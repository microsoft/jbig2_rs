use vstd::prelude::*;

verus! {

spec fn qe_state_ok(index: int) -> bool {
    let s = super::QE_STATES@[index];
    s.next_mps < 47 && s.next_lps < 47 && s.qe > 0 && s.qe <= 0x5601
}

spec fn all_qe_states_ok(i: int) -> bool
    decreases (if i < 47 { 47 - i } else { 0 }),
{ if i >= 47 { true } else { qe_state_ok(i) && all_qe_states_ok(i + 1) } }

proof fn extract_qe_state_ok(start: int, target: int)
    requires 0 <= start <= target < 47, all_qe_states_ok(start),
    ensures qe_state_ok(target),
    decreases target - start,
{ if start < target { extract_qe_state_ok(start + 1, target); } }

pub(super) proof fn qe_transition_valid(index: int)
    requires
        0 <= index < 47,
    ensures
        super::QE_STATES@[index].next_mps < 47,
        super::QE_STATES@[index].next_lps < 47,
        super::QE_STATES@[index].qe > 0,
        super::QE_STATES@[index].qe <= 0x5601,
{
    assert(all_qe_states_ok(0)) by (compute_only);
    extract_qe_state_ok(0, index);
}

pub(crate) proof fn packed_context_bounds(context: super::ArithmeticContext)
    requires
        super::arithmetic_spec::context_valid(context),
    ensures
        super::arithmetic_spec::context_index(context) < 47,
        super::arithmetic_spec::context_mps(context) <= 1,
        context.packed == ((super::arithmetic_spec::context_index(context) * 2)
            + super::arithmetic_spec::context_mps(context)),
{
}

spec fn packed_mps_entry_ok(packed: u8) -> bool {
    let p = packed as int;
    let s = super::QE_STATES@[p / 2];
    super::QE_PACKED_VALS@[p] == s.qe
        && super::NEXT_MPS_PACKED@[p] < 94
        && (super::NEXT_MPS_PACKED@[p] / 2) == s.next_mps
        && (super::NEXT_MPS_PACKED@[p] % 2) == (packed % 2)
}

spec fn all_packed_mps_ok(i: int) -> bool
    decreases (if i < 94 { 94 - i } else { 0 }),
{ if i >= 94 { true } else { packed_mps_entry_ok(i as u8) && all_packed_mps_ok(i + 1) } }

proof fn extract_packed_mps_ok(start: int, target: int)
    requires 0 <= start <= target < 94, all_packed_mps_ok(start),
    ensures packed_mps_entry_ok(target as u8),
    decreases target - start,
{ if start < target { extract_packed_mps_ok(start + 1, target); } }

pub(super) proof fn packed_tables_match(packed: u8)
    requires
        packed < 94,
    ensures
        super::QE_PACKED_VALS@[packed as int] == super::QE_STATES@[(packed / 2) as int].qe,
        super::NEXT_MPS_PACKED@[packed as int] < 94,
        (super::NEXT_MPS_PACKED@[packed as int] / 2)
            == super::QE_STATES@[(packed / 2) as int].next_mps,
        (super::NEXT_MPS_PACKED@[packed as int] % 2) == (packed % 2),
        super::QE_STATES@[(packed / 2) as int].next_mps < 47,
        super::QE_STATES@[(packed / 2) as int].next_lps < 47,
        super::QE_STATES@[(packed / 2) as int].qe > 0,
        super::QE_STATES@[(packed / 2) as int].qe <= 0x5601,
{
    qe_transition_valid((packed / 2) as int);
    assert(all_packed_mps_ok(0)) by (compute_only);
    extract_packed_mps_ok(0, packed as int);
}

proof fn single_shot_renormalize_step_induction(
    decoder: &super::ArithmeticDecoder,
    shift: u32,
)
    requires
        super::arithmetic_spec::decoder_state_valid(decoder),
        0 < decoder.interval < super::MIN_INTERVAL,
        1 <= shift <= decoder.bit_count,
        shift <= 8,
        ((decoder.interval << (shift - 1) as u32) as u32) < super::MIN_INTERVAL,
        super::MIN_INTERVAL <= ((decoder.interval << shift) as u32) <= 0xffffu32,
        (decoder.code >> (32u32 - shift)) == 0,
    ensures
        super::arithmetic_spec::normalized_state(decoder) == (
            0u8,
            (decoder.interval << shift) as u32,
            decoder.byte_position,
            decoder.current_byte,
            (decoder.code << shift) as u32,
            (decoder.bit_count - shift as u8) as u8,
            decoder.marker,
        ),
    decreases shift,
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    reveal(super::arithmetic_spec::decoder_valid);
    let interval = decoder.interval;
    let code = decoder.code;
    assert(
        ((interval << 1u32) as nat) == (interval as nat) * 2
        && ((code >> 31u32) == 0)
        && ((code << 1u32) as nat) == (code as nat) * 2
        && (code as nat) * 2 <= u32::MAX as nat
    ) by (bit_vector)
        requires
            0 < interval < 0x8000u32,
            1 <= shift <= 8,
            (code >> sub(32u32, shift)) == 0;
    let step1 = super::ArithmeticDecoder {
        bytes: decoder.bytes,
        byte_position: decoder.byte_position,
        current_byte: decoder.current_byte,
        code: code << 1u32,
        interval: interval << 1u32,
        bit_count: (decoder.bit_count - 1) as u8,
        marker: decoder.marker,
    };
    reveal_with_fuel(super::arithmetic_spec::normalized_state, 2);
    assert(super::arithmetic_spec::normalized_state(decoder)
        == super::arithmetic_spec::normalized_state(&step1));
    if shift == 1 {
        assert((interval << 1u32) >= 0x8000u32);
    } else {
        let rem = (shift - 1) as u32;
        assert(
            ((interval << 1u32) < 0x8000u32)
            && ((interval << 1u32) > 0u32)
            && (((interval << 1u32) << sub(rem, 1u32)) == (interval << rem))
            && (((interval << 1u32) << rem) == (interval << shift))
            && (((code << 1u32) << rem) == (code << shift))
            && (((code << 1u32) >> sub(32u32, rem)) == 0u32)
        ) by (bit_vector)
            requires
                0 < interval < 0x8000u32,
                2 <= shift <= 8,
                rem == sub(shift, 1u32),
                (interval << rem) < 0x8000u32,
                0x8000u32 <= (interval << shift) <= 0xffffu32,
                (code >> sub(32u32, shift)) == 0;
        single_shot_renormalize_step_induction(&step1, rem);
    }
}

