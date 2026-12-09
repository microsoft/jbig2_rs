//! Explicit, bounded recovery of supported embedded metadata inconsistencies.

use super::embedded_prescan::{is_prescan_parse_error, parsed_needs_prescan, prescan_embedded};
use super::embedded_recoveries::{
    apply_embedded_edits, collect_segment_windows, plan_pre_page_resource_recoveries,
    plan_retention_recoveries,
};
use super::embedded_stripes::{
    plan_end_of_stripe_recoveries, record_arithmetic_marker, record_page_flags, required_flags,
};
use super::{
    allocation_size, build_document_info, enforce_input_work, enforce_stream_limit,
    enforce_work_limit, parse_sequential, DecodeError, Decoder, DecoderContext, DocumentInfo,
    GlobalSegments, HuffmanTable, LimitExceeded, LimitKind, Limits, MalformedError, Organization,
    ParsedData, ParsedSegment, SegmentType,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

/// Caller-selected policy for embedded JBIG2 streams. Existing APIs stay strict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub enum EmbeddedPolicy {
    /// Apply the same validation as the existing embedded entry points.
    Strict,
    /// Allow only the documented metadata, flag, stripe, and complete-marker recoveries.
    BestEffort,
}

/// A metadata inconsistency explicitly recovered by the embedded policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub enum EmbeddedRecoveryKind {
    /// A page used an intermediate region despite its auxiliary-buffer flag.
    AuxiliaryBuffersFlag,
    /// A page used a refinement region despite its refinement-capability flag.
    RefinementsFlag,
    /// A complete known-length arithmetic generic region ended in FF D0.
    ///
    /// BYTEIN treats this existing marker identically to FF AC; only its
    /// nonstandard terminator code is normalized. Missing bytes are never added.
    ArithmeticTerminatorCode,
    /// Missing advisory retention flag (`retain_this_segment` or
    /// `retain_referred_segment`) on a segment still referenced by a later
    /// segment in the stream or page.
    RetentionFlags,
    /// Exclusive (1-based) or leading-zero `EndOfStripe` row on a known-height
    /// striped page where a subsequent region starts at that exact row.
    EndOfStripeExclusiveRow,
    /// A page-associated non-drawing resource segment (`SymbolDictionary`,
    /// `PatternDictionary`, or `Tables`) appeared before its page's
    /// `PageInformation` segment and was re-associated to page 0.
    PrePageResourceAssociation,
    /// An unretained, unreferenced, fixed-length reserved segment type `1` was skipped.
    UnreferencedReservedType1,
    /// Reserved bit 4 (`0x10`) in region-information flags byte 16 was cleared.
    ReservedRegionBit4,
    /// An empty, unreferenced `EndOfPage` segment with `page == 0` was omitted
    /// in globals or re-associated to the sole open page.
    ZeroAssociatedEndOfPage,
    /// An empty, unreferenced `EndOfPage` segment referencing an already-closed
    /// page was re-associated to the sole open page.
    ClosedPageEndOfPage,
    /// A known-length Huffman text region omitted its final strip end-of-strip OOB.
    MissingFinalHuffmanStripEnd,
    /// A known-length arithmetic text region omitted its final strip end-of-strip OOB.
    MissingFinalArithmeticStripEnd,
    /// Unused refinement-aggregation flags (`SDHUFFAGGINST` / `SDRTEMPLATE`)
    /// and any trailing unused custom `Tables` reference were cleared on a
    /// non-refinement `SymbolDictionary`.
    UnusedSymbolDictionaryAggregationFlags,
    /// An `IntermediateGenericRegion` (`type = 36`) with `data_length = 0xffffffff`
    /// and a complete standard terminator was normalized to known length.
    UnknownLengthIntermediateGenericRegion,
    /// An out-of-range gray-scale pattern index in halftone rendering was
    /// clamped to `pattern_count - 1`.
    HalftonePatternIndexClamped,
    /// Mid-raster `UnexpectedEof` in an MMR generic region was treated as
    /// end-of-stream leaving remaining rows white (`0`).
    TruncatedMmrGenericRegion,
    /// An unreferenced unknown necessary `Extension` segment (`type = 62`,
    /// bit 31 set) was omitted.
    UnknownNecessaryExtension,
}

