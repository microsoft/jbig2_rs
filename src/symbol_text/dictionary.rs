//! Height-class decoding, collective bitmaps and exported dictionary assembly.

use super::bitmap::{
    bitmap_from_packed_bytes, clone_bitmap, crop_bitmap_columns, generic_template_from_u8,
    refinement_template_from_u8,
};
use super::codec::{
    byte_align, decode_checked_symbol_id, new_arithmetic_codec, new_huffman_codec,
    normalized_bounded_arithmetic, validate_bounded_arithmetic_marker,
};
#[cfg(verus_keep_ghost)]
use super::symbol_text_spec;
use super::tables::{
    associate_dictionary_tables, materialize_huffman_table, select_dictionary_tables,
    wrap_custom_tables,
};
use super::text::decode_text_region_body;
use super::{
    check_dimensions, check_symbol_counts, checked_unsigned_delta, enforce_limit,
    parse_symbol_dictionary_header, required_integer, symbol_by_id, symbol_id_code_length,
    ArithmeticDictionaryResult, BitReader, Bitmap, CombinationOperator, DecodeError,
    DictionaryClassState, DictionaryContexts, EntropyInteger, EofbPolicy, GenericArithmeticCall,
    GenericContexts, HuffmanChoiceSet, HuffmanFieldTables, HuffmanTable, IntegerField,
    LimitExceeded, LimitKind, Limits, MalformedError, ReferenceCorner, RefinementContextSnapshot,
    RefinementGeometry, RefinementRequest, ResourceTracker, StandardHuffmanTables, SymbolCodebook,
    SymbolCodec, SymbolDictionaryHeader, SymbolDictionaryInput, SymbolDictionaryOutput,
    SymbolIdRequest, SymbolTextError, TemplateOffset, TextRegionConfig,
};
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures out == symbol_text_spec::dictionary_context_models_match(current, retained),
))]
pub(super) fn dictionary_context_models_match(
    current: &SymbolDictionaryHeader,
    retained: &SymbolDictionaryHeader,
) -> bool {
    if current.config.huffman != retained.config.huffman
        || current.config.refinement_aggregation != retained.config.refinement_aggregation
        || current.config.template != retained.config.template
        || current.config.refinement_template != retained.config.refinement_template
        || current.adaptive_count != retained.adaptive_count
    {
        return false;
    }
    let mut index = 0_usize;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= 4,
            forall|done: int| 0 <= done < index ==>
                current.adaptive@[done] == retained.adaptive@[done],
        decreases 4 - index,
    ))]
    while index < 4 {
        if current.adaptive[index].x != retained.adaptive[index].x
            || current.adaptive[index].y != retained.adaptive[index].y
        {
            return false;
        }
        index += 1;
    }
    index = 0;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            index <= 2,
            forall|done: int| 0 <= done < index ==>
                current.refinement_adaptive@[done] == retained.refinement_adaptive@[done],
        decreases 2 - index,
    ))]
    while index < 2 {
        if current.refinement_adaptive[index].x != retained.refinement_adaptive[index].x
            || current.refinement_adaptive[index].y != retained.refinement_adaptive[index].y
        {
            return false;
        }
        index += 1;
    }
    true
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures out == symbol_text_spec::dictionary_context_validation(header, used_contexts),
))]
pub(super) fn validate_dictionary_contexts(
    header: &SymbolDictionaryHeader,
    used_contexts: Option<&DictionaryContexts>,
) -> Result<(), SymbolTextError> {
    let config = header.config;
    if config.bitmap_context_used {
        let used =
            used_contexts.ok_or(SymbolTextError::InvalidState("missing retained contexts"))?;
        if !config.huffman && !config.refinement_aggregation && used.generic.is_none() {
            return Err(SymbolTextError::InvalidState(
                "missing retained generic contexts",
            ));
        }
        if config.refinement_aggregation && used.refinement.is_none() {
            return Err(SymbolTextError::InvalidState(
                "missing retained refinement contexts",
            ));
        }
        if !dictionary_context_models_match(header, &used.model) {
            return Err(SymbolTextError::InvalidState(
                "incompatible retained dictionary context model",
            ));
        }
    } else if used_contexts.is_some() {
        return Err(SymbolTextError::InvalidState(
            "unexpected retained contexts without the context-used flag",
        ));
    }
    Ok(())
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        symbol_text_spec::codebook_valid(input.imported_symbols),
        header_len <= input.payload@.len(),
        header.adaptive_count <= 4,
        code_length <= 32,
        total_symbols as int == symbol_text_spec::codebook_len(input.imported_symbols) + header.new_symbols as int,
        header.exported_symbols <= total_symbols,
    ensures match out {
        Ok(output) =>
            symbol_text_spec::bitmaps_valid(output.exported_symbols@)
                && output.consumed_bytes <= input.payload@.len(),
        Err(_) => true,
    },
))]
fn decode_symbol_dictionary_body(
    input: &SymbolDictionaryInput<'_>,
    header: SymbolDictionaryHeader,
    header_len: usize,
    total_symbols: u32,
    code_length: u8,
    mmr_scratch: &mut crate::mmr::MmrScratch,
) -> Result<SymbolDictionaryOutput, SymbolTextError> {
    let limits = input.limits;
    let config = header.config;

    validate_dictionary_contexts(&header, input.used_contexts)?;

    let body = input
        .payload
        .get(header_len..)
        .ok_or(MalformedError::IntegerOverflow)?;

    let refinement_adaptive: [(i8, i8); 2] = [
        (
            i8::try_from(header.refinement_adaptive[0].x)
                .map_err(|_| MalformedError::IntegerOverflow)?,
            i8::try_from(header.refinement_adaptive[0].y)
                .map_err(|_| MalformedError::IntegerOverflow)?,
        ),
        (
            i8::try_from(header.refinement_adaptive[1].x)
                .map_err(|_| MalformedError::IntegerOverflow)?,
            i8::try_from(header.refinement_adaptive[1].y)
                .map_err(|_| MalformedError::IntegerOverflow)?,
        ),
    ];

    let (exported_symbols, retained_generic, retained_refinement, consumed_within_body) =
        if config.huffman {
            let (exported, retained_refinement, consumed) = decode_symbol_dictionary_huffman(
                &header,
                input.imported_symbols,
                body,
                total_symbols,
                refinement_adaptive,
                input.custom_tables,
                input.used_contexts,
                limits,
                mmr_scratch,
            )?;
            (exported, None, retained_refinement, consumed)
        } else {
            if !input.custom_tables.is_empty() {
                return Err(SymbolTextError::InvalidTableAssociation(
                    "custom tables on an arithmetic symbol dictionary",
                ));
            }
            let (exported, retained_generic, retained_refinement, consumed) =
                decode_symbol_dictionary_arithmetic(
                    &header,
                    input.imported_symbols,
                    body,
                    code_length,
                    total_symbols,
                    refinement_adaptive,
                    input.used_contexts,
                    limits,
                )?;
            (exported, retained_generic, retained_refinement, consumed)
        };

    let retained_contexts = if config.bitmap_context_retained {
        Some(DictionaryContexts {
            model: header,
            generic: retained_generic,
            refinement: retained_refinement,
        })
    } else {
        None
    };

    let consumed_bytes = header_len
        .checked_add(consumed_within_body)
        .ok_or(MalformedError::IntegerOverflow)?;
    Ok(SymbolDictionaryOutput {
        exported_symbols,
        retained_contexts,
        consumed_bytes,
    })
}

