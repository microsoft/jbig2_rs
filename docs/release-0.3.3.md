# jbig2-decoder 0.3.3

Published on [crates.io](https://crates.io/crates/jbig2-decoder/0.3.3) and as
GitHub Release [`v0.3.3`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.3)
from `release/0.3`.

`jbig2-decoder` 0.3.3 is a production-ready maintenance release on the 0.3
line. It adds three Verus-verified `EmbeddedPolicy::BestEffort` recoveries
identified by the Edge PDF test suite (#278–#280, PRs #281 and #282) while
leaving all `EmbeddedPolicy::Strict` and standalone validators, ITU-T T.88
normative proofs, zero `unsafe` code, Rust 1.88.0 MSRV, and zero runtime
dependencies unchanged.

## Changes from 0.3.2

- **#278 (`EmbeddedRecoveryKind::RetentionFlags`):** Add
  `Decoder::parse_globals_with_policy` and
  `DecoderContext::parse_globals_with_policy`, and normalize missing advisory
  `retain_this_segment` / `retain_referred_segment` bits across local and
  global references (both short and long header forms) under
  `EmbeddedPolicy::BestEffort`, with a Verus-verified `retention_bit_location`
  bounds/mask proof (`src/document/embedded_recoveries.rs`). Strict
  `parse_globals` and `validate_retention` remain untouched.
- **#279 (`EmbeddedRecoveryKind::EndOfStripeExclusiveRow`):** Normalize
  exclusive (1-based) `EndOfStripe` rows (`row -> row - 1`) and omit leading
  no-op `EndOfStripe(0)` segments exclusively on known-height striped pages
  when no preceding region modified row `>= row` and a subsequent intersecting
  region starts at `y == row` (`src/document/embedded_stripes.rs`).
  Unknown-height (`0xFFFFFFFF`) pages and overlapping stripes remain strictly
  rejected.
- **#280 (`EmbeddedRecoveryKind::PrePageResourceAssociation`):** Re-associate
  non-drawing resource segments (`SymbolDictionary`, `PatternDictionary`,
  `Tables`) appearing before their page's `PageInformation` segment to page 0
  (supporting both 1-byte and 4-byte `page_association` fields) only when
  `PageInformation(P)` follows later in the stream
  (`src/document/embedded_recoveries.rs`). Missing `PageInformation` and
  pre-page drawing segments remain strictly rejected.

## Verification and scope summary

- **Whole-crate Verus on `v0.3.3`:** `1,910` verified obligations (`0` errors),
  `843` directly verified production functions, `20` unchanged reviewed
  standard-library/callback/formatting limitations, zero `unsafe` code, and
  zero runtime-proof divergences.
- **Runtime coverage:** `93.78%` lines / `88.24%` regions / `86.51%` branches
  on pinned LLVM coverage (`baseline_nonregression_passed`).
- **Contract sensitivity & distribution:** All `65` semantic groups (`510`
  compiling strong/weaker contrasts) balanced across 16 CI shards under the
  unchanged `1,050`-second guard, native mutations, and multi-platform
  MSRV/stable archive & fresh-consumer distribution checks passed.

See [release validation](publication-readiness.md) for full release-line
receipts and [verification limitations](verifier-limitations.md) for explicit
trust boundaries.
