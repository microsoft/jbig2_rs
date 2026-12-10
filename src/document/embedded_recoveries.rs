//! Bounded recovery planners and byte-edit application for `EmbeddedPolicy::BestEffort`.

use super::embedded::{budget, record, EmbeddedRecovery, EmbeddedRecoveryKind};
use super::{
    allocation_size, keyed_get, keyed_get_mut, keyed_index, keyed_insert, DecodeError,
    GlobalSegments, LimitKind, Limits, MalformedError, ParsedSegment, SegmentType,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[derive(Debug, Clone, Copy)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) struct SegmentWindow {
    pub(super) header_start: usize,
    pub(super) payload_start: usize,
    pub(super) end: usize,
}

#[derive(Debug, Clone, Copy)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) enum ByteEdit {
    OrBit { offset: usize, mask: u8 },
    SetByte { offset: usize, value: u8 },
    RemoveRange { start: usize, end: usize },
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(()) => final(edits)@ == old(edits)@.push(edit),
        Err(_) => final(edits)@ == old(edits)@,
    },
))]
pub(super) fn push_edit(edits: &mut Vec<ByteEdit>, edit: ByteEdit) -> Result<(), DecodeError> {
    let count = edits
        .len()
        .checked_add(1)
        .ok_or(MalformedError::IntegerOverflow)?;
    let requested_bytes = allocation_size::<ByteEdit>(count)?;
    edits
        .try_reserve(1)
        .map_err(|_| DecodeError::Allocation { requested_bytes })?;
    edits.push(edit);
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(windows) =>
            windows@.len() == segments@.len()
            && forall|i: int| 0 <= i < windows@.len() ==> (
                windows@[i].header_start <= windows@[i].payload_start
                && windows@[i].payload_start <= windows@[i].end
                && windows@[i].end <= input_len
                && windows@[i].payload_start - windows@[i].header_start
                    == segments@[i].header.byte_length
                && windows@[i].end - windows@[i].payload_start
                    == segments@[i].payload@.len()
            ),
        Err(_) => true,
    },
))]
pub(super) fn collect_segment_windows(
    segments: &[ParsedSegment<'_>],
    input_len: usize,
) -> Result<Vec<SegmentWindow>, DecodeError> {
    let mut windows: Vec<SegmentWindow> = Vec::new();
    let requested_bytes = allocation_size::<SegmentWindow>(segments.len())?;
    windows
        .try_reserve(segments.len())
        .map_err(|_| DecodeError::Allocation { requested_bytes })?;
    let mut offset = 0_usize;
    let mut index = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= segments@.len(),
            windows@.len() == index,
            offset <= input_len,
            forall|i: int| 0 <= i < index ==> (
                windows@[i].header_start <= windows@[i].payload_start
                && windows@[i].payload_start <= windows@[i].end
                && windows@[i].end <= input_len
                && windows@[i].payload_start - windows@[i].header_start
                    == segments@[i].header.byte_length
                && windows@[i].end - windows@[i].payload_start
                    == segments@[i].payload@.len()
            ),
        decreases segments@.len() - index,
    ))]
    while index < segments.len() {
        let segment = &segments[index];
        let header_start = offset;
        let payload_start = header_start
            .checked_add(segment.header.byte_length)
            .ok_or(MalformedError::IntegerOverflow)?;
        let end = payload_start
            .checked_add(segment.payload.len())
            .ok_or(MalformedError::IntegerOverflow)?;
        if end > input_len {
            return Err(MalformedError::InvalidPageState(
                "embedded segment windows exceed stream length",
            )
            .into());
        }
        windows.push(SegmentWindow {
            header_start,
            payload_start,
            end,
        });
        offset = end;
        index += 1;
    }
    if offset != input_len {
        return Err(MalformedError::InvalidPageState(
            "embedded segment windows do not cover the stream",
        )
        .into());
    }
    Ok(windows)
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        header_start + header_len <= input@.len(),
    ensures match out {
        Ok((byte_offset, mask)) =>
            byte_offset >= header_start + 5
            && byte_offset < header_start + header_len
            && byte_offset < input@.len()
            && mask != 0u8
            && (((input@[(header_start + 5) as int] >> 5u8) <= 4u8) ==> (mask & 0xe0u8) == 0u8),
        Err(_) => true,
    },
))]
#[allow(clippy::cast_possible_truncation)]
pub(super) fn retention_bit_location(
    input: &[u8],
    header_start: usize,
    header_len: usize,
    bit_index: usize,
    segment_number: u32,
    referred: u32,
) -> Result<(usize, u8), DecodeError> {
    let header_end = header_start
        .checked_add(header_len)
        .ok_or(MalformedError::IntegerOverflow)?;
    let count_offset = header_start
        .checked_add(5)
        .ok_or(MalformedError::IntegerOverflow)?;
    if count_offset >= header_end || count_offset >= input.len() {
        return Err(MalformedError::InvalidRetentionFlags {
            segment: segment_number,
            referred,
        }
        .into());
    }
    let count_byte = input[count_offset];
    let count_code = count_byte >> 5_u8;
    if count_code <= 4 {
        if bit_index > count_code as usize {
            return Err(MalformedError::InvalidRetentionFlags {
                segment: segment_number,
                referred,
            }
            .into());
        }
        let shift = bit_index as u8;
        let mask = 1_u8 << shift;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(shift <= 4u8);
            assert(mask != 0u8 && (mask & 0xe0u8) == 0u8) by (bit_vector)
                requires shift <= 4u8, mask == (1u8 << shift);
        }
        Ok((count_offset, mask))
    } else if count_code == 7 {
        let byte_rel = bit_index / 8;
        let bit_in_byte = (bit_index % 8) as u8;
        let long_base = header_start
            .checked_add(9)
            .ok_or(MalformedError::IntegerOverflow)?;
        let byte_offset = long_base
            .checked_add(byte_rel)
            .ok_or(MalformedError::IntegerOverflow)?;
        if byte_offset >= header_end || byte_offset >= input.len() {
            return Err(MalformedError::InvalidRetentionFlags {
                segment: segment_number,
                referred,
            }
            .into());
        }
        let mask = 1_u8 << bit_in_byte;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert(mask != 0u8) by (bit_vector)
                requires bit_in_byte < 8u8, mask == (1u8 << bit_in_byte);
        }
        Ok((byte_offset, mask))
    } else {
        Err(MalformedError::InvalidRetentionFlags {
            segment: segment_number,
            referred,
        }
        .into())
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[cfg_attr(verus_keep_ghost, verus_verify)]
pub(super) fn plan_retention_recoveries(
    input: &[u8],
    segments: &[ParsedSegment<'_>],
    globals: Option<&GlobalSegments>,
    recoveries: &mut Vec<EmbeddedRecovery>,
    edits: &mut Vec<ByteEdit>,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    if segments.len() <= 64 {
        let mut needs_scan = false;
        let mut s_idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant s_idx <= segments@.len(),
            decreases segments@.len() - s_idx,
        ))]
        while s_idx < segments.len() {
            let seg = &segments[s_idx];
            if !seg.header.retention_flags.values.is_empty()
                && !seg.header.retention_flags.retain_this_segment()
            {
                let mut o_idx = 0_usize;
                #[cfg_attr(verus_keep_ghost, verus_spec(
                    invariant o_idx <= segments@.len(),
                    decreases segments@.len() - o_idx,
                ))]
                while o_idx < segments.len() {
                    let other = &segments[o_idx];
                    if other.header.number > seg.header.number {
                        let mut r_idx = 0_usize;
                        #[cfg_attr(verus_keep_ghost, verus_spec(
                            invariant r_idx <= other.header.referred_segments@.len(),
                            decreases other.header.referred_segments@.len() - r_idx,
                        ))]
                        while r_idx < other.header.referred_segments.len() {
                            if other.header.referred_segments[r_idx] == seg.header.number {
                                needs_scan = true;
                                break;
                            }
                            r_idx += 1;
                        }
                    }
                    if needs_scan {
                        break;
                    }
                    o_idx += 1;
                }
            }
            let mut r_idx = 0_usize;
            #[cfg_attr(verus_keep_ghost, verus_spec(
                invariant r_idx <= seg.header.referred_segments@.len(),
                decreases seg.header.referred_segments@.len() - r_idx,
            ))]
            while !needs_scan && r_idx < seg.header.referred_segments.len() {
                if seg.header.retention_flags.retain_referred_segment(r_idx) == Some(false) {
                    let referred = seg.header.referred_segments[r_idx];
                    let mut o_idx = 0_usize;
                    #[cfg_attr(verus_keep_ghost, verus_spec(
                        invariant o_idx <= segments@.len(),
                        decreases segments@.len() - o_idx,
                    ))]
                    while o_idx < segments.len() {
                        let other = &segments[o_idx];
                        if other.header.number > seg.header.number {
                            let mut ref_pos = 0_usize;
                            #[cfg_attr(verus_keep_ghost, verus_spec(
                                invariant ref_pos <= other.header.referred_segments@.len(),
                                decreases other.header.referred_segments@.len() - ref_pos,
                            ))]
                            while ref_pos < other.header.referred_segments.len() {
                                if other.header.referred_segments[ref_pos] == referred {
                                    needs_scan = true;
                                    break;
                                }
                                ref_pos += 1;
                            }
                        }
                        if needs_scan {
                            break;
                        }
                        o_idx += 1;
                    }
                }
                r_idx += 1;
            }
            if needs_scan {
                break;
            }
            s_idx += 1;
        }
        if !needs_scan {
            return Ok(());
        }
    }
    let windows = collect_segment_windows(segments, input.len())?;
    let mut local_indexes: Vec<(u32, usize)> = Vec::new();
    let local_bytes = allocation_size::<(u32, usize)>(segments.len())?;
    budget(
        LimitKind::Memory,
        local_bytes,
        limits.max_decoder_managed_memory_bytes,
    )?;
    local_indexes
        .try_reserve(segments.len())
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: local_bytes,
        })?;
    let mut idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant idx <= segments@.len(),
        decreases segments@.len() - idx,
    ))]
    while idx < segments.len() {
        let _ = keyed_insert(&mut local_indexes, segments[idx].header.number, idx);
        idx += 1;
    }

    let global_count = match globals {
        Some(state) => state.types.len(),
        None => 0,
    };
    let max_tracked = segments
        .len()
        .checked_add(global_count)
        .ok_or(MalformedError::IntegerOverflow)?;
    let mut last_references: Vec<(u32, u32)> = Vec::new();
    let ref_bytes = allocation_size::<(u32, u32)>(max_tracked)?;
    budget(
        LimitKind::Memory,
        ref_bytes,
        limits.max_decoder_managed_memory_bytes,
    )?;
    last_references
        .try_reserve(max_tracked)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: ref_bytes,
        })?;

    let mut seg_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant seg_idx <= segments@.len(),
        decreases segments@.len() - seg_idx,
    ))]
    while seg_idx < segments.len() {
        let seg = &segments[seg_idx];
        let mut r_idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant r_idx <= seg.header.referred_segments@.len(),
            decreases seg.header.referred_segments@.len() - r_idx,
        ))]
        while r_idx < seg.header.referred_segments.len() {
            let referred = seg.header.referred_segments[r_idx];
            let exists_local = keyed_index(&local_indexes, referred).is_some();
            let exists_global = match globals {
                Some(state) => keyed_index(&state.types, referred).is_some(),
                None => false,
            };
            if exists_local || exists_global {
                if let Some(last) = keyed_get_mut(&mut last_references, referred) {
                    if seg.header.number > *last {
                        *last = seg.header.number;
                    }
                } else {
                    let _ = keyed_insert(&mut last_references, referred, seg.header.number);
                }
            }
            r_idx += 1;
        }
        seg_idx += 1;
    }

    let mut s_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            s_idx <= segments@.len(),
            windows@.len() == segments@.len(),
            forall|i: int| 0 <= i < windows@.len() ==> (
                windows@[i].header_start <= windows@[i].payload_start
                && windows@[i].payload_start <= windows@[i].end
                && windows@[i].end <= input@.len()
                && windows@[i].payload_start - windows@[i].header_start
                    == segments@[i].header.byte_length
            ),
        decreases segments@.len() - s_idx,
    ))]
    while s_idx < segments.len() {
        let seg = &segments[s_idx];
        let win = windows[s_idx];
        if let Some(&last) = keyed_get(&last_references, seg.header.number) {
            if last > seg.header.number
                && !seg.header.retention_flags.values.is_empty()
                && !seg.header.retention_flags.retain_this_segment()
            {
                let (byte_offset, mask) = retention_bit_location(
                    input,
                    win.header_start,
                    seg.header.byte_length,
                    0,
                    seg.header.number,
                    seg.header.number,
                )?;
                push_edit(
                    edits,
                    ByteEdit::OrBit {
                        offset: byte_offset,
                        mask,
                    },
                )?;
                record(
                    recoveries,
                    EmbeddedRecovery {
                        segment: seg.header.number,
                        page: seg.header.page_association,
                        byte_offset,
                        kind: EmbeddedRecoveryKind::RetentionFlags,
                    },
                    input_bytes,
                    limits,
                )?;
            }
        }
        let mut r_idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                s_idx < segments@.len(),
                windows@.len() == segments@.len(),
                seg == &segments@[s_idx as int],
                win == windows@[s_idx as int],
                win.header_start + seg.header.byte_length <= input@.len(),
                r_idx <= seg.header.referred_segments@.len(),
            decreases seg.header.referred_segments@.len() - r_idx,
        ))]
        while r_idx < seg.header.referred_segments.len() {
            let referred = seg.header.referred_segments[r_idx];
            if let Some(&last) = keyed_get(&last_references, referred) {
                if last != seg.header.number
                    && seg.header.retention_flags.retain_referred_segment(r_idx) == Some(false)
                {
                    let bit_index = r_idx
                        .checked_add(1)
                        .ok_or(MalformedError::IntegerOverflow)?;
                    let (byte_offset, mask) = retention_bit_location(
                        input,
                        win.header_start,
                        seg.header.byte_length,
                        bit_index,
                        seg.header.number,
                        referred,
                    )?;
                    push_edit(
                        edits,
                        ByteEdit::OrBit {
                            offset: byte_offset,
                            mask,
                        },
                    )?;
                    record(
                        recoveries,
                        EmbeddedRecovery {
                            segment: seg.header.number,
                            page: seg.header.page_association,
                            byte_offset,
                            kind: EmbeddedRecoveryKind::RetentionFlags,
                        },
                        input_bytes,
                        limits,
                    )?;
                }
            }
            r_idx += 1;
        }
        s_idx += 1;
    }
    Ok(())
}

