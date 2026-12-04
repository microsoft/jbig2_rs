//! Bounded `EndOfStripe` exclusive/leading-zero recovery planner (#279).

use super::embedded::{budget, record, EmbeddedRecovery, EmbeddedRecoveryKind};
use super::embedded_recoveries::{push_edit, ByteEdit, SegmentWindow};
use super::{
    allocation_size, keyed_get_mut, keyed_insert, DecodeError, LimitKind, Limits, MalformedError,
    ParsedData, ParsedSegment, SegmentType,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Debug, Clone, Copy)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
struct KnownPageStripeState {
    width: u32,
    height: u32,
    last_stripe_end: Option<u32>,
    open_stripe_max_row: Option<u32>,
    closed: bool,
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn is_immediate_region(segment_type: SegmentType) -> bool {
    matches!(
        segment_type,
        SegmentType::ImmediateTextRegion
            | SegmentType::ImmediateLosslessTextRegion
            | SegmentType::ImmediateHalftoneRegion
            | SegmentType::ImmediateLosslessHalftoneRegion
            | SegmentType::ImmediateGenericRegion
            | SegmentType::ImmediateLosslessGenericRegion
            | SegmentType::ImmediateGenericRefinementRegion
            | SegmentType::ImmediateLosslessGenericRefinementRegion
    )
}

#[cfg_attr(verus_keep_ghost, verus_spec(
    requires offset + 4 <= p@.len(),
))]
fn read_be_u32(p: &[u8], offset: usize) -> u32 {
    (u32::from(p[offset]) << 24)
        | (u32::from(p[offset + 1]) << 16)
        | (u32::from(p[offset + 2]) << 8)
        | u32::from(p[offset + 3])
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn immediate_region_box(segment: &ParsedSegment<'_>) -> Option<(u32, u32, u32, u32)> {
    if !is_immediate_region(segment.header.segment_type) || segment.payload.len() < 17 {
        return None;
    }
    let p = segment.payload;
    let width = read_be_u32(p, 0);
    let height = read_be_u32(p, 4);
    let x = read_be_u32(p, 8);
    let y = read_be_u32(p, 12);
    Some((width, height, x, y))
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn has_subsequent_immediate_region_at_row(
    segments: &[ParsedSegment<'_>],
    start_index: usize,
    page: u32,
    page_width: u32,
    page_height: u32,
    target_row: u32,
) -> bool {
    if start_index >= segments.len() {
        return false;
    }
    let mut j = start_index + 1;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant j <= segments@.len(),
        decreases segments@.len() - j,
    ))]
    while j < segments.len() {
        let seg = &segments[j];
        if seg.header.page_association == page {
            if matches!(
                seg.header.segment_type,
                SegmentType::EndOfPage | SegmentType::EndOfStripe
            ) {
                return false;
            }
            if let Some((w, h, x, y)) = immediate_region_box(seg) {
                if w > 0 && h > 0 && x < page_width && y < page_height && y == target_row {
                    return true;
                }
            }
        }
        j += 1;
    }
    false
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn segment_is_referenced(segments: &[ParsedSegment<'_>], target: u32) -> bool {
    let mut i = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant i <= segments@.len(),
        decreases segments@.len() - i,
    ))]
    while i < segments.len() {
        let refs = &segments[i].header.referred_segments;
        let mut r = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant r <= refs@.len(),
            decreases refs@.len() - r,
        ))]
        while r < refs.len() {
            if refs[r] == target {
                return true;
            }
            r += 1;
        }
        i += 1;
    }
    false
}