/// One allowlisted metadata or complete-marker override.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct EmbeddedRecovery {
    /// Segment whose metadata or complete terminator was overridden.
    pub segment: u32,
    /// Affected page number.
    pub page: u32,
    /// Offset of the overridden byte in the supplied stream.
    pub byte_offset: usize,
    /// The specific, allowlisted recovery.
    pub kind: EmbeddedRecoveryKind,
}

/// Successful embedded output and explicit recovery diagnostics.
///
/// An empty `recoveries` list means no source metadata was overridden. Errors
/// never return a partial bitmap. The supplied source and globals are immutable.
#[derive(Debug)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub struct EmbeddedResult<T> {
    /// Inspected metadata or completely decoded document.
    pub value: T,
    /// Every applied recovery, in source page-information order.
    pub recoveries: Vec<EmbeddedRecovery>,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(crate) struct PreparedEmbedded {
    bytes: Option<Vec<u8>>,
    recoveries: Vec<EmbeddedRecovery>,
    pub(crate) limits: Limits,
}

#[cfg(verus_keep_ghost)]
verus! {
    pub(crate) closed spec fn recovery_view(prepared: &PreparedEmbedded) -> Seq<EmbeddedRecovery> {
        prepared.recoveries@
    }

    pub(crate) closed spec fn limits_view(prepared: &PreparedEmbedded) -> Limits {
        prepared.limits
    }

    pub(crate) closed spec fn bytes_view(prepared: &PreparedEmbedded) -> Option<Seq<u8>> {
        match prepared.bytes {
            Some(ref bytes) => Some(bytes@),
            None => None,
        }
    }
}