pub(super) proof fn single_shot_renormalize_matches(
    decoder: &super::ArithmeticDecoder,
    shift: u32,
)
    requires
        super::arithmetic_spec::decoder_state_valid(decoder),
        decoder.interval < super::MIN_INTERVAL,
        shift == vstd::std_specs::bits::u32_leading_zeros(decoder.interval).wrapping_sub(16u32),
        shift <= decoder.bit_count as u32,
        (decoder.code >> (32u32 - shift)) == 0,
    ensures
        1 <= shift <= 8,
        decoder.interval > 0,
        super::MIN_INTERVAL <= ((decoder.interval << shift) as u32) <= 0xffffu32,
        super::arithmetic_spec::normalized_state(decoder) == (
            0u8,
            (decoder.interval << shift) as u32,
            decoder.byte_position,
            decoder.current_byte,
            (decoder.code << shift) as u32,
            (decoder.bit_count - shift as u8) as u8,
            decoder.marker,
        ),
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    let interval = decoder.interval;
    vstd::std_specs::bits::axiom_u32_leading_zeros(interval);
    let lz = vstd::std_specs::bits::u32_leading_zeros(interval);
    assert(
        interval > 0
        && 17 <= lz <= 31
        && shift == sub(lz, 16u32)
        && 1 <= shift <= 8
        && ((interval << sub(shift, 1u32)) < 0x8000u32)
        && (0x8000u32 <= (interval << shift) <= 0xffffu32)
    ) by (bit_vector)
        requires
            interval < 0x8000u32,
            0 <= lz <= 32,
            (interval == 0) <==> (lz == 32),
            (0 <= lz < 32) ==> (((interval >> sub(31u32, lz)) & 1u32) != 0u32),
            (interval >> sub(32u32, lz)) == 0u32,
            shift == sub(lz, 16u32),
            shift <= 8u32;
    single_shot_renormalize_step_induction(decoder, shift);
}

