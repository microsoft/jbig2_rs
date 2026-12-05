//! Best-effort embedded recovery tests for #278 (retention flags),
//! #279 (exclusive/leading-zero `EndOfStripe`), and #280 (pre-page resources).

use super::*;
use jbig2_decoder::{EmbeddedPolicy, EmbeddedRecoveryKind};

pub(super) fn huffman_one_pixel_dict_payload() -> Vec<u8> {
    // Huffman symbol dictionary (SDHUFF=1, SDREFAGG=0) exporting 1 new 1x1 black symbol:
    // flags=0x0001, exported=1, new=1;
    // B.4 dh=+1 (0, 1b) + B.2 dw=+1 (10, 2b) + B.2 OOB (111111, 6b) + B.1 size=0 (0_0000, 5b)
    // = 0_10_111111_00000 + 2 pad bits = 0x5f, 0x80;
    // uncompressed 1x1 collective bitmap = 0x80;
    // export runs (Table A): 0 non-exported (0_0000), 1 exported (0_0001), 6 pad bits = 0x00, 0x40.
    let mut payload = vec![0x00, 0x01];
    payload.extend_from_slice(&1_u32.to_be_bytes());
    payload.extend_from_slice(&1_u32.to_be_bytes());
    payload.extend_from_slice(&[0x5f, 0x80, 0x80, 0x00, 0x40]);
    payload
}

fn huffman_export_only_dict_payload(imported_total: u32, exported: u32) -> Vec<u8> {
    // Huffman symbol dictionary (SDHUFF=1) adding 0 new symbols and exporting `exported` of `imported_total` imported symbols.
    let mut payload = vec![0x00, 0x01];
    payload.extend_from_slice(&exported.to_be_bytes());
    payload.extend_from_slice(&0_u32.to_be_bytes());
    // Export runs (Table A, 0..15 = 0_xxxx, 5 bits each):
    // 0 non-exported, `exported` exported, plus `(imported_total - exported)` non-exported if any remain.
    assert!(imported_total < 16 && exported <= imported_total);
    let mut bits: Vec<u8> = Vec::new();
    let push5 = |buf: &mut Vec<u8>, val: u32| {
        buf.push(0);
        for shift in (0..4).rev() {
            buf.push(((val >> shift) & 1) as u8);
        }
    };
    push5(&mut bits, 0);
    push5(&mut bits, exported);
    if imported_total > exported {
        push5(&mut bits, imported_total - exported);
    }
    while bits.len() % 8 != 0 {
        bits.push(0);
    }
    for chunk in bits.chunks(8) {
        let mut byte = 0_u8;
        for &b in chunk {
            byte = (byte << 1) | b;
        }
        payload.push(byte);
    }
    payload
}

