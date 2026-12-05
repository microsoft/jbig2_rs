//! Huffman implementation.

use super::super::HuffmanCodec;
#[cfg(verus_keep_ghost)]
use super::*;
#[cfg(not(verus_keep_ghost))]
use super::{
    assemble_owned_exported_symbols, associate_dictionary_tables, bitmap_from_packed_bytes,
    byte_align, crop_bitmap_columns, decode_export_runs, decode_one_new_symbol,
    materialize_huffman_table, new_huffman_codec, refinement_template_from_u8, required_integer,
    select_dictionary_tables, symbol_id_code_length, wrap_custom_tables, BitReader, Bitmap,
    DecodeError, DictionaryClassState, DictionaryContexts, EntropyInteger, EofbPolicy,
    HuffmanChoiceSet, HuffmanFieldTables, HuffmanTable, IntegerField, Limits, MalformedError,
    RefinementContextSnapshot, ResourceTracker, StandardHuffmanTables, SymbolCodebook, SymbolCodec,
    SymbolDictionaryHeader, SymbolTextError,
};
use crate::huffman::HuffmanValue;
use crate::mmr::{decode_mmr_reused, MmrScratch};

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires crate::huffman::huffman_spec::reader_valid(old(reader)),
    ensures
        crate::huffman::huffman_spec::reader_valid(final(reader)),
        final(reader).bytes@ == old(reader).bytes@,
        match out {
            Ok(bitmap) =>
                crate::spec::bitmap::storage_valid(&bitmap)
                    && bitmap.width == width
                    && bitmap.height == height,
            Err(_) => true,
        },
))]
pub(in crate::symbol_text) fn decode_collective_bitmap(
    reader: &mut BitReader<'_>,
    bitmap_size: u32,
    width: u32,
    height: u32,
    limits: &Limits,
    mmr_scratch: &mut MmrScratch,
) -> Result<Bitmap, SymbolTextError> {
    byte_align(reader)?;
    let byte_offset = reader
        .bit_position
        .checked_div(8)
        .ok_or(MalformedError::IntegerOverflow)?;
    let length = if bitmap_size == 0 {
        (u64::from(width)
            .checked_add(7)
            .ok_or(MalformedError::IntegerOverflow)?
            / 8)
        .checked_mul(u64::from(height))
        .ok_or(MalformedError::IntegerOverflow)?
    } else {
        u64::from(bitmap_size)
    };
    let length_usize = usize::try_from(length).map_err(|_| MalformedError::IntegerOverflow)?;
    let end = byte_offset
        .checked_add(length_usize)
        .ok_or(MalformedError::IntegerOverflow)?;
    let remaining = if byte_offset <= reader.bytes.len() {
        reader.bytes.len() - byte_offset
    } else {
        0
    };
    let source = reader
        .bytes
        .get(byte_offset..end)
        .ok_or(MalformedError::UnexpectedEof {
            offset: u64::try_from(byte_offset).map_err(|_| MalformedError::IntegerOverflow)?,
            needed: length,
            remaining: u64::try_from(remaining).map_err(|_| MalformedError::IntegerOverflow)?,
        })?;
    let bitmap = if bitmap_size == 0 {
        bitmap_from_packed_bytes(width, height, source, limits)?
    } else {
        decode_mmr_reused(
            source,
            width,
            height,
            limits,
            EofbPolicy::Optional,
            mmr_scratch,
        )?
    };
    reader.bit_position = end.checked_mul(8).ok_or(MalformedError::IntegerOverflow)?;
    Ok(bitmap)
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        symbol_text_spec::codebook_valid(imported),
        header.adaptive_count <= 4,
        total_symbols as nat
            == symbol_text_spec::codebook_len(imported) + header.new_symbols as nat,
    ensures match out {
        Ok((exported, _, consumed)) =>
            symbol_text_spec::bitmaps_valid(exported@)
                && consumed == body@.len(),
        Err(_) => true,
    },
))]
pub(in crate::symbol_text) fn decode_symbol_dictionary_huffman(
    header: &SymbolDictionaryHeader,
    imported: SymbolCodebook<'_>,
    body: &[u8],
    total_symbols: u32,
    refinement_adaptive: [(i8, i8); 2],
    custom_tables: &[&HuffmanTable],
    used_contexts: Option<&DictionaryContexts>,
    limits: &Limits,
    mmr_scratch: &mut MmrScratch,
) -> Result<(Vec<Bitmap>, Option<RefinementContextSnapshot>, usize), SymbolTextError> {
    let config = header.config;
    // T.88 6.5.8.2.3: implicit fixed-width IDs, constant for this dictionary.
    let code_length = symbol_id_code_length(total_symbols)?.max(1);
    let custom_wrapped = wrap_custom_tables(custom_tables)?;
    let bindings = associate_dictionary_tables(&config, &custom_wrapped)?;
    let choices = select_dictionary_tables(&config, &bindings)?;
    let tables = materialize_huffman_tables!(HuffmanChoiceSet::Dictionary(choices), limits)?;
    let refinement_template = config.refinement_aggregation.then(|| {
        #[cfg(verus_keep_ghost)]
        ensures(|out: crate::generic_region::RefinementTemplate| {
            equal(
                out,
                if config.refinement_template == 0 {
                    crate::generic_region::RefinementTemplate::Template0
                } else {
                    crate::generic_region::RefinementTemplate::Template1
                },
            )
        });
        refinement_template_from_u8(config.refinement_template)
    });
    if !config.refinement_aggregation {
        let mut huffman = new_huffman_codec(body, tables, 0, None, limits)?;
        return decode_symbol_dictionary_huffman_pure(
            header,
            imported,
            body,
            total_symbols,
            &mut huffman,
            limits,
            mmr_scratch,
        );
    }
    let mut codec = SymbolCodec::Huffman(new_huffman_codec(
        body,
        tables,
        0,
        refinement_template,
        limits,
    )?);
    #[cfg(verus_keep_ghost)]
    production_huffman_segment_setup!(
        codec,
        body,
        0,
        config.refinement_aggregation,
        config.refinement_template
    );
    if let Some(used) = used_contexts.and_then(|used| used.refinement.as_ref()) {
        let SymbolCodec::Huffman(huffman) = &mut codec else {
            return Err(SymbolTextError::InvalidState(
                "Huffman dictionary has non-Huffman state",
            ));
        };
        let contexts = huffman
            .refinement
            .as_mut()
            .ok_or(SymbolTextError::InvalidState(
                "missing Huffman refinement contexts",
            ))?;
        contexts.restore(used, limits)?;
    }
    let mut resources = ResourceTracker {
        work_units: 0,
        decoded_bitmap_bytes: 0,
    };

    let new_symbol_capacity =
        usize::try_from(header.new_symbols).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut new_symbols: Vec<Bitmap> = Vec::new();
    new_symbols
        .try_reserve(new_symbol_capacity)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: u64::from(header.new_symbols),
        })?;

    let mut class_state = DictionaryClassState::new(header.new_symbols, limits)?;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            new_symbols@.len() <= header.new_symbols as nat,
            new_symbol_capacity == header.new_symbols as nat,
            class_state.decoded_symbols as nat == new_symbols@.len(),
            class_state.declared_new_symbols == header.new_symbols,
            !class_state.class_open,
            header.adaptive_count <= 4,
            symbol_text_spec::dictionary_state_valid(&class_state),
            symbol_text_spec::codebook_valid(imported),
            symbol_text_spec::bitmaps_valid(new_symbols@),
            symbol_text_spec::codec_valid(&codec),
            symbol_text_spec::work_units(&resources) <= limits.max_work_units,
        decreases limits.max_work_units - symbol_text_spec::work_units(&resources),
    ))]
    while u32::try_from(new_symbols.len()).map_err(|_| MalformedError::IntegerOverflow)?
        < header.new_symbols
    {
        #[cfg_attr(not(verus_keep_ghost), allow(unused_variables))]
        let class_start_work = resources.work_units;
        let height_delta = required_integer(&mut codec, IntegerField::HeightDelta)?;
        let _height = class_state.begin_height_class(height_delta, limits, &mut resources)?;

        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                new_symbols@.len() <= header.new_symbols as nat,
                new_symbol_capacity == header.new_symbols as nat,
                class_state.decoded_symbols as nat == new_symbols@.len(),
                class_state.declared_new_symbols == header.new_symbols,
                class_state.class_open,
                header.adaptive_count <= 4,
                symbol_text_spec::dictionary_state_valid(&class_state),
                symbol_text_spec::codebook_valid(imported),
                symbol_text_spec::bitmaps_valid(new_symbols@),
                symbol_text_spec::codec_valid(&codec),
                symbol_text_spec::work_units(&resources) <= limits.max_work_units,
                resources.work_units > class_start_work,
            decreases limits.max_work_units - symbol_text_spec::work_units(&resources),
        ))]
        while let EntropyInteger::Value(width_delta) =
            codec.decode_integer(IntegerField::WidthDelta)?
        {
            let (width, height) =
                class_state.add_individual_symbol(width_delta, limits, &mut resources)?;
            let instances = required_integer(&mut codec, IntegerField::AggregationInstances)?;
            let instances = u32::try_from(instances)
                .map_err(|_| SymbolTextError::InvalidEntropyValue("aggregation instances"))?;
            let bitmap = decode_one_new_symbol(
                header,
                &mut codec,
                imported,
                &new_symbols,
                &mut None,
                &mut 0,
                Some(instances),
                width,
                height,
                code_length,
                refinement_adaptive,
                limits,
                &mut resources,
            )?;
            if new_symbols.len() >= new_symbol_capacity {
                return Err(SymbolTextError::InvalidCount("too many new symbols"));
            }
            new_symbols.push(bitmap);
        }
        class_state.finish_height_class()?;
    }
    class_state.finish()?;

    let exported = decode_export_runs(
        &mut codec,
        total_symbols,
        header.exported_symbols,
        limits,
        &mut resources,
    )?;

    let consumed_within_body = codec
        .huffman_mut()?
        .reader
        .bit_position
        .checked_add(7)
        .ok_or(MalformedError::IntegerOverflow)?
        / 8;
    if consumed_within_body != body.len() {
        return Err(SymbolTextError::InvalidState(
            "Huffman symbol dictionary did not exactly consume its segment data",
        ));
    }

    let SymbolCodec::Huffman(huffman) = &codec else {
        return Err(SymbolTextError::InvalidState(
            "Huffman dictionary has non-Huffman state",
        ));
    };
    let retained_refinement = match huffman.refinement.as_ref() {
        Some(contexts) => Some(contexts.try_snapshot(limits)?),
        None => None,
    };
    let exported_symbols =
        assemble_owned_exported_symbols(imported, new_symbols, &exported, limits)?;
    Ok((exported_symbols, retained_refinement, consumed_within_body))
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures
        out.max_width >= limits.max_width,
        out.max_height == limits.max_height,
        out.max_pixels_per_page == limits.max_pixels_per_page,
        out.max_decoder_managed_memory_bytes == limits.max_decoder_managed_memory_bytes,
        out.max_stream_bytes == limits.max_stream_bytes,
        out.max_pages == limits.max_pages,
        out.max_segments == limits.max_segments,
        out.max_symbols == limits.max_symbols,
        out.max_references_per_segment == limits.max_references_per_segment,
        out.max_total_references == limits.max_total_references,
        out.max_reference_graph_depth == limits.max_reference_graph_depth,
        out.max_nesting_depth == limits.max_nesting_depth,
        out.max_work_units == limits.max_work_units,
        out.max_cumulative_decoded_bitmap_bytes == limits.max_cumulative_decoded_bitmap_bytes,
        out.max_retained_state_bytes == limits.max_retained_state_bytes,
))]
fn collective_strip_limits(limits: &Limits) -> Limits {
    let product = u64::from(limits.max_width).saturating_mul(u64::from(limits.max_symbols));
    let collective_max_width = if product > u64::from(u32::MAX) {
        u32::MAX
    } else {
        #[allow(clippy::cast_possible_truncation)]
        let narrowed = product as u32;
        if narrowed > limits.max_width {
            narrowed
        } else {
            limits.max_width
        }
    };
    Limits {
        max_width: collective_max_width,
        ..*limits
    }
}

