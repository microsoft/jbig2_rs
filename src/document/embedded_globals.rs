//! `EmbeddedPolicy::BestEffort` globals-stream preparation (#278, #284, #285, #286).

use super::embedded::{
    budget, record, EmbeddedPolicy, EmbeddedRecovery, EmbeddedResult, PreparedEmbedded,
};
#[cfg(verus_keep_ghost)]
use super::embedded::{bytes_view, limits_view, recovery_view};
use super::embedded_prescan::{is_prescan_parse_error, parsed_needs_prescan, prescan_embedded};
use super::embedded_recoveries::{
    apply_embedded_edits, collect_segment_windows, plan_retention_recoveries,
};
use super::{
    allocation_size, enforce_input_work, enforce_stream_limit, enforce_work_limit,
    parse_sequential, DecodeError, Decoder, DecoderContext, GlobalSegments, LimitKind, Limits,
    MalformedError, ParsedSegment,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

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
pub(crate) fn prepare_globals(
    input: &[u8],
    policy: EmbeddedPolicy,
    limits: &Limits,
) -> Result<PreparedEmbedded, DecodeError> {
    if let EmbeddedPolicy::Strict = policy {
        return Ok(PreparedEmbedded::strict(*limits));
    }
    enforce_stream_limit(input.len(), limits)?;
    enforce_input_work(input.len(), limits)?;
    let (prescan_bytes, mut recoveries, prescan_work, initial_parsed) =
        match parse_sequential(input, limits, false) {
            Ok(parsed_segments) if !parsed_needs_prescan(&parsed_segments, true) => {
                (None, Vec::new(), 0_u64, Some(parsed_segments))
            }
            Ok(_) => {
                let (bytes, recs, work) = prescan_embedded(input, None, true, limits)?;
                (bytes, recs, work, None)
            }
            Err(error) if is_prescan_parse_error(&error, true) => {
                let (bytes, recs, work) = prescan_embedded(input, None, true, limits)?;
                (bytes, recs, work, None)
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
        let post_prepared = prepare_globals_parsed(&prescanned, &remaining, None, &mut recoveries)?;
        let final_limits = post_prepared.limits();
        let final_bytes = match post_prepared.into_bytes() {
            Some(edited) => edited,
            None => prescanned,
        };
        let mut final_limits = final_limits;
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
        return Ok(PreparedEmbedded::from_parts(
            Some(final_bytes),
            recoveries,
            final_limits,
        ));
    }
    prepare_globals_parsed(input, limits, initial_parsed, &mut recoveries)
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(prepared) =>
            limits_view(&prepared).max_work_units <= limits.max_work_units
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
fn prepare_globals_parsed(
    input: &[u8],
    limits: &Limits,
    initial_parsed: Option<Vec<ParsedSegment<'_>>>,
    prior_recoveries: &mut Vec<EmbeddedRecovery>,
) -> Result<PreparedEmbedded, DecodeError> {
    let global_segments = match initial_parsed {
        Some(segs) => segs,
        None => parse_sequential(input, limits, false)?,
    };
    let mut seg_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant seg_idx <= global_segments@.len(),
        decreases global_segments@.len() - seg_idx,
    ))]
    while seg_idx < global_segments.len() {
        let seg = &global_segments[seg_idx];
        if seg.header.page_association != 0 {
            return Err(MalformedError::InvalidPageAssociation {
                segment: seg.header.number,
                page: seg.header.page_association,
            }
            .into());
        }
        seg_idx += 1;
    }
    enforce_work_limit(input.len(), &global_segments, limits)?;
    let windows = collect_segment_windows(&global_segments, input.len())?;

    let input_bytes = u64::try_from(input.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let count =
        u64::try_from(global_segments.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let references = super::references::count_total_references(&global_segments)?;
    let mut extra_work = input_bytes
        .checked_add(count)
        .and_then(|work| work.checked_add(references))
        .ok_or(MalformedError::IntegerOverflow)?;
    budget(LimitKind::Work, extra_work, limits.max_work_units)?;

    let mut recoveries = Vec::new();
    let mut edits = Vec::new();
    plan_retention_recoveries(
        input,
        &global_segments,
        &windows,
        None,
        &mut recoveries,
        &mut edits,
        input_bytes,
        limits,
    )?;

    let had_prior = !prior_recoveries.is_empty();
    let retained = if recoveries.is_empty() {
        0
    } else {
        input_bytes
            .checked_add(allocation_size::<EmbeddedRecovery>(recoveries.len())?)
            .ok_or(MalformedError::IntegerOverflow)?
    };
    let bytes = if recoveries.is_empty() {
        None
    } else {
        extra_work = extra_work
            .checked_add(input_bytes)
            .ok_or(MalformedError::IntegerOverflow)?;
        budget(LimitKind::Work, extra_work, limits.max_work_units)?;
        Some(apply_embedded_edits(input, &edits)?)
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
    Ok(PreparedEmbedded::from_parts(
        bytes,
        out_recoveries,
        remaining,
    ))
}

impl Decoder {
    /// Parses and validates an immutable embedded global-segment stream with an
    /// explicit recovery policy.
    ///
    /// Under [`EmbeddedPolicy::BestEffort`], supported non-strict metadata and
    /// framing inconsistencies in global segments are normalized before running
    /// the strict [`Decoder::parse_globals`] validator.
    ///
    /// # Errors
    ///
    /// Returns the same typed errors as [`Decoder::parse_globals`].
    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match out {
            Ok(output) => super::document_spec::global_segment_count(&output.value)
                == super::document_spec::global_depth_count(&output.value),
            Err(_) => true,
        },
    ))]
    pub fn parse_globals_with_policy(
        &self,
        input: &[u8],
        policy: EmbeddedPolicy,
    ) -> Result<EmbeddedResult<GlobalSegments>, DecodeError> {
        let prepared = prepare_globals(input, policy, self.limits())?;
        let result = Decoder::new(prepared.limits()).parse_globals(prepared.input(input));
        prepared.finish(result)
    }
}

impl DecoderContext<'_> {
    /// Parses global segments with the explicit policy of
    /// [`Decoder::parse_globals_with_policy`].
    ///
    /// # Errors
    ///
    /// Returns the same typed errors and always performs normal context cleanup.
    #[cfg_attr(verus_keep_ghost, verus_verify)]
    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures
            super::document_spec::decoder_context_finished(old(self), final(self)),
            match out {
                Ok(output) => super::document_spec::global_segment_count(&output.value)
                    == super::document_spec::global_depth_count(&output.value),
                Err(_) => true,
            },
    ))]
    pub fn parse_globals_with_policy(
        &mut self,
        input: &[u8],
        policy: EmbeddedPolicy,
    ) -> Result<EmbeddedResult<GlobalSegments>, DecodeError> {
        let result = self.decoder.parse_globals_with_policy(input, policy);
        self.finish_call();
        result
    }
}