#[allow(clippy::too_many_lines)]
#[cfg_attr(verus_keep_ghost, verus_spec(
    requires
        windows@.len() == segments@.len(),
        forall|i: int| 0 <= i < windows@.len() ==> (
            windows@[i].header_start <= windows@[i].payload_start
            && windows@[i].payload_start <= windows@[i].end
            && windows@[i].end <= input@.len()
            && windows@[i].payload_start - windows@[i].header_start
                == segments@[i].header.byte_length
        ),
))]
pub(super) fn plan_pre_page_resource_recoveries(
    input: &[u8],
    segments: &[ParsedSegment<'_>],
    windows: &[SegmentWindow],
    recoveries: &mut Vec<EmbeddedRecovery>,
    edits: &mut Vec<ByteEdit>,
    input_bytes: u64,
    limits: &Limits,
) -> Result<(), DecodeError> {
    let mut first_page_info: Vec<(u32, usize)> = Vec::new();
    let max_pages = segments.len().min(limits.max_pages as usize);
    let table_bytes = allocation_size::<(u32, usize)>(max_pages)?;
    budget(
        LimitKind::Memory,
        table_bytes,
        limits.max_decoder_managed_memory_bytes,
    )?;
    first_page_info
        .try_reserve(max_pages)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: table_bytes,
        })?;
    let mut idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant idx <= segments@.len(),
        decreases segments@.len() - idx,
    ))]
    while idx < segments.len() {
        let seg = &segments[idx];
        if matches!(seg.header.segment_type, SegmentType::PageInformation)
            && seg.header.page_association > 0
            && first_page_info.len() < max_pages
        {
            let _ = keyed_insert(&mut first_page_info, seg.header.page_association, idx);
        }
        idx += 1;
    }

    let mut s_idx = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            s_idx <= segments@.len(),
            windows@.len() == segments@.len(),
            forall|i: int| 0 <= i < windows@.len() ==> (
                windows@[i].header_start <= windows@[i].payload_start
                && windows@[i].payload_start <= windows@[i].end
                && windows@[i].end <= input@.len()
                && windows@[i].payload_start - windows@[i].header_start
                    == segments@[i].header.byte_length
            ),
        decreases segments@.len() - s_idx,
    ))]
    while s_idx < segments.len() {
        let seg = &segments[s_idx];
        let page = seg.header.page_association;
        let is_non_drawing_resource = matches!(
            seg.header.segment_type,
            SegmentType::SymbolDictionary | SegmentType::PatternDictionary | SegmentType::Tables
        );
        if page > 0 && is_non_drawing_resource {
            if let Some(&info_idx) = keyed_get(&first_page_info, page) {
                if s_idx < info_idx {
                    let win = windows[s_idx];
                    let flags_offset = win
                        .header_start
                        .checked_add(4)
                        .ok_or(MalformedError::IntegerOverflow)?;
                    if flags_offset >= win.payload_start {
                        return Err(MalformedError::InvalidPageAssociation {
                            segment: seg.header.number,
                            page,
                        }
                        .into());
                    }
                    let flags = input[flags_offset];
                    let page_width: usize = if flags & 0x40 != 0 { 4 } else { 1 };
                    let tail_width = 4_usize + page_width;
                    if seg.header.byte_length < tail_width + 5 {
                        return Err(MalformedError::InvalidPageAssociation {
                            segment: seg.header.number,
                            page,
                        }
                        .into());
                    }
                    let pa_start = win.payload_start - tail_width;
                    let mut byte_idx = 0_usize;
                    #[cfg_attr(verus_keep_ghost, verus_spec(
                        invariant
                            byte_idx <= page_width,
                            pa_start + page_width <= win.payload_start,
                        decreases page_width - byte_idx,
                    ))]
                    while byte_idx < page_width {
                        push_edit(
                            edits,
                            ByteEdit::SetByte {
                                offset: pa_start + byte_idx,
                                value: 0,
                            },
                        )?;
                        byte_idx += 1;
                    }
                    record(
                        recoveries,
                        EmbeddedRecovery {
                            segment: seg.header.number,
                            page,
                            byte_offset: pa_start,
                            kind: EmbeddedRecoveryKind::PrePageResourceAssociation,
                        },
                        input_bytes,
                        limits,
                    )?;
                }
            }
        }
        s_idx += 1;
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(bytes) => bytes@.len() <= input@.len(),
        Err(_) => true,
    },
))]
#[cold]
#[inline(never)]
pub(super) fn apply_embedded_edits(
    input: &[u8],
    edits: &[ByteEdit],
) -> Result<Vec<u8>, DecodeError> {
    let input_bytes = u64::try_from(input.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut bytes: Vec<u8> = Vec::new();
    bytes
        .try_reserve(input.len())
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: input_bytes,
        })?;
    let mut byte = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant byte <= input@.len(), bytes@.len() == byte,
        decreases input@.len() - byte,
    ))]
    while byte < input.len() {
        bytes.push(input[byte]);
        byte += 1;
    }

    let mut has_removals = false;
    let mut index = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= edits@.len(),
            bytes@.len() == input@.len(),
        decreases edits@.len() - index,
    ))]
    while index < edits.len() {
        match edits[index] {
            ByteEdit::OrBit { offset, mask } => {
                let slot = bytes
                    .get_mut(offset)
                    .ok_or(MalformedError::InvalidPageState(
                        "recovery offset is outside the stream",
                    ))?;
                *slot |= mask;
            }
            ByteEdit::SetByte { offset, value } => {
                let slot = bytes
                    .get_mut(offset)
                    .ok_or(MalformedError::InvalidPageState(
                        "recovery offset is outside the stream",
                    ))?;
                *slot = value;
            }
            ByteEdit::RemoveRange { .. } => {
                has_removals = true;
            }
        }
        index += 1;
    }

    if !has_removals {
        return Ok(bytes);
    }

    let mut compacted: Vec<u8> = Vec::new();
    compacted
        .try_reserve(bytes.len())
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: input_bytes,
        })?;
    let mut pos = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            pos <= bytes@.len(),
            bytes@.len() == input@.len(),
            compacted@.len() <= pos,
        decreases bytes@.len() - pos,
    ))]
    while pos < bytes.len() {
        let mut removed = false;
        let mut e_idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant e_idx <= edits@.len(),
            decreases edits@.len() - e_idx,
        ))]
        while e_idx < edits.len() {
            if let ByteEdit::RemoveRange { start, end } = edits[e_idx] {
                if pos >= start && pos < end {
                    removed = true;
                }
            }
            e_idx += 1;
        }
        if !removed {
            compacted.push(bytes[pos]);
        }
        pos += 1;
    }
    Ok(compacted)
}
