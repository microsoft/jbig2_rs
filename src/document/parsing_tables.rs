//! Single-pass container parsing that retains validated `SegmentType::Tables`
//! `HuffmanTable` instances (#288) so decoding never parses custom tables twice.

use super::parsing::{parse_known_segment_data, parse_random_access, read_payload};
use super::{
    allocation_size, build_document_info, enforce_input_work, enforce_segment_limit,
    enforce_stream_limit, enforce_work_limit, inspect_file_header, parse_segment_header,
    ByteReader, DecodeError, DocumentInfo, GlobalSegments, HuffmanTable, Limits, MalformedError,
    Organization, ParsedData, ParsedSegment, SegmentHeader, SegmentType, UnsupportedFeature,
};

#[cfg(verus_keep_ghost)]
use super::document_spec;
#[cfg(verus_keep_ghost)]
use vstd::prelude::*;

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((parsed_data, _table)) =>
            document_spec::known_segment_data_fields(seg_header.segment_type, body@, parsed_data),
        Err(_) => true,
    },
))]
fn parse_segment_data_and_table(
    seg_header: &SegmentHeader,
    body: &[u8],
    limits: &Limits,
) -> Result<(ParsedData, Option<Box<HuffmanTable>>), DecodeError> {
    if matches!(seg_header.segment_type, SegmentType::Tables) {
        let table = match HuffmanTable::from_encoded(body, limits) {
            Ok(table) => Box::new(table),
            Err(error) => return Err(DecodeError::from(error)),
        };
        let parsed_data = ParsedData::Other;
        #[cfg(verus_keep_ghost)]
        proof! {
            reveal(document_spec::known_segment_data_fields);
        }
        return Ok((parsed_data, Some(table)));
    }
    let parsed_data = parse_known_segment_data(seg_header, body, limits)?;
    Ok((parsed_data, None))
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok((parsed, _tables)) => document_spec::sequential_container_fields(
            stream@, parsed@, ordered,
        ),
        Err(_) => true,
    },
))]
#[allow(clippy::type_complexity)]
pub(super) fn collect_sequential_with_tables<'a>(
    stream: &'a [u8],
    limits: &Limits,
    ordered: bool,
) -> Result<(Vec<ParsedSegment<'a>>, Vec<(u32, Box<HuffmanTable>)>), DecodeError> {
    let mut reader = ByteReader::new(stream);
    let mut parsed: Vec<ParsedSegment<'a>> = Vec::new();
    let mut tables: Vec<(u32, Box<HuffmanTable>)> = Vec::new();
    let mut previous_number = None;
    #[cfg(verus_keep_ghost)]
    proof_decl! { let ghost mut windows = Seq::<(int, int, int)>::empty(); }
    #[cfg_attr(verus_keep_ghost, verus_spec(
        invariant
            reader.position <= reader.bytes@.len() && reader.bytes@ == stream@,
            document_spec::sequential_windows(
                stream@, parsed@, windows, reader.position as int, ordered,
            ),
            document_spec::segment_metadata(parsed@),
            match previous_number {
                Some(number) => parsed@.len() > 0 && parsed@.last().header.number == number,
                None => parsed@.len() == 0,
            },
        invariant_except_break
            parsed@.len() > 0 ==> parsed@.last().header.segment_type != SegmentType::EndOfFile,
        ensures
            reader.position == stream@.len(),
            document_spec::sequential_windows(
                stream@, parsed@, windows, reader.position as int, ordered,
            ),
            document_spec::segment_metadata(parsed@),
        decreases reader.bytes@.len() - reader.position,
    ))]
    while reader.remaining() != 0 {
        enforce_segment_limit(parsed.len(), limits)?;
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost header_start = reader.position as int; }
        let header = parse_segment_header(&mut reader, limits)?;
        if let Some(previous) = previous_number {
            if ordered && header.number <= previous {
                return Err(MalformedError::NonIncreasingSegmentNumber {
                    previous,
                    current: header.number,
                }
                .into());
            }
        }
        previous_number = Some(header.number);
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost payload_start = reader.position as int; }
        let payload = read_payload(&mut reader, &header, limits)?;
        let is_end = matches!(header.segment_type, SegmentType::EndOfFile);
        let (data, parsed_table) = parse_segment_data_and_table(&header, payload, limits)?;
        if let Some(table) = parsed_table {
            let requested_bytes = allocation_size::<(u32, Box<HuffmanTable>)>(1)?;
            if tables.try_reserve(1).is_err() {
                return Err(DecodeError::Allocation { requested_bytes });
            }
            tables.push((header.number, table));
        }
        let new_len = parsed
            .len()
            .checked_add(1)
            .ok_or(MalformedError::IntegerOverflow)?;
        let segment_allocation = allocation_size::<ParsedSegment<'_>>(new_len)?;
        if parsed.try_reserve(1).is_err() {
            return Err(DecodeError::Allocation {
                requested_bytes: segment_allocation,
            });
        }
        #[cfg(verus_keep_ghost)]
        proof_decl! { let ghost old_segments = parsed@; }
        parsed.push(ParsedSegment {
            header,
            payload,
            data,
        });
        #[cfg(verus_keep_ghost)]
        production_sequential_window_append!(
            stream,
            parsed,
            old_segments,
            windows,
            header_start,
            payload_start,
            reader,
            ordered
        );
        if is_end {
            if reader.remaining() != 0 {
                return Err(MalformedError::TrailingData(reader.remaining() as u64).into());
            }
            break;
        }
    }
    #[cfg(verus_keep_ghost)]
    production_sequential_complete!(stream, parsed, windows, reader, ordered);
    Ok((parsed, tables))
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(res) =>
            document_spec::embedded_metadata(&res.0)
            && document_spec::document_segment_count(&res.0) as nat == res.1@.len()
            && document_spec::document_pages(&res.0).len()
                == document_spec::page_information_count(res.1@, res.1@.len())
            && document_spec::sequential_container_fields(stream@, res.1@, false),
        Err(_) => true,
    },
))]
#[allow(clippy::type_complexity)]
pub(crate) fn parse_embedded_with_tables<'a>(
    stream: &'a [u8],
    limits: &Limits,
    globals: Option<&GlobalSegments>,
) -> Result<
    (
        DocumentInfo,
        Vec<ParsedSegment<'a>>,
        Vec<(u32, Box<HuffmanTable>)>,
    ),
    DecodeError,
