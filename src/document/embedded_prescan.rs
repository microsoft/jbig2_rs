//! Bounded, single-pass `EmbeddedPolicy::BestEffort` pre-scan for framing and
//! header-level recoveries (#284, #285, #286) before `parse_sequential`.
//!
//! When a stream requires no pre-scan edits, this pass returns `None` without
//! allocating or copying the input bytes.

use super::embedded::{budget, record, EmbeddedRecovery, EmbeddedRecoveryKind};
use super::embedded_prescan_sd::{emit_header_without_ref, trailing_unused_tables_ref_index};
use super::parsing::{find_unknown_generic_length, read_be_u32_at, read_payload};
use super::{
    allocation_size, keyed_insert, parse_segment_header, ByteReader, DecodeError, GlobalSegments,
    LimitKind, Limits, MalformedError, SegmentType,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures out == matches!(
        kind,
        SegmentType::IntermediateTextRegion
            | SegmentType::ImmediateTextRegion
            | SegmentType::ImmediateLosslessTextRegion
            | SegmentType::IntermediateHalftoneRegion
            | SegmentType::ImmediateHalftoneRegion
            | SegmentType::ImmediateLosslessHalftoneRegion
            | SegmentType::IntermediateGenericRegion
            | SegmentType::ImmediateGenericRegion
            | SegmentType::ImmediateLosslessGenericRegion
            | SegmentType::IntermediateGenericRefinementRegion
            | SegmentType::ImmediateGenericRefinementRegion
            | SegmentType::ImmediateLosslessGenericRefinementRegion
    ),
))]
fn is_region_segment(kind: SegmentType) -> bool {
    matches!(
        kind,
        SegmentType::IntermediateTextRegion
            | SegmentType::ImmediateTextRegion
            | SegmentType::ImmediateLosslessTextRegion
            | SegmentType::IntermediateHalftoneRegion
            | SegmentType::ImmediateHalftoneRegion
            | SegmentType::ImmediateLosslessHalftoneRegion
            | SegmentType::IntermediateGenericRegion
            | SegmentType::ImmediateGenericRegion
            | SegmentType::ImmediateLosslessGenericRegion
            | SegmentType::IntermediateGenericRefinementRegion
            | SegmentType::ImmediateGenericRefinementRegion
            | SegmentType::ImmediateLosslessGenericRefinementRegion
    )
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Some(idx) => idx < list@.len() && list@[idx as int] == page,
        None => true,
    },
))]
fn find_page(list: &[u32], page: u32) -> Option<usize> {
    let mut i = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= list@.len(),
        decreases list@.len() - i,
    ))]
    while i < list.len() {
        if list[i] == page {
            return Some(i);
        }
        i += 1;
    }
    None
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires start <= end <= input@.len(),
    ensures match out {
        Ok(()) => final(bytes)@ == old(bytes)@ + input@.subrange(start as int, end as int),
        Err(_) => final(bytes)@ == old(bytes)@,
    },
))]
fn append_slice(
    bytes: &mut Vec<u8>,
    input: &[u8],
    start: usize,
    end: usize,
) -> Result<(), DecodeError> {
    let count = end - start;
    bytes
        .try_reserve(count)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: count as u64,
        })?;
    let mut index = start;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            start <= index <= end <= input@.len(),
            bytes@ == old(bytes)@ + input@.subrange(start as int, index as int),
        decreases end - index,
    ))]
    while index < end {
        bytes.push(input[index]);
        index += 1;
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(
    requires offset + 4 <= bytes@.len(),
    ensures final(bytes)@.len() == old(bytes)@.len(),
))]
#[allow(clippy::cast_possible_truncation)]
fn write_be_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset] = (value >> 24) as u8;
    bytes[offset + 1] = (value >> 16) as u8;
    bytes[offset + 2] = (value >> 8) as u8;
    bytes[offset + 3] = value as u8;
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(()) => final(bytes)@.len() == old(bytes)@.len(),
        Err(_) => true,
    },
))]
#[allow(clippy::cast_possible_truncation)]
fn patch_page_association(
    bytes: &mut [u8],
    offset: usize,
    width: usize,
    page: u32,
) -> Result<(), DecodeError> {
    let end = offset
        .checked_add(width)
        .ok_or(MalformedError::IntegerOverflow)?;
    if end > bytes.len() {
        return Err(MalformedError::IntegerOverflow.into());
    }
    if width == 1 {
        let Ok(byte) = u8::try_from(page) else {
            return Err(MalformedError::IntegerOverflow.into());
        };
        bytes[offset] = byte;
        Ok(())
    } else if width == 4 {
        write_be_u32(bytes, offset, page);
        Ok(())
    } else {
        Err(MalformedError::IntegerOverflow.into())
    }
}

