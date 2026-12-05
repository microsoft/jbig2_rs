//! `SymbolDictionary` unused refinement-aggregation helper (#285) for
//! `EmbeddedPolicy::BestEffort` pre-scan header rewriting.

use super::{keyed_get, DecodeError, GlobalSegments, MalformedError, SegmentHeader, SegmentType};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(()) => final(bytes)@.len() == old(bytes)@.len() + 1,
        Err(_) => final(bytes)@ == old(bytes)@,
    },
))]
fn push_byte(bytes: &mut Vec<u8>, value: u8) -> Result<(), DecodeError> {
    bytes
        .try_reserve(1)
        .map_err(|_| DecodeError::Allocation { requested_bytes: 1 })?;
    bytes.push(value);
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(()) => final(bytes)@.len() == old(bytes)@.len() + 4,
        Err(_) => final(bytes)@ == old(bytes)@,
    },
))]
#[allow(clippy::cast_possible_truncation)]
fn push_be_u32(bytes: &mut Vec<u8>, value: u32) -> Result<(), DecodeError> {
    bytes
        .try_reserve(4)
        .map_err(|_| DecodeError::Allocation { requested_bytes: 4 })?;
    bytes.push((value >> 24) as u8);
    bytes.push((value >> 16) as u8);
    bytes.push((value >> 8) as u8);
    bytes.push(value as u8);
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn lookup_segment_type(
    seen_types: &[(u32, SegmentType)],
    globals: Option<&GlobalSegments>,
    number: u32,
) -> Option<SegmentType> {
    if let Some(kind) = keyed_get(seen_types, number) {
        return Some(*kind);
    }
    if let Some(state) = globals {
        if let Some(kind) = keyed_get(&state.types, number) {
            return Some(*kind);
        }
    }
    None
}

/// Returns the index in `header.referred_segments` of the single trailing unused
/// `Tables` reference to drop when `SDHUFF == 1 && SDREFAGG == 0 && SDHUFFAGGINST == 1`.
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Some(idx) => idx < header.referred_segments@.len(),
        None => true,
    },
))]
#[allow(clippy::bool_to_int_with_if)]
pub(super) fn trailing_unused_tables_ref_index(
    header: &SegmentHeader,
    sdflags: u16,
    seen_types: &[(u32, SegmentType)],
    globals: Option<&GlobalSegments>,
) -> Option<usize> {
    let huffman = (sdflags & 0x0001) != 0;
    let agg_custom = (sdflags & 0x0080) != 0;
    if !huffman || !agg_custom {
        return None;
    }
    let height_custom: usize = if ((sdflags >> 2) & 3) == 3 { 1 } else { 0 };
    let width_custom: usize = if ((sdflags >> 4) & 3) == 3 { 1 } else { 0 };
    let bmsize_custom: usize = if (sdflags & 0x0040) != 0 { 1 } else { 0 };
    let active_custom = height_custom + width_custom + bmsize_custom;

    let mut tables_count = 0_usize;
    let mut last_tables_idx: Option<usize> = None;
    let mut i = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= header.referred_segments@.len(),
            tables_count <= i,
            match last_tables_idx {
                Some(idx) => idx < i,
                None => true,
            },
        decreases header.referred_segments@.len() - i,
    ))]
    while i < header.referred_segments.len() {
        let target = header.referred_segments[i];
        if matches!(
            lookup_segment_type(seen_types, globals, target),
            Some(SegmentType::Tables)
        ) {
            tables_count += 1;
            last_tables_idx = Some(i);
        }
        i += 1;
    }
    if tables_count == active_custom + 1 {
        last_tables_idx
    } else {
        None
    }
}

