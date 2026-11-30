# jbig2-decoder 0.3.1

Published on [crates.io](https://crates.io/crates/jbig2-decoder/0.3.1) and as
GitHub Release [`v0.3.1`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.1)
from `release/0.3`.

`jbig2-decoder` 0.3.1 is a production-ready performance maintenance release on
the 0.3 line. It packages eight Verus-verified decoder optimizations validated
against PDFium workloads while preserving zero `unsafe` code, zero public API
changes, Rust 1.88.0 MSRV, and zero runtime dependencies.

## Changes from 0.3.0

- **#247:** Pack `ArithmeticContext` to 1 byte (`packed < 94`) with 128-entry
  `QE_PACKED_VALS` / `NEXT_MPS_PACKED` lookup tables and remove redundant
  probability-state re-validation in `decode_generic_on_into`.
- **#248 & #254:** Single-shot `leading_zeros()` renormalization via `vstd`
  bit-specification axioms and 3-register cached MQ arithmetic fast paths
  (including cached integer and IAID loops).
- **#249 & #250:** Safe `split_at_mut` direct packed-byte generic and
  refinement decoders with 8-pixel MPS/LTP skip fast paths.
- **#251:** Operator- and alignment-specialized bitmap composition kernels
  preserving exact clipped exterior frames.
- **#252:** Compact `HuffmanTable` layout with `.rodata` `const` Annex B
  standard tables A–O, linear bucket placement, inlined multi-path
  `BitReader::read_bits`, and exact segment-type pre-reservation.
- **#253:** Document-scoped `GenericContexts` scratch reuse across generic,
  pattern, and halftone segments, plus pristine-page `XOR` direct decode.

## Verification and scope summary

- **Whole-crate Verus on `v0.3.1`:** `1,732` verified obligations (`0` errors),
  `799` directly verified production functions, `20` unchanged reviewed
  standard-library/callback/formatting limitations, zero `unsafe` code, and
  zero runtime-proof divergences.
- **Runtime coverage:** `93.58%` lines / `88.21%` regions / `86.43%` branches
  on pinned LLVM coverage (`baseline_nonregression_passed`).
- **Contract sensitivity & distribution:** All `65` semantic groups (`510`
  compiling strong/weaker contrasts), native mutations, and multi-platform
  MSRV/stable archive & fresh-consumer distribution checks passed.
- **External validation follow-up on `main`:** Subsequent proof-only and
  traceability work on `main` (`0.4.0-dev`, PRs #260–#267) raised Verus
  obligations to `1,797`, completed 100% clause-level T.88 (08/2018) and
  T.6 (1988) enumeration (`318` requirements across `241 / 241` clauses),
  added MIR public-entry reachability and validator-handoff tooling, and
  completed external validation approval ([#135](https://github.com/microsoft/jbig2_rs/issues/135)).

See [release validation](publication-readiness.md) for full release-line
receipts and [verification limitations](verifier-limitations.md) for explicit
trust boundaries.