spec fn packed_lps_entry_ok(packed: u8) -> bool {
    let p = packed as int;
    let s = super::QE_STATES@[p / 2];
    let next_lps = super::NEXT_LPS_PACKED@[p];
    let shift = super::QE_SHIFT_PACKED@[p];
    let renorm = super::QE_RENORM_PACKED@[p];
    let expected_mps: u8 = if s.switch_mps { (packed & 1u8) ^ 1u8 } else { packed & 1u8 };
    next_lps < 94u8 && (next_lps / 2u8) == s.next_lps && (next_lps % 2u8) == expected_mps
        && 1u8 <= shift && shift <= 15u8
        && (((s.qe as u32) << ((shift - 1u8) as u32)) < super::MIN_INTERVAL)
        && (((s.qe as u32) << (shift as u32)) == (renorm as u32))
        && super::MIN_INTERVAL <= (renorm as u32) && (renorm as u32) <= 0xe008u32
}

spec fn all_packed_lps_ok(i: int) -> bool
    decreases (if i < 94 { 94 - i } else { 0 }),
{ if i >= 94 { true } else { packed_lps_entry_ok(i as u8) && all_packed_lps_ok(i + 1) } }

proof fn extract_packed_lps_ok(start: int, target: int)
    requires 0 <= start <= target < 94, all_packed_lps_ok(start),
    ensures packed_lps_entry_ok(target as u8),
    decreases target - start,
{ if start < target { extract_packed_lps_ok(start + 1, target); } }

pub(super) proof fn packed_lps_tables_match(packed: u8)
    requires
        packed < 94,
    ensures
        super::NEXT_LPS_PACKED@[packed as int] < 94,
        (super::NEXT_LPS_PACKED@[packed as int] / 2)
            == super::QE_STATES@[(packed / 2) as int].next_lps,
        (super::NEXT_LPS_PACKED@[packed as int] % 2) == if super::QE_STATES@[(packed / 2) as int].switch_mps {
            (packed % 2) ^ 1u8
        } else {
            packed % 2
        },
        1 <= super::QE_SHIFT_PACKED@[packed as int] <= 15,
        (((super::QE_STATES@[(packed / 2) as int].qe as u32)
            << ((super::QE_SHIFT_PACKED@[packed as int] - 1) as u32)) < super::MIN_INTERVAL),
        (((super::QE_STATES@[(packed / 2) as int].qe as u32)
            << (super::QE_SHIFT_PACKED@[packed as int] as u32))
            == super::QE_RENORM_PACKED@[packed as int] as u32),
        super::MIN_INTERVAL <= super::QE_RENORM_PACKED@[packed as int] as u32 <= 0xe008u32,
{
    assert(all_packed_lps_ok(0)) by (compute_only);
    extract_packed_lps_ok(0, packed as int);
    assert((packed & 1u8) == (packed % 2u8)) by (bit_vector);
}

