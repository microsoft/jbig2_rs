//! Text-region segment dispatch with zero-overhead `BestEffort` lazy retry (#284).

#[cfg(verus_keep_ghost)]
use super::decode_spec;
use super::{
    collect_referred_symbols, collect_referred_tables, compose_immediate_owned, decode_text_region,
    decode_text_region_into, direct_text_page_index, insert_buffer, note_page_write,
    require_auxiliary_page, symbol_text_error_into_decode, validate_text_segment_tail, Bitmap,
    DecodeError, DecodeWork, HuffmanTables, Limits, MalformedError, ParsedSegment, RegionBuffers,
    RetainedBudget, RuntimePages, SegmentType, SymbolStore, TextRegionInput,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_verify)]
fn is_missing_final_text_oob_error(error: &DecodeError) -> bool {
    matches!(
        error,
        DecodeError::Malformed(
            MalformedError::InvalidSymbolText("too many text instances")
                | MalformedError::UnexpectedEof { .. }
        )
    )
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires decode_spec::runtime_pages_valid(old(pages)), decode_spec::region_buffers_valid(old(buffers)), decode_spec::symbol_store_valid(symbols),
    ensures out.is_ok() ==> decode_spec::runtime_pages_valid(final(pages)) && decode_spec::region_buffers_valid(final(buffers))
        && decode_spec::region_dispatch_frame(old(pages)@, final(pages)@, old(buffers)@, final(buffers)@, segment.header.number, segment.header.page_association, segment.header.segment_type == SegmentType::IntermediateTextRegion),
))]
pub(super) fn decode_text_segment_impl(
    segment: &ParsedSegment<'_>,
    pages: &mut RuntimePages,
    buffers: &mut RegionBuffers,
    symbols: &SymbolStore,
    tables: &HuffmanTables,
    retained: &mut RetainedBudget,
    work: &mut DecodeWork,
    limits: &Limits,
    recoveries: Option<&mut Vec<crate::Recovery>>,
    best_effort: Option<&mut Vec<crate::EmbeddedRecovery>>,
) -> Result<(), DecodeError> {
    let available_symbols = collect_referred_symbols(segment, symbols, retained.bytes, limits)?;
    let custom_tables = collect_referred_tables(segment, tables)?;
    let text_input = TextRegionInput {
        payload: segment.payload,
        symbols: available_symbols.codebook(),
        custom_tables: &custom_tables,
        limits,
        allow_missing_final_huffman_oob: recoveries.is_some()
            && segment.header.data_length.is_some(),
        allow_missing_final_arithmetic_oob: recoveries.is_some()
            && segment.header.data_length.is_some(),
    };
    let mut direct_failed_with: Option<DecodeError> = None;
    if let Some(page_index) = direct_text_page_index(segment, pages, work, limits) {
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost original_pages = pages@; }
        let direct_res = decode_text_region_into(&text_input, &mut pages[page_index].1.bitmap)
            .map_err(symbol_text_error_into_decode);
        match direct_res {
            Ok(output) => {
                validate_text_segment_tail(
                    segment,
                    output.consumed_bytes,
                    output.missing_final_huffman_oob,
                    output.missing_final_arithmetic_oob,
                    recoveries,
                )?;
                let region_work = u64::from(output.region.width)
                    .checked_mul(u64::from(output.region.height))
                    .ok_or(MalformedError::IntegerOverflow)?;
                work.charge(region_work, limits)?;
                note_page_write(&mut pages[page_index].1, &output.region)?;
                work.charge(region_work, limits)?;
                pages[page_index].1.pristine = false;
                #[cfg(verus_keep_ghost)]
                proof! {
                    reveal(decode_spec::runtime_pages_valid);
                    assert forall|entry: int| 0 <= entry < pages@.len()
                        implies crate::spec::bitmap::storage_valid(#[trigger] &pages@[entry].1.bitmap) by {
                        if entry != page_index { assert(pages@[entry] == original_pages[entry]); }
                    }
                    assert forall|entry: int| 0 <= entry < original_pages.len()
                        && original_pages[entry].0 != segment.header.page_association
                        implies pages@[entry] == original_pages[entry] by { assert(entry != page_index); }
                }
                return Ok(());
            }
            Err(error) => {
                if best_effort.is_some()
                    && segment.header.data_length.is_some()
                    && is_missing_final_text_oob_error(&error)
                {
                    let w = pages[page_index].1.bitmap.width();
                    let h = pages[page_index].1.bitmap.height();
                    let dp = pages[page_index].1.default_pixel;
                    pages[page_index].1.bitmap = Bitmap::filled(w, h, dp, limits)?;
                    #[cfg(verus_keep_ghost)]
                    proof! {
                        reveal(decode_spec::runtime_pages_valid);
                        assert forall|entry: int| 0 <= entry < pages@.len()
                            implies crate::spec::bitmap::storage_valid(#[trigger] &pages@[entry].1.bitmap) by {
                            if entry != page_index { assert(pages@[entry] == original_pages[entry]); }
                        }
                        assert forall|entry: int| 0 <= entry < original_pages.len()
                            && original_pages[entry].0 != segment.header.page_association
                            implies pages@[entry] == original_pages[entry] by { assert(entry != page_index); }
                    }
                    direct_failed_with = Some(error);
                } else {
                    return Err(error);
                }
            }
        }
    }
    let primary_res = match direct_failed_with {
        Some(err) => Err(err),
        None => decode_text_region(&text_input).map_err(symbol_text_error_into_decode),
    };
    let (output, used_best_effort_retry) = match primary_res {
        Ok(output) => (output, false),
        Err(error)
            if best_effort.is_some()
                && segment.header.data_length.is_some()
                && is_missing_final_text_oob_error(&error) =>
        {
            let retry_input = TextRegionInput {
                payload: segment.payload,
                symbols: available_symbols.codebook(),
                custom_tables: &custom_tables,
                limits,
                allow_missing_final_huffman_oob: true,
                allow_missing_final_arithmetic_oob: true,
            };
            let retried =
                decode_text_region(&retry_input).map_err(symbol_text_error_into_decode)?;
            (retried, true)
        }
        Err(error) => return Err(error),
    };
    if used_best_effort_retry {
        if output.consumed_bytes != segment.payload.len() {
            let trailing = segment
                .payload
                .len()
                .checked_sub(output.consumed_bytes)
                .and_then(|bytes| u64::try_from(bytes).ok())
                .ok_or(MalformedError::IntegerOverflow)?;
            return Err(MalformedError::TrailingData(trailing).into());
        }
        if let Some(best) = best_effort {
            if output.missing_final_huffman_oob || output.missing_final_arithmetic_oob {
                best.push(crate::EmbeddedRecovery {
                    segment: segment.header.number,
                    page: segment.header.page_association,
                    byte_offset: 0,
                    kind: if output.missing_final_huffman_oob {
                        crate::EmbeddedRecoveryKind::MissingFinalHuffmanStripEnd
                    } else {
                        crate::EmbeddedRecoveryKind::MissingFinalArithmeticStripEnd
                    },
                });
            }
        }
    } else {
        validate_text_segment_tail(
            segment,
            output.consumed_bytes,
            output.missing_final_huffman_oob,
            output.missing_final_arithmetic_oob,
            recoveries,
        )?;
    }
    let region_work = u64::from(output.region.width)
        .checked_mul(u64::from(output.region.height))
        .ok_or(MalformedError::IntegerOverflow)?;
    work.charge(region_work, limits)?;
    if matches!(
        segment.header.segment_type,
        SegmentType::IntermediateTextRegion
    ) {
        require_auxiliary_page(segment, pages)?;
        insert_buffer(
            buffers,
            segment.header.number,
            output.region,
            output.bitmap,
            retained,
            limits,
        )?;
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(decode_spec::buffer_insertion_result);
            assert(buffers@.len() == old(buffers)@.len() + 1 && buffers@.last().0 == segment.header.number);
        }
    } else {
        compose_immediate_owned(
            segment,
            pages,
            &output.region,
            output.bitmap,
            false,
            work,
            limits,
        )?;
    }
    Ok(())
}