impl PreparedEmbedded {
    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures
            bytes_view(&out).is_none(),
            recovery_view(&out).len() == 0,
            limits_view(&out) == limits,
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    pub(super) fn strict(limits: Limits) -> Self {
        let prepared = Self {
            bytes: None,
            recoveries: Vec::new(),
            limits,
        };
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(bytes_view);
            reveal(recovery_view);
            reveal(limits_view);
        }
        prepared
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures
            bytes_view(&out) == match bytes { Some(b) => Some(b@), None => None },
            recovery_view(&out) == recoveries@,
            limits_view(&out) == limits,
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    pub(super) fn from_parts(
        bytes: Option<Vec<u8>>,
        recoveries: Vec<EmbeddedRecovery>,
        limits: Limits,
    ) -> Self {
        let prepared = Self {
            bytes,
            recoveries,
            limits,
        };
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(bytes_view);
            reveal(recovery_view);
            reveal(limits_view);
        }
        prepared
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match out {
            Some(bytes) => bytes_view(&self) == Some(bytes@),
            None => bytes_view(&self).is_none(),
        },
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    pub(super) fn into_bytes(self) -> Option<Vec<u8>> {
        #[cfg(verus_keep_ghost)]
        proof! { reveal(bytes_view); }
        self.bytes
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures out == limits_view(self),
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    pub(crate) fn limits(&self) -> Limits {
        #[cfg(verus_keep_ghost)]
        proof! { reveal(limits_view); }
        self.limits
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures out@ == match bytes_view(self) {
            Some(bytes) => bytes,
            None => original@,
        },
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    pub(crate) fn input<'a>(&'a self, original: &'a [u8]) -> &'a [u8] {
        #[cfg(verus_keep_ghost)]
        proof! { reveal(bytes_view); }
        match self.bytes.as_ref() {
            Some(bytes) => bytes,
            None => original,
        }
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match result {
            Ok(value) => match out {
                Ok(output) => output.value == value && output.recoveries@ == recovery_view(&self),
                Err(_) => false,
            },
            Err(error) => out == Err(error),
        },
    ))]
    pub(crate) fn finish<T>(
        self,
        result: Result<T, DecodeError>,
    ) -> Result<EmbeddedResult<T>, DecodeError> {
        #[cfg(verus_keep_ghost)]
        proof! { reveal(recovery_view); }
        Ok(EmbeddedResult {
            value: result?,
            recoveries: self.recoveries,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match result {
            Ok(value) => match out {
                Ok(output) => output.value == value,
                Err(_) => false,
            },
            Err(error) => out == Err(error),
        },
    ))]
    pub(crate) fn finish_with_runtime<T>(
        self,
        result: Result<T, DecodeError>,
        extra: &[EmbeddedRecovery],
    ) -> Result<EmbeddedResult<T>, DecodeError> {
        let value = result?;
        let mut recoveries = self.recoveries;
        let mut idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant idx <= extra@.len(),
            decreases extra@.len() - idx,
        ))]
        while idx < extra.len() {
            recoveries.push(extra[idx]);
            idx += 1;
        }
        Ok(EmbeddedResult { value, recoveries })
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures out.is_ok() == (actual <= limit),
))]
pub(super) fn budget(kind: LimitKind, actual: u64, limit: u64) -> Result<(), DecodeError> {
    if actual > limit {
        return Err(LimitExceeded {
            kind,
            limit,
            actual,
        }
        .into());
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(()) => final(recoveries)@ == old(recoveries)@.push(recovery),
        Err(_) => final(recoveries)@ == old(recoveries)@,
    },
))]
pub(super) fn record(
    recoveries: &mut Vec<EmbeddedRecovery>,
    recovery: EmbeddedRecovery,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    let count = recoveries
        .len()
        .checked_add(1)
        .ok_or(MalformedError::IntegerOverflow)?;
    let bytes = allocation_size::<EmbeddedRecovery>(count)?;
    let total = input_bytes
        .checked_add(bytes)
        .ok_or(MalformedError::IntegerOverflow)?;
    budget(
        LimitKind::RetainedState,
        total,
        limits.max_retained_state_bytes,
    )?;
    budget(
        LimitKind::Memory,
        total,
        limits.max_decoder_managed_memory_bytes,
    )?;
    recoveries
        .try_reserve(1)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: bytes,
        })?;
    recoveries.push(recovery);
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((prepared, parsed)) =>
            (policy == EmbeddedPolicy::Strict ==> (
                bytes_view(&prepared).is_none()
                && recovery_view(&prepared).len() == 0
                && limits_view(&prepared) == *limits
                && parsed.is_none()
            ))
            && limits_view(&prepared).max_work_units <= limits.max_work_units
            && limits_view(&prepared).max_retained_state_bytes <= limits.max_retained_state_bytes
            && limits_view(&prepared).max_decoder_managed_memory_bytes
                <= limits.max_decoder_managed_memory_bytes
            && match bytes_view(&prepared) {
                Some(bytes) => bytes.len() <= input@.len() && parsed.is_none(),
                None => true,
            }
            && match parsed {
                Some((info, _, _)) => super::document_spec::embedded_metadata(&info),
                None => true,
            },
        Err(_) => true,
    },
))]
#[allow(clippy::too_many_lines, clippy::type_complexity)]
pub(crate) fn prepare_for_decode<'a>(
    input: &'a [u8],
    globals: Option<&GlobalSegments>,
    policy: EmbeddedPolicy,
    limits: &Limits,
) -> Result<
    (
        PreparedEmbedded,
        Option<(
            DocumentInfo,
            Vec<ParsedSegment<'a>>,
            Vec<(u32, Box<HuffmanTable>)>,
        )>,
    ),
    DecodeError,
