//! Focused coverage tests exercising all branches of #284–#289 paths:
//! `DecodeContext` policy entrypoints, multi-table preparsed lookup, long-prefix
//! encoded tables, halftone in-range clamping, MMR inline/heap/best-effort
//! branches, text lazy retry & intermediate paths, and `SymbolDictionary`
//! header rewriter edge cases.

#![allow(
    clippy::cast_possible_truncation,
    clippy::too_many_arguments,
    clippy::too_many_lines
)]

use super::embedded_edge_recoveries::{
    huffman_one_pixel_dict_payload, mmr_solid_black_immediate_region,
};
use super::*;
use jbig2_decoder::{EmbeddedPolicy, EmbeddedRecoveryKind};

pub(super) fn push_bits(
    out: &mut Vec<u8>,
    bit_buf: &mut u8,
    bit_count: &mut u8,
    bits: u32,
    len: u8,
) {
    for shift in (0..len).rev() {
        *bit_buf = (*bit_buf << 1) | (((bits >> shift) & 1) as u8);
        *bit_count += 1;
        if *bit_count == 8 {
            out.push(*bit_buf);
            *bit_buf = 0;
            *bit_count = 0;
        }
    }
}

pub(super) fn finish_bits(out: &mut Vec<u8>, bit_buf: &mut u8, bit_count: &mut u8) {
    if *bit_count > 0 {
        out.push(*bit_buf << (8 - *bit_count));
        *bit_buf = 0;
        *bit_count = 0;
    }
}

fn custom_table_long_prefix_payload() -> Vec<u8> {
    // Encoded custom Huffman table (SegmentType::Tables) with prefix_len = 17 (> 16)
    // to exercise `HuffmanTable::from_encoded` -> `from_line_source` -> `long_prefix_table`
    // with `preowned: Some(...)`.
    // flags: HTOOB=0, HTPS=5 (pref_len_bits=5 -> 1..=31), HTRS=1 (range_len_bits=1)
    // flags byte = (5 - 1) << 1 | (1 - 1) << 4 = 0x08.
    let mut payload = vec![0x08];
    payload.extend_from_slice(&0_i32.to_be_bytes()); // HTLOW = 0
    payload.extend_from_slice(&2_i32.to_be_bytes()); // HTHIGH = 2
    let mut bit_buf = 0_u8;
    let mut bit_count = 0_u8;
    // Line 0: value 0 (range_len = 0), prefix_len = 17 (10001)
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 17, 5);
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 0, 1);
    // Line 1: value 1 (range_len = 0), prefix_len = 17 (10001)
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 17, 5);
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 0, 1);
    // Lower tail: prefix_len = 0 (not used)
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 0, 5);
    // Upper tail: prefix_len = 0 (not used)
    push_bits(&mut payload, &mut bit_buf, &mut bit_count, 0, 5);
    finish_bits(&mut payload, &mut bit_buf, &mut bit_count);
    payload
}

pub(super) fn simple_custom_table_payload(has_oob: bool) -> Vec<u8> {
    let mut payload = vec![0x12 | u8::from(has_oob)];
    payload.extend_from_slice(&0_i32.to_be_bytes());
    payload.extend_from_slice(&4_i32.to_be_bytes());
    if has_oob {
        payload.extend_from_slice(&[0xaa, 0x80]);
    } else {
        payload.push(0x6a);
    }
    payload
}