/// Re-encodes `header` into `buf` with the referred segment at `drop_index` removed.
/// Guaranteed to emit `<= header.byte_length` bytes.
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        drop_index < header.referred_segments@.len(),
        header.referred_segments@.len() >= 1,
        header_start <= input@.len(),
        header.byte_length <= input@.len() - header_start,
    ensures match out {
        Ok(()) => final(buf)@.len() <= old(buf)@.len() + header.byte_length,
        Err(_) => true,
    },
))]
#[allow(clippy::cast_possible_truncation, clippy::too_many_lines)]
pub(super) fn emit_header_without_ref(
    buf: &mut Vec<u8>,
    input: &[u8],
    header_start: usize,
    header: &SegmentHeader,
    drop_index: usize,
) -> Result<(), DecodeError> {
    if header.byte_length < 11 {
        return Err(MalformedError::IntegerOverflow.into());
    }
    let orig_count = header.referred_segments.len();
    let new_count = orig_count - 1;
    let flags_offset = header_start
        .checked_add(4)
        .ok_or(MalformedError::IntegerOverflow)?;
    let flags_byte = input[flags_offset];
    let page_is_long = (flags_byte & 0x40) != 0;
    let ref_width: usize = if header.number <= 256 {
        1
    } else if header.number <= 65_536 {
        2
    } else {
        4
    };
    let retain_self =
        !header.retention_flags.values.is_empty() && header.retention_flags.retain_this_segment();

    let count_and_ret_len: usize = if new_count <= 4 {
        1
    } else {
        if new_count >= (1_usize << 29) {
            return Err(MalformedError::IntegerOverflow.into());
        }
        let ret_bytes = (new_count / 8) + 1;
        4_usize
            .checked_add(ret_bytes)
            .ok_or(MalformedError::IntegerOverflow)?
    };
    let page_len: usize = if page_is_long { 4 } else { 1 };
    let refs_len = new_count
        .checked_mul(ref_width)
        .ok_or(MalformedError::IntegerOverflow)?;
    let len_1 = 5_usize
        .checked_add(count_and_ret_len)
        .ok_or(MalformedError::IntegerOverflow)?;
    let len_2 = len_1
        .checked_add(refs_len)
        .ok_or(MalformedError::IntegerOverflow)?;
    let len_3 = len_2
        .checked_add(page_len)
        .ok_or(MalformedError::IntegerOverflow)?;
    let total_len = len_3
        .checked_add(4)
        .ok_or(MalformedError::IntegerOverflow)?;
    if total_len > header.byte_length {
        return Err(MalformedError::IntegerOverflow.into());
    }

    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost start_len = buf@.len(); }
    push_be_u32(buf, header.number)?;
    push_byte(buf, flags_byte)?;

    if new_count <= 4 {
        let mut b = (new_count as u8) << 5;
        if retain_self {
            b |= 1_u8;
        }
        let mut out_bit = 1_usize;
        let mut i = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                i <= orig_count,
                orig_count == header.referred_segments@.len(),
                new_count == orig_count - 1,
                new_count <= 4,
                out_bit <= 1 + new_count,
                buf@.len() == start_len + 5,
            decreases orig_count - i,
        ))]
        while i < orig_count {
            if i != drop_index {
                if header.retention_flags.retain_referred_segment(i) == Some(true) && out_bit < 8 {
                    b |= 1_u8 << (out_bit as u8);
                }
                if out_bit <= new_count {
                    out_bit += 1;
                }
            }
            i += 1;
        }
        push_byte(buf, b)?;
    } else {
        let count_u32 = u32::try_from(new_count).map_err(|_| MalformedError::IntegerOverflow)?;
        if count_u32 >= (1_u32 << 29) {
            return Err(MalformedError::IntegerOverflow.into());
        }
        push_be_u32(buf, 0xe000_0000_u32 | count_u32)?;
        let ret_bytes = (new_count / 8) + 1;
        let mut byte_idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                byte_idx <= ret_bytes,
                orig_count == header.referred_segments@.len(),
                new_count == orig_count - 1,
                new_count < (1usize << 29usize),
                ret_bytes == (new_count / 8) + 1,
                buf@.len() == start_len + 9 + byte_idx,
            decreases ret_bytes - byte_idx,
        ))]
        while byte_idx < ret_bytes {
            let mut b = 0_u8;
            let mut bit = 0_usize;
            #[cfg_attr(verus_keep_ghost, verus_spec(
                invariant
                    bit <= 8,
                    byte_idx < ret_bytes,
                    orig_count == header.referred_segments@.len(),
                    new_count == orig_count - 1,
                    new_count < (1usize << 29usize),
                    ret_bytes == (new_count / 8) + 1,
                decreases 8 - bit,
            ))]
            while bit < 8 {
                let abs_bit = byte_idx * 8 + bit;
                let keep = if abs_bit == 0 {
                    retain_self
                } else {
                    let new_ref_idx = abs_bit - 1;
                    if new_ref_idx < new_count {
                        let old_ref_idx = if new_ref_idx < drop_index {
                            new_ref_idx
                        } else {
                            new_ref_idx + 1
                        };
                        header.retention_flags.retain_referred_segment(old_ref_idx) == Some(true)
                    } else {
                        false
                    }
                };
                if keep {
                    b |= 1_u8 << (bit as u8);
                }
                bit += 1;
            }
            push_byte(buf, b)?;
            byte_idx += 1;
        }
    }

    let mut r = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            r <= orig_count,
            orig_count == header.referred_segments@.len(),
            new_count == orig_count - 1,
            ref_width == 1 || ref_width == 2 || ref_width == 4,
            refs_len == new_count * ref_width,
            total_len == 5 + count_and_ret_len + refs_len + page_len + 4,
            total_len <= header.byte_length,
            buf@.len() <= start_len + 5 + count_and_ret_len + (if r <= drop_index { r as int } else { r as int - 1 }) * ref_width,
        decreases orig_count - r,
    ))]
    while r < orig_count {
        if r != drop_index {
            let target = header.referred_segments[r];
            if ref_width == 1 {
                push_byte(buf, (target & 0xff) as u8)?;
            } else if ref_width == 2 {
                push_byte(buf, ((target >> 8) & 0xff) as u8)?;
                push_byte(buf, (target & 0xff) as u8)?;
            } else {
                push_be_u32(buf, target)?;
            }
        }
        r += 1;
    }

    if page_is_long {
        push_be_u32(buf, header.page_association)?;
    } else {
        push_byte(buf, (header.page_association & 0xff) as u8)?;
    }
    let data_len = header.data_length.unwrap_or(u32::MAX);
    push_be_u32(buf, data_len)?;
    Ok(())
}
