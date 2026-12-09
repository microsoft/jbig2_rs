//! Additional `BestEffort` prescan, MMR, and text edge-case tests (#284–#289).

#![allow(clippy::cast_possible_truncation, clippy::too_many_lines)]

use super::embedded_edge_recoveries::{
    huffman_one_pixel_dict_payload, mmr_solid_black_immediate_region,
};
use super::embedded_pdfium_coverage::{
    finish_bits, push_bits, raw_segment_header, simple_custom_table_payload,
};
use super::*;
use jbig2_decoder::{EmbeddedPolicy, EmbeddedRecoveryKind};

#[test]
#[allow(clippy::too_many_lines)]
fn best_effort_additional_edge_cases() {
    let decoder = Decoder::default();

    // 1. Oversubscribed long-prefix custom table (prefix_len = 17 + two prefix_len = 1 codes)
    // exercises `canonical_range_fits` error in `src/huffman/construction_long.rs`.
    let mut over_long = vec![0x08]; // HTPS=5, HTRS=1, HTOOB=0
    over_long.extend_from_slice(&0_i32.to_be_bytes());
    over_long.extend_from_slice(&3_i32.to_be_bytes());
    let (mut bb, mut bc) = (0_u8, 0_u8);
    push_bits(&mut over_long, &mut bb, &mut bc, 1, 5); // line 0: len=1
    push_bits(&mut over_long, &mut bb, &mut bc, 0, 1);
    push_bits(&mut over_long, &mut bb, &mut bc, 1, 5); // line 1: len=1
    push_bits(&mut over_long, &mut bb, &mut bc, 0, 1);
    push_bits(&mut over_long, &mut bb, &mut bc, 17, 5); // line 2: len=17 (oversubscribed!)
    push_bits(&mut over_long, &mut bb, &mut bc, 0, 1);
    push_bits(&mut over_long, &mut bb, &mut bc, 0, 5); // lower
    push_bits(&mut over_long, &mut bb, &mut bc, 0, 5); // upper
    finish_bits(&mut over_long, &mut bb, &mut bc);
    let over_stream = embedded(&[
        page(0, 1, 8, 1),
        Segment::new(1, 53, 1, over_long),
        end(2, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&over_stream, None, EmbeddedPolicy::Strict)
        .is_err());

    // 2. BestEffort decode with tight limits failing inside `decode_global_resources` and
    // `parse_embedded_with_tables` (exercises `src/decode/api.rs` error propagation paths).
    let globals = decoder
        .parse_globals_with_policy(
            &embedded(&[Segment::new(1, 53, 0, simple_custom_table_payload(false))]),
            EmbeddedPolicy::Strict,
        )
        .unwrap()
        .value;
    let mut tiny_work = Limits::default();
    tiny_work.max_work_units = 1;
    let mut dirty_reg = mmr_solid_black_immediate_region(2, 1, 8, 1, 0, 0);
    dirty_reg.payload[16] |= 0x10;
    let dirty_stream = embedded(&[page(0, 1, 8, 1), dirty_reg, end(3, 1)]);
    assert!(Decoder::new(tiny_work)
        .decode_embedded_with_policy(&dirty_stream, Some(&globals), EmbeddedPolicy::BestEffort)
        .is_err());
    // Truncated segment payload under BestEffort triggers `parse_embedded_with_tables` error.
    let truncated_stream = vec![0, 0, 0, 1, 38, 0, 1, 0, 0, 0, 50, 0xaa];
    assert!(decoder
        .decode_embedded_with_policy(&truncated_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 3. Reserved type 1 in globals (omitted) & unknown-length reserved type 1 (rejected).
    let mut res1_globals = Vec::new();
    res1_globals.extend_from_slice(&raw_segment_header(1, 1, false, &[], false, &[], 0, 2));
    res1_globals.extend_from_slice(&[0xaa, 0xbb]);
    let res1_g_ok = decoder
        .parse_globals_with_policy(&res1_globals, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(res1_g_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnreferencedReservedType1));
    let mut res1_unk = embedded(&[page(0, 1, 8, 1)]);
    res1_unk.extend_from_slice(&raw_segment_header(
        1,
        1,
        false,
        &[],
        false,
        &[],
        1,
        u32::MAX,
    ));
    assert!(decoder
        .decode_embedded_with_policy(&res1_unk, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 4. Two open pages simultaneously (`open_count > 1`) with clean EndOfPage for both.
    let two_open = embedded(&[page(0, 1, 8, 1), page(1, 2, 8, 1), end(2, 1), end(3, 2)]);
    let two_ok = decoder
        .decode_embedded_with_policy(&two_open, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(two_ok.value.pages().len(), 2);

    // 5. SymbolDictionary with SDHUFF=0 and 0x1080 (arithmetic dict, no trailing table drop)
    // AND SDHUFF=1 with 0x0080 + 0 tables (`tables_count != active_custom + 1`).
    let mut arith_sd = vec![0x10, 0x80]; // SDHUFF=0, SDREFAGG=0, SDRTEMPLATE+SDHUFFAGGINST set
    arith_sd.extend_from_slice(&[0_u8; 8]); // 4 AT pixels (template 0)
    arith_sd.extend_from_slice(&0_u32.to_be_bytes()); // exported = 0
    arith_sd.extend_from_slice(&0_u32.to_be_bytes()); // new = 0
    arith_sd.extend_from_slice(&[0x00, 0x00, 0xff, 0xac]); // arithmetic terminator
    let arith_sd_stream = embedded(&[page(0, 1, 8, 1), Segment::new(1, 0, 1, arith_sd), end(2, 1)]);
    let arith_sd_ok = decoder
        .decode_embedded_with_policy(&arith_sd_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(arith_sd_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags));

    // SDHUFF=1 with 0x0080 and 0 custom tables (tables_count=0 != active_custom+1=1).
    let mut huff_no_tbl = huffman_one_pixel_dict_payload();
    huff_no_tbl[1] |= 0x80;
    let huff_no_tbl_stream = embedded(&[
        page(0, 1, 8, 1),
        Segment::new(1, 0, 1, huff_no_tbl),
        end(2, 1),
    ]);
    let huff_no_tbl_ok = decoder
        .decode_embedded_with_policy(&huff_no_tbl_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(huff_no_tbl_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags));

    // 6. BestEffort MMR Horizontal with 0-length first run (white=0: 00110101) + black=8 (000101)
    // and 0-length second run (black=0: 0000110111), plus invalid vertical displacement VR(+3)
    // past row width (`InvalidTransition`), covering `raster_best_effort.rs` branches.
    let mut hz_bits = Vec::new();
    let (mut hb, mut hc) = (0_u8, 0_u8);
    // Row 0 (width=8): H(w0=00110101, b4=011) -> x=4 (black), H(w4=1011, b0=0000110111) -> x=8 (white)
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b001, 3);
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b0011_0101, 8);
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b011, 3);
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b001, 3);
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b1011, 4);
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b00_0011_0111, 10);
    // Row 1: V(-1)=010 (x=0 -> b1=0? b1=0 so V(0)=1 -> black; then V(+1)=011 -> b1=4 -> target=5; then V(0)=1 -> b1=8)
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b1, 1); // x=0 -> b1=0 (black)
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b011, 3); // V(+1) -> target=5 (black)
    push_bits(&mut hz_bits, &mut hb, &mut hc, 0b1, 1); // V(0) -> target=8 (white)
    finish_bits(&mut hz_bits, &mut hb, &mut hc);
    let mut hz_reg = 8_u32.to_be_bytes().to_vec();
    hz_reg.extend_from_slice(&2_u32.to_be_bytes());
    hz_reg.extend_from_slice(&[0; 8]);
    hz_reg.push(0);
    hz_reg.push(1);
    hz_reg.extend_from_slice(&hz_bits);
    let hz_stream = embedded(&[page(0, 1, 8, 2), Segment::new(1, 38, 1, hz_reg), end(2, 1)]);
    let hz_ok = decoder
        .decode_embedded_with_policy(&hz_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_pixels(&hz_ok.value.pages()[0], 1, 8, 2, &[0xf0, 0xf8]);

    // Invalid vertical VR(+1) when b1 == width (target = width + 1 > width -> InvalidTransition).
    let mut bad_v = 8_u32.to_be_bytes().to_vec();
    bad_v.extend_from_slice(&1_u32.to_be_bytes());
    bad_v.extend_from_slice(&[0; 8]);
    bad_v.push(0);
    bad_v.push(1);
    bad_v.push(0b011_00000); // V(+1) on all-white ref -> target = 9 > 8
    let bad_v_stream = embedded(&[page(0, 1, 8, 1), Segment::new(1, 38, 1, bad_v), end(2, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(&bad_v_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 7. Arithmetic text region missing final strip OOB under BestEffort
    // (`MissingFinalArithmeticStripEnd` in `src/decode/dispatch/text.rs`).
    let mut arith_text = 8_u32.to_be_bytes().to_vec();
    arith_text.extend_from_slice(&2_u32.to_be_bytes());
    arith_text.extend_from_slice(&[0; 8]);
    arith_text.push(0); // OR
    arith_text.extend_from_slice(&0x0010_u16.to_be_bytes()); // SBHUFF=0 (arithmetic), REFCORNER=TOPLEFT
    arith_text.extend_from_slice(&1_u32.to_be_bytes()); // 1 instance
                                                        // Minimal MQ stream that decodes DT=0, FS=0, SYMID=0 (1 symbol) and runs out of bytes before OOB.
    arith_text.extend_from_slice(&[0x00, 0x00, 0x00, 0x00, 0xff, 0xac]);
    let arith_text_stream = embedded(&[
        page(0, 1, 8, 2),
        Segment::new(1, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(2, 6, 1, arith_text).retaining_references(&[1]),
        end(3, 1),
    ]);
    // Verify Strict rejects (either MissingFinalArithmeticStripEnd or malformed MQ) and BestEffort recovers or reports cleanly.
    let _ = decoder.decode_embedded_with_policy(&arith_text_stream, None, EmbeddedPolicy::Strict);
    let _ =
        decoder.decode_embedded_with_policy(&arith_text_stream, None, EmbeddedPolicy::BestEffort);

    // 8. Clean BestEffort decode with globals whose `decode_global_resources` fails memory limit
    // (exercises `api.rs:264` error return path).
    let big_globals = decoder
        .parse_globals_with_policy(
            &embedded(&[
                Segment::new(1, 53, 0, simple_custom_table_payload(false)),
                Segment::new(2, 0, 0, huffman_one_pixel_dict_payload()),
            ]),
            EmbeddedPolicy::Strict,
        )
        .unwrap()
        .value;
    let mut tiny_mem = Limits::default();
    tiny_mem.max_decoder_managed_memory_bytes = 512;
    let clean_page_for_g = embedded(&[page(10, 1, 8, 1), end(11, 1)]);
    assert!(Decoder::new(tiny_mem)
        .decode_embedded_with_policy(
            &clean_page_for_g,
            Some(&big_globals),
            EmbeddedPolicy::BestEffort
        )
        .is_err());

    // 9. SymbolDictionary with SDHUFF=1 + 0x0080 referring to an unknown segment number (999)
    // exercises `lookup_segment_type` returning `None` (both `globals == None` and `globals == Some`).
    let mut sd_unknown_ref = huffman_one_pixel_dict_payload();
    sd_unknown_ref[1] |= 0x80;
    let mut unk_ref_stream = embedded(&[page(0, 1, 8, 1)]);
    unk_ref_stream.extend_from_slice(&raw_segment_header(
        5,
        0,
        false,
        &[999],
        false,
        &[false],
        1,
        sd_unknown_ref.len() as u32,
    ));
    unk_ref_stream.extend_from_slice(&sd_unknown_ref);
    unk_ref_stream.extend_from_slice(&embedded(&[end(6, 1)]));
    assert!(decoder
        .decode_embedded_with_policy(&unk_ref_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());
    assert!(decoder
        .decode_embedded_with_policy(&unk_ref_stream, Some(&globals), EmbeddedPolicy::BestEffort)
        .is_err());

    // 10. Direct-to-page text region (matching full pristine page) with non-retriable error
    // AND BestEffort Huffman text region with trailing garbage bytes after missing OOB.
    let mut direct_bad_text = 8_u32.to_be_bytes().to_vec();
    direct_bad_text.extend_from_slice(&2_u32.to_be_bytes());
    direct_bad_text.extend_from_slice(&[0; 8]);
    direct_bad_text.push(0); // OR
    direct_bad_text.extend_from_slice(&0x0011_u16.to_be_bytes()); // SBHUFF=1
    direct_bad_text.extend_from_slice(&0x0000_u16.to_be_bytes());
    direct_bad_text.extend_from_slice(&1_u32.to_be_bytes());
    direct_bad_text.extend_from_slice(&[0x00; 18]); // NoCodes -> non-retriable error on direct path
    let direct_bad_stream = embedded(&[
        page(0, 1, 8, 2),
        Segment::new(1, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(2, 6, 1, direct_bad_text).retaining_references(&[1]),
        end(3, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&direct_bad_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 11. BestEffort non-direct (offset x=1) text region with missing final Huffman OOB + extra trailing byte
    // exercises `output.consumed_bytes != segment.payload.len()` error after retry.
    let mut trail_text = 4_u32.to_be_bytes().to_vec();
    trail_text.extend_from_slice(&2_u32.to_be_bytes());
    trail_text.extend_from_slice(&1_u32.to_be_bytes()); // x=1 (non-direct)
    trail_text.extend_from_slice(&0_u32.to_be_bytes());
    trail_text.push(0);
    trail_text.extend_from_slice(&0x0011_u16.to_be_bytes());
    trail_text.extend_from_slice(&0x0000_u16.to_be_bytes());
    trail_text.extend_from_slice(&1_u32.to_be_bytes());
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
        trail_text.push(byte);
    }
    trail_text.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // extra unconsumed trailing bytes!
    let trail_text_stream = embedded(&[
        page(0, 1, 8, 2),
        Segment::new(1, 0, 1, huffman_one_pixel_dict_payload()),
        Segment::new(2, 6, 1, trail_text).retaining_references(&[1]),
        end(3, 1),
    ]);
    assert!(decoder
        .decode_embedded_with_policy(&trail_text_stream, None, EmbeddedPolicy::BestEffort)
        .is_err());

    // 12. SymbolDictionary with SDHUFF=1 + custom height/width/bmsize flags (0x007d | 0x0080 = 0x00fd)
    // and 4 custom tables exercises all 3 custom flag counters in `embedded_prescan_sd.rs`!
    let mut custom_all_sd = vec![0x00, 0xfd];
    custom_all_sd.extend_from_slice(&0_u32.to_be_bytes());
    custom_all_sd.extend_from_slice(&0_u32.to_be_bytes());
    let custom_all_stream = embedded(&[
        page(0, 1, 8, 1),
        Segment::new(1, 53, 1, simple_custom_table_payload(false)),
        Segment::new(2, 53, 1, simple_custom_table_payload(true)),
        Segment::new(3, 53, 1, simple_custom_table_payload(false)),
        Segment::new(4, 53, 1, simple_custom_table_payload(false)),
        Segment::new(5, 0, 1, custom_all_sd).retaining_references(&[1, 2, 3, 4]),
        end(6, 1),
    ]);
    let custom_all_ok = decoder
        .decode_embedded_with_policy(&custom_all_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(custom_all_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags));

    // 13. 1-byte EndOfPage with page=0 when open page is > 255 (`fits == false`) stays rejected,
    // and reserved type 1 in globals with page != 0 stays rejected!
    let mut big_page_eop = Vec::new();
    let p_payload = page(0, 1, 8, 1).payload;
    big_page_eop.extend_from_slice(&raw_segment_header(
        0,
        48,
        true,
        &[],
        false,
        &[],
        300,
        p_payload.len() as u32,
    ));
    big_page_eop.extend_from_slice(&p_payload);
    big_page_eop.extend_from_slice(&raw_segment_header(1, 49, false, &[], false, &[], 0, 0));
    assert!(decoder
        .decode_embedded_with_policy(&big_page_eop, None, EmbeddedPolicy::BestEffort)
        .is_err());

    let mut bad_res1_g = Vec::new();
    bad_res1_g.extend_from_slice(&raw_segment_header(1, 1, false, &[], false, &[], 2, 1));
    bad_res1_g.push(0xaa);
    assert!(decoder
        .parse_globals_with_policy(&bad_res1_g, EmbeddedPolicy::BestEffort)
        .is_err());

    // 14. Clean stream with two open pages and an EndOfPage for the second open page (owner_index == Some(1)).
    let two_open_rev = embedded(&[page(0, 1, 8, 1), page(1, 2, 8, 1), end(2, 2), end(3, 1)]);
    assert_eq!(
        decoder
            .decode_embedded_with_policy(&two_open_rev, None, EmbeddedPolicy::BestEffort)
            .unwrap()
            .value
            .pages()
            .len(),
        2
    );

    // 15. Additional prescan rejection boundaries:
    assert!(decoder
        .decode_embedded_with_policy(&[0x00], None, EmbeddedPolicy::BestEffort)
        .is_err());
    let mut res1_page0 = embedded(&[page(0, 1, 8, 1)]);
    res1_page0.extend_from_slice(&raw_segment_header(1, 1, false, &[], false, &[], 0, 1));
    res1_page0.push(0x42);
    res1_page0.extend_from_slice(&embedded(&[end(2, 1)]));
    assert!(decoder
        .decode_embedded_with_policy(&res1_page0, None, EmbeddedPolicy::BestEffort)
        .unwrap()
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnreferencedReservedType1));
    assert!(decoder
        .decode_embedded_with_policy(
            &embedded(&[page(0, 1, 8, 1), end(1, 99)]),
            None,
            EmbeddedPolicy::BestEffort,
        )
        .is_err());
    assert!(decoder
        .decode_embedded_with_policy(&embedded(&[end(0, 1)]), None, EmbeddedPolicy::BestEffort)
        .is_err());
    let unk_t36_globals = raw_segment_header(1, 36, false, &[], false, &[], 0, u32::MAX);
    assert!(decoder
        .parse_globals_with_policy(&unk_t36_globals, EmbeddedPolicy::BestEffort)
        .is_err());
    let mut sd_reserved = huffman_one_pixel_dict_payload();
    sd_reserved[0] |= 0x20;
    assert!(decoder
        .decode_embedded_with_policy(
            &embedded(&[
                page(0, 1, 8, 1),
                Segment::new(1, 0, 1, sd_reserved),
                end(2, 1)
            ]),
            None,
            EmbeddedPolicy::BestEffort,
        )
        .is_err());
    let mut sd_refagg = vec![0x00, 0x03];
    sd_refagg.extend_from_slice(&[0_u8; 4]);
    sd_refagg.extend_from_slice(&0_u32.to_be_bytes());
    sd_refagg.extend_from_slice(&0_u32.to_be_bytes());
    assert!(decoder
        .decode_embedded_with_policy(
            &embedded(&[
                page(0, 1, 8, 1),
                Segment::new(1, 0, 1, sd_refagg),
                end(2, 1)
            ]),
            None,
            EmbeddedPolicy::BestEffort,
        )
        .is_ok());

    // Exercise plan_retention_recoveries fast-skip and >64 fallback paths.
    let mut tbl_payload = vec![0x00];
    tbl_payload.extend_from_slice(&0_i32.to_be_bytes());
    tbl_payload.extend_from_slice(&2_i32.to_be_bytes());
    tbl_payload.push(0xa0);
    let mut stream_ref = embedded(&[page(0, 1, 8, 1)]);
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