pub(super) fn raw_segment_header(
    number: u32,
    seg_type: u8,
    long_page: bool,
    refs: &[u32],
    retain_self: bool,
    retain_refs: &[bool],
    page: u32,
    data_len: u32,
) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&number.to_be_bytes());
    let mut flags = seg_type & 0x3f;
    if long_page {
        flags |= 0x40;
    }
    out.push(flags);
    let count = refs.len();
    if count <= 4 {
        let mut b = (count as u8) << 5;
        if retain_self {
            b |= 1;
        }
        for (i, &r) in retain_refs.iter().enumerate() {
            if r {
                b |= 1 << (i + 1);
            }
        }
        out.push(b);
    } else {
        let head = (7_u32 << 29) | (count as u32);
        out.extend_from_slice(&head.to_be_bytes());
        let ret_bytes = (count / 8) + 1;
        let mut ret = vec![0_u8; ret_bytes];
        if retain_self {
            ret[0] |= 1;
        }
        for (i, &r) in retain_refs.iter().enumerate() {
            if r {
                let bit = i + 1;
                ret[bit / 8] |= 1 << (bit % 8);
            }
        }
        out.extend_from_slice(&ret);
    }
    for &r in refs {
        if number <= 256 {
            out.push(r as u8);
        } else if number <= 65_536 {
            out.extend_from_slice(&(r as u16).to_be_bytes());
        } else {
            out.extend_from_slice(&r.to_be_bytes());
        }
    }
    if long_page {
        out.extend_from_slice(&page.to_be_bytes());
    } else {
        out.push(page as u8);
    }
    out.extend_from_slice(&data_len.to_be_bytes());
    out
}