> {
    if let EmbeddedPolicy::Strict = policy {
        let prepared = PreparedEmbedded {
            bytes: None,
            recoveries: Vec::new(),
            limits: *limits,
        };
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(bytes_view);
            reveal(recovery_view);
            reveal(limits_view);
        }
        return Ok((prepared, None));
    }
    enforce_stream_limit(input.len(), limits)?;
    enforce_input_work(input.len(), limits)?;
    let (prescan_bytes, mut recoveries, prescan_work, initial_parsed, initial_tables) =
        match super::parsing_tables::collect_sequential_with_tables(input, limits, false) {
            Ok((parsed_segments, tables)) if !parsed_needs_prescan(&parsed_segments, false) => {
                (None, Vec::new(), 0_u64, Some(parsed_segments), tables)
            }
            Ok(_) => {
                let (bytes, recs, work) = prescan_embedded(input, globals, false, limits)?;
                (bytes, recs, work, None, Vec::new())
            }
            Err(error) if is_prescan_parse_error(&error, false) => {
                let (bytes, recs, work) = prescan_embedded(input, globals, false, limits)?;
                (bytes, recs, work, None, Vec::new())
            }
            Err(error) => return Err(error),
        };
    if let Some(prescanned) = prescan_bytes {
        let mut remaining = *limits;
        budget(LimitKind::Work, prescan_work, remaining.max_work_units)?;
        remaining.max_work_units = remaining
            .max_work_units
            .checked_sub(prescan_work)
            .ok_or(MalformedError::IntegerOverflow)?;
        let (post_prepared, _post_parsed) = prepare_for_decode_parsed(
            &prescanned,
            globals,
            &remaining,
            None,
            Vec::new(),
            &mut recoveries,
        )?;
        let final_bytes = match post_prepared.bytes {
            Some(edited) => edited,
            None => prescanned,
        };
        let mut final_limits = post_prepared.limits;
        let retained = u64::try_from(final_bytes.len())
            .ok()
            .and_then(|n| {
                allocation_size::<EmbeddedRecovery>(recoveries.len())
                    .ok()
                    .and_then(|r| n.checked_add(r))
            })
            .ok_or(MalformedError::IntegerOverflow)?;
        budget(
            LimitKind::RetainedState,
            retained,
            final_limits.max_retained_state_bytes,
        )?;
        budget(
            LimitKind::Memory,
            retained,
            final_limits.max_decoder_managed_memory_bytes,
        )?;
        final_limits.max_retained_state_bytes = final_limits
            .max_retained_state_bytes
            .checked_sub(retained)
            .ok_or(MalformedError::IntegerOverflow)?;
        final_limits.max_decoder_managed_memory_bytes = final_limits
            .max_decoder_managed_memory_bytes
            .checked_sub(retained)
            .ok_or(MalformedError::IntegerOverflow)?;
        let prepared = PreparedEmbedded {
            bytes: Some(final_bytes),
            recoveries,
            limits: final_limits,
        };
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(bytes_view);
            reveal(limits_view);
        }
        return Ok((prepared, None));
    }
    prepare_for_decode_parsed(
        input,
        globals,
        limits,
        initial_parsed,
        initial_tables,
        &mut recoveries,
    )
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((prepared, parsed)) =>
            limits_view(&prepared).max_work_units <= limits.max_work_units
            && limits_view(&prepared).max_retained_state_bytes <= limits.max_retained_state_bytes
            && limits_view(&prepared).max_decoder_managed_memory_bytes
                <= limits.max_decoder_managed_memory_bytes
            && match bytes_view(&prepared) {
                Some(bytes) => bytes.len() <= input@.len() && parsed.is_none(),
                None => true,
            }
            && match parsed {
                Some((info, _, _)) => super::document_spec::embedded_metadata(&info),
                None => true,
            },
        Err(_) => true,
    },
))]
#[allow(clippy::too_many_lines, clippy::type_complexity)]
fn prepare_for_decode_parsed<'a>(
    input: &'a [u8],
    globals: Option<&GlobalSegments>,
    limits: &Limits,
    initial_parsed: Option<Vec<ParsedSegment<'a>>>,
    initial_tables: Vec<(u32, Box<HuffmanTable>)>,
    prior_recoveries: &mut Vec<EmbeddedRecovery>,
) -> Result<
    (
        PreparedEmbedded,
        Option<(
            DocumentInfo,
            Vec<ParsedSegment<'a>>,
            Vec<(u32, Box<HuffmanTable>)>,
        )>,
    ),
    DecodeError,