proof fn partial_renormalize_step_induction(
    decoder: &super::ArithmeticDecoder,
    count: u32,
)
    requires
        super::arithmetic_spec::decoder_state_valid(decoder),
        0 < decoder.interval < super::MIN_INTERVAL,
        count <= decoder.bit_count as u32,
        count <= 8,
        ((decoder.interval << count) as u32) < super::MIN_INTERVAL,
        count == 0 || (decoder.code >> (32u32 - count)) == 0,
    ensures
        super::arithmetic_spec::normalized_state(decoder)
            == super::arithmetic_spec::normalized_state(&super::ArithmeticDecoder {
                bytes: decoder.bytes,
                byte_position: decoder.byte_position,
                current_byte: decoder.current_byte,
                code: (decoder.code << count) as u32,
                interval: (decoder.interval << count) as u32,
                bit_count: (decoder.bit_count - count as u8) as u8,
                marker: decoder.marker,
            }),
    decreases count,
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    let interval = decoder.interval;
    let code = decoder.code;
    if count == 0 {
        assert(((interval << 0u32) == interval) && ((code << 0u32) == code)) by (bit_vector);
        return;
    }
    assert(
        ((interval << 1u32) as nat) == (interval as nat) * 2
        && 0u32 < (interval << 1u32) < 0x8000u32
        && ((code >> 31u32) == 0u32)
        && ((code << 1u32) as nat) == (code as nat) * 2
        && (code as nat) * 2 <= u32::MAX as nat
    ) by (bit_vector)
        requires
            0 < interval < 0x8000u32,
            1 <= count <= 8,
            (interval << count) < 0x8000u32,
            (code >> sub(32u32, count)) == 0u32;
    let step1 = super::ArithmeticDecoder {
        bytes: decoder.bytes,
        byte_position: decoder.byte_position,
        current_byte: decoder.current_byte,
        code: code << 1u32,
        interval: interval << 1u32,
        bit_count: (decoder.bit_count - 1) as u8,
        marker: decoder.marker,
    };
    reveal_with_fuel(super::arithmetic_spec::normalized_state, 2);
    assert(super::arithmetic_spec::normalized_state(decoder)
        == super::arithmetic_spec::normalized_state(&step1));
    let rem = (count - 1) as u32;
    assert(
        (((interval << 1u32) << rem) == (interval << count))
        && (((code << 1u32) << rem) == (code << count))
        && (rem == 0u32 || (((code << 1u32) >> sub(32u32, rem)) == 0u32))
    ) by (bit_vector)
        requires
            0 < interval < 0x8000u32,
            1 <= count <= 8,
            rem == sub(count, 1u32),
            (interval << count) < 0x8000u32,
            (code >> sub(32u32, count)) == 0u32;
    partial_renormalize_step_induction(&step1, rem);
}

proof fn renorm_with_non_ff_refill_matches(
    frame: &super::ArithmeticDecoder,
    shift: u32,
)
    requires
        super::arithmetic_spec::decoder_state_valid(frame),
        0 < frame.interval < super::MIN_INTERVAL,
        (frame.bit_count as u32) < shift <= (frame.bit_count as u32) + 8,
        shift <= 15,
        frame.current_byte != 0xff,
        frame.byte_position + 1 < frame.bytes@.len(),
        frame.byte_position < usize::MAX,
        ((frame.interval << (shift - 1) as u32) as u32) < super::MIN_INTERVAL,
        super::MIN_INTERVAL <= ((frame.interval << shift) as u32) <= 0xffffu32,
        frame.bit_count == 0 || (frame.code >> (32u32 - frame.bit_count as u32)) == 0,
        ({
            let bc = frame.bit_count as u32;
            let rem = (shift - bc) as u32;
            let next_b = frame.bytes@[(frame.byte_position + 1) as int];
            let c_pre = frame.code << bc;
            let c_ref_nat = (c_pre as nat) + (((next_b as u32) << 8u32) as nat);
            c_ref_nat <= u32::MAX as nat
                && ((c_ref_nat as u32) >> (32u32 - rem)) == 0
        }),
    ensures
        ({
            let bc = frame.bit_count as u32;
            let rem = (shift - bc) as u32;
            let next_pos = (frame.byte_position + 1) as usize;
            let next_b = frame.bytes@[next_pos as int];
            let c_pre = frame.code << bc;
            let c_ref = ((c_pre as nat) + (((next_b as u32) << 8u32) as nat)) as u32;
            super::arithmetic_spec::normalized_state(frame) == (
                0u8,
                (frame.interval << shift) as u32,
                next_pos,
                next_b,
                (c_ref << rem) as u32,
                (8 - rem as u8) as u8,
                frame.marker,
            )
        }),
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    let bc = frame.bit_count as u32;
    let rem = (shift - bc) as u32;
    let interval = frame.interval;
    assert(
        0u32 < (interval << bc) < 0x8000u32
        && (((interval << bc) << sub(rem, 1u32)) == (interval << sub(shift, 1u32)))
        && (((interval << bc) << rem) == (interval << shift))
    ) by (bit_vector)
        requires
            0u32 < interval < 0x8000u32,
            bc < shift <= add(bc, 8u32),
            bc <= 8u32,
            shift <= 15u32,
            rem == sub(shift, bc),
            (interval << sub(shift, 1u32)) < 0x8000u32,
            0x8000u32 <= (interval << shift) <= 0xffffu32;
    partial_renormalize_step_induction(frame, bc);
    let c_pre: u32 = frame.code << bc;
    let at_zero = super::ArithmeticDecoder {
        bytes: frame.bytes,
        byte_position: frame.byte_position,
        current_byte: frame.current_byte,
        code: c_pre,
        interval: (interval << bc) as u32,
        bit_count: 0u8,
        marker: frame.marker,
    };
    let next_pos = (frame.byte_position + 1) as usize;
    let next_b = frame.bytes@[next_pos as int];
    let inc: u32 = (next_b as u32) << 8u32;
    assert(((next_b as u32) << 8) == inc) by (bit_vector)
        requires inc == ((next_b as u32) << 8u32);
    let c_ref = ((c_pre as nat) + (inc as nat)) as u32;
    let refilled = super::ArithmeticDecoder {
        bytes: frame.bytes,
        byte_position: next_pos,
        current_byte: next_b,
        code: c_ref,
        interval: (interval << bc) as u32,
        bit_count: 8u8,
        marker: frame.marker,
    };
    assert(super::arithmetic_spec::refill_step(&at_zero)
        == (0u8, next_pos, next_b, c_ref, 8u8, frame.marker));
    // Unfold one step of normalized_state(&at_zero) which calls refill_step then shifts by 1
    let ref_interval = refilled.interval;
    assert(
        ((ref_interval << 1u32) as nat) == (ref_interval as nat) * 2
        && ((c_ref >> 31u32) == 0u32)
        && ((c_ref << 1u32) as nat) == (c_ref as nat) * 2
        && (c_ref as nat) * 2 <= u32::MAX as nat
    ) by (bit_vector)
        requires
            0u32 < ref_interval < 0x8000u32,
            1u32 <= rem <= 8u32,
            (c_ref >> sub(32u32, rem)) == 0u32;
    let after_one = super::ArithmeticDecoder {
        bytes: frame.bytes,
        byte_position: next_pos,
        current_byte: next_b,
        code: c_ref << 1u32,
        interval: refilled.interval << 1u32,
        bit_count: 7u8,
        marker: frame.marker,
    };
    reveal_with_fuel(super::arithmetic_spec::normalized_state, 2);
    assert(super::arithmetic_spec::normalized_state(&at_zero)
        == super::arithmetic_spec::normalized_state(&after_one));
    assert(super::arithmetic_spec::normalized_state(&refilled)
        == super::arithmetic_spec::normalized_state(&after_one));
    single_shot_renormalize_step_induction(&refilled, rem);
}

