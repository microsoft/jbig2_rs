use vstd::prelude::*;

verus! {

pub(super) proof fn span_byte_is_in_bounds(
    bitmap: &crate::bitmap::Bitmap,
    row: u32,
    x: u32,
)
    requires
        super::mmr_spec::bitmap_storage_valid(bitmap),
        row < bitmap.height,
        x < bitmap.width,
    ensures
        super::mmr_spec::span_byte(bitmap, row, x) < bitmap.data@.len(),
{
    reveal(super::mmr_spec::bitmap_storage_valid);
    vstd::arithmetic::div_mod::lemma_fundamental_div_mod(x as int, 8);
    vstd::arithmetic::div_mod::lemma_mod_bound(x as int, 8);
    assert((x as int) == 8 * ((x as int) / 8) + (x as int) % 8);
    assert(0 <= (x as int) % 8 < 8);
    assert((x as int) < (bitmap.stride as int) * 8);
    assert((x as int) / 8 < bitmap.stride as int);
    assert((x as nat) / 8 < bitmap.stride as nat);
    assert(bitmap.stride > 0);
    let s = bitmap.stride as int;
    let q = (x as int) / 8;
    let r = row as int;
    let h = bitmap.height as int;
    assert(q < s);
    assert(r < h);
    vstd::arithmetic::mul::lemma_mul_is_distributive_add_other_way(s, r, 1);
    assert(r * s + q < (r + 1) * s);
    vstd::arithmetic::mul::lemma_mul_inequality(r + 1, h, s);
    assert((r + 1) * s <= h * s);
    assert(
        row as nat * bitmap.stride as nat + x as nat / 8
            < bitmap.height as nat * bitmap.stride as nat
    );
    reveal(super::mmr_spec::span_byte);
    assert(
        super::mmr_spec::span_byte(bitmap, row, x)
            == row as nat * bitmap.stride as nat + x as nat / 8
    );
    assert(
        bitmap.data@.len()
            == bitmap.stride as nat * bitmap.height as nat
    );
    vstd::arithmetic::mul::lemma_mul_is_commutative(
        bitmap.stride as int,
        bitmap.height as int,
    );
    assert(
        bitmap.data@.len()
            == bitmap.height as nat * bitmap.stride as nat
    );
}

pub(super) proof fn strict_progress_is_bounded(
    old_x: u32,
    new_x: u32,
    width: u32,
)
    requires old_x < new_x, new_x <= width,
    ensures width - new_x < width - old_x,
{}

pub(super) proof fn makeup_counter_terminates(
    count: u32,
    maximum: u32,
)
    requires count <= maximum,
    ensures
        maximum - count <= maximum,
        count < maximum ==> maximum - (count + 1) < maximum - count,
{}

pub(super) proof fn row_counter_terminates(row: u32, height: u32)
    requires row < height,
    ensures height - (row + 1) < height - row,
{}

pub(super) proof fn work_increment_preserves_limit(
    old_work: u64,
    new_work: u64,
    limit: u64,
)
    requires new_work == old_work + 1, new_work <= limit,
    ensures old_work <= new_work, new_work <= limit,
{}

pub(super) proof fn transition_prefix_empty(width: u32)
    ensures super::mmr_spec::transition_prefix_valid(Seq::<u32>::empty(), 0, width),
{
    reveal(super::mmr_spec::transition_prefix_valid);
}

pub(super) proof fn transition_prefix_advance(
    transitions: Seq<u32>,
    scanned: u32,
    width: u32,
)
    requires
        super::mmr_spec::transition_prefix_valid(transitions, scanned, width),
        scanned < width,
    ensures
        super::mmr_spec::transition_prefix_valid(
            transitions,
            (scanned as int + 1) as u32,
            width,
        ),
{
    reveal(super::mmr_spec::transition_prefix_valid);
}

pub(super) proof fn transition_prefix_push(
    transitions: Seq<u32>,
    scanned: u32,
    width: u32,
)
    requires
        super::mmr_spec::transition_prefix_valid(transitions, scanned, width),
        scanned < width,
    ensures
        super::mmr_spec::transition_prefix_valid(
            transitions.push(scanned),
            (scanned as int + 1) as u32,
            width,
        ),
{
    reveal(super::mmr_spec::transition_prefix_valid);
    assert forall|index: int|
        0 <= index < transitions.push(scanned).len()
    implies #[trigger] transitions.push(scanned)[index] < scanned + 1 by {
        if index < transitions.len() {
            assert(transitions.push(scanned)[index] == transitions[index]);
        } else {
            assert(index == transitions.len());
            assert(transitions.push(scanned)[index] == scanned);
        }
    }
    assert forall|left: int, right: int|
        0 <= left < right < transitions.push(scanned).len()
    implies
        #[trigger] transitions.push(scanned)[left]
            <= #[trigger] transitions.push(scanned)[right] by {
        if right < transitions.len() {
            assert(transitions.push(scanned)[left] == transitions[left]);
            assert(transitions.push(scanned)[right] == transitions[right]);
        } else {
            assert(right == transitions.len());
            assert(transitions.push(scanned)[right] == scanned);
            assert(transitions.push(scanned)[left] == transitions[left]);
            assert(transitions[left] < scanned);
        }
    }
}

