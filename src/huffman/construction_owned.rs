//! Zero-clone owned Huffman table construction with 1..=8-bit prefix LUT support.

#[cfg(verus_keep_ghost)]
use super::*;
#[cfg(not(verus_keep_ghost))]
use super::{
    build_prefix_lookup_1_to_8, build_prefix_lookup_short, check_table_memory, construction_long,
    try_reserve, validate_lines, HuffmanError, HuffmanLine, HuffmanLines, HuffmanTable,
    HuffmanTableError, Limits, TableSlice, MIN_FAST_PREFIX_LEN, SHORT_PREFIX_MAX,
};

impl HuffmanTable {
    /// Zero-clone constructor from an owned `Vec<HuffmanLine>`, optionally building a
    /// 256-entry 8-bit prefix lookup table covering all prefix lengths `1..=8`.
    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        ensures match out {
            Ok(table) =>
                huffman_spec::canonical_assignment(owned_lines@, &table)
                    && huffman_lookup_spec::table_lookup_valid(&table),
            Err(_) => true,
        },
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    #[allow(clippy::too_many_lines)]
    pub(super) fn from_owned_lines(
        owned_lines: Vec<HuffmanLine>,
        build_1_to_8_lut: bool,
        limits: &Limits,
    ) -> Result<Self, HuffmanError> {
        let line_count = owned_lines.len();
        validate_lines(HuffmanLines::Borrowed(&owned_lines))?;
        check_table_memory(line_count, false, limits)?;

        let mut max_seen_len = 0_u8;
        let mut scan_index = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                scan_index <= line_count,
                line_count == owned_lines@.len(),
                forall|i: int| 0 <= i < scan_index ==>
                    owned_lines@[i].prefix_len <= max_seen_len,
                max_seen_len > 0 ==> exists|i: int|
                    0 <= i < scan_index && owned_lines@[i].prefix_len == max_seen_len,
            decreases line_count - scan_index,
        ))]
        while scan_index < line_count {
            let plen = owned_lines[scan_index].prefix_len;
            if plen > max_seen_len {
                max_seen_len = plen;
            }
            scan_index += 1;
        }
        if max_seen_len == 0 {
            return Err(HuffmanError::InvalidTable(HuffmanTableError::NoCodes));
        }
        if usize::from(max_seen_len) > SHORT_PREFIX_MAX {
            let cloned = owned_lines.clone();
            return construction_long::from_line_source_long(
                HuffmanLines::Borrowed(&cloned),
                owned_lines,
                line_count,
                limits,
            );
        }

        let max_prefix_len = max_seen_len;
        let max_length = usize::from(max_prefix_len);
        let mut short_length_count = [0_u32; SHORT_PREFIX_MAX + 1];
        let mut count_index = 0_usize;
        #[cfg(verus_keep_ghost)]
        proof! {
            let padded = Seq::new(256, |i: int| if i <= 32 { short_length_count@[i] } else { 0u32 });
            huffman_spec::histogram_empty(owned_lines@, padded);
        }
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                count_index <= line_count,
                line_count == owned_lines@.len(),
                1 <= max_prefix_len <= 32,
                max_length == max_prefix_len as usize,
                forall|i: int| 0 <= i < line_count ==> owned_lines@[i].prefix_len <= max_prefix_len,
                exists|i: int| 0 <= i < line_count && owned_lines@[i].prefix_len == max_prefix_len,
                forall|l: int| 0 <= l <= 32 ==>
                    short_length_count@[l] == huffman_spec::bucket(owned_lines@, l as nat, count_index as nat).len(),
            decreases line_count - count_index,
        ))]
        while count_index < line_count {
            #[cfg(verus_keep_ghost)]
            proof_decl! {
                let ghost before_counts = Seq::new(256, |i: int| if i <= 32 { short_length_count@[i] } else { 0u32 });
            }
            let plen = usize::from(owned_lines[count_index].prefix_len);
            if plen != 0 {
                let next_count =
                    short_length_count[plen]
                        .checked_add(1)
                        .ok_or(HuffmanError::InvalidTable(
                            HuffmanTableError::Oversubscribed,
                        ))?;
                short_length_count[plen] = next_count;
            }
            #[cfg(verus_keep_ghost)]
            proof! {
                let after_counts = Seq::new(256, |i: int| if i <= 32 { short_length_count@[i] } else { 0u32 });
                assert(huffman_spec::histogram(owned_lines@, before_counts, count_index as nat)) by {
                    assert forall|l: int| 0 <= l < 256 implies
                        before_counts[l] == huffman_spec::bucket(owned_lines@, l as nat, count_index as nat).len()
                    by {
                        if l > 32 {
                            huffman_spec::bucket_absent_above_max(owned_lines@, l as nat, count_index as nat, max_prefix_len);
                        }
                    };
                };
                huffman_spec::histogram_step(
                    owned_lines@,
                    before_counts,
                    after_counts,
                    count_index as nat,
                );
            }
            count_index += 1;
        }
        #[cfg(verus_keep_ghost)]
        proof! {
            let witness = choose|i: int| 0 <= i < line_count && owned_lines@[i].prefix_len == max_prefix_len;
            huffman_spec::bucket_nonempty_witness(owned_lines@, max_prefix_len as nat, line_count as nat, witness);
            assert(short_length_count@[max_prefix_len as int] > 0);
        }

        let mut min_length = 1_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                1 <= min_length <= max_length,
                max_length <= 32,
                max_length == max_prefix_len as usize,
                short_length_count@[max_prefix_len as int] > 0,
                forall|length: int| 1 <= length < min_length ==>
                    #[trigger] short_length_count@[length] == 0,
            decreases max_length - min_length,
        ))]
        while min_length < max_length && short_length_count[min_length] == 0 {
            min_length += 1;
        }

        let mut short_first_code = [0_u32; SHORT_PREFIX_MAX + 1];
        let mut short_first_line = [0_u32; SHORT_PREFIX_MAX + 1];
        let mut total_coded = 0_u32;
        let mut length = 1_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                1 <= length <= max_length + 1,
                1 <= max_prefix_len <= 32,
                max_length == max_prefix_len as usize,
                line_count == owned_lines@.len(),
                short_first_code@[0] == 0,
                short_first_line@[0] == 0,
                short_length_count@[max_prefix_len as int] > 0,
                forall|i: int| 0 <= i < line_count ==> owned_lines@[i].prefix_len <= max_prefix_len,
                exists|i: int| 0 <= i < line_count && owned_lines@[i].prefix_len == max_prefix_len,
                forall|l: int| 0 <= l <= 32 ==>
                    short_length_count@[l] == huffman_spec::bucket(owned_lines@, l as nat, line_count as nat).len(),
                total_coded as nat == huffman_spec::ordered_before(owned_lines@, length as nat).len(),
                forall|l: int| 1 <= l < length ==>
                    huffman_spec::first_prefix(owned_lines@, l as nat)
                        == Some(WideCode { limbs: [short_first_code@[l] as u64, 0, 0, 0] }),
                forall|l: int| 1 <= l < length ==>
                    short_first_line@[l] as nat == huffman_spec::ordered_before(owned_lines@, l as nat).len(),
                forall|l: int| 1 <= l < length ==> (
                    short_length_count@[l] > 0 ==> (
                        huffman_spec::canonical_range_fits(
                            WideCode { limbs: [short_first_code@[l] as u64, 0, 0, 0] },
                            short_length_count@[l],
                            l as usize,
                        )
                        && (short_first_code@[l] as u64 + short_length_count@[l] as u64)
                            <= (1u64 << (l as u64))
                    )
                ),
            decreases max_length + 1 - length,
        ))]
        while length <= max_length {
            let prev_code = u64::from(short_first_code[length - 1]);
            let prev_count = u64::from(short_length_count[length - 1]);
            let next_u64 = (prev_code + prev_count) << 1;
            let code_u32 = u32::try_from(next_u64)
                .map_err(|_| HuffmanError::InvalidTable(HuffmanTableError::Oversubscribed))?;
            short_first_code[length] = code_u32;
            short_first_line[length] = total_coded;
            let count = short_length_count[length];
            if count != 0 {
                let last = u64::from(code_u32) + u64::from(count - 1);
                if last >= (1_u64 << length) {
                    return Err(HuffmanError::InvalidTable(
                        HuffmanTableError::Oversubscribed,
                    ));
                }
                total_coded = total_coded
                    .checked_add(count)
                    .ok_or(HuffmanError::InvalidTable(
                        HuffmanTableError::Oversubscribed,
                    ))?;
            }
            #[cfg(verus_keep_ghost)]
            proof! {
                reveal_with_fuel(huffman_spec::first_prefix, 2);
                huffman_spec::short_canonical_step(
                    short_first_code@[(length - 1) as int],
                    short_length_count@[(length - 1) as int],
                    next_u64,
                );
                if length == 1 {
                    let z = WideCode { limbs: [0u64, 0u64, 0u64, 0u64] };
                    assert(ext_equal(z.limbs, [short_first_code@[0] as u64, 0u64, 0u64, 0u64]));
                    assert(huffman_spec::first_prefix(owned_lines@, 0) == Some(z));
                } else {
                    assert(huffman_spec::first_prefix(owned_lines@, (length - 1) as nat)
                        == Some(WideCode { limbs: [short_first_code@[(length - 1) as int] as u64, 0, 0, 0] }));
                }
                assert(huffman_spec::first_prefix(owned_lines@, length as nat)
                    == Some(WideCode { limbs: [code_u32 as u64, 0, 0, 0] }));
                if count != 0 {
                    huffman_spec::short_range_fits(code_u32, count, length);
                }
            }
            length += 1;
        }

        let mut ordered_lines = Vec::new();
        #[allow(clippy::cast_possible_truncation)]
        let total_usize = total_coded as usize;
        try_reserve::<u32>(&mut ordered_lines, total_usize)?;
        ordered_lines.resize(total_usize, 0);

        let mut next_slot = short_first_line;
        #[cfg(verus_keep_ghost)]
        proof! {
            assert forall|l: int| 1 <= l <= max_length implies
                (short_first_line@[l] as nat + short_length_count@[l] as nat) <= ordered_lines@.len()
                && ordered_lines@.subrange(short_first_line@[l] as int, next_slot@[l] as int)
                    == huffman_spec::bucket(owned_lines@, l as nat, 0)
            by {
                assert(short_first_line@[l] as nat
                    == huffman_spec::ordered_before(owned_lines@, l as nat).len());
                huffman_spec::ordered_before_disjoint(
                    owned_lines@, l as nat, (max_length + 1) as nat,
                );
                vstd::assert_seqs_equal!(
                    ordered_lines@.subrange(short_first_line@[l] as int, next_slot@[l] as int),
                    huffman_spec::bucket(owned_lines@, l as nat, 0)
                );
            };
        }
        let mut place_index = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                place_index <= line_count,
                line_count == owned_lines@.len(),
                1 <= max_prefix_len <= 32,
                max_length == max_prefix_len as usize,
                ordered_lines@.len() == total_coded as nat,
                total_coded as nat == huffman_spec::ordered_before(owned_lines@, max_prefix_len as nat + 1).len(),
                forall|i: int| 0 <= i < line_count ==> owned_lines@[i].prefix_len <= max_prefix_len,
                forall|l: int| 0 <= l <= 32 ==>
                    short_length_count@[l] == huffman_spec::bucket(owned_lines@, l as nat, line_count as nat).len(),
                forall|l: int| 1 <= l <= max_length ==>
                    short_first_line@[l] as nat == huffman_spec::ordered_before(owned_lines@, l as nat).len()
                    && (short_first_line@[l] as nat + short_length_count@[l] as nat) <= ordered_lines@.len()
                    && next_slot@[l] as nat == short_first_line@[l] as nat
                        + huffman_spec::bucket(owned_lines@, l as nat, place_index as nat).len()
                    && ordered_lines@.subrange(short_first_line@[l] as int, next_slot@[l] as int)
                        == huffman_spec::bucket(owned_lines@, l as nat, place_index as nat),
            decreases line_count - place_index,
        ))]
        while place_index < line_count {
            let plen = usize::from(owned_lines[place_index].prefix_len);
            if plen != 0 {
                #[allow(clippy::cast_possible_truncation)]
                let slot = next_slot[plen] as usize;
                #[allow(clippy::cast_possible_truncation)]
                let idx_u32 = place_index as u32;
                #[cfg(verus_keep_ghost)]
                proof! {
                    huffman_spec::bucket_prefix_bound(
                        owned_lines@, plen as nat, place_index as nat, line_count as nat,
                    );
                    assert(slot < ordered_lines@.len());
                }
                #[cfg(verus_keep_ghost)]
                proof_decl! {
                    let ghost before_order = ordered_lines@;
                    let ghost before_next = next_slot@;
                }
                ordered_lines[slot] = idx_u32;
                next_slot[plen] += 1;
                #[cfg(verus_keep_ghost)]
                proof! {
                    assert(ordered_lines@ == before_order.update(slot as int, idx_u32));
                    assert forall|l: int| 1 <= l <= max_length implies
                        next_slot@[l] as nat == short_first_line@[l] as nat
                            + huffman_spec::bucket(owned_lines@, l as nat, (place_index + 1) as nat).len()
                        && ordered_lines@.subrange(short_first_line@[l] as int, next_slot@[l] as int)
                            == huffman_spec::bucket(owned_lines@, l as nat, (place_index + 1) as nat)
                    by {
                        reveal(huffman_spec::bucket);
                        if l == plen as int {
                            let s = short_first_line@[l] as int;
                            let e = before_next[l] as int;
                            assert(slot as int == e);
                            assert(next_slot@[l] as int == e + 1);
                            assert(s <= e < ordered_lines@.len());
                            vstd::assert_seqs_equal!(
                                ordered_lines@.subrange(s, e + 1),
                                before_order.subrange(s, e).push(idx_u32)
                            );
                        } else {
                            huffman_spec::ordered_before_disjoint(owned_lines@, l as nat, plen as nat);
                            huffman_spec::bucket_monotone(
                                owned_lines@, l as nat, place_index as nat, line_count as nat,
                            );
                            let s = short_first_line@[l] as int;
                            let e = before_next[l] as int;
                            assert(next_slot@[l] as int == e);
                            assert(e <= s + short_length_count@[l] as int);
                            assert((slot as int) < s || (slot as int) >= e);
                            vstd::assert_seqs_equal!(
                                ordered_lines@.subrange(s, e),
                                before_order.subrange(s, e)
                            );
                        }
                    };
                }
            } else {
                #[cfg(verus_keep_ghost)]
                proof! {
                    assert forall|l: int| 1 <= l <= max_length implies
                        #[trigger] huffman_spec::bucket(owned_lines@, l as nat, (place_index + 1) as nat)
                            == huffman_spec::bucket(owned_lines@, l as nat, place_index as nat)
                    by {
                        reveal(huffman_spec::bucket);
                    };
                }
            }
            place_index += 1;
        }

        let is_fast_shape = min_length >= MIN_FAST_PREFIX_LEN;
        let use_lut = is_fast_shape || build_1_to_8_lut;
        let lut_entries = if is_fast_shape {
            check_table_memory(line_count, true, limits)?;
            build_prefix_lookup_short(
                &short_length_count,
                &short_first_code,
                &short_first_line,
                &ordered_lines,
            )?
        } else if build_1_to_8_lut {
            check_table_memory(line_count, true, limits)?;
            build_prefix_lookup_1_to_8(
                &short_length_count,
                &short_first_code,
                &short_first_line,
                &ordered_lines,
                max_prefix_len,
            )?
        } else {
            Vec::new()
        };

        #[cfg(verus_keep_ghost)]
        proof! {
            let output = Self {
                lines: TableSlice::Owned(owned_lines),
                ordered_lines: TableSlice::Owned(ordered_lines),
                short_length_count,
                short_first_code,
                short_first_line,
                long_tables: None,
                prefix_lookup: TableSlice::Owned(lut_entries),
                prefer_prefix_lookup: use_lut,
                max_prefix_len,
            };
            let counts_full = huffman_spec::table_length_counts(&output);
            let codes_full = huffman_spec::table_first_codes(&output);
            let starts_full = huffman_spec::table_first_lines(&output);
            let order_view = huffman_spec::slice_view(&output.ordered_lines);
            let lines_view = huffman_spec::slice_view(&output.lines);
            huffman_spec::linear_buckets_match_ordered_before(
                lines_view,
                short_first_line@,
                short_length_count@,
                order_view,
                max_prefix_len as nat + 1,
            );
            vstd::assert_seqs_equal!(
                order_view,
                order_view.subrange(0, huffman_spec::ordered_before(lines_view, max_prefix_len as nat + 1).len() as int)
            );
            huffman_lookup_spec::table_lookup_definition();
            if is_fast_shape {
                assert(min_length >= 8);
                assert(max_prefix_len >= 8);
                assert(huffman_lookup_spec::fast_shape(counts_full));
                assert(huffman_spec::slice_view(&output.prefix_lookup).len() == 256);
            } else if build_1_to_8_lut {
                assert(1 <= min_length < 8);
                assert(counts_full[min_length as int] > 0);
                assert(!huffman_lookup_spec::fast_shape(counts_full));
            }
            huffman_spec::canonical_assignment_definition();
            assert(huffman_spec::histogram(lines_view, counts_full, line_count as nat)) by {
                assert forall|l: int| 0 <= l < 256 implies
                    counts_full[l] == huffman_spec::bucket(lines_view, l as nat, line_count as nat).len()
                by {
                    if l > 32 {
                        huffman_spec::bucket_absent_above_max(lines_view, l as nat, line_count as nat, max_prefix_len);
                    }
                };
            };
            assert(counts_full[max_prefix_len as int] > 0);
            assert(forall|i: int| max_prefix_len < i < 256 ==> counts_full[i] == 0) by {
                assert forall|i: int| max_prefix_len < i < 256 implies counts_full[i] == 0 by {
                    if i <= 32 {
                        huffman_spec::bucket_absent_above_max(lines_view, i as nat, line_count as nat, max_prefix_len);
                    }
                };
            };
            assert(codes_full[0].limbs@ == seq![0u64, 0u64, 0u64, 0u64]);
            assert(huffman_spec::assignment_prefix(
                lines_view, codes_full, starts_full, order_view, max_prefix_len as nat + 1,
            ));
            huffman_spec::assignment_complete(lines_view, &output);
        }
        Ok(Self {
            lines: TableSlice::Owned(owned_lines),
            ordered_lines: TableSlice::Owned(ordered_lines),
            short_length_count,
            short_first_code,
            short_first_line,
            long_tables: None,
            prefix_lookup: TableSlice::Owned(lut_entries),
            prefer_prefix_lookup: use_lut,
            max_prefix_len,
        })
    }

    #[cfg_attr(verus_keep_ghost, verus_spec(out =>
        requires lengths@.len() <= i32::MAX as int + 1,
        ensures match out {
            Ok(Some(table)) => huffman_lookup_spec::table_lookup_valid(&table),
            Ok(None) | Err(_) => true,
        },
    ))]
    #[cfg_attr(verus_keep_ghost, allow(unused, verus_impl_method_marker))]
    #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
    pub(super) fn try_new_symbol_ids_short_lut(
        lengths: &[u8],
        limits: &Limits,
    ) -> Result<Option<Self>, HuffmanError> {
        if lengths.len() < 2 {
            return Ok(None);
        }
        let mut has_short = false;
        let mut max_len = 0_u8;
        let mut i = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant i <= lengths@.len(),
            decreases lengths@.len() - i,
        ))]
        while i < lengths.len() {
            let l = lengths[i];
            if l > 0 && l < 8 {
                has_short = true;
            }
            if l > max_len {
                max_len = l;
            }
            i += 1;
        }
        if !has_short || usize::from(max_len) > SHORT_PREFIX_MAX {
            return Ok(None);
        }
        check_table_memory(lengths.len(), true, limits)?;
        let mut owned_lines = Vec::new();
        try_reserve::<HuffmanLine>(&mut owned_lines, lengths.len())?;
        let mut idx = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                idx <= lengths@.len(),
                lengths@.len() <= i32::MAX as int + 1,
            decreases lengths@.len() - idx,
        ))]
        while idx < lengths.len() {
            owned_lines.push(HuffmanLine::normal(idx as i32, lengths[idx], 0));
            idx += 1;
        }
        Ok(Some(Self::from_owned_lines(owned_lines, true, limits)?))
    }
}