fn huffman_single_symbol_text_payload(
    width: u32,
    height: u32,
    x: u32,
    y: u32,
    symbol_count: u32,
    symbol_id: u32,
) -> Vec<u8> {
    // Pure Huffman immediate text region placing 1 instance of `symbol_id` at (0, 0).
    // Uses SBHUFF=1, STRIPS=1, REF_CORNER=TOPLEFT (1), SBHUFFFS=B.6, SBHUFFDS=B.8, SBHUFFDT=B.11.
    let mut payload = Vec::new();
    payload.extend_from_slice(&width.to_be_bytes());
    payload.extend_from_slice(&height.to_be_bytes());
    payload.extend_from_slice(&x.to_be_bytes());
    payload.extend_from_slice(&y.to_be_bytes());
    payload.push(0); // OR operator
                     // Text region flags: SBHUFF=1 (bit 0), SBSTRIPS=0 (1 strip), REFCORNER=1 (TOPLEFT, bits 4..5 = 0x10)
    payload.extend_from_slice(&0x0011_u16.to_be_bytes());
    // Huffman flags: all standard defaults (0x0000: FS=B.6, DS=B.8, DT=B.11)
    payload.extend_from_slice(&0x0000_u16.to_be_bytes());
    // SBNUMINSTANCES = 1
    payload.extend_from_slice(&1_u32.to_be_bytes());

    // Build bit stream for symbol-ID runcode table + symbol-ID lengths + 1 instance.
    let mut bits: Vec<u8> = Vec::new();
    let push_bits = |buf: &mut Vec<u8>, value: u32, count: usize| {
        for shift in (0..count).rev() {
            buf.push(((value >> shift) & 1) as u8);
        }
    };
    // Runcode table: 35 4-bit lengths. Assign length 1 to code 1 (literal prefix_len=1) if symbol_count <= 2,
    // or code 2 (literal prefix_len=2) if symbol_count <= 4.
    let code_len: u32 = if symbol_count <= 2 { 1 } else { 2 };
    for sym in 0..35_u32 {
        push_bits(&mut bits, u32::from(sym == code_len), 4);
    }
    // Emit `symbol_count` symbols each with code length `code_len` (encoded as single `0` bit in runcode table).
    for _ in 0..symbol_count {
        push_bits(&mut bits, 0, 1);
    }
    while bits.len() % 8 != 0 {
        bits.push(0);
    }
    // Initial STRIPT = -decode(DT) = -1 (B.11: 0 = 1), then first strip DT = +1 (B.11: 0 = 1) -> STRIPT = 0
    push_bits(&mut bits, 0, 1);
    push_bits(&mut bits, 0, 1);
    // First S (B.6 / TABLE_F: 0..127 has preflen 2, code 00, rlen 7 -> 00_0000000, 9 bits)
    push_bits(&mut bits, 0, 9);
    // Symbol ID (`symbol_id` encoded in `code_len` bits)
    push_bits(&mut bits, symbol_id, code_len as usize);
    // End of strip: DS (B.8 / TABLE_H OOB = preflen 2, code 01 -> 2 bits)
    push_bits(&mut bits, 1, 2);
    while bits.len() % 8 != 0 {
        bits.push(0);
    }
    for chunk in bits.chunks(8) {
        let mut byte = 0_u8;
        for &bit in chunk {
            byte = (byte << 1) | bit;
        }
        payload.push(byte);
    }
    payload
}

fn striped_page(number: u32, page_num: u32, width: u32, height: u32, max_stripe: u16) -> Segment {
    let mut seg = page(number, page_num, width, height);
    let striping = 0x8000_u16 | (max_stripe & 0x7fff);
    seg.payload[17] = (striping >> 8) as u8;
    seg.payload[18] = (striping & 0xff) as u8;
    seg
}

pub(super) fn mmr_solid_black_immediate_region(
    number: u32,
    page_num: u32,
    width: u32,
    height: u32,
    x: u32,
    y: u32,
) -> Segment {
    // Immediate generic region (type 38), MMR=1 (flags=1), 8xH all-black rows:
    // Row 0 (ref=all white): H(0 white, 8 black) -> 001 + 00110101 + 000101 = 001_00110101_000101
    // Subsequent rows: V(0) = 1
    let mut payload = Vec::new();
    payload.extend_from_slice(&width.to_be_bytes());
    payload.extend_from_slice(&height.to_be_bytes());
    payload.extend_from_slice(&x.to_be_bytes());
    payload.extend_from_slice(&y.to_be_bytes());
    payload.push(0); // OR
    payload.push(1); // MMR = 1
    assert_eq!(width, 8);
    let mut bits: Vec<u8> = Vec::new();
    // Row 0: H (001) + white 0 (00110101) + black 8 (000101)
    for bit in [0, 0, 1, 0, 0, 1, 1, 0, 1, 0, 1, 0, 0, 0, 1, 0, 1] {
        bits.push(bit);
    }
    // Remaining rows: V(0) (a1=b1=0) + V(0) (a2=b2=8)
    for _ in 1..height {
        bits.push(1);
        bits.push(1);
    }
    // EOFB: 000000000001 000000000001
    for _ in 0..2 {
        bits.extend_from_slice(&[0; 11]);
        bits.push(1);
    }
    while bits.len() % 8 != 0 {
        bits.push(0);
    }
    for chunk in bits.chunks(8) {
        let mut byte = 0_u8;
        for &b in chunk {
            byte = (byte << 1) | b;
        }
        payload.push(byte);
    }
    Segment::new(number, 38, page_num, payload)
}