pub(super) proof fn transition_prefix_span(
    transitions: Seq<u32>,
    start: u32,
    end: u32,
    width: u32,
    pushed: bool,
)
    requires
        super::mmr_spec::transition_prefix_valid(transitions, start, width),
        start < end <= width,
    ensures
        super::mmr_spec::transition_prefix_valid(
            if pushed { transitions.push(start) } else { transitions },
            end,
            width,
        ),
        (if pushed { transitions.push(start) } else { transitions }).len()
            <= transitions.len() + 1,
{
    reveal(super::mmr_spec::transition_prefix_valid);
    if pushed {
        assert forall|index: int|
            0 <= index < transitions.push(start).len()
        implies #[trigger] transitions.push(start)[index] < end by {
            if index < transitions.len() {
                assert(transitions.push(start)[index] == transitions[index]);
                assert(transitions[index] < start);
            } else {
                assert(index == transitions.len());
                assert(transitions.push(start)[index] == start);
            }
        }
        assert forall|left: int, right: int|
            0 <= left < right < transitions.push(start).len()
        implies
            #[trigger] transitions.push(start)[left]
                <= #[trigger] transitions.push(start)[right] by {
            if right < transitions.len() {
                assert(transitions.push(start)[left] == transitions[left]);
                assert(transitions.push(start)[right] == transitions[right]);
            } else {
                assert(right == transitions.len());
                assert(transitions.push(start)[right] == start);
                assert(transitions.push(start)[left] == transitions[left]);
                assert(transitions[left] < start);
            }
        }
    }
}

pub(super) proof fn transition_prefix_finish(
    transitions: Seq<u32>,
    width: u32,
)
    requires super::mmr_spec::transition_prefix_valid(transitions, width, width),
    ensures super::mmr_spec::reference_line_valid(
        transitions.push(width).push(width),
        width,
    ),
{
    reveal(super::mmr_spec::transition_prefix_valid);
    reveal(super::mmr_spec::reference_line_valid);
    reveal(super::mmr_spec::transitions_ordered);
    assert forall|index: int|
        0 <= index < transitions.push(width).push(width).len()
    implies #[trigger] transitions.push(width).push(width)[index] <= width by {
        if index < transitions.len() {
            assert(transitions.push(width).push(width)[index] == transitions[index]);
        }
    }
    assert forall|left: int, right: int|
        0 <= left < right < transitions.push(width).push(width).len()
    implies
        #[trigger] transitions.push(width).push(width)[left]
            <= #[trigger] transitions.push(width).push(width)[right] by {
        if right < transitions.len() {
            assert(transitions.push(width).push(width)[left] == transitions[left]);
            assert(transitions.push(width).push(width)[right] == transitions[right]);
        } else if left < transitions.len() {
            assert(transitions.push(width).push(width)[left] == transitions[left]);
        }
    }
}

pub(super) open spec fn unpack_run_entry(entry: u32) -> super::RunCode {
    super::RunCode {
        bits: ((entry >> 17u32) & 0x01ffu32) as u16,
        length: ((entry >> 13u32) & 0x0fu32) as u8,
        value: (entry & 0x0fffu32) as u16,
        terminal: (entry & 0x1000u32) != 0,
    }
}