> {
    let parsed_segments = match initial_parsed {
        Some(segs) => segs,
        None => parse_sequential(input, limits, false)?,
    };
    enforce_work_limit(input.len(), &parsed_segments, limits)?;

    let input_bytes = u64::try_from(input.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let count =
        u64::try_from(parsed_segments.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut page_count = 0_u64;
    let mut first_page = 0_u32;
    let mut has_end_of_stripe = false;
    let mut has_pre_page_resource = false;
    let mut pc_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant pc_idx <= parsed_segments@.len(),
        decreases parsed_segments@.len() - pc_idx,
    ))]
    while pc_idx < parsed_segments.len() {
        let seg = &parsed_segments[pc_idx];
        match seg.header.segment_type {
            SegmentType::PageInformation => {
                if page_count == 0 {
                    first_page = seg.header.page_association;
                }
                page_count = page_count
                    .checked_add(1)
                    .ok_or(MalformedError::IntegerOverflow)?;
            }
            SegmentType::EndOfStripe => {
                has_end_of_stripe = true;
            }
            SegmentType::SymbolDictionary
            | SegmentType::PatternDictionary
            | SegmentType::Tables => {
                let page = seg.header.page_association;
                if page > 0 && (page_count == 0 || page_count > 1 || page != first_page) {
                    has_pre_page_resource = true;
                }
            }
            _ => {}
        }
        pc_idx += 1;
    }
    let references = super::references::count_total_references(&parsed_segments)?;
    let mut extra_work = count
        .checked_mul(page_count)
        .and_then(|work| work.checked_add(input_bytes))
        .and_then(|work| work.checked_add(count))
        .and_then(|work| work.checked_add(references))
        .ok_or(MalformedError::IntegerOverflow)?;
    budget(LimitKind::Work, extra_work, limits.max_work_units)?;

    let mut recoveries = Vec::new();
    let mut edits = Vec::new();

    let mut has_retention_recovery = false;
    if references > 0 {
        if parsed_segments.len() > 64 {
            has_retention_recovery = true;
        } else {
            let mut s_idx = 0_usize;
            #[cfg_attr(verus_keep_ghost, verus_spec(
                invariant s_idx <= parsed_segments@.len(),
                decreases parsed_segments@.len() - s_idx,
            ))]
            while s_idx < parsed_segments.len() && !has_retention_recovery {
                let seg = &parsed_segments[s_idx];
                if !seg.header.retention_flags.values.is_empty()
                    && !seg.header.retention_flags.retain_this_segment()
                {
                    let mut o_idx = 0_usize;
                    #[cfg_attr(verus_keep_ghost, verus_spec(
                        invariant o_idx <= parsed_segments@.len(),
                        decreases parsed_segments@.len() - o_idx,
                    ))]
                    while o_idx < parsed_segments.len() && !has_retention_recovery {
                        let other = &parsed_segments[o_idx];
                        if other.header.number > seg.header.number {
                            let mut r_idx = 0_usize;
                            #[cfg_attr(verus_keep_ghost, verus_spec(
                                invariant r_idx <= other.header.referred_segments@.len(),
                                decreases other.header.referred_segments@.len() - r_idx,
                            ))]
                            while r_idx < other.header.referred_segments.len() {
                                if other.header.referred_segments[r_idx] == seg.header.number {
                                    has_retention_recovery = true;
                                    break;
                                }
                                r_idx += 1;
                            }
                        }
                        o_idx += 1;
                    }
                }
                let mut r_idx = 0_usize;
                #[cfg_attr(verus_keep_ghost, verus_spec(
                    invariant r_idx <= seg.header.referred_segments@.len(),
                    decreases seg.header.referred_segments@.len() - r_idx,
                ))]
                while r_idx < seg.header.referred_segments.len() && !has_retention_recovery {
                    if seg.header.retention_flags.retain_referred_segment(r_idx) == Some(false) {
                        let referred = seg.header.referred_segments[r_idx];
                        let mut o_idx = 0_usize;
                        #[cfg_attr(verus_keep_ghost, verus_spec(
                            invariant o_idx <= parsed_segments@.len(),
                            decreases parsed_segments@.len() - o_idx,
                        ))]
                        while o_idx < parsed_segments.len() && !has_retention_recovery {
                            let other = &parsed_segments[o_idx];
                            if other.header.number > seg.header.number {
                                let mut ref_pos = 0_usize;
                                #[cfg_attr(verus_keep_ghost, verus_spec(
                                    invariant ref_pos <= other.header.referred_segments@.len(),
                                    decreases other.header.referred_segments@.len() - ref_pos,
                                ))]
                                while ref_pos < other.header.referred_segments.len() {
                                    if other.header.referred_segments[ref_pos] == referred {
                                        has_retention_recovery = true;
                                        break;
                                    }
                                    ref_pos += 1;
                                }
                            }
                            o_idx += 1;
                        }
                    }
                    r_idx += 1;
                }
                s_idx += 1;
            }
        }
    }

    if has_pre_page_resource || has_retention_recovery || has_end_of_stripe {
        let windows = collect_segment_windows(&parsed_segments, input.len())?;
        if has_pre_page_resource {
            plan_pre_page_resource_recoveries(
                input,
                &parsed_segments,
                &windows,
                &mut recoveries,
                &mut edits,
                input_bytes,
                limits,
            )?;
        }
        if has_retention_recovery {
            plan_retention_recoveries(
                input,
                &parsed_segments,
                &windows,
                globals,
                &mut recoveries,
                &mut edits,
                input_bytes,
                limits,
            )?;
        }
        if has_end_of_stripe {
            plan_end_of_stripe_recoveries(
                input,
                &parsed_segments,
                &windows,
                &mut recoveries,
                &mut edits,
                input_bytes,
                limits,
            )?;
        }
    }

    let mut offset = 0_usize;
    let mut index = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= parsed_segments@.len(),
            offset <= input@.len(),
        decreases parsed_segments@.len() - index,
    ))]
    while index < parsed_segments.len() {
        let segment = &parsed_segments[index];
        let payload_start = offset
            .checked_add(segment.header.byte_length)
            .ok_or(MalformedError::IntegerOverflow)?;
        let end = payload_start
            .checked_add(segment.payload.len())
            .ok_or(MalformedError::IntegerOverflow)?;
        if end > input.len() {
            return Err(MalformedError::InvalidPageState(
                "embedded segment windows exceed stream length",
            )
            .into());
        }
        if let ParsedData::Page(_) = segment.data {
            let flag_offset = payload_start
                .checked_add(16)
                .ok_or(MalformedError::IntegerOverflow)?;
            let flags = *input
                .get(flag_offset)
                .ok_or(MalformedError::InvalidPageState(
                    "page-information flag offset is outside the stream",
                ))?;
            let required = required_flags(&parsed_segments, segment.header.page_association);
            record_page_flags(
                &mut recoveries,
                &mut edits,
                &segment.header,
                flag_offset,
                flags,
                required,
                input_bytes,
                limits,
            )?;
        } else {
            record_arithmetic_marker(
                &mut recoveries,
                &mut edits,
                segment,
                payload_start,
                input_bytes,
                limits,
            )?;
        }
        offset = end;
        index += 1;
    }
    if offset != input.len() {
        return Err(MalformedError::InvalidPageState(
            "embedded segment windows do not cover the stream",
        )
        .into());
    }

    let had_prior = !prior_recoveries.is_empty();
    let retained = if recoveries.is_empty() {
        0
    } else {
        input_bytes
            .checked_add(allocation_size::<EmbeddedRecovery>(recoveries.len())?)
            .ok_or(MalformedError::IntegerOverflow)?
    };
    let (bytes, parsed) = if recoveries.is_empty() {
        if had_prior {
            (None, None)
        } else {
            let info = build_document_info(
                Organization::Sequential,
                None,
                &parsed_segments,
                limits,
                globals,
                true,
            )?;
            (None, Some((info, parsed_segments, initial_tables)))
        }
    } else {
        extra_work = extra_work
            .checked_add(input_bytes)
            .ok_or(MalformedError::IntegerOverflow)?;
        budget(LimitKind::Work, extra_work, limits.max_work_units)?;
        (Some(apply_embedded_edits(input, &edits)?), None)
    };
    let mut rec_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant rec_idx <= recoveries@.len(),
        decreases recoveries@.len() - rec_idx,
    ))]
    while rec_idx < recoveries.len() {
        record(prior_recoveries, recoveries[rec_idx], input_bytes, limits)?;
        rec_idx += 1;
    }
    let out_recoveries = if had_prior { Vec::new() } else { recoveries };
    let mut remaining = *limits;
    remaining.max_work_units = remaining
        .max_work_units
        .checked_sub(extra_work)
        .ok_or(MalformedError::IntegerOverflow)?;
    remaining.max_retained_state_bytes = remaining
        .max_retained_state_bytes
        .checked_sub(retained)
        .ok_or(MalformedError::IntegerOverflow)?;
    remaining.max_decoder_managed_memory_bytes = remaining
        .max_decoder_managed_memory_bytes
        .checked_sub(retained)
        .ok_or(MalformedError::IntegerOverflow)?;
    let prepared = PreparedEmbedded {
        bytes,
        recoveries: out_recoveries,
        limits: remaining,
    };
    #[cfg(verus_keep_ghost)]
    proof! {
        reveal(bytes_view);
        reveal(limits_view);
    }
    Ok((prepared, parsed))
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(prepared) =>
            (policy == EmbeddedPolicy::Strict ==> (
                bytes_view(&prepared).is_none()
                && recovery_view(&prepared).len() == 0
                && limits_view(&prepared) == *limits
            ))
            && limits_view(&prepared).max_work_units <= limits.max_work_units
            && limits_view(&prepared).max_retained_state_bytes <= limits.max_retained_state_bytes
            && limits_view(&prepared).max_decoder_managed_memory_bytes
                <= limits.max_decoder_managed_memory_bytes
            && match bytes_view(&prepared) {
                Some(bytes) => bytes.len() <= input@.len(),
                None => true,
            },
        Err(_) => true,
    },
))]
pub(crate) fn prepare(
    input: &[u8],
    globals: Option<&GlobalSegments>,
    policy: EmbeddedPolicy,
    limits: &Limits,
) -> Result<PreparedEmbedded, DecodeError> {
    let (prepared, _parsed) = prepare_for_decode(input, globals, policy, limits)?;
    Ok(prepared)
}

