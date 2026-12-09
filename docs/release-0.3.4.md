# jbig2-decoder 0.3.4

Published on [crates.io](https://crates.io/crates/jbig2-decoder/0.3.4) and as
GitHub Release [`v0.3.4`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.4)
from `release/0.3`.

`jbig2-decoder` 0.3.4 is a production-ready maintenance release on the 0.3
line. It packages six Verus-verified PDFium acceptance, limit, and performance
improvements (#284–#289, PRs #290 and #291) while leaving all
`EmbeddedPolicy::Strict` and standalone normative validators, reviewed ITU-T
T.88 specifications and proofs (`specs/*`, `proofs/*`), zero `unsafe` code,
Rust 1.88.0 MSRV, and zero runtime dependencies unchanged.

## Changes from 0.3.3

- **#284 (`EmbeddedPolicy::BestEffort` parity with standalone `Compatibility`):**
  Bridges `UnreferencedReservedType1`, `ReservedRegionBit4`,
  `ZeroAssociatedEndOfPage` (both page streams and `JBIG2Globals`),
  `ClosedPageEndOfPage`, and lazy retry-on-error for
  `MissingFinalHuffmanStripEnd` / `MissingFinalArithmeticStripEnd` into
  `EmbeddedPolicy::BestEffort` while preserving fast direct-to-page text
  rendering on clean streams.
- **#285 (`EmbeddedRecoveryKind::UnusedSymbolDictionaryAggregationFlags`):**
  Under `EmbeddedPolicy::BestEffort`, clears unused `SDHUFFAGGINST | SDRTEMPLATE`
  (`0x1080`) flags on non-refinement `SymbolDictionary` segments
  (`SDREFAGG == 0`, upper reserved bits clear) and drops the trailing unused
  custom `Tables` reference when `SDHUFF == 1 && SDHUFFAGGINST == 1` (in both
  page streams and globals).
- **#286 (Four approved Hayro `lenient_*` `BestEffort` recoveries):**
  Under `EmbeddedPolicy::BestEffort`, recovers unknown-length
  `IntermediateGenericRegion` (`type = 36`) with complete terminator, clamps
  out-of-range halftone gray pattern indices to `pattern_count - 1`, allows
  mid-raster `UnexpectedEof` in MMR generic regions (`row > 0 || x > 0`,
  leaving remaining rows white while keeping 0-byte payloads rejected), and
  omits unreferenced unknown necessary `Extension` (`type = 62`, bit 31 set)
  segments — keeping `Strict` mode and all four out-of-scope rejections
  unchanged.
- **#287 (`fast_t3.rs` performance):** Eliminates the 2 KiB stack context copy
  and writeback in `src/generic_region/fast_t3.rs`, outlines
  `decode_t3_noskip` (`#[inline(never)]`), and unrolls the 8-bit inner byte
  loop.
- **#288 (Huffman and MMR performance):** Single-pass `SegmentType::Tables`
  parsing without per-table `Box` allocations, zero-clone line ownership
  transfer in `HuffmanTable::from_encoded`, skipping 512 B heap LUT allocation
  for `< 16`-line custom tables, and inline `[u32; 512]` stack transition
  buffers in MMR for narrow widths (`<= 510`).
- **#289 (Collective Huffman height-class strip width limit):** Decouples
  T.88 6.5.9 pure-Huffman collective height-class strip width from individual
  `Limits::max_width` (up to `min(u32::MAX, max_width * max_symbols)`) while
  preserving individual symbol `max_width`, `max_height`,
  `max_pixels_per_page`, `max_decoder_managed_memory_bytes`, and
  `max_cumulative_decoded_bitmap_bytes` in both `Strict` and `BestEffort`
  modes.

## Verification and scope summary

- **Whole-crate Verus on `v0.3.4`:** `1,972` verified obligations (`0` errors),
  `887` directly verified production functions, `20` unchanged reviewed
  standard-library/callback/formatting limitations, zero `unsafe` code, and
  zero runtime-proof divergences.
- **Runtime coverage:** `93.96%` lines / `88.36%` regions / `86.46%` branches
  on pinned LLVM coverage (`baseline_nonregression_passed`).
- **Contract sensitivity & distribution:** All `65` semantic groups (`510`
  compiling strong/weaker contrasts) balanced across 16 CI shards under the
  unchanged `1,050`-second guard, native contract mutations, and multi-platform
  MSRV/stable archive & fresh-consumer distribution checks passed.

See [release validation](publication-readiness.md) for full release-line
receipts and [verification limitations](verifier-limitations.md) for explicit
trust boundaries.