#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires
        windows@.len() == segments@.len(),
        forall|i: int| 0 <= i < windows@.len() ==> (
            windows@[i].header_start <= windows@[i].payload_start
            && windows@[i].payload_start <= windows@[i].end
            && windows@[i].end <= input@.len()
            && windows@[i].end - windows@[i].payload_start
                == segments@[i].payload@.len()
        ),
))]
pub(super) fn plan_end_of_stripe_recoveries(
    input: &[u8],
    segments: &[ParsedSegment<'_>],
    windows: &[SegmentWindow],
    recoveries: &mut Vec<EmbeddedRecovery>,
    edits: &mut Vec<ByteEdit>,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    #[cfg_attr(not(verus_keep_ghost), allow(unused_variables))]
    let input_len = input.len();
    let mut known_pages: Vec<(u32, KnownPageStripeState)> = Vec::new();
    let max_pages = segments.len().min(limits.max_pages as usize);
    let table_bytes = allocation_size::<(u32, KnownPageStripeState)>(max_pages)?;
    budget(
        LimitKind::Memory,
        table_bytes,
        limits.max_decoder_managed_memory_bytes,
    )?;
    known_pages
        .try_reserve(max_pages)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: table_bytes,
        })?;

    let mut idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            idx <= segments@.len(),
            input_len == input@.len(),
            windows@.len() == segments@.len(),
            forall|i: int| 0 <= i < windows@.len() ==> (
                windows@[i].header_start <= windows@[i].payload_start
                && windows@[i].payload_start <= windows@[i].end
                && windows@[i].end <= input@.len()
                && windows@[i].end - windows@[i].payload_start
                    == segments@[i].payload@.len()
            ),
        decreases segments@.len() - idx,
    ))]
    while idx < segments.len() {
        let seg = &segments[idx];
        let page = seg.header.page_association;
        if let ParsedData::Page(page_info) = seg.data {
            if let Some(height) = page_info.height {
                if page_info.striped && page > 0 && known_pages.len() < max_pages {
                    let _ = keyed_insert(
                        &mut known_pages,
                        page,
                        KnownPageStripeState {
                            width: page_info.width,
                            height,
                            last_stripe_end: None,
                            open_stripe_max_row: None,
                            closed: false,
                        },
                    );
                }
            }
        } else if page > 0 {
            if let Some(state) = keyed_get_mut(&mut known_pages, page) {
                if !state.closed {
                    match (&seg.header.segment_type, &seg.data) {
                        (SegmentType::EndOfPage, _) => {
                            state.closed = true;
                        }
                        (SegmentType::EndOfStripe, ParsedData::EndOfStripe(row)) => {
                            let row = *row;
                            let open_ok = match state.open_stripe_max_row {
                                Some(max_row) => max_row < row,
                                None => true,
                            };
                            let has_next_at_row = open_ok
                                && has_subsequent_immediate_region_at_row(
                                    segments,
                                    idx,
                                    page,
                                    state.width,
                                    state.height,
                                    row,
                                );
                            let win = windows[idx];
                            if has_next_at_row && row > 0 {
                                let normalized_row = row - 1;
                                let strictly_increasing = match state.last_stripe_end {
                                    Some(prev) => normalized_row > prev,
                                    None => true,
                                };
                                if strictly_increasing && seg.payload.len() == 4 {
                                    let encoded = [
                                        ((normalized_row >> 24) & 0xff) as u8,
                                        ((normalized_row >> 16) & 0xff) as u8,
                                        ((normalized_row >> 8) & 0xff) as u8,
                                        (normalized_row & 0xff) as u8,
                                    ];
                                    #[cfg(verus_keep_ghost)]
                                    proof! {
                                        assert(win.payload_start + 4 <= win.end);
                                        assert(win.end <= input@.len());
                                    }
                                    let mut b = 0_usize;
                                    #[cfg_attr(verus_keep_ghost, verus_spec(
                                        invariant
                                            b <= 4,
                                            win.payload_start + 4 <= input_len,
                                            input_len == input@.len(),
                                        decreases 4 - b,
                                    ))]
                                    while b < 4 {
                                        push_edit(
                                            edits,
                                            ByteEdit::SetByte {
                                                offset: win.payload_start + b,
                                                value: encoded[b],
                                            },
                                        )?;
                                        b += 1;
                                    }
                                    record(
                                        recoveries,
                                        EmbeddedRecovery {
                                            segment: seg.header.number,
                                            page,
                                            byte_offset: win.payload_start,
                                            kind: EmbeddedRecoveryKind::EndOfStripeExclusiveRow,
                                        },
                                        input_bytes,
                                        limits,
                                    )?;
                                    state.last_stripe_end = Some(normalized_row);
                                    state.open_stripe_max_row = None;
                                } else {
                                    state.last_stripe_end = Some(row);
                                    state.open_stripe_max_row = None;
                                }
                            } else if has_next_at_row
                                && row == 0
                                && state.last_stripe_end.is_none()
                                && state.open_stripe_max_row.is_none()
                                && seg.header.referred_segments.is_empty()
                                && !segment_is_referenced(segments, seg.header.number)
                            {
                                push_edit(
                                    edits,
                                    ByteEdit::RemoveRange {
                                        start: win.header_start,
                                        end: win.end,
                                    },
                                )?;
                                record(
                                    recoveries,
                                    EmbeddedRecovery {
                                        segment: seg.header.number,
                                        page,
                                        byte_offset: win.header_start,
                                        kind: EmbeddedRecoveryKind::EndOfStripeExclusiveRow,
                                    },
                                    input_bytes,
                                    limits,
                                )?;
                            } else {
                                state.last_stripe_end = Some(row);
                                state.open_stripe_max_row = None;
                            }
                        }
                        _ => {
                            if let Some((w, h, x, y)) = immediate_region_box(seg) {
                                if w > 0 && h > 0 && x < state.width && y < state.height {
                                    let bottom = u64::from(y)
                                        .saturating_add(u64::from(h))
                                        .min(u64::from(state.height));
                                    if bottom > 0 {
                                        let end_row = (bottom - 1) as u32;
                                        state.open_stripe_max_row = match state.open_stripe_max_row
                                        {
                                            Some(prev) if prev >= end_row => Some(prev),
                                            _ => Some(end_row),
                                        };
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        idx += 1;
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures (out & !0x22u8) == 0u8,
))]
pub(super) fn required_flags(segments: &[super::ParsedSegment<'_>], page: u32) -> u8 {
    let mut required = 0_u8;
    let mut index = 0_usize;
    #[cfg(verus_keep_ghost)]
    proof! {
        assert((0u8 & !0x22u8) == 0u8) by (bit_vector);
    }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= segments@.len(),
            (required & !0x22u8) == 0u8,
        decreases segments@.len() - index,
    ))]
    while index < segments.len() {
        let region = &segments[index].header;
        if region.page_association == page {
            let add = match region.segment_type {
                SegmentType::IntermediateTextRegion
                | SegmentType::IntermediateHalftoneRegion
                | SegmentType::IntermediateGenericRegion => 0x20,
                SegmentType::IntermediateGenericRefinementRegion => 0x22,
                SegmentType::ImmediateGenericRefinementRegion
                | SegmentType::ImmediateLosslessGenericRefinementRegion => 0x02,
                _ => 0,
            };
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(((required | add) & !0x22u8) == 0u8) by (bit_vector)
                    requires (required & !0x22u8) == 0u8,
                        add == 0u8 || add == 0x02u8 || add == 0x20u8 || add == 0x22u8;
            }
            required |= add;
        }
        index += 1;
    }
    required
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures
        final(recoveries)@.len() >= old(recoveries)@.len(),
        final(recoveries)@.len() <= old(recoveries)@.len() + 2,
))]
#[allow(clippy::too_many_arguments)]
pub(super) fn record_page_flags(
    recoveries: &mut Vec<EmbeddedRecovery>,
    edits: &mut Vec<ByteEdit>,
    header: &super::SegmentHeader,
    flag_offset: usize,
    flags: u8,
    required: u8,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    if required & 0x20 != 0 && flags & 0x20 == 0 {
        push_edit(
            edits,
            ByteEdit::OrBit {
                offset: flag_offset,
                mask: 0x20,
            },
        )?;
        record(
            recoveries,
            EmbeddedRecovery {
                segment: header.number,
                page: header.page_association,
                byte_offset: flag_offset,
                kind: EmbeddedRecoveryKind::AuxiliaryBuffersFlag,
            },
            input_bytes,
            limits,
        )?;
    }
    if required & 0x02 != 0 && flags & 0x02 == 0 {
        push_edit(
            edits,
            ByteEdit::OrBit {
                offset: flag_offset,
                mask: 0x02,
            },
        )?;
        record(
            recoveries,
            EmbeddedRecovery {
                segment: header.number,
                page: header.page_association,
                byte_offset: flag_offset,
                kind: EmbeddedRecoveryKind::RefinementsFlag,
            },
            input_bytes,
            limits,
        )?;
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures
        final(recoveries)@.len() >= old(recoveries)@.len(),
        final(recoveries)@.len() <= old(recoveries)@.len() + 1,
))]
pub(super) fn record_arithmetic_marker(
    recoveries: &mut Vec<EmbeddedRecovery>,
    edits: &mut Vec<ByteEdit>,
    segment: &super::ParsedSegment<'_>,
    offset: usize,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    if matches!(
        segment.header.segment_type,
        SegmentType::IntermediateGenericRegion
            | SegmentType::ImmediateGenericRegion
            | SegmentType::ImmediateLosslessGenericRegion
    ) && segment.header.data_length.is_some()
        && matches!(segment.payload.get(17), Some(flags) if *flags & 1 == 0)
        && segment.payload.ends_with(&[0xff, 0xd0])
    {
        let (_, header_length) =
            crate::generic_region::parse_generic_region_header(segment.payload, limits)
                .map_err(DecodeError::from)?;
        let coded_length = segment
            .payload
            .len()
            .checked_sub(header_length)
            .ok_or(MalformedError::IntegerOverflow)?;
        if coded_length < 2 {
            return Err(MalformedError::InvalidGenericRegion(
                crate::GenericRegionErrorKind::InvalidArithmeticTerminator,
            )
            .into());
        }
        let byte_offset = offset
            .checked_add(segment.payload.len())
            .and_then(|end| end.checked_sub(1))
            .ok_or(MalformedError::IntegerOverflow)?;
        push_edit(
            edits,
            ByteEdit::SetByte {
                offset: byte_offset,
                value: 0xac,
            },
        )?;
        record(
            recoveries,
            EmbeddedRecovery {
                segment: segment.header.number,
                page: segment.header.page_association,
                byte_offset,
                kind: EmbeddedRecoveryKind::ArithmeticTerminatorCode,
            },
            input_bytes,
            limits,
        )?;
    }
    Ok(())
}