pub(super) proof fn inline_mps_renorm_gen_matches(
    decoder: &super::ArithmeticDecoder,
    context: super::ArithmeticContext,
    qe: u32,
    next_a: u32,
    next_c: u32,
    shift: u32,
    with_refill: bool,
)
    requires
        super::arithmetic_spec::decoder_valid(decoder),
        super::arithmetic_spec::context_valid(context),
        qe == super::QE_STATES@[super::arithmetic_spec::context_index(context) as int].qe as u32,
        decoder.code >= (qe << 16u32),
        next_a == (decoder.interval - qe) as u32,
        next_c == (decoder.code - (qe << 16u32)) as u32,
        next_a < super::MIN_INTERVAL,
        shift == if next_a >= 0x4000u32 { 1u32 } else { 2u32 },
        !with_refill ==> (
            (decoder.bit_count as u32) >= shift
            && (next_c >> (32u32 - shift)) == 0u32
        ),
        with_refill ==> (
            next_c < if shift == 1u32 { 0x7fff_0000u32 } else { 0x3fff_0000u32 }
            && (decoder.bit_count as u32) < shift
            && decoder.current_byte != 0xff
            && decoder.byte_position + 1 < decoder.bytes@.len()
            && decoder.byte_position < usize::MAX
        ),
    ensures
        super::MIN_INTERVAL <= ((next_a << shift) as u32) <= 0xffffu32,
        ({
            let mps = super::arithmetic_spec::context_mps(context);
            let s = super::QE_STATES@[super::arithmetic_spec::context_index(context) as int];
            let dec = if next_a >= qe { mps } else { mps ^ 1u8 };
            &&& super::arithmetic_spec::entry_decision(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
                mps,
            ) == dec
            &&& super::arithmetic_spec::entry_index(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
            ) == if next_a >= qe { s.next_mps } else { s.next_lps }
            &&& super::arithmetic_spec::entry_mps(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
                mps,
            ) == if next_a >= qe || !s.switch_mps { mps } else { mps ^ 1u8 }
            &&& (!with_refill ==> super::arithmetic_spec::decision_state(decoder, context) == (
                dec,
                (next_a << shift) as u32,
                decoder.byte_position,
                decoder.current_byte,
                (next_c << shift) as u32,
                (decoder.bit_count - shift as u8) as u8,
                decoder.marker,
            ))
            &&& (with_refill ==> ({
                let bc = decoder.bit_count as u32;
                let rem = (shift - bc) as u32;
                let next_pos = (decoder.byte_position + 1) as usize;
                let next_b = decoder.bytes@[next_pos as int];
                let c_pre = next_c << bc;
                let c_ref_nat = (c_pre as nat) + (((next_b as u32) << 8u32) as nat);
                c_ref_nat <= u32::MAX as nat
                    && super::arithmetic_spec::decision_state(decoder, context) == (
                        dec,
                        (next_a << shift) as u32,
                        next_pos,
                        next_b,
                        ((c_ref_nat as u32) << rem) as u32,
                        (8 - rem as u8) as u8,
                        decoder.marker,
                    )
            }))
        }),
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    reveal(super::arithmetic_spec::decoder_valid);
    super::arithmetic_spec::decision_model_equations(decoder, context);
    super::arithmetic_spec::entry_model_equations(
        decoder.interval,
        decoder.code,
        super::arithmetic_spec::context_index(context),
        super::arithmetic_spec::context_mps(context),
    );
    reveal(super::arithmetic_spec::exchange_is_mps);
    reveal(super::arithmetic_spec::exchange_decision);
    reveal(super::arithmetic_spec::exchange_index);
    reveal(super::arithmetic_spec::exchange_mps);
    let idx = super::arithmetic_spec::context_index(context);
    qe_transition_valid(idx as int);
    let mps = super::arithmetic_spec::context_mps(context);
    assert((1u8 - mps) == (mps ^ 1u8)) by (bit_vector)
        requires mps <= 1u8;
    let c = decoder.code;
    let interval = decoder.interval;
    assert(
        (c >> 16u32) >= qe
        && next_a >= 0x29ffu32
        && (next_a << sub(shift, 1u32)) < 0x8000u32
        && 0x8000u32 <= (next_a << shift) <= 0xffffu32
    ) by (bit_vector)
        requires
            0x8000u32 <= interval <= 0xffffu32,
            0u32 < qe <= 0x5601u32,
            c >= (qe << 16u32),
            next_a == sub(interval, qe),
            next_a < 0x8000u32,
            shift == if next_a >= 0x4000u32 { 1u32 } else { 2u32 };
    let frame = super::ArithmeticDecoder {
        bytes: decoder.bytes,
        byte_position: decoder.byte_position,
        current_byte: decoder.current_byte,
        code: next_c,
        interval: next_a,
        bit_count: decoder.bit_count,
        marker: decoder.marker,
    };
    if !with_refill {
        single_shot_renormalize_step_induction(&frame, shift);
    } else {
        let bc = decoder.bit_count as u32;
        let rem = (shift - bc) as u32;
        let next_b = decoder.bytes@[(decoder.byte_position + 1) as int];
        let c_pre: u32 = next_c << bc;
        let inc: u32 = (next_b as u32) << 8u32;
        assert(
            (bc == 0u32 || (next_c >> sub(32u32, bc)) == 0u32)
            && ((c_pre as nat) + (inc as nat) <= u32::MAX as nat)
            && ((add(c_pre, inc) as nat) == (c_pre as nat) + (inc as nat))
            && ((add(c_pre, inc) >> sub(32u32, rem)) == 0u32)
        ) by (bit_vector)
            requires
                shift == 1u32 || shift == 2u32,
                bc < shift,
                rem == sub(shift, bc),
                c_pre == (next_c << bc),
                inc == ((next_b as u32) << 8u32),
                next_c < if shift == 1u32 { 0x7fff_0000u32 } else { 0x3fff_0000u32 };
        renorm_with_non_ff_refill_matches(&frame, shift);
    }
}