#[allow(clippy::too_many_arguments, clippy::too_many_lines)]
#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    requires
        symbol_text_spec::codebook_valid(imported),
        crate::huffman::huffman_spec::reader_valid(&old(huffman).reader),
        old(huffman).reader.bytes@ == body@,
        total_symbols as nat
            == symbol_text_spec::codebook_len(imported) + header.new_symbols as nat,
    ensures match out {
        Ok((exported, _, consumed)) =>
            symbol_text_spec::bitmaps_valid(exported@)
                && consumed == body@.len(),
        Err(_) => true,
    },
))]
fn decode_symbol_dictionary_huffman_pure(
    header: &SymbolDictionaryHeader,
    imported: SymbolCodebook<'_>,
    body: &[u8],
    total_symbols: u32,
    huffman: &mut HuffmanCodec<'_>,
    limits: &Limits,
    mmr_scratch: &mut MmrScratch,
) -> Result<(Vec<Bitmap>, Option<RefinementContextSnapshot>, usize), SymbolTextError> {
    let height_delta_table = huffman.tables.table_for(IntegerField::HeightDelta).ok_or(
        SymbolTextError::InvalidTableAssociation("no Huffman table bound for field"),
    )?;
    let width_delta_table = huffman.tables.table_for(IntegerField::WidthDelta).ok_or(
        SymbolTextError::InvalidTableAssociation("no Huffman table bound for field"),
    )?;
    let bitmap_size_table = huffman
        .tables
        .table_for(IntegerField::DictionaryBitmapSize)
        .ok_or(SymbolTextError::InvalidTableAssociation(
            "no Huffman table bound for field",
        ))?;
    let export_run_table = huffman.tables.table_for(IntegerField::ExportRun).ok_or(
        SymbolTextError::InvalidTableAssociation("no Huffman table bound for field"),
    )?;
    let reader = &mut huffman.reader;

    let mut resources = ResourceTracker {
        work_units: 0,
        decoded_bitmap_bytes: 0,
    };
    let new_symbol_capacity =
        usize::try_from(header.new_symbols).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut new_symbols: Vec<Bitmap> = Vec::new();
    new_symbols
        .try_reserve(new_symbol_capacity)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: u64::from(header.new_symbols),
        })?;
    let mut class_state = DictionaryClassState::new(header.new_symbols, limits)?;
    let collective_limits = collective_strip_limits(limits);

    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            new_symbols@.len() <= header.new_symbols as nat,
            new_symbol_capacity == header.new_symbols as nat,
            class_state.decoded_symbols as nat == new_symbols@.len(),
            class_state.declared_new_symbols == header.new_symbols,
            !class_state.class_open,
            symbol_text_spec::dictionary_state_valid(&class_state),
            symbol_text_spec::codebook_valid(imported),
            symbol_text_spec::bitmaps_valid(new_symbols@),
            crate::huffman::huffman_spec::reader_valid(reader),
            reader.bytes@ == body@,
            collective_limits.max_work_units == limits.max_work_units,
            symbol_text_spec::work_units(&resources) <= limits.max_work_units,
        decreases limits.max_work_units - symbol_text_spec::work_units(&resources),
    ))]
    while u32::try_from(new_symbols.len()).map_err(|_| MalformedError::IntegerOverflow)?
        < header.new_symbols
    {
        #[cfg_attr(not(verus_keep_ghost), allow(unused_variables))]
        let class_start_work = resources.work_units;
        let height_delta = match height_delta_table.decode(reader)? {
            HuffmanValue::Integer(value) => i64::from(value),
            HuffmanValue::OutOfBand => {
                return Err(SymbolTextError::UnexpectedOutOfBand(
                    "required integer field",
                ));
            }
        };
        let height = class_state.begin_height_class(height_delta, limits, &mut resources)?;

        let mut widths: Vec<u32> = Vec::new();
        let decoded_count =
            u32::try_from(new_symbols.len()).map_err(|_| MalformedError::IntegerOverflow)?;
        let remaining = header
            .new_symbols
            .checked_sub(decoded_count)
            .and_then(|count| usize::try_from(count).ok())
            .ok_or(MalformedError::IntegerOverflow)?;
        let requested_width_bytes = remaining
            .checked_mul(core::mem::size_of::<u32>())
            .and_then(|bytes| u64::try_from(bytes).ok())
            .ok_or(MalformedError::IntegerOverflow)?;
        widths
            .try_reserve(remaining)
            .map_err(|_| DecodeError::Allocation {
                requested_bytes: requested_width_bytes,
            })?;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant
                widths@.len() <= remaining,
                new_symbols@.len() + widths@.len()
                    == class_state.decoded_symbols as nat,
                class_state.declared_new_symbols == header.new_symbols,
                class_state.decoded_symbols <= class_state.declared_new_symbols,
                class_state.class_open,
                symbol_text_spec::dictionary_state_valid(&class_state),
                collective_limits.max_work_units == limits.max_work_units,
                symbol_text_spec::work_units(&resources) <= limits.max_work_units,
                resources.work_units > class_start_work,
                crate::huffman::huffman_spec::reader_valid(reader),
                reader.bytes@ == body@,
            decreases limits.max_work_units - symbol_text_spec::work_units(&resources),
        ))]
        while let HuffmanValue::Integer(width_delta) = width_delta_table.decode(reader)? {
            let (width, _) = class_state.add_symbol(
                i64::from(width_delta),
                &collective_limits,
                &mut resources,
            )?;
            if width > limits.max_width {
                return Err(SymbolTextError::InvalidDimensions);
            }
            if widths.len() >= remaining {
                return Err(SymbolTextError::InvalidCount("too many new symbols"));
            }
            widths.push(width);
        }
        let mut total_width = 0_u32;
        let mut width_index = 0_usize;
        #[cfg_attr(verus_keep_ghost, verus_spec(
            invariant width_index <= widths@.len(),
            decreases widths@.len() - width_index,
        ))]
        while width_index < widths.len() {
            total_width = total_width
                .checked_add(widths[width_index])
                .ok_or(MalformedError::IntegerOverflow)?;
            width_index += 1;
        }
        let bitmap_size = match bitmap_size_table.decode(reader)? {
            HuffmanValue::Integer(raw) => u32::try_from(raw)
                .map_err(|_| SymbolTextError::InvalidEntropyValue("bitmap size"))?,
            HuffmanValue::OutOfBand => {
                return Err(SymbolTextError::UnexpectedOutOfBand(
                    "collective bitmap size",
                ));
            }
        };
        let collective = decode_collective_bitmap(
            reader,
            bitmap_size,
            total_width,
            height,
            &collective_limits,
            mmr_scratch,
        )?;
        resources.charge_bitmap(total_width, height, &collective_limits)?;

        if widths.len() == 1 {
            if new_symbols.len() >= new_symbol_capacity {
                return Err(SymbolTextError::InvalidCount("too many new symbols"));
            }
            new_symbols.push(collective);
        } else {
            let mut x_start = 0_u32;
            #[cfg_attr(not(verus_keep_ghost), allow(unused_variables))]
            let symbols_before = new_symbols.len();
            let mut crop_index = 0_usize;
            #[cfg_attr(verus_keep_ghost, verus_spec(
                invariant
                    crop_index <= widths@.len(),
                    new_symbols@.len() == symbols_before + crop_index,
                    symbol_text_spec::bitmaps_valid(new_symbols@),
                    crate::spec::bitmap::storage_valid(&collective),
                decreases widths@.len() - crop_index,
            ))]
            while crop_index < widths.len() {
                let width = widths[crop_index];
                let cropped = crop_bitmap_columns(&collective, x_start, width, limits)?;
                if new_symbols.len() >= new_symbol_capacity {
                    return Err(SymbolTextError::InvalidCount("too many new symbols"));
                }
                new_symbols.push(cropped);
                x_start = x_start
                    .checked_add(width)
                    .ok_or(MalformedError::IntegerOverflow)?;
                crop_index += 1;
            }
        }
        class_state.finish_height_class()?;
    }
    class_state.finish()?;

    // Decode export runs directly via hoisted `export_run_table`.
    let exported_usize =
        usize::try_from(header.exported_symbols).map_err(|_| MalformedError::IntegerOverflow)?;
    let mut exported: Vec<u32> = Vec::new();
    exported
        .try_reserve(exported_usize)
        .map_err(|_| DecodeError::Allocation {
            requested_bytes: u64::from(header.exported_symbols)
                .saturating_mul(core::mem::size_of::<u32>() as u64),
        })?;
    let mut export_flag = false;
    let mut seen = 0_u32;
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            seen <= total_symbols,
            exported@.len() <= header.exported_symbols as nat,
            forall|k: int| 0 <= k < exported@.len() ==> (exported@[k] as nat) < total_symbols as nat,
            crate::huffman::huffman_spec::reader_valid(reader),
            reader.bytes@ == body@,
            symbol_text_spec::work_units(&resources) <= limits.max_work_units,
        decreases limits.max_work_units - symbol_text_spec::work_units(&resources),
    ))]
    while seen < total_symbols {
        resources.charge_work(1, limits)?;
        let run = match export_run_table.decode(reader)? {
            HuffmanValue::Integer(raw) => u32::try_from(raw)
                .map_err(|_| SymbolTextError::InvalidEntropyValue("export run length"))?,
            HuffmanValue::OutOfBand => {
                return Err(SymbolTextError::UnexpectedOutOfBand("export run length"));
            }
        };
        let next_seen = seen.checked_add(run).ok_or(SymbolTextError::InvalidCount(
            "export run exceeds total symbols",
        ))?;
        if next_seen > total_symbols {
            return Err(SymbolTextError::InvalidCount(
                "export run exceeds total symbols",
            ));
        }
        if export_flag {
            let new_exported = u32::try_from(exported.len())
                .map_err(|_| MalformedError::IntegerOverflow)?
                .checked_add(run)
                .ok_or(SymbolTextError::InvalidCount(
                    "exported symbol count exceeds declared count",
                ))?;
            if new_exported > header.exported_symbols {
                return Err(SymbolTextError::InvalidCount(
                    "exported symbol count exceeds declared count",
                ));
            }
            let mut r = 0_u32;
            #[cfg_attr(verus_keep_ghost, verus_spec(
                invariant
                    r <= run,
                    seen as nat + run as nat <= total_symbols as nat,
                    exported@.len() + (run - r) as nat <= header.exported_symbols as nat,
                    forall|k: int| 0 <= k < exported@.len() ==>
                        (exported@[k] as nat) < total_symbols as nat,
                decreases run - r,
            ))]
            while r < run {
                exported.push(seen + r);
                r += 1;
            }
        }
        seen = next_seen;
        export_flag = !export_flag;
    }
    if exported.len() != exported_usize {
        return Err(SymbolTextError::InvalidCount(
            "exported symbol count mismatch",
        ));
    }

    let consumed_within_body = reader
        .bit_position
        .checked_add(7)
        .ok_or(MalformedError::IntegerOverflow)?
        / 8;
    if consumed_within_body != body.len() {
        return Err(SymbolTextError::InvalidState(
            "Huffman symbol dictionary did not exactly consume its segment data",
        ));
    }
    let exported_symbols =
        assemble_owned_exported_symbols(imported, new_symbols, &exported, limits)?;
    Ok((exported_symbols, None, consumed_within_body))
}