spec fn run_code_matches_slot(black: bool, code: super::RunCode) -> bool {
    if code.terminal {
        (code.value as int) < 64
            && if black {
                super::BLACK_TERMINATING@[code.value as int] == code
            } else {
                super::WHITE_TERMINATING@[code.value as int] == code
            }
    } else if code.value <= 1728 {
        code.value >= 64
            && (code.value as int) % 64 == 0
            && ({
                let i = (code.value as int) / 64 - 1;
                0 <= i < 27
                    && if black {
                        super::BLACK_MAKEUP@[i] == code
                    } else {
                        super::WHITE_MAKEUP@[i] == code
                    }
            })
    } else {
        code.value >= 1792
            && ((code.value as int) - 1792) % 64 == 0
            && ({
                let i = ((code.value as int) - 1792) / 64;
                0 <= i < 13 && super::COMMON_MAKEUP@[i] == code
            })
    }
}

proof fn run_code_slot_implies_in_tables(black: bool, code: super::RunCode)
    requires run_code_matches_slot(black, code),
    ensures super::mmr_spec::run_code_in_implementation_tables(black, code),
{
    if code.terminal {
        let i = code.value as int;
        if black {
            assert(0 <= i < super::BLACK_TERMINATING@.len() && super::BLACK_TERMINATING@[i] == code);
        } else {
            assert(0 <= i < super::WHITE_TERMINATING@.len() && super::WHITE_TERMINATING@[i] == code);
        }
    } else if code.value <= 1728 {
        let i = (code.value as int) / 64 - 1;
        if black {
            assert(0 <= i < super::BLACK_MAKEUP@.len() && super::BLACK_MAKEUP@[i] == code);
        } else {
            assert(0 <= i < super::WHITE_MAKEUP@.len() && super::WHITE_MAKEUP@[i] == code);
        }
    } else {
        let i = ((code.value as int) - 1792) / 64;
        assert(0 <= i < super::COMMON_MAKEUP@.len() && super::COMMON_MAKEUP@[i] == code);
    }
}

spec fn mode_lut_slot_ok(idx: int) -> bool {
    let entry = super::tables::MODE_LUT@[idx];
    entry == 0 || (
        1 <= entry <= 10
        && ({
            let code = super::MODE_CODES@[(entry - 1) as int];
            1 <= code.length <= 7
                && (((idx as u32) >> ((7u32 - code.length as u32) as u32)) == code.bits as u32)
        })
    )
}

spec fn mode_lut_all_ok(n: nat) -> bool
    decreases n,
{
    if n == 0 {
        true
    } else {
        mode_lut_slot_ok((n - 1) as int) && mode_lut_all_ok((n - 1) as nat)
    }
}

proof fn mode_lut_all_implies(n: nat, idx: int)
    requires
        mode_lut_all_ok(n),
        0 <= idx < n,
    ensures mode_lut_slot_ok(idx),
    decreases n,
{
    if idx < n - 1 {
        mode_lut_all_implies((n - 1) as nat, idx);
    }
}

pub(super) proof fn mode_lut_entry_valid(peek7: usize)
    requires peek7 < 128,
    ensures ({
        let entry = super::tables::MODE_LUT@[peek7 as int];
        entry != 0 ==> (
            1 <= entry <= 10
            && ({
                let code = super::MODE_CODES@[(entry - 1) as int];
                &&& 1 <= code.length <= 7
                &&& super::mmr_spec::mode_code_in_implementation_table(code)
                &&& (((peek7 as u32) >> ((7u32 - code.length as u32) as u32)) == code.bits as u32)
            })
        )
    }),
{
    assert(mode_lut_all_ok(128)) by (compute_only);
    mode_lut_all_implies(128, peek7 as int);
    let entry = super::tables::MODE_LUT@[peek7 as int];
    if entry != 0 {
        let idx = (entry - 1) as int;
        assert(0 <= idx < super::MODE_CODES@.len());
    }
}

spec fn run_lut9_slot_ok(black: bool, idx: int) -> bool {
    let entry = if black {
        super::tables::BLACK_RUN_LUT9@[idx]
    } else {
        super::tables::WHITE_RUN_LUT9@[idx]
    };
    entry == 0
        || (entry == super::tables::RUN_LUT_Z4 && idx < 32)
        || (entry != super::tables::RUN_LUT_Z4 && ({
            let code = unpack_run_entry(entry);
            1 <= code.length <= 9
                && run_code_matches_slot(black, code)
                && (((idx as u32) >> ((9u32 - code.length as u32) as u32)) == code.bits as u32)
        }))
}

spec fn run_lut9_all_ok(black: bool, n: nat) -> bool
    decreases n,
{
    if n == 0 {
        true
    } else {
        run_lut9_slot_ok(black, (n - 1) as int) && run_lut9_all_ok(black, (n - 1) as nat)
    }
}