#[test]
fn context_policy_multi_tables_long_prefix_and_halftone_in_range() {
    let decoder = Decoder::default();
    let mut ctx = decoder.context();

    // Globals with TWO Tables segments (including one with >16-bit prefix length)
    // plus a zero-associated EndOfPage to exercise both clean (Strict) and modified
    // (BestEffort) paths in `DecodeContext::parse_globals_with_policy` and
    // `take_preparsed_table` loop iteration past index 0.
    let globals_clean = embedded(&[
        Segment::new(1, 53, 0, simple_custom_table_payload(false)),
        Segment::new(2, 53, 0, custom_table_long_prefix_payload()),
    ]);
    let strict_globals = ctx
        .parse_globals_with_policy(&globals_clean, EmbeddedPolicy::Strict)
        .unwrap();
    assert!(strict_globals.recoveries.is_empty());

    let globals_dirty = embedded(&[
        Segment::new(1, 53, 0, simple_custom_table_payload(false)),
        Segment::new(2, 53, 0, custom_table_long_prefix_payload()),
        end(3, 0),
    ]);
    let be_globals = ctx
        .parse_globals_with_policy(&globals_dirty, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(be_globals
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ZeroAssociatedEndOfPage));

    // Page stream with THREE local Tables segments so `take_preparsed_table` exercises
    // `swap_remove` + `index += 1` (past index 0), plus standalone Compatibility with a
    // Tables segment to exercise the `None` fallback.
    let clean_page = embedded(&[
        page(10, 1, 8, 1),
        Segment::new(11, 53, 1, simple_custom_table_payload(false)),
        Segment::new(12, 53, 1, custom_table_long_prefix_payload()),
        Segment::new(13, 53, 1, simple_custom_table_payload(true)),
        mmr_solid_black_immediate_region(14, 1, 8, 1, 0, 0),
        end(15, 1),
    ]);
    let strict_out = ctx
        .decode_embedded_with_policy(
            &clean_page,
            Some(&strict_globals.value),
            EmbeddedPolicy::Strict,
        )
        .unwrap();
    assert_pixels(&strict_out.value.pages()[0], 1, 8, 1, &[0xff]);

    // Standalone compatibility decode with a Tables segment (hits `take_preparsed_table -> None`).
    let compat_standalone = standalone(
        true,
        Some(1),
        &[
            page(0, 1, 8, 1),
            Segment::new(1, 53, 1, simple_custom_table_payload(false)),
            end(2, 1),
        ],
    );
    let _ = decoder.decode_with_policy(
        &compat_standalone,
        jbig2_decoder::DecodePolicy::Compatibility,
    );

    // Custom long-prefix table (HTPS=5 -> 17+ bit prefix possible) with all-zero lengths
    // exercises `construction_long.rs` `NoCodes` error path.
    let mut long_nocodes = vec![0x08];
    long_nocodes.extend_from_slice(&0_i32.to_be_bytes());
    long_nocodes.extend_from_slice(&2_i32.to_be_bytes());
    long_nocodes.extend_from_slice(&[0x00, 0x00, 0x00]);
    let nocodes_stream = embedded(&[
        page(0, 1, 8, 1),
        Segment::new(1, 53, 1, long_nocodes),
        end(2, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&nocodes_stream, None, EmbeddedPolicy::Strict)
        .is_err());
    let be_clean_out = ctx
        .decode_embedded_with_policy(
            &clean_page,
            Some(&be_globals.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert_pixels(&be_clean_out.value.pages()[0], 1, 8, 1, &[0xff]);

    let mut dirty_reg = mmr_solid_black_immediate_region(13, 1, 8, 1, 0, 0);
    dirty_reg.payload[16] |= 0x10;
    let dirty_page = embedded(&[page(10, 1, 8, 1), dirty_reg, end(14, 1)]);
    let be_dirty_out = ctx
        .decode_embedded_with_policy(
            &dirty_page,
            Some(&be_globals.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert!(be_dirty_out
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ReservedRegionBit4));
    assert_pixels(&be_dirty_out.value.pages()[0], 1, 8, 1, &[0xff]);

    // Valid halftone region with in-range pattern index under BestEffort (covers clamp_pattern_indices false branch).
    let mut pat_payload = vec![1, 1, 1];
    pat_payload.extend_from_slice(&2_u32.to_be_bytes()); // 3 patterns (0, 1, 2)
    pat_payload.extend_from_slice(&[0x2e, 0x80]);
    let pat_seg = Segment::new(1, 16, 0, pat_payload);
    let mut ht_payload = 1_u32.to_be_bytes().to_vec();
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&[0; 8]);
    ht_payload.push(0);
    ht_payload.push(0x01); // HMMMR=1
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&0_i32.to_be_bytes());
    ht_payload.extend_from_slice(&0_i32.to_be_bytes());
    ht_payload.extend_from_slice(&256_u16.to_be_bytes());
    ht_payload.extend_from_slice(&0_u16.to_be_bytes());
    // Gray value 0 (all white planes: V(0) + EOFB twice) -> index 0 < pattern_count (3).
    ht_payload.extend_from_slice(&[0x80, 0x08, 0x00, 0x80, 0x80, 0x08, 0x00, 0x80]);
    let ht_seg = Segment::new(2, 22, 1, ht_payload).retaining_references(&[1]);
    let ht_stream = embedded(&[page(0, 1, 1, 1), pat_seg, ht_seg, end(3, 1)]);
    let ht_ok = decoder
        .decode_embedded_with_policy(&ht_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ht_ok.recoveries.is_empty());
    assert_pixels(&ht_ok.value.pages()[0], 1, 1, 1, &[0x00]);
}

#[test]
#[allow(clippy::too_many_lines)]
fn mmr_best_effort_modes_wide_heap_errors_and_inline_budget_paths() {
    let decoder = Decoder::default();

    // 1. Complete narrow MMR generic region under BestEffort using Horizontal + Pass + Vertical modes.
    // Row 0 (width=8): Horizontal white=1 (000111), black=2 (11) -> x=3; Horizontal white=2 (0111), black=1 (010) -> x=6; V(0) -> x=8.
    // Row 1 (width=8): Pass (0001) skips over b2=3 (black run [1,3)); V(0) -> b1=5 (white [3,5)); V(0) -> b1=6; V(0) -> b1=8.
    let mut bits = Vec::new();
    let (mut buf, mut cnt) = (0_u8, 0_u8);
    // Row 0: H(w1=000111, b2=11) + H(w2=0111, b1=010) + V(0)=1
    push_bits(&mut bits, &mut buf, &mut cnt, 0b001, 3);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b00_0111, 6);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b11, 2);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b001, 3);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b0111, 4);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b010, 3);
    push_bits(&mut bits, &mut buf, &mut cnt, 0b1, 1);
    // Row 1: Pass (0001) -> x=3; V(0)=1 -> b1=5 (white); V(-1)=010 -> x=5 (black); V(+1)=011 -> x=8? Wait: use V(0)x3.
    push_bits(&mut bits, &mut buf, &mut cnt, 0b0001, 4); // Pass -> x=3 (white)
    push_bits(&mut bits, &mut buf, &mut cnt, 0b1, 1); // V(0) -> x=5 (white -> black)
    push_bits(&mut bits, &mut buf, &mut cnt, 0b1, 1); // V(0) -> x=6 (black -> white)
    push_bits(&mut bits, &mut buf, &mut cnt, 0b1, 1); // V(0) -> x=8 (white -> black)
    finish_bits(&mut bits, &mut buf, &mut cnt);

    let mut reg = 8_u32.to_be_bytes().to_vec();
    reg.extend_from_slice(&2_u32.to_be_bytes());
    reg.extend_from_slice(&[0; 8]);
    reg.push(0);
    reg.push(1); // MMR
    reg.extend_from_slice(&bits);
    let stream = embedded(&[page(0, 1, 8, 2), Segment::new(1, 38, 1, reg), end(2, 1)]);
    let ok = decoder
        .decode_embedded_with_policy(&stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok.recoveries.is_empty());
    assert_pixels(&ok.value.pages()[0], 1, 8, 2, &[0b0110_0100, 0b0000_0100]);

    // 2. Truncated mid-row inside Horizontal run (x > 0) under BestEffort.
    let mut mid_horiz = Vec::new();
    let (mut buf, mut cnt) = (0_u8, 0_u8);
    push_bits(&mut mid_horiz, &mut buf, &mut cnt, 0b001, 3); // H
    push_bits(&mut mid_horiz, &mut buf, &mut cnt, 0b00_0111, 6); // w1
    push_bits(&mut mid_horiz, &mut buf, &mut cnt, 0b11, 2); // b2 -> x=3
    push_bits(&mut mid_horiz, &mut buf, &mut cnt, 0b001, 3); // H -> truncated inside run!
    finish_bits(&mut mid_horiz, &mut buf, &mut cnt);
    let mut reg_h = 8_u32.to_be_bytes().to_vec();
    reg_h.extend_from_slice(&2_u32.to_be_bytes());
    reg_h.extend_from_slice(&[0; 8]);
    reg_h.push(0);
    reg_h.push(1);
    reg_h.extend_from_slice(&mid_horiz);
    let stream_h = embedded(&[page(0, 1, 8, 2), Segment::new(1, 38, 1, reg_h), end(2, 1)]);
    let ok_h = decoder
        .decode_embedded_with_policy(&stream_h, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok_h
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::TruncatedMmrGenericRegion));
    assert_pixels(&ok_h.value.pages()[0], 1, 8, 2, &[0b0110_0000, 0x00]);

    // 3. Complete wide (> 510) MMR generic region under BestEffort (Heap transition buffer path).
    let mut wide_reg = 520_u32.to_be_bytes().to_vec();
    wide_reg.extend_from_slice(&1_u32.to_be_bytes());
    wide_reg.extend_from_slice(&[0; 8]);
    wide_reg.push(0);
    wide_reg.push(1);
    wide_reg.push(0x80); // V(0) -> all white row
    let wide_stream = embedded(&[
        page(0, 1, 520, 1),
        Segment::new(1, 38, 1, wide_reg),
        end(2, 1),
    ]);
    let ok_wide = decoder
        .decode_embedded_with_policy(&wide_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok_wide.recoveries.is_empty());

    // 4. Empty 0-byte MMR generic region under BestEffort must still fail (row == 0 && x == 0).
    let mut empty_reg = 8_u32.to_be_bytes().to_vec();
    empty_reg.extend_from_slice(&2_u32.to_be_bytes());
    empty_reg.extend_from_slice(&[0; 8]);
    empty_reg.push(0);
    empty_reg.push(1);
    let empty_stream = embedded(&[
        page(0, 1, 8, 2),
        Segment::new(1, 38, 1, empty_reg),
        end(2, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&empty_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 5. Extension mode (0000001) in MMR generic region under BestEffort must still fail.
    let mut ext_reg = 8_u32.to_be_bytes().to_vec();
    ext_reg.extend_from_slice(&1_u32.to_be_bytes());
    ext_reg.extend_from_slice(&[0; 8]);
    ext_reg.push(0);
    ext_reg.push(1);
    ext_reg.push(0x02); // 0000001_0 = Extension mode
    let ext_stream = embedded(&[page(0, 1, 8, 1), Segment::new(1, 38, 1, ext_reg), end(2, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(&ext_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 5b. Unknown-length MMR generic region with non-zero EOFB padding under BestEffort
    // exercises `EofbPolicy::Required` `finish_block` error propagation (`finish?;`).
    let mut trail_reg = 8_u32.to_be_bytes().to_vec();
    trail_reg.extend_from_slice(&1_u32.to_be_bytes());
    trail_reg.extend_from_slice(&[0; 8]);
    trail_reg.push(0);
    trail_reg.push(1);
    trail_reg.extend_from_slice(&[0x80, 0x08, 0x00, 0x81, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01]);
    let mut trail_stream = embedded(&[page(0, 1, 8, 1)]);
    trail_stream.extend_from_slice(&raw_segment_header(
        1,
        38,
        false,
        &[],
        false,
        &[],
        1,
        u32::MAX,
    ));
    trail_stream.extend_from_slice(&trail_reg);
    trail_stream.extend_from_slice(&embedded(&[end(2, 1)]));
    assert!(decoder
        .decode_embedded_with_policy(&trail_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 6. Narrow inline transition memory budget rejection (width=16 -> (16+2)*8 = 144 bytes > limit).
    let mut tight = Limits::default();
    tight.max_decoder_managed_memory_bytes = 64;
    let mut reg16 = 16_u32.to_be_bytes().to_vec();
    reg16.extend_from_slice(&1_u32.to_be_bytes());
    reg16.extend_from_slice(&[0; 8]);
    reg16.push(0);
    reg16.push(1);
    reg16.push(0x80);
    let narrow_stream = embedded(&[page(0, 1, 16, 1), Segment::new(1, 38, 1, reg16), end(2, 1)]);
    assert!(matches!(
        Decoder::new(tight).decode_embedded_with_policy(
            &narrow_stream,
            None,
            EmbeddedPolicy::Strict,
        ),
        Err(DecodeError::LimitExceeded(detail)) if detail.kind == LimitKind::Memory
    ));

    // 7. Context reuse: decode wide (520) MMR so MmrScratch retains ~4176B heap buffer,
    // then decode a narrow (8x1000 -> bitmap=1000B) MMR on the SAME context under 5000B
    // memory limit so `bitmap_bytes + retained_bytes = 5176 > 5000` triggers `scratch.release()`.
    let mut mid_limits = Limits::default();
    mid_limits.max_decoder_managed_memory_bytes = 5_000;
    let decoder_mid = Decoder::new(mid_limits);
    let mut ctx = decoder_mid.context();
    ctx.decode_embedded_with_policy(&wide_stream, None, EmbeddedPolicy::Strict)
        .unwrap();
    let mut tall_reg = 8_u32.to_be_bytes().to_vec();
    tall_reg.extend_from_slice(&1000_u32.to_be_bytes());
    tall_reg.extend_from_slice(&[0; 8]);
    tall_reg.push(0);
    tall_reg.push(1);
    tall_reg.extend_from_slice(&[0xff; 125]); // 1000x V(0) = 1000 all-white rows
    let tall_narrow_stream = embedded(&[
        page(0, 1, 8, 1000),
        Segment::new(1, 38, 1, tall_reg),
        end(2, 1),
    ]);
    ctx.decode_embedded_with_policy(&tall_narrow_stream, None, EmbeddedPolicy::Strict)
        .unwrap();
}

#[test]
#[allow(clippy::too_many_lines)]
fn text_lazy_retry_direct_intermediate_and_sd_rewriter_variants() {
    let decoder = Decoder::default();

    // 1. Direct-to-page text region with missing final Huffman strip end under BestEffort
    // (exercises direct fast path error -> blank-page restore -> lazy retry with recovery!).
    let mut direct_text = 8_u32.to_be_bytes().to_vec();
    direct_text.extend_from_slice(&2_u32.to_be_bytes());
    direct_text.extend_from_slice(&[0; 8]);
    direct_text.push(0); // OR
    direct_text.extend_from_slice(&0x0011_u16.to_be_bytes()); // SBHUFF=1, REFCORNER=TOPLEFT
    direct_text.extend_from_slice(&0x0000_u16.to_be_bytes()); // standard tables
    direct_text.extend_from_slice(&1_u32.to_be_bytes()); // 1 instance
    let mut runcodes = [0_u8; 35];
    runcodes[5] = 1;
    let mut hbits: Vec<u8> = Vec::new();
    for &rc in &runcodes {
        for shift in (0..4).rev() {
            hbits.push((rc >> shift) & 1);
        }
    }
    hbits.push(0);
    while hbits.len() % 8 != 0 {
        hbits.push(0);
    }
    for chunk in hbits.chunks(8) {
        let mut byte = 0_u8;
        for &b in chunk {
            byte = (byte << 1) | b;
        }
        direct_text.push(byte);
    }
    direct_text.extend_from_slice(&[0x00, 0x00]);
    let direct_stream = embedded(&[
        page(0, 1, 8, 2),
        Segment::new(1, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(2, 6, 1, direct_text.clone()).retaining_references(&[1]),
        end(3, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&direct_stream, None, EmbeddedPolicy::Strict)
        .is_err());
    let direct_ok = decoder
        .decode_embedded_with_policy(&direct_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(direct_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::MissingFinalHuffmanStripEnd));
    assert_pixels(&direct_ok.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);

    // 2. Intermediate text region (type 4) with missing final Huffman strip end under BestEffort.
    let mut aux_page = page(0, 1, 8, 2);
    aux_page.payload[16] |= 0x20;
    let inter_stream = embedded(&[
        aux_page,
        Segment::new(1, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(2, 4, 1, direct_text).retaining_references(&[1]),
        end(3, 1),
    ]);
    let inter_ok = decoder
        .decode_embedded_with_policy(&inter_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(inter_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::MissingFinalHuffmanStripEnd));
    assert_pixels(&inter_ok.value.pages()[0], 1, 8, 2, &[0x00, 0x00]);

    // 3. Non-retriable text region error under BestEffort (truncated header).
    let bad_text_stream = embedded(&[
        page(0, 1, 8, 1),
        Segment::new(1, 6, 1, vec![0x00, 0x01]),
        end(2, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&bad_text_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 4. SymbolDictionary #285 header rewriter edge cases:
    //    - 2-byte refs (number > 256), 4-byte refs (number > 65536), long count (> 4 refs),
    //      long page association (flags & 0x40), retain_self = true, trailing Tables in globals!
    let table_payload = simple_custom_table_payload(false);
    let globals = decoder
        .parse_globals_with_policy(
            &embedded(&[Segment::new(1, 53, 0, table_payload.clone())]),
            EmbeddedPolicy::Strict,
        )
        .unwrap()
        .value;
    let mut sd_payload = huffman_one_pixel_dict_payload();
    sd_payload[0] |= 0x10;
    sd_payload[1] |= 0x80;

    // 6 referred segments: 5 symbol dicts + 1 trailing unused global table #1
    // -> new_count = 5 (> 4), exercising the long-count retention-bitmask re-encoder!
    let mut big_stream = Vec::new();
    big_stream.extend_from_slice(&embedded(&[
        page(0, 1, 8, 1),
        Segment::new(10, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(11, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(12, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(13, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(14, 0, 1, huffman_one_pixel_dict_payload()),
    ]));
    // Segment 300 (> 256 -> 2-byte refs), 6 refs (long count -> new_count=5 > 4), long page=1,
    // retain_self=true, with trailing unused global table (1) placed in the middle so both
    // `new_ref_idx < drop_index` and `new_ref_idx >= drop_index` execute!
    let mut sd_6 = huffman_one_pixel_dict_payload();
    let len = sd_6.len();
    sd_6[len - 2] = 0x28;
    sd_6[len - 1] = 0x40;
    sd_6[0] |= 0x10;
    sd_6[1] |= 0x80;
    big_stream.extend_from_slice(&raw_segment_header(
        300,
        0,
        true,
        &[10, 11, 1, 12, 13, 14],
        true,
        &[true, false, true, false, true, true],
        1,
        sd_6.len() as u32,
    ));
    big_stream.extend_from_slice(&sd_6);
    // Also a SDHUFF=1 dict with ONLY 0x1000 (SDRTEMPLATE, no 0x0080 -> sd_fix with drop_idx=None!)
    let mut sd_no_drop = huffman_one_pixel_dict_payload();
    sd_no_drop[0] |= 0x10;
    big_stream.extend_from_slice(&raw_segment_header(
        301,
        0,
        false,
        &[],
        false,
        &[],
        1,
        sd_no_drop.len() as u32,
    ));
    big_stream.extend_from_slice(&sd_no_drop);
    // Also a 4-byte ref segment (number = 70_000) referring to segment 300 + global table 1!
    let mut sd_big = huffman_one_pixel_dict_payload();
    let len2 = sd_big.len();
    sd_big[len2 - 2] = 0x08;
    sd_big[len2 - 1] = 0x40;
    sd_big[0] |= 0x10;
    sd_big[1] |= 0x80;
    big_stream.extend_from_slice(&raw_segment_header(
        70_000,
        0,
        false,
        &[300, 1],
        false,
        &[false, false],
        1,
        sd_big.len() as u32,
    ));
    big_stream.extend_from_slice(&sd_big);
    big_stream.extend_from_slice(&embedded(&[end(70_001, 1)]));

    let big_ok = decoder
        .decode_embedded_with_policy(&big_stream, Some(&globals), EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(
        big_ok
            .recoveries
            .iter()
            .filter(|r| r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags)
            .count(),
        3
    );

    // 5. Referenced reserved type 1 and referenced necessary extension 62 must stay rejected.
    let mut ref_ext = embedded(&[page(0, 1, 8, 1), extension(1, 1, 0x8000_1234, &[0xaa])]);
    ref_ext.extend_from_slice(&raw_segment_header(
        2,
        53,
        false,
        &[1],
        false,
        &[false],
        1,
        table_payload.len() as u32,
    ));
    ref_ext.extend_from_slice(&table_payload);
    ref_ext.extend_from_slice(&embedded(&[end(3, 1)]));
    assert!(decoder
        .decode_embedded_with_policy(&ref_ext, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 6. Non-necessary unknown Extension (bit 31 clear) passes cleanly with 0 recoveries.
    let non_nec_ext = embedded(&[
        page(0, 1, 8, 1),
        extension(1, 1, 0x0000_1234, &[0xde, 0xad]),
        end(2, 1),
    ]);
    let non_nec_ok = decoder
        .decode_embedded_with_policy(&non_nec_ext, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(non_nec_ok.recoveries.is_empty());

    // 7. Unknown-length IntermediateGenericRegion (type 36) using MMR (00 00 + row count)
    // AND long-page, plus Arithmetic unknown-length type 36 (FF AC + row count),
    // plus long-page EndOfPage recovery (width = 4)!
    let mut unk_page = page(0, 1, 8, 1);
    unk_page.payload[16] |= 0x20;
    let mut unk_mmr_inter = 8_u32.to_be_bytes().to_vec();
    unk_mmr_inter.extend_from_slice(&4_u32.to_be_bytes());
    unk_mmr_inter.extend_from_slice(&[0; 8]);
    unk_mmr_inter.push(0x00);
    unk_mmr_inter.push(1); // MMR
    unk_mmr_inter.extend_from_slice(&[0x80, 0x08, 0x00, 0x80, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01]);
    let mut unk_mmr_stream = embedded(&[unk_page.clone()]);
    unk_mmr_stream.extend_from_slice(&raw_segment_header(
        1,
        36,
        true,
        &[],
        false,
        &[],
        1,
        u32::MAX,
    ));
    unk_mmr_stream.extend_from_slice(&unk_mmr_inter);
    // Long-page (4-byte) EndOfPage with page_association = 0 -> exercises 4-byte EOP rewrite!
    unk_mmr_stream.extend_from_slice(&raw_segment_header(2, 49, true, &[], false, &[], 0, 0));
    let unk_mmr_ok = decoder
        .decode_embedded_with_policy(&unk_mmr_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(unk_mmr_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnknownLengthIntermediateGenericRegion));
    assert!(unk_mmr_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ZeroAssociatedEndOfPage));

    // Arithmetic unknown-length IntermediateGenericRegion (type 36, FF AC + row count).
    let mut unk_arith = 8_u32.to_be_bytes().to_vec();
    unk_arith.extend_from_slice(&4_u32.to_be_bytes());
    unk_arith.extend_from_slice(&[0; 8]);
    unk_arith.push(0);
    unk_arith.push(0x06); // template 3, non-MMR
    unk_arith.extend_from_slice(&[0xff, 0xff]); // AT pixel (-1, -1)
    unk_arith.extend_from_slice(&[0x00, 0x00, 0xff, 0xac, 0x00, 0x00, 0x00, 0x01]);
    let mut unk_arith_stream = embedded(&[unk_page]);
    unk_arith_stream.extend_from_slice(&raw_segment_header(
        1,
        36,
        false,
        &[],
        false,
        &[],
        1,
        u32::MAX,
    ));
    unk_arith_stream.extend_from_slice(&unk_arith);
    unk_arith_stream.extend_from_slice(&embedded(&[end(2, 1)]));
    let unk_arith_ok = decoder
        .decode_embedded_with_policy(&unk_arith_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(unk_arith_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnknownLengthIntermediateGenericRegion));

    // 8. Exercise prepare_for_decode_parsed fast-skip paths:
    // (a) Missing retain_referred_segment when a later segment refers to the same resource (<= 64 segs).
    let ref_segs = vec![page(0, 1, 8, 1)];
    // Segment 1: Tables segment (retained custom table with 1-bit codes for 0 and 1).
    let mut tbl_payload = vec![0x00]; // flags: OOB=0, HTPS=1, HTRS=1
    tbl_payload.extend_from_slice(&0_i32.to_be_bytes());
    tbl_payload.extend_from_slice(&2_i32.to_be_bytes());
    tbl_payload.push(0xa0); // 1-bit code for 0, 1-bit code for 1, 0-bit lower, 0-bit upper
    let mut stream_ref = embedded(&ref_segs);
    stream_ref.extend_from_slice(&raw_segment_header(
        1,
        53,
        false,
        &[],
        true,
        &[],
        1,
        u32::try_from(tbl_payload.len()).unwrap(),
    ));
    stream_ref.extend_from_slice(&tbl_payload);
    // Two dummy text/extension references with retain_referred_segment = false on the earlier one.
    stream_ref.extend_from_slice(&raw_segment_header(
        2,
        62,
        false,
        &[1],
        false,
        &[false],
        1,
        4,
    ));
    stream_ref.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
    stream_ref.extend_from_slice(&raw_segment_header(
        3,
        62,
        false,
        &[1],
        false,
        &[false],
        1,
        4,
    ));
    stream_ref.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
    stream_ref.extend_from_slice(&embedded(&[end(4, 1)]));
    let ref_ok = decoder
        .decode_embedded_with_policy(&stream_ref, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ref_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::RetentionFlags));

    // (b) > 64 segments with references > 0 falls back directly to plan_retention_recoveries.
    let mut many_stream = embedded(&[page(0, 1, 8, 1)]);
    many_stream.extend_from_slice(&raw_segment_header(
        1,
        53,
        false,
        &[],
        true,
        &[],
        1,
        u32::try_from(tbl_payload.len()).unwrap(),
    ));
    many_stream.extend_from_slice(&tbl_payload);
    for seg_no in 2_u32..66 {
        many_stream.extend_from_slice(&raw_segment_header(
            seg_no,
            62,
            false,
            &[1],
            false,
            &[true],
            1,
            4,
        ));
        many_stream.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]);
    }
    many_stream.extend_from_slice(&embedded(&[end(66, 1)]));
    let many_ok = decoder
        .decode_embedded_with_policy(&many_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(many_ok.recoveries.is_empty());
}