/// Ensures `out` is initialized with `input[..prefix_end]` the first time a
/// pre-scan recovery triggers.
#[cfg_attr(verus_keep_ghost, verus_spec(out_res =>
    requires
        prefix_end <= input@.len(),
        match *old(out) {
            Some(ref bytes) => bytes@.len() <= prefix_end,
            None => true,
        },
    ensures match out_res {
        Ok(()) => match *final(out) {
            Some(ref bytes) => bytes@.len() <= prefix_end,
            None => false,
        },
        Err(_) => true,
    },
))]
fn ensure_buffer(
    out: &mut Option<Vec<u8>>,
    input: &[u8],
    prefix_end: usize,
) -> Result<(), DecodeError> {
    if out.is_none() {
        let mut bytes = Vec::new();
        bytes
            .try_reserve(input.len())
            .map_err(|_| DecodeError::Allocation {
                requested_bytes: input.len() as u64,
            })?;
        append_slice(&mut bytes, input, 0, prefix_end)?;
        *out = Some(bytes);
    }
    Ok(())
}

/// Bounded pre-scan pass for `EmbeddedPolicy::BestEffort`.
///
/// Handles framing and header-level recoveries that must run before strict
/// `parse_sequential`:
/// - `#284` #1: `UnreferencedReservedType1` (omit fixed-length unretained type 1)
/// - `#284` #2: `ReservedRegionBit4` (clear bit 4 `0x10` in region flags byte 16)
/// - `#284` #3: `ZeroAssociatedEndOfPage` / `ClosedPageEndOfPage`
/// - `#285`: `UnusedSymbolDictionaryAggregationFlags` (clear `0x1080` and drop trailing unused `Tables` ref)
/// - `#286` #1: `UnknownLengthIntermediateGenericRegion` (normalize unknown-length type 36)
/// - `#286` #4: `UnknownNecessaryExtension` (omit unknown necessary type 62 extension)
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((maybe_bytes, _recoveries, _work)) => match maybe_bytes {
            Some(bytes) => bytes@.len() <= input@.len(),
            None => true,
        },
        Err(_) => true,
    },
))]
#[allow(
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::type_complexity,
    clippy::checked_conversions
)]
pub(super) fn prescan_embedded(
    input: &[u8],
    globals: Option<&GlobalSegments>,
    is_globals: bool,
    limits: &Limits,
) -> Result<(Option<Vec<u8>>, Vec<EmbeddedRecovery>, u64), DecodeError> {
    let input_bytes = u64::try_from(input.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut reader = ByteReader::new(input);
    let mut out: Option<Vec<u8>> = None;
    let mut recoveries: Vec<EmbeddedRecovery> = Vec::new();
    let mut open: Vec<u32> = Vec::new();
    let mut closed: Vec<u32> = Vec::new();
    let mut seen_types: Vec<(u32, SegmentType)> = Vec::new();
    let mut segments = 0_usize;
    let mut pages_seen = 0_usize;
    let mut extra_work = input_bytes;
    budget(LimitKind::Work, extra_work, limits.max_work_units)?;

    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            reader.position <= reader.bytes@.len(),
            reader.bytes@ == input@,
            match out {
                Some(ref bytes) => bytes@.len() <= reader.position,
                None => true,
            },
        decreases reader.bytes@.len() - reader.position,
    ))]
    while reader.remaining() != 0 {
        super::enforce_segment_limit(segments, limits)?;
        segments += 1;
        let start = reader.position();
        let available = reader.remaining_bytes();

        // #284 #1: Unreferenced, unretained, fixed-length reserved segment type 1.
        if available.len() >= 11 && available[4] == 1 && available[5] == 0 {
            let number = read_be_u32_at(available, 0);
            let page = u32::from(available[6]);
            let page_ok = if is_globals {
                page == 0
            } else {
                page == 0 || find_page(&open, page).is_some()
            };
            let length = read_be_u32_at(available, 7);
            if !page_ok || length == u32::MAX {
                return Err(MalformedError::ReservedSegmentType(1).into());
            }
            let length_usize =
                usize::try_from(length).map_err(|_| MalformedError::IntegerOverflow)?;
            reader.read_bytes(11)?;
            reader.read_bytes(length_usize)?;
            ensure_buffer(&mut out, input, start)?;
            record(
                &mut recoveries,
                EmbeddedRecovery {
                    segment: number,
                    page,
                    byte_offset: start,
                    kind: EmbeddedRecoveryKind::UnreferencedReservedType1,
                },
                input_bytes,
                limits,
            )?;
            continue;
        }

        // Parse segment header; handle #286 #1 (unknown-length type 36) if rejected solely for it.
        let header_res = parse_segment_header(&mut reader, limits);
        let header = match header_res {
            Ok(h) => h,
            Err(DecodeError::Malformed(MalformedError::InvalidUnknownSegmentLength(36)))
                if !is_globals =>
            {
                let payload_start = reader.position();
                let header_len = payload_start
                    .checked_sub(start)
                    .ok_or(MalformedError::IntegerOverflow)?;
                if header_len < 11 || payload_start > input.len() {
                    return Err(MalformedError::InvalidUnknownSegmentLength(36).into());
                }
                let number = read_be_u32_at(input, start);
                let flags_byte = input[start + 4];
                let page_width: usize = if flags_byte & 0x40 != 0 { 4 } else { 1 };
                let page_offset = payload_start
                    .checked_sub(4 + page_width)
                    .ok_or(MalformedError::IntegerOverflow)?;
                if page_offset < start + 5 {
                    return Err(MalformedError::InvalidUnknownSegmentLength(36).into());
                }
                let page = if page_width == 4 {
                    read_be_u32_at(input, page_offset)
                } else {
                    u32::from(input[page_offset])
                };
                let remaining = reader.remaining_bytes();
                let total_payload_len = find_unknown_generic_length(remaining, limits)?;
                if total_payload_len < 24 || total_payload_len > remaining.len() {
                    return Err(MalformedError::MissingGenericRegionTerminator.into());
                }
                let mmr = (remaining[17] & 0x01) != 0;
                let row_count = read_be_u32_at(remaining, total_payload_len - 4);
                let strip_tail: usize = if mmr { 6 } else { 4 };
                let norm_payload_len = total_payload_len - strip_tail;
                let norm_len_u32 =
                    u32::try_from(norm_payload_len).map_err(|_| MalformedError::IntegerOverflow)?;
                let mut region_flags = remaining[16];
                let clear_bit4 = (region_flags & 0xf0) == 0x10;
                if clear_bit4 {
                    region_flags &= !0x10;
                }

                reader.read_bytes(total_payload_len)?;
                ensure_buffer(&mut out, input, start)?;
                let buf = out.as_mut().ok_or(MalformedError::IntegerOverflow)?;
                let out_header_start = buf.len();
                append_slice(buf, input, start, payload_start)?;
                let out_len_offset = out_header_start + header_len - 4;
                write_be_u32(buf, out_len_offset, norm_len_u32);
                let out_payload_start = buf.len();
                append_slice(buf, input, payload_start, payload_start + norm_payload_len)?;
                write_be_u32(buf, out_payload_start + 4, row_count);
                if clear_bit4 {
                    buf[out_payload_start + 16] = region_flags;
                }

                let type_bytes = allocation_size::<(u32, SegmentType)>(
                    seen_types
                        .len()
                        .checked_add(1)
                        .ok_or(MalformedError::IntegerOverflow)?,
                )?;
                budget(
                    LimitKind::Memory,
                    type_bytes,
                    limits.max_decoder_managed_memory_bytes,
                )?;
                seen_types
                    .try_reserve(1)
                    .map_err(|_| DecodeError::Allocation {
                        requested_bytes: type_bytes,
                    })?;
                let _ = keyed_insert(
                    &mut seen_types,
                    number,
                    SegmentType::IntermediateGenericRegion,
                );
                record(
                    &mut recoveries,
                    EmbeddedRecovery {
                        segment: number,
                        page,
                        byte_offset: payload_start - 4,
                        kind: EmbeddedRecoveryKind::UnknownLengthIntermediateGenericRegion,
                    },
                    input_bytes,
                    limits,
                )?;
                if clear_bit4 {
                    record(
                        &mut recoveries,
                        EmbeddedRecovery {
                            segment: number,
                            page,
                            byte_offset: payload_start + 16,
                            kind: EmbeddedRecoveryKind::ReservedRegionBit4,
                        },
                        input_bytes,
                        limits,
                    )?;
                }
                continue;
            }
            Err(error) => return Err(error),
        };

        let payload_start = reader.position();
        let payload = read_payload(&mut reader, &header, limits)?;
        let end = reader.position();
        if end > input.len() || start > payload_start || payload_start > end {
            return Err(MalformedError::IntegerOverflow.into());
        }

        // #286 #4: Omit unknown necessary Extension segments (type 62, bit 31 set).
        if header.segment_type == SegmentType::Extension && payload.len() >= 4 {
            let ext_type = read_be_u32_at(payload, 0);
            if (ext_type & 0x8000_0000) != 0 {
                ensure_buffer(&mut out, input, start)?;
                record(
                    &mut recoveries,
                    EmbeddedRecovery {
                        segment: header.number,
                        page: header.page_association,
                        byte_offset: start,
                        kind: EmbeddedRecoveryKind::UnknownNecessaryExtension,
                    },
                    input_bytes,
                    limits,
                )?;
                continue;
            }
        }

        // #284 #3 (globals): Omit empty, unreferenced EndOfPage with page == 0 in globals.
        if is_globals
            && header.segment_type == SegmentType::EndOfPage
            && header.page_association == 0
            && payload.is_empty()
            && header.referred_segments.is_empty()
        {
            ensure_buffer(&mut out, input, start)?;
            record(
                &mut recoveries,
                EmbeddedRecovery {
                    segment: header.number,
                    page: 0,
                    byte_offset: start,
                    kind: EmbeddedRecoveryKind::ZeroAssociatedEndOfPage,
                },
                input_bytes,
                limits,
            )?;
            continue;
        }

        // Track segment type for #285 Tables reference classification.
        {
            let type_bytes = allocation_size::<(u32, SegmentType)>(
                seen_types
                    .len()
                    .checked_add(1)
                    .ok_or(MalformedError::IntegerOverflow)?,
            )?;
            budget(
                LimitKind::Memory,
                type_bytes,
                limits.max_decoder_managed_memory_bytes,
            )?;
            seen_types
                .try_reserve(1)
                .map_err(|_| DecodeError::Allocation {
                    requested_bytes: type_bytes,
                })?;
            let _ = keyed_insert(&mut seen_types, header.number, header.segment_type);
        }

        let mut effective_page = header.page_association;
        let mut eop_patch: Option<(usize, usize, u32, EmbeddedRecoveryKind)> = None;

        if !is_globals {
            if header.segment_type == SegmentType::PageInformation {
                super::enforce_page_limit(pages_seen, limits)?;
                pages_seen += 1;
                let req = allocation_size::<u32>(
                    open.len()
                        .checked_add(1)
                        .ok_or(MalformedError::IntegerOverflow)?,
                )?;
                open.try_reserve(1).map_err(|_| DecodeError::Allocation {
                    requested_bytes: req,
                })?;
                open.push(effective_page);
            } else if header.segment_type == SegmentType::EndOfPage {
                let mut owner_index = find_page(&open, effective_page);
                if (effective_page == 0 || owner_index.is_none())
                    && payload.is_empty()
                    && header.referred_segments.is_empty()
                    && open.len() == 1
                {
                    let kind = if effective_page == 0 {
                        Some(EmbeddedRecoveryKind::ZeroAssociatedEndOfPage)
                    } else if find_page(&closed, effective_page).is_some() {
                        Some(EmbeddedRecoveryKind::ClosedPageEndOfPage)
                    } else {
                        None
                    };
                    if let Some(kind) = kind {
                        let target_page = open[0];
                        let flag_offset = start
                            .checked_add(4)
                            .ok_or(MalformedError::IntegerOverflow)?;
                        let flags = *input
                            .get(flag_offset)
                            .ok_or(MalformedError::IntegerOverflow)?;
                        let width: usize = if flags & 0x40 != 0 { 4 } else { 1 };
                        let fits = width == 4 || target_page <= u32::from(u8::MAX);
                        let tail_len = 4 + width;
                        if fits
                            && payload_start >= tail_len
                            && payload_start - tail_len >= start + 5
                        {
                            let offset = payload_start - tail_len;
                            effective_page = target_page;
                            owner_index = Some(0);
                            eop_patch = Some((offset, width, target_page, kind));
                        }
                    }
                }
                if let Some(index) = owner_index {
                    let closed_page = open.remove(index);
                    let req = allocation_size::<u32>(
                        closed
                            .len()
                            .checked_add(1)
                            .ok_or(MalformedError::IntegerOverflow)?,
                    )?;
                    closed.try_reserve(1).map_err(|_| DecodeError::Allocation {
                        requested_bytes: req,
                    })?;
                    closed.push(closed_page);
                }
            }
        }

        // #284 #2: Reserved region flags bit 4 (0x10) when flags & 0xf0 == 0x10.
        let clear_region_bit4 = is_region_segment(header.segment_type)
            && payload.len() >= 17
            && (payload[16] & 0xf0) == 0x10;

        // #285: Non-refinement SymbolDictionary with unused SDHUFFAGGINST / SDRTEMPLATE bits.
        let sd_fix: Option<(u16, Option<usize>)> =
            if header.segment_type == SegmentType::SymbolDictionary && payload.len() >= 10 {
                let sdflags = ((u16::from(payload[0])) << 8) | u16::from(payload[1]);
                let refagg = (sdflags & 0x0002) != 0;
                if (sdflags & 0xe000) == 0 && !refagg && (sdflags & 0x1080) != 0 {
                    let drop_ref =
                        trailing_unused_tables_ref_index(&header, sdflags, &seen_types, globals);
                    Some((sdflags & !0x1080, drop_ref))
                } else {
                    None
                }
            } else {
                None
            };

        let needs_edit = eop_patch.is_some() || clear_region_bit4 || sd_fix.is_some();
        if needs_edit {
            ensure_buffer(&mut out, input, start)?;
        }

        if let Some(buf) = out.as_mut() {
            let out_start = buf.len();
            if let Some((new_sdflags, Some(drop_idx))) = sd_fix {
                if header.byte_length != payload_start - start {
                    return Err(MalformedError::IntegerOverflow.into());
                }
                emit_header_without_ref(buf, input, start, &header, drop_idx)?;
                let out_payload_start = buf.len();
                append_slice(buf, input, payload_start, end)?;
                if out_payload_start + 1 >= buf.len() {
                    return Err(MalformedError::IntegerOverflow.into());
                }
                buf[out_payload_start] = ((new_sdflags >> 8) & 0xff) as u8;
                buf[out_payload_start + 1] = (new_sdflags & 0xff) as u8;
            } else {
                append_slice(buf, input, start, end)?;
                if let Some((offset, width, target_page, _)) = eop_patch {
                    let rel = offset
                        .checked_sub(start)
                        .ok_or(MalformedError::IntegerOverflow)?;
                    patch_page_association(buf, out_start + rel, width, target_page)?;
                }
                if clear_region_bit4 {
                    let rel = (payload_start - start) + 16;
                    buf[out_start + rel] &= !0x10;
                }
                if let Some((new_sdflags, None)) = sd_fix {
                    let rel = payload_start - start;
                    buf[out_start + rel] = ((new_sdflags >> 8) & 0xff) as u8;
                    buf[out_start + rel + 1] = (new_sdflags & 0xff) as u8;
                }
            }
        }

        if let Some((offset, _width, target_page, kind)) = eop_patch {
            record(
                &mut recoveries,
                EmbeddedRecovery {
                    segment: header.number,
                    page: target_page,
                    byte_offset: offset,
                    kind,
                },
                input_bytes,
                limits,
            )?;
        }
        if clear_region_bit4 {
            record(
                &mut recoveries,
                EmbeddedRecovery {
                    segment: header.number,
                    page: effective_page,
                    byte_offset: payload_start + 16,
                    kind: EmbeddedRecoveryKind::ReservedRegionBit4,
                },
                input_bytes,
                limits,
            )?;
        }
        if sd_fix.is_some() {
            record(
                &mut recoveries,
                EmbeddedRecovery {
                    segment: header.number,
                    page: effective_page,
                    byte_offset: payload_start,
                    kind: EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags,
                },
                input_bytes,
                limits,
            )?;
        }
    }

    if out.is_some() {
        extra_work = extra_work
            .checked_add(input_bytes)
            .ok_or(MalformedError::IntegerOverflow)?;
        budget(LimitKind::Work, extra_work, limits.max_work_units)?;
    }
    Ok((out, recoveries, extra_work))
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) fn is_prescan_parse_error(error: &DecodeError, is_globals: bool) -> bool {
    match error {
        DecodeError::Malformed(MalformedError::ReservedSegmentType(1))
        | DecodeError::Unsupported(crate::UnsupportedFeature::Extension(_)) => true,
        DecodeError::Malformed(MalformedError::InvalidUnknownSegmentLength(36)) => !is_globals,
        _ => false,
    }
}