proof fn run_lut9_all_implies(black: bool, n: nat, idx: int)
    requires
        run_lut9_all_ok(black, n),
        0 <= idx < n,
    ensures run_lut9_slot_ok(black, idx),
    decreases n,
{
    if idx < n - 1 {
        run_lut9_all_implies(black, (n - 1) as nat, idx);
    }
}

spec fn run_lut_z4_slot_ok(black: bool, idx: int) -> bool {
    let entry = if black {
        super::tables::BLACK_RUN_LUT9_Z4@[idx]
    } else {
        super::tables::WHITE_RUN_LUT9_Z4@[idx]
    };
    entry == 0
        || ({
            let code = unpack_run_entry(entry);
            10 <= code.length <= 13
                && run_code_matches_slot(black, code)
                && (((idx as u32) >> ((13u32 - code.length as u32) as u32)) == code.bits as u32)
        })
}

spec fn run_lut_z4_all_ok(black: bool, n: nat) -> bool
    decreases n,
{
    if n == 0 {
        true
    } else {
        run_lut_z4_slot_ok(black, (n - 1) as int) && run_lut_z4_all_ok(black, (n - 1) as nat)
    }
}

proof fn run_lut_z4_all_implies(black: bool, n: nat, idx: int)
    requires
        run_lut_z4_all_ok(black, n),
        0 <= idx < n,
    ensures run_lut_z4_slot_ok(black, idx),
    decreases n,
{
    if idx < n - 1 {
        run_lut_z4_all_implies(black, (n - 1) as nat, idx);
    }
}

pub(super) proof fn run_lut_primary_valid(black: bool, peek9: usize)
    requires peek9 < 512,
    ensures ({
        let entry = if black {
            super::tables::BLACK_RUN_LUT9@[peek9 as int]
        } else {
            super::tables::WHITE_RUN_LUT9@[peek9 as int]
        };
        (entry == super::tables::RUN_LUT_Z4 ==> peek9 < 32)
        && (entry != 0 && entry != super::tables::RUN_LUT_Z4 ==> ({
            let code = unpack_run_entry(entry);
            &&& 1 <= code.length <= 9
            &&& super::mmr_spec::run_code_in_implementation_tables(black, code)
            &&& (((peek9 as u32) >> ((9u32 - code.length as u32) as u32)) == code.bits as u32)
        }))
    }),
{
    if black {
        assert(run_lut9_all_ok(true, 512)) by (compute_only);
        run_lut9_all_implies(true, 512, peek9 as int);
    } else {
        assert(run_lut9_all_ok(false, 512)) by (compute_only);
        run_lut9_all_implies(false, 512, peek9 as int);
    }
    let entry = if black {
        super::tables::BLACK_RUN_LUT9@[peek9 as int]
    } else {
        super::tables::WHITE_RUN_LUT9@[peek9 as int]
    };
    if entry != 0 && entry != super::tables::RUN_LUT_Z4 {
        run_code_slot_implies_in_tables(black, unpack_run_entry(entry));
    }
}

pub(super) proof fn run_lut_z4_valid(black: bool, z4_idx: usize)
    requires z4_idx < 512,
    ensures ({
        let entry = if black {
            super::tables::BLACK_RUN_LUT9_Z4@[z4_idx as int]
        } else {
            super::tables::WHITE_RUN_LUT9_Z4@[z4_idx as int]
        };
        entry != 0 ==> ({
            let code = unpack_run_entry(entry);
            &&& 10 <= code.length <= 13
            &&& super::mmr_spec::run_code_in_implementation_tables(black, code)
            &&& (((z4_idx as u32) >> ((13u32 - code.length as u32) as u32)) == code.bits as u32)
        })
    }),
{
    if black {
        assert(run_lut_z4_all_ok(true, 512)) by (compute_only);
        run_lut_z4_all_implies(true, 512, z4_idx as int);
    } else {
        assert(run_lut_z4_all_ok(false, 512)) by (compute_only);
        run_lut_z4_all_implies(false, 512, z4_idx as int);
    }
    let entry = if black {
        super::tables::BLACK_RUN_LUT9_Z4@[z4_idx as int]
    } else {
        super::tables::WHITE_RUN_LUT9_Z4@[z4_idx as int]
    };
    if entry != 0 {
        run_code_slot_implies_in_tables(black, unpack_run_entry(entry));
    }
}

}