impl Decoder {
    /// Inspects an embedded stream with an explicit, observable recovery policy.
    ///
    /// Best effort overrides inconsistent page auxiliary/refinement flags
    /// (T.88 7.4.8.5) and normalizes an existing FF D0 marker at the exact end of
    /// a known-length arithmetic generic region to FF AC (E.2.9, E.3.3).
    /// It never adds compressed data or repairs framing or dimensions.
    /// Preparation debits work and temporary storage from the existing budgets;
    /// any later resource error reports the remaining effective budget.
    ///
    /// # Errors
    ///
    /// Returns typed validation, resource or allocation errors. There is no retry.
    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match out {
            Ok(output) => super::document_spec::embedded_metadata(&output.value),
            Err(_) => true,
        },
    ))]
    pub fn inspect_embedded_with_policy(
        &self,
        input: &[u8],
        globals: Option<&GlobalSegments>,
        policy: EmbeddedPolicy,
    ) -> Result<EmbeddedResult<DocumentInfo>, DecodeError> {
        let prepared = prepare(input, globals, policy, self.limits())?;
        let result =
            Decoder::new(prepared.limits).inspect_embedded_internal(prepared.input(input), globals);
        prepared.finish(result)
    }
}

impl DecoderContext<'_> {
    /// Inspects with the explicit policy of [`Decoder::inspect_embedded_with_policy`].
    ///
    /// # Errors
    ///
    /// Returns the same typed errors and always performs normal context cleanup.
    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(
        ensures super::document_spec::decoder_context_finished(old(self), final(self)),
    ))]
    pub fn inspect_embedded_with_policy(
        &mut self,
        input: &[u8],
        globals: Option<&GlobalSegments>,
        policy: EmbeddedPolicy,
    ) -> Result<EmbeddedResult<DocumentInfo>, DecodeError> {
        let result = self
            .decoder
            .inspect_embedded_with_policy(input, globals, policy);
        self.finish_call();
        result
    }
}
