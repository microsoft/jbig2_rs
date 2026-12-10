//! Best-effort MMR raster helper allowing mid-raster `UnexpectedEof` (#286).

#[cfg(verus_keep_ghost)]
use super::raster::{buf_is_inline, buf_valid};
use super::raster::{TransitionBuf, INLINE_MAX_WIDTH, INLINE_TRANSITION_CAP};
#[cfg(verus_keep_ghost)]
use super::*;
#[cfg(not(verus_keep_ghost))]
use super::{
    bit_reader, check_inline_transition_budget, decode_horizontal_runs, decode_mode,
    enforce_input_limit, enforce_work, fill_span, prepare_transition_storage,
    reference_elements_from, BitReader, Bitmap, Limits, MalformedError, MmrError, MmrScratch, Mode,
};

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((bitmap, reader, _truncated)) =>
            crate::spec::bitmap::storage_valid(&bitmap)
            && bitmap.width == width
            && bitmap.height == height
            && mmr_spec::reader_valid(&reader)
            && reader.bytes@ == data@,
        Err(_) => true,
    },
))]
#[allow(clippy::too_many_lines)]
#[cold]
#[inline(never)]
pub(super) fn decode_bitmap_best_effort<'a>(
    data: &'a [u8],
    width: u32,
    height: u32,
    limits: &Limits,
    scratch: &mut MmrScratch,
) -> Result<(Bitmap, BitReader<'a>, bool), MmrError> {
    enforce_input_limit(data, limits)?;
    if data.len() > usize::MAX / 8 {
        return Err(MmrError::IntegerOverflow);
    }
    let pixels = u64::from(width)
        .checked_mul(u64::from(height))
        .ok_or(MmrError::IntegerOverflow)?;
    let mut work = pixels.checked_mul(2).ok_or(MmrError::IntegerOverflow)?;
    enforce_work(work, limits)?;
    let mut bitmap = match Bitmap::blank(width, height, limits) {
        Ok(bitmap) => bitmap,
        Err(error) => return Err(MmrError::Bitmap(error)),
    };
    #[cfg(verus_keep_ghost)]
    proof! {
        crate::views::bitmap_fields(&bitmap);
        reveal(crate::spec::bitmap::storage_valid);
        reveal(mmr_spec::bitmap_storage_valid);
        crate::bitmap::bitmap_shared::stride_covers_width(width);
    }
    let use_inline = width <= INLINE_MAX_WIDTH;
    let (mut buf_a, mut buf_b) = if use_inline {
        check_inline_transition_budget(width, &bitmap, limits, scratch)?;
        (
            TransitionBuf::Inline {
                data: [0_u32; INLINE_TRANSITION_CAP],
                len: 0,
            },
            TransitionBuf::Inline {
                data: [0_u32; INLINE_TRANSITION_CAP],
                len: 0,
            },
        )
    } else {
        prepare_transition_storage(width, &bitmap, limits, scratch)?;
        (
            TransitionBuf::Heap(&mut scratch.transitions),
            TransitionBuf::Heap(&mut scratch.row_transitions),
        )
    };
    let mut prev_buf = &mut buf_a;
    let mut curr_buf = &mut buf_b;
    prev_buf.clear();
    curr_buf.clear();
    prev_buf.push(width);
    prev_buf.push(width);
    #[cfg(verus_keep_ghost)]
    proof! {
        reveal(mmr_spec::reference_line_valid);
        reveal(mmr_spec::transitions_ordered);
    }

    let mut reader = bit_reader(data);
    #[cfg(verus_keep_ghost)]
    proof! {
        reveal(mmr_spec::reader_valid);
    }
    let max_modes = u64::from(width)
        .checked_mul(2)
        .and_then(|value| value.checked_add(2))
        .ok_or(MmrError::IntegerOverflow)?;

    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            row <= height,
            bitmap.width == width,
            bitmap.height == height,
            bitmap.stride as nat == crate::spec::bitmap::stride_for_width(width as nat),
            mmr_spec::bitmap_storage_valid(&bitmap),
            buf_valid(prev_buf),
            buf_valid(curr_buf),
            buf_is_inline(prev_buf) == (width <= INLINE_MAX_WIDTH),
            buf_is_inline(curr_buf) == (width <= INLINE_MAX_WIDTH),
            mmr_spec::reference_line_valid(prev_buf@, width),
            prev_buf@.len() <= width as nat + 2,
            mmr_spec::reader_valid(&reader),
            reader.bytes@ == data@,
        decreases height - row,
    ))]
    for row in 0..height {
        let mut x = 0_u32;
        let mut black = false;
        let mut emitted = false;
        let mut initial = true;
        let mut mode_count = 0_u64;
        let mut ref_idx = 0_usize;
        curr_buf.clear();
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(mmr_spec::transition_prefix_valid);
            reveal(mmr_spec::transitions_ordered);
        }

        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                row < height,
                x <= width,
                mode_count <= max_modes,
                bitmap.width == width,
                bitmap.height == height,
                bitmap.stride as nat == crate::spec::bitmap::stride_for_width(width as nat),
                mmr_spec::bitmap_storage_valid(&bitmap),
                buf_valid(prev_buf),
                buf_valid(curr_buf),
                buf_is_inline(prev_buf) == (width <= INLINE_MAX_WIDTH),
                buf_is_inline(curr_buf) == (width <= INLINE_MAX_WIDTH),
                mmr_spec::reference_line_valid(prev_buf@, width),
                prev_buf@.len() <= width as nat + 2,
                ref_idx < prev_buf@.len(),
                mmr_spec::transition_prefix_valid(curr_buf@, x, width),
                curr_buf@.len() <= x as nat,
                mmr_spec::reader_valid(&reader),
                reader.bytes@ == data@,
            decreases max_modes + 1 - mode_count,
        ))]
        while x < width {
            mode_count = mode_count.checked_add(1).ok_or(MmrError::IntegerOverflow)?;
            work = work.checked_add(1).ok_or(MmrError::IntegerOverflow)?;
            enforce_work(work, limits)?;
            if mode_count > max_modes {
                return Err(MmrError::TooManyModes);
            }
            let (b1, b2) = reference_elements_from(
                prev_buf.as_slice(),
                x,
                black,
                width,
                initial,
                &mut ref_idx,
            )?;
            let mode_offset = reader.bit_position;
            let mode = match decode_mode(&mut reader) {
                Ok(mode) => mode,
                Err(MmrError::Reader(MalformedError::UnexpectedEof { .. })) if row > 0 || x > 0 => {
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        crate::views::bitmap_fields(&bitmap);
                        reveal(crate::spec::bitmap::storage_valid);
                        reveal(mmr_spec::bitmap_storage_valid);
                    }
                    return Ok((bitmap, reader, true));
                }
                Err(error) => return Err(error),
            };
            match mode {
                Mode::Extension => {
                    return Err(MmrError::ExtensionMode {
                        bit_offset: mode_offset,
                    });
                }
                Mode::Pass => {
                    if b2 <= x || b2 > width {
                        return Err(MmrError::NonProgress);
                    }
                    fill_span(&mut bitmap, row, x, b2, black)?;
                    if emitted != black {
                        curr_buf.push(x);
                    }
                    emitted = black;
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        reveal(mmr_spec::transition_prefix_valid);
                        reveal(mmr_spec::transitions_ordered);
                    }
                    x = b2;
                }
                Mode::Horizontal => {
                    let (after_first, end) =
                        match decode_horizontal_runs(&mut reader, black, x, width) {
                            Ok(pair) => pair,
                            Err(MmrError::Reader(MalformedError::UnexpectedEof { .. }))
                                if row > 0 || x > 0 =>
                            {
                                #[cfg(verus_keep_ghost)]
                                proof! {
                                    crate::views::bitmap_fields(&bitmap);
                                    reveal(crate::spec::bitmap::storage_valid);
                                    reveal(mmr_spec::bitmap_storage_valid);
                                }
                                return Ok((bitmap, reader, true));
                            }
                            Err(error) => return Err(error),
                        };
                    fill_span(&mut bitmap, row, x, after_first, black)?;
                    if x != after_first {
                        if emitted != black {
                            curr_buf.push(x);
                        }
                        emitted = black;
                    }
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        reveal(mmr_spec::transition_prefix_valid);
                        reveal(mmr_spec::transitions_ordered);
                    }
                    fill_span(&mut bitmap, row, after_first, end, !black)?;
                    if after_first != end {
                        if emitted == black {
                            curr_buf.push(after_first);
                        }
                        emitted = !black;
                    }
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        reveal(mmr_spec::transition_prefix_valid);
                        reveal(mmr_spec::transitions_ordered);
                    }
                    x = end;
                }
                Mode::Vertical(displacement) => {
                    let target = match displacement {
                        -3 => b1.checked_sub(3),
                        -2 => b1.checked_sub(2),
                        -1 => b1.checked_sub(1),
                        0 => Some(b1),
                        1 => b1.checked_add(1),
                        2 => b1.checked_add(2),
                        3 => b1.checked_add(3),
                        _ => None,
                    }
                    .ok_or(MmrError::InvalidTransition)?;
                    if target < x || target > width {
                        return Err(MmrError::InvalidTransition);
                    }
                    fill_span(&mut bitmap, row, x, target, black)?;
                    if x != target {
                        if emitted != black {
                            curr_buf.push(x);
                        }
                        emitted = black;
                    }
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        reveal(mmr_spec::transition_prefix_valid);
                        reveal(mmr_spec::transitions_ordered);
                    }
                    x = target;
                    black = !black;
                }
            }
            #[cfg(verus_keep_ghost)]
            proof! {
                crate::views::bitmap_fields(&bitmap);
                reveal(crate::spec::bitmap::storage_valid);
            }
            initial = false;
        }
        curr_buf.push(width);
        curr_buf.push(width);
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(mmr_spec::transition_prefix_valid);
            reveal(mmr_spec::reference_line_valid);
            reveal(mmr_spec::transitions_ordered);
        }
        core::mem::swap(&mut prev_buf, &mut curr_buf);
    }

    #[cfg(verus_keep_ghost)]
    proof! {
        crate::views::bitmap_fields(&bitmap);
        reveal(crate::spec::bitmap::storage_valid);
        reveal(mmr_spec::bitmap_storage_valid);
    }
    Ok((bitmap, reader, false))
}