pub(super) proof fn inline_lps_renorm_gen_matches(
    decoder: &super::ArithmeticDecoder,
    context: super::ArithmeticContext,
    qe: u32,
    next_a: u32,
    shift: u32,
    renorm: u32,
    with_refill: bool,
)
    requires
        super::arithmetic_spec::decoder_valid(decoder),
        super::arithmetic_spec::context_valid(context),
        qe == super::QE_STATES@[super::arithmetic_spec::context_index(context) as int].qe as u32,
        decoder.code < (qe << 16u32),
        next_a == (decoder.interval - qe) as u32,
        1 <= shift <= 15,
        ((qe << (shift - 1) as u32) as u32) < super::MIN_INTERVAL,
        ((qe << shift) as u32) == renorm,
        super::MIN_INTERVAL <= renorm <= 0xe008u32,
        !with_refill ==> (decoder.bit_count as u32) >= shift,
        with_refill ==> (
            (decoder.bit_count as u32) < shift <= (decoder.bit_count as u32) + 8
            && decoder.current_byte != 0xff
            && decoder.byte_position + 1 < decoder.bytes@.len()
            && decoder.byte_position < usize::MAX
        ),
    ensures
        super::MIN_INTERVAL <= renorm <= 0xffffu32,
        ({
            let mps = super::arithmetic_spec::context_mps(context);
            let s = super::QE_STATES@[super::arithmetic_spec::context_index(context) as int];
            let dec = if next_a >= qe { mps ^ 1u8 } else { mps };
            &&& super::arithmetic_spec::entry_decision(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
                mps,
            ) == dec
            &&& super::arithmetic_spec::entry_index(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
            ) == if next_a >= qe { s.next_lps } else { s.next_mps }
            &&& super::arithmetic_spec::entry_mps(
                decoder.interval,
                decoder.code,
                super::arithmetic_spec::context_index(context),
                mps,
            ) == if next_a >= qe && s.switch_mps { mps ^ 1u8 } else { mps }
            &&& (!with_refill ==> super::arithmetic_spec::decision_state(decoder, context) == (
                dec,
                renorm,
                decoder.byte_position,
                decoder.current_byte,
                (decoder.code << shift) as u32,
                (decoder.bit_count - shift as u8) as u8,
                decoder.marker,
            ))
            &&& (with_refill ==> ({
                let bc = decoder.bit_count as u32;
                let rem = (shift - bc) as u32;
                let next_pos = (decoder.byte_position + 1) as usize;
                let next_b = decoder.bytes@[next_pos as int];
                let c_pre = decoder.code << bc;
                let c_ref_nat = (c_pre as nat) + (((next_b as u32) << 8u32) as nat);
                c_ref_nat <= u32::MAX as nat
                    && super::arithmetic_spec::decision_state(decoder, context) == (
                        dec,
                        renorm,
                        next_pos,
                        next_b,
                        ((c_ref_nat as u32) << rem) as u32,
                        (8 - rem as u8) as u8,
                        decoder.marker,
                    )
            }))
        }),
{
    reveal(super::arithmetic_spec::decoder_state_valid);
    reveal(super::arithmetic_spec::decoder_valid);
    super::arithmetic_spec::decision_model_equations(decoder, context);
    super::arithmetic_spec::entry_model_equations(
        decoder.interval,
        decoder.code,
        super::arithmetic_spec::context_index(context),
        super::arithmetic_spec::context_mps(context),
    );
    reveal(super::arithmetic_spec::exchange_is_mps);
    reveal(super::arithmetic_spec::exchange_decision);
    reveal(super::arithmetic_spec::exchange_index);
    reveal(super::arithmetic_spec::exchange_mps);
    let idx = super::arithmetic_spec::context_index(context);
    qe_transition_valid(idx as int);
    let c = decoder.code;
    assert((c >> 16u32) < qe) by (bit_vector)
        requires 0u32 < qe <= 0x5601u32, c < (qe << 16u32);
    let mps = super::arithmetic_spec::context_mps(context);
    assert((1u8 - mps) == (mps ^ 1u8)) by (bit_vector)
        requires mps <= 1u8;
    let frame = super::ArithmeticDecoder {
        bytes: decoder.bytes,
        byte_position: decoder.byte_position,
        current_byte: decoder.current_byte,
        code: c,
        interval: qe,
        bit_count: decoder.bit_count,
        marker: decoder.marker,
    };
    if !with_refill {
        assert((c >> sub(32u32, shift)) == 0u32) by (bit_vector)
            requires
                0u32 < qe <= 0x5601u32,
                c < (qe << 16u32),
                1u32 <= shift <= 8u32,
                (qe << shift) == renorm,
                0x8000u32 <= renorm <= 0xe008u32;
        single_shot_renormalize_step_induction(&frame, shift);
    } else {
        let bc = decoder.bit_count as u32;
        let rem = (shift - bc) as u32;
        let next_b = decoder.bytes@[(decoder.byte_position + 1) as int];
        let c_pre: u32 = c << bc;
        let inc: u32 = (next_b as u32) << 8u32;
        assert(
            (bc == 0u32 || (c >> sub(32u32, bc)) == 0u32)
            && ((c_pre as nat) + (inc as nat) <= u32::MAX as nat)
            && ((add(c_pre, inc) as nat) == (c_pre as nat) + (inc as nat))
            && ((add(c_pre, inc) >> sub(32u32, rem)) == 0u32)
        ) by (bit_vector)
            requires
                0u32 < qe <= 0x5601u32,
                c < (qe << 16u32),
                1u32 <= shift <= 15u32,
                bc <= 8u32,
                bc < shift <= add(bc, 8u32),
                rem == sub(shift, bc),
                c_pre == (c << bc),
                inc == ((next_b as u32) << 8u32),
                (qe << shift) == renorm,
                0x8000u32 <= renorm <= 0xe008u32;
        renorm_with_non_ff_refill_matches(&frame, shift);
    }
}