/// Decodes one complete symbol-dictionary segment payload (T.88 6.5, 7.4.2).
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires symbol_text_spec::codebook_valid(input.imported_symbols),
    ensures match out {
        Ok(output) =>
            symbol_text_spec::bitmaps_valid(output.exported_symbols@)
                && output.consumed_bytes <= input.payload@.len(),
        Err(_) => true,
    },
))]
pub(crate) fn decode_symbol_dictionary(
    input: &SymbolDictionaryInput<'_>,
) -> Result<SymbolDictionaryOutput, SymbolTextError> {
    let limits = input.limits;
    let (header, header_len) = parse_symbol_dictionary_header(input.payload, limits)?;
    let imported_count =
        u32::try_from(input.imported_symbols.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let total_symbols = check_symbol_counts(
        imported_count,
        header.new_symbols,
        header.exported_symbols,
        limits,
    )?;
    let code_length = symbol_id_code_length(total_symbols)?;
    #[cfg(verus_keep_ghost)]
    production_segment_symbol_width!(total_symbols, code_length, input, header);
    let mut scratch = crate::mmr::MmrScratch::default();
    decode_symbol_dictionary_body(
        input,
        header,
        header_len,
        total_symbols,
        code_length,
        &mut scratch,
    )
}

/// Decodes one complete symbol-dictionary segment payload reusing `mmr_scratch`.
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires symbol_text_spec::codebook_valid(input.imported_symbols),
    ensures match out {
        Ok(output) =>
            symbol_text_spec::bitmaps_valid(output.exported_symbols@)
                && output.consumed_bytes <= input.payload@.len(),
        Err(_) => true,
    },
))]
pub(crate) fn decode_symbol_dictionary_with_scratch(
    input: &SymbolDictionaryInput<'_>,
    mmr_scratch: &mut crate::mmr::MmrScratch,
) -> Result<SymbolDictionaryOutput, SymbolTextError> {
    let limits = input.limits;
    let (header, header_len) = parse_symbol_dictionary_header(input.payload, limits)?;
    let imported_count =
        u32::try_from(input.imported_symbols.len()).map_err(|_| MalformedError::IntegerOverflow)?;
    let total_symbols = check_symbol_counts(
        imported_count,
        header.new_symbols,
        header.exported_symbols,
        limits,
    )?;
    let id_code_length = symbol_id_code_length(total_symbols)?;
    decode_symbol_dictionary_body(
        input,
        header,
        header_len,
        total_symbols,
        id_code_length,
        mmr_scratch,
    )
}

mod arithmetic;
pub(in crate::symbol_text) mod cycles;
mod exports;
mod huffman;

#[allow(unused_imports)]
pub(super) use arithmetic::{
    decode_dictionary_single_instance_refinement, decode_one_new_symbol,
    decode_symbol_dictionary_arithmetic,
};
#[cfg(any(test, verus_keep_ghost))]
pub(super) use exports::assemble_exported_symbols;
pub(super) use exports::{assemble_owned_exported_symbols, decode_export_runs};
#[allow(unused_imports)]
pub(super) use huffman::{decode_collective_bitmap, decode_symbol_dictionary_huffman};