/// Zero-allocation fast check on already-parsed segments for whether
/// `prescan_embedded` needs to normalize `#284` #2/#3 or `#285`.
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) fn parsed_needs_prescan(
    segments: &[super::ParsedSegment<'_>],
    is_globals: bool,
) -> bool {
    let mut i = 0_usize;
    let mut open_count = 0_usize;
    let mut single_open_page = 0_u32;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= segments@.len(),
            open_count <= i,
        decreases segments@.len() - i,
    ))]
    while i < segments.len() {
        let seg = &segments[i];
        let kind = seg.header.segment_type;
        if kind == SegmentType::SymbolDictionary && seg.payload.len() >= 10 {
            let sdflags = ((u16::from(seg.payload[0])) << 8) | u16::from(seg.payload[1]);
            if (sdflags & 0xe000) == 0 && (sdflags & 0x0002) == 0 && (sdflags & 0x1080) != 0 {
                return true;
            }
        }
        if is_globals {
            if kind == SegmentType::EndOfPage
                && seg.header.page_association == 0
                && seg.payload.is_empty()
                && seg.header.referred_segments.is_empty()
            {
                return true;
            }
        } else {
            if is_region_segment(kind)
                && seg.payload.len() >= 17
                && (seg.payload[16] & 0xf0) == 0x10
            {
                return true;
            }
            if kind == SegmentType::PageInformation {
                open_count += 1;
                if open_count == 1 {
                    single_open_page = seg.header.page_association;
                }
            } else if kind == SegmentType::EndOfPage {
                let page = seg.header.page_association;
                if seg.payload.is_empty() && seg.header.referred_segments.is_empty() {
                    if page == 0 || (open_count == 1 && page != single_open_page) {
                        return true;
                    }
                    if open_count == 1 && page == single_open_page {
                        open_count = 0;
                    } else if open_count > 1 {
                        // Multiple simultaneously open pages: defer exact check to prescan.
                        return true;
                    }
                }
            }
        }
        i += 1;
    }
    false
}