> {
    enforce_stream_limit(stream.len(), limits)?;
    enforce_input_work(stream.len(), limits)?;
    let (parsed, tables) = collect_sequential_with_tables(stream, limits, false)?;
    enforce_work_limit(stream.len(), &parsed, limits)?;
    let info = build_document_info(
        Organization::Sequential,
        None,
        &parsed,
        limits,
        globals,
        true,
    )?;
    Ok((info, parsed, tables))
}

#[cfg_attr(verus_keep_ghost, verus_spec(out =>
    ensures match out {
        Ok(res) =>
            document_spec::standalone_metadata(stream@, &res.0)
            && document_spec::document_segment_count(&res.0) as nat == res.1@.len()
            && document_spec::document_pages(&res.0).len()
                == document_spec::page_information_count(res.1@, res.1@.len()),
        Err(_) => true,
    },
))]
#[allow(clippy::type_complexity)]
pub(crate) fn parse_standalone_with_tables<'a>(
    stream: &'a [u8],
    limits: &Limits,
) -> Result<
    (
        DocumentInfo,
        Vec<ParsedSegment<'a>>,
        Vec<(u32, Box<HuffmanTable>)>,
    ),
    DecodeError,
> {
    enforce_stream_limit(stream.len(), limits)?;
    enforce_input_work(stream.len(), limits)?;
    let fh = inspect_file_header(stream)?;
    if fh.uses_colour_regions() {
        return Err(DecodeError::Unsupported(UnsupportedFeature::Colour));
    }
    let header_length = fh.byte_length();
    if header_length > stream.len() {
        return Err(MalformedError::IntegerOverflow.into());
    }
    let body = &stream[header_length..];
    let (parsed, tables) = match fh.organization() {
        Organization::Sequential => collect_sequential_with_tables(body, limits, true)?,
        Organization::RandomAccess => (parse_random_access(body, limits)?, Vec::new()),
    };
    enforce_work_limit(stream.len(), &parsed, limits)?;
    let info = build_document_info(
        fh.organization(),
        fh.page_count(),
        &parsed,
        limits,
        None,
        false,
    )?;
    Ok((info, parsed, tables))
}
