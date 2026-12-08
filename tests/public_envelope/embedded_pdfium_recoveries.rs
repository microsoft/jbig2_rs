//! Integration tests for `EmbeddedPolicy::BestEffort` recoveries (#284, #285, #286)
//! and strict-mode / out-of-scope rejection invariants.

use super::embedded_edge_recoveries::{
    huffman_one_pixel_dict_payload, mmr_solid_black_immediate_region,
};
use super::*;
use jbig2_decoder::{EmbeddedPolicy, EmbeddedRecoveryKind};

fn minimal_custom_huffman_table_payload(has_oob: bool) -> Vec<u8> {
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

#[test]
#[allow(clippy::too_many_lines)]
fn best_effort_bridges_standalone_compatibility_recoveries_and_strict_rejects() {
    let decoder = Decoder::default();

    // #284 #1: Unreferenced, unretained, fixed-length reserved segment type 1.
    let mut reserved1 = embedded(&[page(0, 1, 8, 1)]);
    reserved1.extend_from_slice(&1_u32.to_be_bytes());
    reserved1.push(1);
    reserved1.push(0);
    reserved1.push(1);
    reserved1.extend_from_slice(&3_u32.to_be_bytes());
    reserved1.extend_from_slice(&[0xaa, 0xbb, 0xcc]);
    reserved1.extend_from_slice(&embedded(&[end(2, 1)]));
    assert!(matches!(
        decoder.decode_embedded_with_policy(&reserved1, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::ReservedSegmentType(
            1
        )))
    ));
    let ok1 = decoder
        .decode_embedded_with_policy(&reserved1, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok1
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::UnreferencedReservedType1));
    assert_pixels(&ok1.value.pages()[0], 1, 8, 1, &[0]);

    // #284 #2: Reserved region flags bit 4 (0x10) cleared while colour bit 3 stays rejected.
    let mut reg_bit4 = mmr_solid_black_immediate_region(2, 1, 8, 1, 0, 0);
    reg_bit4.payload[16] |= 0x10;
    let bit4_bytes = embedded(&[page(1, 1, 8, 1), reg_bit4, end(3, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(&bit4_bytes, None, EmbeddedPolicy::Strict)
        .is_err());
    let ok2 = decoder
        .decode_embedded_with_policy(&bit4_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok2
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ReservedRegionBit4));
    assert_pixels(&ok2.value.pages()[0], 1, 8, 1, &[0xff]);

    let mut colour_reg = mmr_solid_black_immediate_region(2, 1, 8, 1, 0, 0);
    colour_reg.payload[16] |= 0x08;
    let colour_bytes = embedded(&[page(1, 1, 8, 1), colour_reg, end(3, 1)]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&colour_bytes, None, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Unsupported(
            jbig2_decoder::UnsupportedFeature::Colour
        ))
    ));

    // #284 #3a: Zero-associated EndOfPage omitted in parse_globals_with_policy.
    let globals_with_eop = embedded(&[extension(0, 0, 0, &[]), end(1, 0)]);
    let simple_page = embedded(&[page(2, 1, 8, 1), end(3, 1)]);
    let strict_globals = decoder
        .parse_globals_with_policy(&globals_with_eop, EmbeddedPolicy::Strict)
        .unwrap();
    assert!(decoder
        .decode_embedded_with_policy(
            &simple_page,
            Some(&strict_globals.value),
            EmbeddedPolicy::Strict
        )
        .is_err());
    let globals_ok = decoder
        .parse_globals_with_policy(&globals_with_eop, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(globals_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ZeroAssociatedEndOfPage));
    let decoded_with_globals = decoder
        .decode_embedded_with_policy(
            &simple_page,
            Some(&globals_ok.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert_pixels(&decoded_with_globals.value.pages()[0], 1, 8, 1, &[0]);

    // #284 #3b: Zero-associated EndOfPage & ClosedPageEndOfPage in page stream.
    let zero_eop = embedded(&[page(0, 1, 8, 1), end(1, 0)]);
    assert!(decoder
        .decode_embedded_with_policy(&zero_eop, None, EmbeddedPolicy::Strict)
        .is_err());
    let zero_eop_ok = decoder
        .decode_embedded_with_policy(&zero_eop, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(zero_eop_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ZeroAssociatedEndOfPage));

    let closed_eop = embedded(&[page(0, 1, 8, 1), end(1, 1), page(2, 2, 8, 1), end(3, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(&closed_eop, None, EmbeddedPolicy::Strict)
        .is_err());
    let closed_eop_ok = decoder
        .decode_embedded_with_policy(&closed_eop, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(closed_eop_ok.value.pages().len(), 2);
    assert!(closed_eop_ok
        .recoveries
        .iter()
        .any(|r| r.kind == EmbeddedRecoveryKind::ClosedPageEndOfPage));

    // #284 #4: Lazy retry for missing final Huffman strip OOB on known-length text region.
    let dict = Segment::new(0, 0, 0, huffman_one_pixel_dict_payload());
    let mut missing_oob_payload = Vec::new();
    missing_oob_payload.extend_from_slice(&8_u32.to_be_bytes());
    missing_oob_payload.extend_from_slice(&2_u32.to_be_bytes());
    missing_oob_payload.extend_from_slice(&[0; 8]);
    missing_oob_payload.push(0);
    missing_oob_payload.extend_from_slice(&0x0011_u16.to_be_bytes());
    missing_oob_payload.extend_from_slice(&0x0000_u16.to_be_bytes());
    missing_oob_payload.extend_from_slice(&1_u32.to_be_bytes());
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
        missing_oob_payload.push(byte);
    }
    missing_oob_payload.extend_from_slice(&[0x00, 0x00]);
    let missing_oob_seg = Segment::new(2, 6, 1, missing_oob_payload).retaining_references(&[0]);
    let missing_oob_stream = embedded(&[dict, page(1, 1, 8, 2), missing_oob_seg, end(3, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(&missing_oob_stream, None, EmbeddedPolicy::Strict)
        .is_err());
    let ok4 = decoder
        .decode_embedded_with_policy(&missing_oob_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok4
        .recoveries
        .iter()
        .any(|r| r.segment == 2 && r.kind == EmbeddedRecoveryKind::MissingFinalHuffmanStripEnd));
    assert_pixels(&ok4.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);
}

#[test]
fn best_effort_clears_unused_symbol_dictionary_aggregation_flags_and_trailing_table() {
    let decoder = Decoder::default();

    let t1 = Segment::new(1, 53, 0, minimal_custom_huffman_table_payload(false));
    let t2 = Segment::new(2, 53, 0, minimal_custom_huffman_table_payload(true));
    let t3 = Segment::new(3, 53, 0, minimal_custom_huffman_table_payload(false));
    let t4 = Segment::new(4, 53, 0, minimal_custom_huffman_table_payload(false));

    let mut sd_payload = 0x10fd_u16.to_be_bytes().to_vec();
    sd_payload.extend_from_slice(&0_u32.to_be_bytes());
    sd_payload.extend_from_slice(&0_u32.to_be_bytes());

    let sd = Segment::new(5, 0, 0, sd_payload).retaining_references(&[1, 2, 3, 4]);
    let stream = embedded(&[t1, t2, t3, t4, sd, page(6, 1, 8, 1), end(7, 1)]);

    assert!(matches!(
        decoder.decode_embedded_with_policy(&stream, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::InvalidSymbolText(
            "aggregation fields without refinement aggregation"
        )))
    ));
    let recovered = decoder
        .decode_embedded_with_policy(&stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(recovered.recoveries.iter().any(|r| r.segment == 5
        && r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags));
    assert_pixels(&recovered.value.pages()[0], 1, 8, 1, &[0]);

    let globals_stream = embedded(&[
        Segment::new(1, 53, 0, minimal_custom_huffman_table_payload(false)),
        Segment::new(2, 53, 0, minimal_custom_huffman_table_payload(true)),
        Segment::new(3, 53, 0, minimal_custom_huffman_table_payload(false)),
        Segment::new(4, 53, 0, minimal_custom_huffman_table_payload(false)),
        Segment::new(5, 0, 0, {
            let mut p = 0x00fd_u16.to_be_bytes().to_vec();
            p.extend_from_slice(&0_u32.to_be_bytes());
            p.extend_from_slice(&0_u32.to_be_bytes());
            p
        })
        .retaining_references(&[1, 2, 3, 4]),
    ]);
    let simple_page = embedded(&[page(6, 1, 8, 1), end(7, 1)]);
    let strict_globals = decoder
        .parse_globals_with_policy(&globals_stream, EmbeddedPolicy::Strict)
        .unwrap();
    assert!(matches!(
        decoder.decode_embedded_with_policy(
            &simple_page,
            Some(&strict_globals.value),
            EmbeddedPolicy::Strict,
        ),
        Err(DecodeError::Malformed(MalformedError::InvalidSymbolText(
            "aggregation fields without refinement aggregation"
        )))
    ));
    let globals_ok = decoder
        .parse_globals_with_policy(&globals_stream, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(globals_ok.recoveries.iter().any(|r| r.segment == 5
        && r.kind == EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags));
    let decoded_globals = decoder
        .decode_embedded_with_policy(
            &simple_page,
            Some(&globals_ok.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert_pixels(&decoded_globals.value.pages()[0], 1, 8, 1, &[0]);
}

#[test]
fn best_effort_recovers_approved_lenient_cases_and_rejects_out_of_scope() {
    let decoder = Decoder::default();

    // #286 #1: Unknown-length IntermediateGenericRegion (type 36) with complete MMR terminator.
    let mut p0 = page(0, 1, 8, 1);
    p0.payload[16] |= 0x20;
    let mut inter_payload = 8_u32.to_be_bytes().to_vec();
    inter_payload.extend_from_slice(&4_u32.to_be_bytes());
    inter_payload.extend_from_slice(&[0; 8]);
    inter_payload.push(0);
    inter_payload.push(1);
    inter_payload.extend_from_slice(&[0x80, 0x08, 0x00, 0x80]);
    inter_payload.extend_from_slice(&[0x00, 0x00]);
    inter_payload.extend_from_slice(&1_u32.to_be_bytes());
    let mut type36 = embedded(&[p0]);
    type36.extend_from_slice(&1_u32.to_be_bytes());
    type36.push(36);
    type36.push(0x00);
    type36.push(1);
    type36.extend_from_slice(&u32::MAX.to_be_bytes());
    type36.extend_from_slice(&inter_payload);
    type36.extend_from_slice(&embedded(&[end(2, 1)]));

    assert!(matches!(
        decoder.decode_embedded_with_policy(&type36, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(
            MalformedError::InvalidUnknownSegmentLength(36)
        ))
    ));
    let ok_t36 = decoder
        .decode_embedded_with_policy(&type36, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok_t36.recoveries.iter().any(|r| r.segment == 1
        && r.kind == EmbeddedRecoveryKind::UnknownLengthIntermediateGenericRegion));
    assert_pixels(&ok_t36.value.pages()[0], 1, 8, 1, &[0]);

    // #286 #2: Out-of-range gray-scale halftone pattern index clamped to pattern_count - 1.
    let mut pat_payload = vec![1, 1, 1];
    pat_payload.extend_from_slice(&2_u32.to_be_bytes());
    pat_payload.extend_from_slice(&[0x2e, 0x80]);
    let pat_seg = Segment::new(1, 16, 0, pat_payload);

    let mut ht_payload = 1_u32.to_be_bytes().to_vec();
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&[0; 8]);
    ht_payload.push(0);
    ht_payload.push(0x01);
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&1_u32.to_be_bytes());
    ht_payload.extend_from_slice(&0_i32.to_be_bytes());
    ht_payload.extend_from_slice(&0_i32.to_be_bytes());
    ht_payload.extend_from_slice(&256_u16.to_be_bytes());
    ht_payload.extend_from_slice(&0_u16.to_be_bytes());
    ht_payload.extend_from_slice(&[0x26, 0xa8, 0x00, 0x40, 0x04]);
    ht_payload.extend_from_slice(&[0x80, 0x08, 0x00, 0x80]);
    let ht_seg = Segment::new(2, 22, 1, ht_payload).retaining_references(&[1]);
    let ht_stream = embedded(&[page(0, 1, 1, 1), pat_seg, ht_seg, end(3, 1)]);

    assert!(matches!(
        decoder.decode_embedded_with_policy(&ht_stream, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::InvalidHalftone(
            jbig2_decoder::HalftoneErrorKind::InvalidPatternIndex {
                index: 3,
                pattern_count: 3,
            }
        )))
    ));
    let ok_ht = decoder
        .decode_embedded_with_policy(&ht_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok_ht
        .recoveries
        .iter()
        .any(|r| r.segment == 2 && r.kind == EmbeddedRecoveryKind::HalftonePatternIndexClamped));
    assert_pixels(&ok_ht.value.pages()[0], 1, 1, 1, &[0x80]);

    // #286 #3: Mid-raster truncated MMR generic region leaves remaining rows white.
    let mut trunc_mmr = 8_u32.to_be_bytes().to_vec();
    trunc_mmr.extend_from_slice(&9_u32.to_be_bytes());
    trunc_mmr.extend_from_slice(&[0; 8]);
    trunc_mmr.push(0);
    trunc_mmr.push(1);
    trunc_mmr.extend_from_slice(&[0x26, 0xA2, 0xFF]);
    let trunc_stream = embedded(&[
        page(0, 1, 8, 9),
        Segment::new(1, 38, 1, trunc_mmr),
        end(2, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&trunc_stream, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::UnexpectedEof { .. }))
    ));
    let ok_mmr = decoder
        .decode_embedded_with_policy(&trunc_stream, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(ok_mmr
        .recoveries
        .iter()
        .any(|r| r.segment == 1 && r.kind == EmbeddedRecoveryKind::TruncatedMmrGenericRegion));
    assert_pixels(
        &ok_mmr.value.pages()[0],
        1,
        8,
        9,
        &[0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0x00],
    );
}

#[test]
fn collective_huffman_dictionary_strip_may_exceed_max_width_while_individual_and_area_limits_hold()
{
    // #289: Pure Huffman dictionary (SDHUFF=1, SDREFAGG=0) with 4 symbols of width 2, height 1
    // (total collective strip width = 8).
    // B.4 dh=+1 (0) + B.2 dw=+2 (110) + 3x dw=0 (000) + OOB (111111) + B.1 size=0 (00000) + 6 pad
    // = 0110_0001 1111_1000 0000_0000 = [0x61, 0xf8, 0x00];
    // uncompressed 8x1 collective bitmap = [0xb6];
    // B.1 export runs: 0 skipped (0_0000), 4 exported (0_0100), 6 pad = [0x01, 0x00].
    let mut dict_payload = vec![0x00, 0x01];
    dict_payload.extend_from_slice(&4_u32.to_be_bytes());
    dict_payload.extend_from_slice(&4_u32.to_be_bytes());
    dict_payload.extend_from_slice(&[0x61, 0xf8, 0x00, 0xb6, 0x01, 0x00]);
    let stream = embedded(&[
        page(0, 1, 4, 1),
        Segment::new(1, 0, 1, dict_payload),
        end(2, 1),
    ]);

    // Individual symbol width (2) <= max_width (4), page width (4) <= max_width (4),
    // collective strip width (8) > max_width (4), total strip pixels (8) <= max_pixels_per_page (16).
    let mut strip_wider_limits = Limits::default();
    strip_wider_limits.max_width = 4;
    strip_wider_limits.max_height = 4;
    strip_wider_limits.max_pixels_per_page = 16;
    let decoder = Decoder::new(strip_wider_limits);
    for policy in [EmbeddedPolicy::Strict, EmbeddedPolicy::BestEffort] {
        let out = decoder
            .decode_embedded_with_policy(&stream, None, policy)
            .expect("valid collective Huffman strip exceeding max_width must decode");
        assert_pixels(&out.value.pages()[0], 1, 4, 1, &[0x00]);
    }

    // Individual symbol width (2) > max_width (1) must still be rejected.
    let mut too_narrow_symbol = strip_wider_limits;
    too_narrow_symbol.max_width = 1;
    assert!(Decoder::new(too_narrow_symbol)
        .decode_embedded_with_policy(&stream, None, EmbeddedPolicy::Strict)
        .is_err());

    // Collective strip pixel area (8 * 1 = 8) > max_pixels_per_page (7) must still be rejected.
    let mut area_capped = strip_wider_limits;
    area_capped.max_pixels_per_page = 7;
    assert!(matches!(
        Decoder::new(area_capped).decode_embedded_with_policy(
            &stream,
            None,
            EmbeddedPolicy::Strict,
        ),
        Err(DecodeError::LimitExceeded(detail))
            if detail.kind == jbig2_decoder::LimitKind::PagePixels
                && detail.limit == 7
                && detail.actual == 8
    ));
}