#[test]
#[allow(clippy::too_many_lines)]
fn best_effort_recovers_missing_retention_flags_in_local_and_global_streams() {
    let decoder = Decoder::default();

    // Pattern 1 (#278): local SymbolDictionary with retain_this = 0 referenced by ImmediateTextRegion.
    let dict = Segment::new(2, 0, 1, huffman_one_pixel_dict_payload()).references(&[], 0);
    let text = Segment::new(
        3,
        6,
        1,
        huffman_single_symbol_text_payload(8, 2, 0, 0, 1, 0),
    )
    .references(&[2], 0);
    let local_bytes = embedded(&[page(1, 1, 8, 2), dict, text, end(4, 1)]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&local_bytes, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(
            MalformedError::InvalidRetentionFlags {
                segment: 2,
                referred: 2,
            }
        ))
    ));
    let recovered = decoder
        .decode_embedded_with_policy(&local_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(recovered.recoveries.len(), 1);
    assert_eq!(
        recovered.recoveries[0].kind,
        EmbeddedRecoveryKind::RetentionFlags
    );
    assert_eq!(recovered.recoveries[0].segment, 2);
    assert_pixels(&recovered.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);

    // Pattern 2 (#278): globals with missing retain_this + page where seg 6 drops global seg 2 and local seg 5
    // while seg 7 still references [2, 5, 6].
    let g1 = Segment::new(1, 0, 0, huffman_one_pixel_dict_payload()).references(&[], 0);
    let g2 = Segment::new(2, 0, 0, huffman_export_only_dict_payload(1, 1)).references(&[1], 0);
    let globals_bytes = embedded(&[g1, g2]);
    assert!(matches!(
        decoder.parse_globals(&globals_bytes),
        Err(DecodeError::Malformed(
            MalformedError::InvalidRetentionFlags {
                segment: 1,
                referred: 1,
            }
        ))
    ));
    assert!(matches!(
        decoder.parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(
            MalformedError::InvalidRetentionFlags {
                segment: 1,
                referred: 1,
            }
        ))
    ));
    let parsed_globals = decoder
        .parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(parsed_globals.recoveries.len(), 1);
    assert_eq!(
        parsed_globals.recoveries[0].kind,
        EmbeddedRecoveryKind::RetentionFlags
    );
    let mut ctx = decoder.context();
    let ctx_globals = ctx
        .parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(ctx_globals.recoveries, parsed_globals.recoveries);

    let clean_globals = decoder
        .parse_globals_with_policy(
            &embedded(&[extension(0, 0, 0, &[])]),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert!(clean_globals.recoveries.is_empty());

    // Negative guards for parse_globals_with_policy: page-associated segment, truncated stream, tight limits.
    let bad_page_globals = embedded(&[extension(0, 1, 0, &[])]);
    assert!(matches!(
        decoder.parse_globals_with_policy(&bad_page_globals, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Malformed(
            MalformedError::InvalidPageAssociation {
                segment: 0,
                page: 1,
            }
        ))
    ));
    let mut trunc_globals = globals_bytes.clone();
    trunc_globals.pop();
    assert!(matches!(
        decoder.parse_globals_with_policy(&trunc_globals, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Malformed(MalformedError::UnexpectedEof { .. }))
    ));
    let mut tight_stream = Limits::default();
    tight_stream.max_stream_bytes = 1;
    assert!(matches!(
        Decoder::new(tight_stream)
            .parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::BestEffort),
        Err(DecodeError::LimitExceeded(LimitExceeded {
            kind: LimitKind::StreamBytes,
            ..
        }))
    ));
    let mut tight_work = Limits::default();
    tight_work.max_work_units = u64::try_from(globals_bytes.len()).unwrap();
    assert!(matches!(
        Decoder::new(tight_work)
            .parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::BestEffort),
        Err(DecodeError::LimitExceeded(LimitExceeded {
            kind: LimitKind::Work,
            ..
        }))
    ));
    let mut tight_mem = Limits::default();
    tight_mem.max_retained_state_bytes = u64::try_from(globals_bytes.len()).unwrap() - 1;
    assert!(matches!(
        Decoder::new(tight_mem)
            .parse_globals_with_policy(&globals_bytes, EmbeddedPolicy::BestEffort),
        Err(DecodeError::LimitExceeded(LimitExceeded {
            kind: LimitKind::RetainedState,
            ..
        }))
    ));

    let seg5 = Segment::new(5, 0, 1, huffman_one_pixel_dict_payload()).references(&[], 0);
    let seg6 = Segment::new(6, 0, 1, huffman_export_only_dict_payload(2, 1)).references(&[2, 5], 0);
    let seg7 = Segment::new(
        7,
        6,
        1,
        huffman_single_symbol_text_payload(8, 2, 0, 0, 3, 2),
    )
    .references(&[2, 5, 6], 0);
    let page_bytes = embedded(&[page(4, 1, 8, 2), seg5, seg6, seg7, end(8, 1)]);
    assert!(decoder
        .decode_embedded_with_policy(
            &page_bytes,
            Some(&parsed_globals.value),
            EmbeddedPolicy::Strict,
        )
        .is_err());
    let page_result = decoder
        .decode_embedded_with_policy(
            &page_bytes,
            Some(&parsed_globals.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert!(page_result
        .recoveries
        .iter()
        .all(|r| r.kind == EmbeddedRecoveryKind::RetentionFlags));
    assert_eq!(page_result.recoveries.len(), 4);
    assert_pixels(&page_result.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);
    let ctx_result = ctx
        .decode_embedded_with_policy(
            &page_bytes,
            Some(&parsed_globals.value),
            EmbeddedPolicy::BestEffort,
        )
        .unwrap();
    assert_eq!(ctx_result.value, page_result.value);
    assert_eq!(ctx_result.recoveries, page_result.recoveries);

    // Long-form retention header (>= 5 references, count_code == 7) with zero retention flags.
    let mut long_stream = vec![page(1, 1, 8, 1)];
    for n in 2..=7_u32 {
        long_stream.push(extension(n, 1, 0, &[]).references(&[], 0));
    }
    let mut long_ref_header = 8_u32.to_be_bytes().to_vec();
    long_ref_header.push(62); // Extension
    long_ref_header.extend_from_slice(&(0xe000_0006_u32).to_be_bytes()); // 6 refs, long form
    long_ref_header.push(0x00); // 7 retention bits all 0!
    long_ref_header.extend_from_slice(&[2, 3, 4, 5, 6, 7]);
    long_ref_header.push(1); // page 1
    long_ref_header.extend_from_slice(&4_u32.to_be_bytes()); // payload len 4
    let mut long_bytes = embedded(&long_stream);
    long_bytes.extend_from_slice(&long_ref_header);
    long_bytes.extend_from_slice(&0_u32.to_be_bytes());
    long_bytes.extend_from_slice(&embedded(&[
        extension(9, 1, 0, &[]).references(&[2, 7], 0),
        end(10, 1),
    ]));
    assert!(decoder
        .decode_embedded_with_policy(&long_bytes, None, EmbeddedPolicy::Strict)
        .is_err());
    let long_ok = decoder
        .decode_embedded_with_policy(&long_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert!(long_ok
        .recoveries
        .iter()
        .any(|r| r.segment == 8 && r.kind == EmbeddedRecoveryKind::RetentionFlags));
    assert_pixels(&long_ok.value.pages()[0], 1, 8, 1, &[0]);
}

#[test]
fn best_effort_normalizes_exclusive_and_leading_zero_end_of_stripe_on_known_height_pages() {
    let decoder = Decoder::default();

    // Reproducer 1 (#279): exclusive non-zero stripe boundary (EndOfStripe(2) between y=0..2 and y=2..4).
    let exclusive_bytes = embedded(&[
        striped_page(1, 1, 8, 4, 2),
        mmr_solid_black_immediate_region(2, 1, 8, 2, 0, 0),
        Segment::new(3, 50, 1, 2_u32.to_be_bytes().to_vec()),
        mmr_solid_black_immediate_region(4, 1, 8, 2, 0, 2),
        end(5, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&exclusive_bytes, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::InvalidPageState(_)))
    ));
    let recovered = decoder
        .decode_embedded_with_policy(&exclusive_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(recovered.recoveries.len(), 1);
    assert_eq!(
        recovered.recoveries[0].kind,
        EmbeddedRecoveryKind::EndOfStripeExclusiveRow
    );
    assert_eq!(recovered.recoveries[0].segment, 3);
    assert_pixels(
        &recovered.value.pages()[0],
        1,
        8,
        4,
        &[0xff, 0xff, 0xff, 0xff],
    );

    // Reproducer 2 (#279): leading empty stripe EndOfStripe(0) before full-page region at y=0.
    let leading_zero_bytes = embedded(&[
        striped_page(1, 1, 8, 4, 4),
        Segment::new(2, 50, 1, 0_u32.to_be_bytes().to_vec()),
        mmr_solid_black_immediate_region(3, 1, 8, 4, 0, 0),
        end(4, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&leading_zero_bytes, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(MalformedError::InvalidPageState(_)))
    ));
    let recovered_zero = decoder
        .decode_embedded_with_policy(&leading_zero_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(recovered_zero.recoveries.len(), 1);
    assert_eq!(
        recovered_zero.recoveries[0].kind,
        EmbeddedRecoveryKind::EndOfStripeExclusiveRow
    );
    assert_eq!(recovered_zero.recoveries[0].segment, 2);
    assert_pixels(
        &recovered_zero.value.pages()[0],
        1,
        8,
        4,
        &[0xff, 0xff, 0xff, 0xff],
    );

    // Negative guard 1: unknown-height (0xFFFFFFFF) page is NEVER normalized.
    let unknown_height_bytes = embedded(&[
        striped_page(1, 1, 8, u32::MAX, 2),
        mmr_solid_black_immediate_region(2, 1, 8, 2, 0, 0),
        Segment::new(3, 50, 1, 2_u32.to_be_bytes().to_vec()),
        mmr_solid_black_immediate_region(4, 1, 8, 2, 0, 2),
        Segment::new(5, 50, 1, 3_u32.to_be_bytes().to_vec()),
        end(6, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(
            &unknown_height_bytes,
            None,
            EmbeddedPolicy::BestEffort
        ),
        Err(DecodeError::Malformed(MalformedError::InvalidPageState(_)))
    ));

    // Negative guard 2: genuine overlapping stripe (rows 0..=2 precedes EndOfStripe(2)) stays rejected.
    let overlap_bytes = embedded(&[
        striped_page(1, 1, 8, 4, 3),
        mmr_solid_black_immediate_region(2, 1, 8, 3, 0, 0),
        Segment::new(3, 50, 1, 2_u32.to_be_bytes().to_vec()),
        mmr_solid_black_immediate_region(4, 1, 8, 2, 0, 2),
        end(5, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&overlap_bytes, None, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Malformed(MalformedError::InvalidPageState(_)))
    ));
}

#[test]
fn best_effort_allows_pre_page_non_drawing_resources_only_when_page_info_follows() {
    let decoder = Decoder::default();

    // Reproducer (#280): 1-byte page_association SymbolDictionary before PageInformation(1).
    let dict = Segment::new(0, 0, 1, huffman_one_pixel_dict_payload());
    let text = Segment::new(
        2,
        6,
        1,
        huffman_single_symbol_text_payload(8, 2, 0, 0, 1, 0),
    )
    .retaining_references(&[0]);
    let pre_page_bytes = embedded(&[dict, page(1, 1, 8, 2), text, end(3, 1)]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&pre_page_bytes, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(
            MalformedError::MissingPageInformation(1)
        ))
    ));
    let recovered = decoder
        .decode_embedded_with_policy(&pre_page_bytes, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(recovered.recoveries.len(), 1);
    assert_eq!(
        recovered.recoveries[0].kind,
        EmbeddedRecoveryKind::PrePageResourceAssociation
    );
    assert_eq!(
        (
            recovered.recoveries[0].segment,
            recovered.recoveries[0].page
        ),
        (0, 1)
    );
    assert_pixels(&recovered.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);

    // 4-byte long page_association (flags bit 0x40 set, page 1 encoded in 4 bytes) before PageInformation(1).
    let long_dict_payload = huffman_one_pixel_dict_payload();
    let mut long_pre_page = Vec::new();
    long_pre_page.extend_from_slice(&0_u32.to_be_bytes()); // seg 0
    long_pre_page.push(0x40); // SymbolDictionary (0) | long 4-byte page_association (0x40)
    long_pre_page.push(0x01); // 0 refs, retain_this = 1
    long_pre_page.extend_from_slice(&1_u32.to_be_bytes()); // 4-byte page_association = 1
    long_pre_page.extend_from_slice(
        &u32::try_from(long_dict_payload.len())
            .unwrap()
            .to_be_bytes(),
    );
    long_pre_page.extend_from_slice(&long_dict_payload);
    let long_text = Segment::new(
        2,
        6,
        1,
        huffman_single_symbol_text_payload(8, 2, 0, 0, 1, 0),
    )
    .retaining_references(&[0]);
    long_pre_page.extend_from_slice(&embedded(&[page(1, 1, 8, 2), long_text, end(3, 1)]));
    assert!(matches!(
        decoder.decode_embedded_with_policy(&long_pre_page, None, EmbeddedPolicy::Strict),
        Err(DecodeError::Malformed(
            MalformedError::MissingPageInformation(1)
        ))
    ));
    let long_recovered = decoder
        .decode_embedded_with_policy(&long_pre_page, None, EmbeddedPolicy::BestEffort)
        .unwrap();
    assert_eq!(long_recovered.recoveries.len(), 1);
    assert_eq!(
        long_recovered.recoveries[0].kind,
        EmbeddedRecoveryKind::PrePageResourceAssociation
    );
    assert_pixels(&long_recovered.value.pages()[0], 1, 8, 2, &[0x80, 0x00]);

    // Negative guard 1: missing PageInformation(1) altogether stays rejected.
    let no_page_info = embedded(&[Segment::new(0, 0, 1, huffman_one_pixel_dict_payload())]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&no_page_info, None, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Malformed(
            MalformedError::MissingPageInformation(1)
        ))
    ));

    // Negative guard 2: drawing region before PageInformation(1) stays rejected.
    let drawing_before_page = embedded(&[
        mmr_solid_black_immediate_region(0, 1, 8, 2, 0, 0),
        page(1, 1, 8, 2),
        end(2, 1),
    ]);
    assert!(matches!(
        decoder.decode_embedded_with_policy(&drawing_before_page, None, EmbeddedPolicy::BestEffort),
        Err(DecodeError::Malformed(
            MalformedError::MissingPageInformation(1)
        ))
    ));
}
