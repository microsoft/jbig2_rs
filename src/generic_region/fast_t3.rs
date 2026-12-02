//! Direct packed-byte Template 3 no-skip arithmetic decoder using a fixed 1024-context array.

use super::fast_support::{copy_prev_row, row_byte};
use super::generic::probability_signal_error;
#[cfg(verus_keep_ghost)]
use super::generic_region_spec;
use super::{GenericRegionError, GenericTemplate};
use crate::arithmetic::{ArithmeticContext, ArithmeticDecoder};
use crate::Bitmap;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(
    requires
        generic_region_spec::contexts_valid(src@),
        old(dst)@.len() == 1_024usize,
    ensures
        final(dst)@.len() == 1_024usize,
        generic_region_spec::contexts_valid(final(dst)@),
))]
#[inline]
fn copy_contexts_out(src: &[ArithmeticContext; 1_024], dst: &mut [ArithmeticContext]) {
    let mut i = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            i <= 1_024usize,
            dst@.len() == 1_024usize,
            generic_region_spec::contexts_valid(src@),
            forall|j: int| 0 <= j < i ==> crate::arithmetic::arithmetic_spec::context_valid(dst@[j]),
        decreases 1_024usize - i,
    ))]
    while i < 1_024 {
        dst[i] = src[i];
        i += 1;
    }
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        dst@.len() >= full_bytes,
        tail_bits < 8,
        tail_bits == 0 || full_bytes < dst@.len(),
        crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
            bytes: old(decoder).bytes,
            byte_position: old(decoder).byte_position,
            current_byte: old(decoder).current_byte,
            code: *old(code),
            interval: *old(interval),
            bit_count: *old(bit_count),
            marker: old(decoder).marker,
        }),
        generic_region_spec::contexts_valid(old(ctx_arr)@),
    ensures
        final(dst)@.len() == old(dst)@.len(),
        generic_region_spec::contexts_valid(final(ctx_arr)@),
        final(decoder).bytes@ == old(decoder).bytes@,
        final(decoder).bytes == old(decoder).bytes,
        out.is_ok() ==> crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
            bytes: final(decoder).bytes,
            byte_position: final(decoder).byte_position,
            current_byte: final(decoder).current_byte,
            code: *final(code),
            interval: *final(interval),
            bit_count: *final(bit_count),
            marker: final(decoder).marker,
        }),
))]
#[allow(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    clippy::cast_possible_truncation,
    clippy::verbose_bit_mask,
    clippy::inline_always
)]
#[inline(always)]
fn decode_row_t3_noskip(
    row_m1: &[u8],
    dst: &mut [u8],
    full_bytes: usize,
    tail_bits: usize,
    decoder: &mut ArithmeticDecoder<'_>,
    ctx_arr: &mut [ArithmeticContext; 1_024],
    interval: &mut u32,
    code: &mut u32,
    bit_count: &mut u8,
) -> Result<(), GenericRegionError> {
    let mut l1 = u32::from(row_byte(row_m1, 0)) << 8;
    let mut l0 = 0_u32;
    let mut b = 0_usize;

    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            b <= full_bytes,
            dst@.len() == old(dst)@.len(),
            full_bytes <= dst@.len(),
            tail_bits < 8,
            tail_bits == 0 || full_bytes < dst@.len(),
            decoder.bytes@ == old(decoder).bytes@,
            decoder.bytes == old(decoder).bytes,
            crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
                bytes: decoder.bytes,
                byte_position: decoder.byte_position,
                current_byte: decoder.current_byte,
                code: *code,
                interval: *interval,
                bit_count: *bit_count,
                marker: decoder.marker,
            }),
            generic_region_spec::contexts_valid(ctx_arr@),
        decreases full_bytes - b,
    ))]
    while b < full_bytes {
        l1 |= u32::from(row_byte(row_m1, b + 1));
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(crate::arithmetic::arithmetic_spec::decoder_state_valid);
            reveal(crate::arithmetic::arithmetic_spec::decoder_valid);
        }
        if (l1 & 0x0007_ffc0) == 0
            && (l0 & 0x000f) == 0
            && ArithmeticDecoder::try_skip_byte_mps(ctx_arr[0], 0, interval, code)
        {
            dst[b] = 0;
            l0 <<= 8;
            l1 <<= 8;
            b += 1;
            continue;
        }
        if (l1 & 0x0007_ffc0) == 0x0007_ffc0
            && (l0 & 0x000f) == 0x000f
            && ArithmeticDecoder::try_skip_byte_mps(ctx_arr[0x03ff], 1, interval, code)
        {
            dst[b] = 0xff;
            l0 = (l0 << 8) | 0xff;
            l1 <<= 8;
            b += 1;
            continue;
        }
        let mut k = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                k <= 8,
                b < full_bytes,
                dst@.len() == old(dst)@.len(),
                full_bytes <= dst@.len(),
                decoder.bytes@ == old(decoder).bytes@,
                decoder.bytes == old(decoder).bytes,
                crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
                    bytes: decoder.bytes,
                    byte_position: decoder.byte_position,
                    current_byte: decoder.current_byte,
                    code: *code,
                    interval: *interval,
                    bit_count: *bit_count,
                    marker: decoder.marker,
                }),
                generic_region_spec::contexts_valid(ctx_arr@),
            decreases 8 - k,
        ))]
        while k < 8 {
            let raw = ((l1 >> 9) & 0x03f0) | (l0 & 0x000f);
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(raw < 1_024u32) by (bit_vector)
                    requires raw == (((l1 >> 9u32) & 0x03f0u32) | (l0 & 0x000fu32));
            }
            let ctx = (raw as usize) & 0x03ff;
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(ctx < 1_024usize) by (bit_vector)
                    requires ctx == ((raw as usize) & 0x03ffusize);
            }
            let sig = decoder.decode_bit_cached(&mut ctx_arr[ctx], interval, code, bit_count);
            if sig > 1 {
                return Err(probability_signal_error(decoder, ctx, 1_024, sig));
            }
            l0 = (l0 << 1) | u32::from(sig);
            l1 <<= 1;
            k += 1;
        }
        dst[b] = l0 as u8;
        b += 1;
    }

    if tail_bits != 0 {
        let mut k = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                k <= tail_bits,
                tail_bits < 8,
                dst@.len() == old(dst)@.len(),
                full_bytes < dst@.len(),
                decoder.bytes@ == old(decoder).bytes@,
                decoder.bytes == old(decoder).bytes,
                crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
                    bytes: decoder.bytes,
                    byte_position: decoder.byte_position,
                    current_byte: decoder.current_byte,
                    code: *code,
                    interval: *interval,
                    bit_count: *bit_count,
                    marker: decoder.marker,
                }),
                generic_region_spec::contexts_valid(ctx_arr@),
            decreases tail_bits - k,
        ))]
        while k < tail_bits {
            let raw = ((l1 >> 9) & 0x03f0) | (l0 & 0x000f);
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(raw < 1_024u32) by (bit_vector)
                    requires raw == (((l1 >> 9u32) & 0x03f0u32) | (l0 & 0x000fu32));
            }
            let ctx = (raw as usize) & 0x03ff;
            #[cfg(verus_keep_ghost)]
            proof! {
                assert(ctx < 1_024usize) by (bit_vector)
                    requires ctx == ((raw as usize) & 0x03ffusize);
            }
            let sig = decoder.decode_bit_cached(&mut ctx_arr[ctx], interval, code, bit_count);
            if sig > 1 {
                return Err(probability_signal_error(decoder, ctx, 1_024, sig));
            }
            l0 = (l0 << 1) | u32::from(sig);
            l1 <<= 1;
            k += 1;
        }
        let tail_mask = 0xffu32 >> (8 - tail_bits);
        dst[full_bytes] = ((l0 & tail_mask) << (8 - tail_bits)) as u8;
    }

    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        crate::spec::bitmap::storage_valid(old(bitmap)),
        rows <= old(bitmap).height,
        crate::arithmetic::arithmetic_spec::decoder_valid(old(decoder)),
        generic_region_spec::contexts_valid(old(contexts)@),
        old(contexts)@.len() == 1_024usize,
    ensures
        crate::spec::bitmap::storage_valid(final(bitmap)),
        final(bitmap).width == old(bitmap).width,
        final(bitmap).height == old(bitmap).height,
        final(contexts)@.len() == 1_024usize,
        generic_region_spec::contexts_valid(final(contexts)@),
        out.is_ok() ==> crate::arithmetic::arithmetic_spec::decoder_valid(final(decoder)),
))]
#[allow(clippy::too_many_lines, clippy::cast_possible_truncation)]
pub(super) fn decode_t3_noskip(
    bitmap: &mut Bitmap,
    rows: u32,
    typical_prediction: bool,
    decoder: &mut ArithmeticDecoder<'_>,
    contexts: &mut [ArithmeticContext],
) -> Result<(), GenericRegionError> {
    let width = bitmap.width;
    #[allow(unused_variables)]
    let height = bitmap.height;
    let stride = bitmap.stride;
    let rows_usize = rows as usize;
    let full_bytes = (width as usize) / 8;
    let tail_bits = (width as usize) % 8;
    let sltp_ctx = GenericTemplate::Template3.sltp_context();
    #[cfg(verus_keep_ghost)]
    proof! {
        crate::views::bitmap_fields(bitmap);
        assert(full_bytes <= stride);
        assert(tail_bits == 0 || full_bytes < stride);
    }

    let mut ctx_arr = [ArithmeticContext::new(); 1_024];
    let mut ci = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            ci <= 1_024usize,
            contexts@.len() == 1_024usize,
            generic_region_spec::contexts_valid(contexts@),
            forall|j: int| 0 <= j < 1_024 ==>
                crate::arithmetic::arithmetic_spec::context_valid(ctx_arr@[j]),
        decreases 1_024usize - ci,
    ))]
    while ci < 1_024 {
        ctx_arr[ci] = contexts[ci];
        ci += 1;
    }

    let mut interval = decoder.interval;
    let mut code = decoder.code;
    let mut bit_count = decoder.bit_count;
    let mut ltp = false;
    let mut y = 0_usize;

    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            y <= rows_usize,
            rows_usize == rows as usize,
            rows <= height,
            bitmap.width == width,
            bitmap.height == height,
            bitmap.stride == stride,
            crate::spec::bitmap::storage_valid(bitmap),
            crate::arithmetic::arithmetic_spec::decoder_valid(&ArithmeticDecoder {
                bytes: decoder.bytes,
                byte_position: decoder.byte_position,
                current_byte: decoder.current_byte,
                code,
                interval,
                bit_count,
                marker: decoder.marker,
            }),
            generic_region_spec::contexts_valid(ctx_arr@),
            contexts@.len() == 1_024usize,
            sltp_ctx < 1_024usize,
            full_bytes == (width as usize) / 8,
            tail_bits == (width as usize) % 8,
            full_bytes <= stride,
            tail_bits == 0 || full_bytes < stride,
        decreases rows_usize - y,
    ))]
    while y < rows_usize {
        if typical_prediction {
            let sltp = decoder.decode_bit_cached(
                &mut ctx_arr[sltp_ctx],
                &mut interval,
                &mut code,
                &mut bit_count,
            );
            if sltp > 1 {
                copy_contexts_out(&ctx_arr, contexts);
                return Err(probability_signal_error(decoder, sltp_ctx, 1_024, sltp));
            }
            ltp ^= sltp != 0;
        }
        if stride == 0 {
            y += 1;
            continue;
        }
        let data_len = bitmap.data.len();
        #[cfg(verus_keep_ghost)]
        proof! {
            crate::views::bitmap_fields(bitmap);
            assert(y * stride + stride <= data_len) by (nonlinear_arith)
                requires
                    y < rows_usize,
                    rows_usize <= height as usize,
                    data_len == stride * (height as usize);
        }
        let _ = data_len;
        let row_start = y * stride;
        #[cfg(verus_keep_ghost)]
        proof! {
            if y > 0 {
                assert(row_start >= stride) by (nonlinear_arith)
                    requires y >= 1, row_start == y * stride;
            }
        }
        let (prev_rows, cur_and_after) = bitmap.data.as_mut_slice().split_at_mut(row_start);
        let dst = &mut cur_and_after[..stride];
        if ltp {
            copy_prev_row(prev_rows, dst, y, stride, row_start);
            #[cfg(verus_keep_ghost)]
            proof! {
                crate::views::bitmap_fields(bitmap);
            }
            y += 1;
            continue;
        }
        let row_m1: &[u8] = if y >= 1 {
            &prev_rows[row_start - stride..row_start]
        } else {
            &[]
        };
        let row_res = decode_row_t3_noskip(
            row_m1,
            dst,
            full_bytes,
            tail_bits,
            decoder,
            &mut ctx_arr,
            &mut interval,
            &mut code,
            &mut bit_count,
        );
        #[cfg(verus_keep_ghost)]
        proof! {
            crate::views::bitmap_fields(bitmap);
        }
        if let Err(err) = row_res {
            copy_contexts_out(&ctx_arr, contexts);
            return Err(err);
        }
        y += 1;
    }

    decoder.interval = interval;
    decoder.code = code;
    decoder.bit_count = bit_count;
    copy_contexts_out(&ctx_arr, contexts);
    Ok(())
}