pub(super) proof fn inline_mps_renorm_matches(
    decoder: &super::ArithmeticDecoder,
    context: super::ArithmeticContext,
    qe: u32,
    next_a: u32,
    next_c: u32,
)
    requires
        super::arithmetic_spec::decoder_valid(decoder),
        super::arithmetic_spec::context_valid(context),
        qe == super::QE_STATES@[super::arithmetic_spec::context_index(context) as int].qe as u32,
        decoder.code >= (qe << 16u32),
        next_a == (decoder.interval - qe) as u32,
        next_c == (decoder.code - (qe << 16u32)) as u32,
        0x4000u32 <= next_a < super::MIN_INTERVAL,
        next_a >= qe,
        decoder.bit_count != 0,
        (next_c & 0x8000_0000u32) == 0,
    ensures
        super::MIN_INTERVAL <= ((next_a << 1u32) as u32) <= 0xffffu32,
        super::arithmetic_spec::entry_decision(
            decoder.interval,
            decoder.code,
            super::arithmetic_spec::context_index(context),
            super::arithmetic_spec::context_mps(context),
        ) == super::arithmetic_spec::context_mps(context),
        super::arithmetic_spec::entry_index(
            decoder.interval,
            decoder.code,
            super::arithmetic_spec::context_index(context),
        ) == super::QE_STATES@[super::arithmetic_spec::context_index(context) as int].next_mps,
        super::arithmetic_spec::entry_mps(
            decoder.interval,
            decoder.code,
            super::arithmetic_spec::context_index(context),
            super::arithmetic_spec::context_mps(context),
        ) == super::arithmetic_spec::context_mps(context),
        super::arithmetic_spec::decision_state(decoder, context) == (
            super::arithmetic_spec::context_mps(context),
            (next_a << 1u32) as u32,
            decoder.byte_position,
            decoder.current_byte,
            (next_c << 1u32) as u32,
            (decoder.bit_count - 1) as u8,
            decoder.marker,
        ),
{
    assert((next_c >> 31u32) == 0u32) by (bit_vector)
        requires (next_c & 0x8000_0000u32) == 0u32;
    inline_mps_renorm_gen_matches(decoder, context, qe, next_a, next_c, 1u32, false);
}

}
