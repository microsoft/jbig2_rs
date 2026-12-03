# jbig2-decoder 0.3.2

Published on [crates.io](https://crates.io/crates/jbig2-decoder/0.3.2) and as
GitHub Release [`v0.3.2`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.2)
from `release/0.3`.

`jbig2-decoder` 0.3.2 is a production-ready performance maintenance release on
the 0.3 line. It backports five Verus-verified x86_64 PDFium performance
optimizations from `main` (#270–#274, PRs #275 and #276) while preserving zero
`unsafe` code, zero public API changes, Rust 1.88.0 MSRV, and zero runtime
dependencies.

## Changes from 0.3.1

- **#270 (MMR prefix LUTs):** Add a 7-bit mode LUT and 2-level 9-bit /
  4-leading-zero run-length LUTs in private leaf submodules under
  `src/mmr/luts.rs` behind verified `#[inline(always)]` accessors (`-11.6%` on
  `F01_200_TT9.jb2`).
- **#271 (MQ arithmetic & Template 3 fast loop):** Add packed LPS/QE
  renormalization tables (`src/arithmetic/lps_tables.rs`), inline MPS/LPS and
  conditional-exchange renormalization with 1-byte non-`0xFF` `byte_in` refill
  (`src/arithmetic/fast.rs`), and a specialized Template 3 no-skip packed-byte
  decoder (`src/generic_region/fast_t3.rs`) (`-9.2%` on `F01_200_TT10.jb2`,
  `-19.3%` to `-21.6%` across Generic T0–T3).
- **#272 (Zero-slicing halftone):** Add `CollectivePatternDictionary` and
  collective halftone rendering (`src/halftone/planes.rs`,
  `src/halftone/render.rs`, `src/halftone/resources.rs`), keeping halftone
  patterns in their contiguous collective bitmap without per-pattern slicing
  (`4.18x`–`4.95x` faster on 700/1024-pattern halftone workloads).
- **#273 (Huffman 8-bit LUTs, hoisted loops & fast `u32` glyph blitting):**
  Add compile-time 256-entry 8-bit prefix LUTs for all 15 T.88 Annex B tables
  A–O (`src/huffman/standard_luts.rs`), `1..=8`-bit prefix LUT attachment for
  short custom/symbol-ID tables (`src/huffman/lookup.rs`), `#[inline(always)]`
  fast decoding paths (`src/huffman/decoding.rs`), hoisted pure-Huffman symbol
  dictionary decoding with `&mut MmrScratch` reuse
  (`src/symbol_text/dictionary/huffman.rs`), and fast `u32` shift-and-OR/XOR
  narrow glyph row blitting (`src/bitmap/fast_compose.rs`).
- **#274 (Direct-to-page text, O(1) swap & zero-reparse `BestEffort`):**
  Add direct-to-page pure-Huffman text decoding (`decode_text_region_into`),
  O(1) pristine full-page bitmap swap (`compose_immediate_owned`), and
  zero-reparse `EmbeddedPolicy::BestEffort` (`prepare_for_decode` +
  `decode_embedded_parsed`, eliminating the `BestEffort` reparse penalty).

## Verification and scope summary

- **Whole-crate Verus on `v0.3.2`:** `1,871` verified obligations (`0` errors),
  `829` directly verified production functions, `20` unchanged reviewed
  standard-library/callback/formatting limitations, zero `unsafe` code, and
  zero runtime-proof divergences.
- **Runtime coverage:** `93.90%` lines / `88.39%` regions / `87.07%` branches
  on pinned LLVM coverage (`baseline_nonregression_passed`).
- **Contract sensitivity & distribution:** All `65` semantic groups (`510`
  compiling strong/weaker contrasts) balanced across 16 CI shards under the
  unchanged `1,050`-second guard, native mutations, and multi-platform
  MSRV/stable archive & fresh-consumer distribution checks passed.

See [release validation](publication-readiness.md) for full release-line
receipts and [verification limitations](verifier-limitations.md) for explicit
trust boundaries.
