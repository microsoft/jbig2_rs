# Release validation

## 0.3.4 maintenance release

`jbig2-decoder` **[0.3.4](release-0.3.4.md)** is distributed through
[crates.io](https://crates.io/crates/jbig2-decoder/0.3.4) and GitHub Release
[`v0.3.4`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.4) from
`release/0.3`. It packages six Verus-verified PDFium acceptance, limit, and
performance fixes backported from `main` (#284–#289 via PRs #290 and #291):
bridging standalone `Compatibility` recoveries into `EmbeddedPolicy::BestEffort`
with lazy retry-on-error text decoding (#284), ignoring unused non-refinement
`SymbolDictionary` aggregation flags and trailing custom `Tables` references
under `BestEffort` (#285), recovering four approved Hayro `lenient_*` cases
under `BestEffort` while keeping strict mode and out-of-scope rejections intact
(#286), eliminating the 2 KiB context copy and unrolling the byte loop in
`fast_t3.rs` (#287), single-pass `Tables` parsing, zero-clone custom Huffman
table construction, small-table LUT skipping, and inline narrow-width MMR
transition buffers (#288), and decoupling T.88 6.5.9 collective Huffman
height-class strip width from individual `Limits::max_width` (#289).
PRs #293–#296 additionally fix PDFium integration regressions: boxed custom
Huffman tables and strict pre-parsed table reuse avoid allocator thrashing
and re-parsing; allocation-free guards skip unnecessary `BestEffort`
recovery planning; strict-first MMR decoding retries only on truncation.

The original GitHub-only candidate at `7014d745` did not reach crates.io and
is superseded by the candidate including these integration fixes. Publication
requires source-bound whole-crate pinned Verus verification, exact production
accounting, all protected PR and integrated-source checks, runtime coverage
non-regression, and an isolated publication rehearsal. The same `20`
reviewed limitations, zero `unsafe` code, and zero runtime-proof divergences
remain required. The combined source verifies `1,978` obligations with
`0` errors and `887` directly verified production functions; pinned runtime
coverage is `93.93%` lines / `88.37%` regions / `86.45%` branches, passing
the non-regression baseline. All `EmbeddedPolicy::Strict` and standalone acceptance
rules and ITU-T T.88 normative proofs remain unchanged.

## Published 0.3.3 maintenance release

`jbig2-decoder` **[0.3.3](release-0.3.3.md)** is published on
[crates.io](https://crates.io/crates/jbig2-decoder/0.3.3) and as GitHub Release
[`v0.3.3`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.3) from
`release/0.3`. It adds three Verus-verified `EmbeddedPolicy::BestEffort`
recoveries backported from `main` (#278–#280 via PRs #281 and #282):
missing advisory retention flags in embedded streams and `JBIG2Globals` via
`Decoder::parse_globals_with_policy` / `DecoderContext::parse_globals_with_policy`
(#278), exclusive and leading-zero `EndOfStripe` rows on known-height striped
pages (#279), and pre-page non-drawing resource association (`SymbolDictionary`,
`PatternDictionary`, `Tables`) when `PageInformation(P)` follows (#280).

All runtime, spec, proof, and test bytes on `v0.3.3` match accepted
`release/0.3` commit `6c350de` (PR #282). Whole-crate pinned Verus verifies
`1,910` obligations (`0` errors), `843` directly verified production functions,
and the same `20` reviewed limitations with zero `unsafe` code and zero
runtime-proof divergences; runtime LLVM coverage is `93.78%` lines / `88.24%`
regions / `86.51%` branches. All `EmbeddedPolicy::Strict` and standalone
validators and ITU-T T.88 normative proofs remain untouched.

## Published 0.3.2 performance maintenance release

`jbig2-decoder` **[0.3.2](release-0.3.2.md)** is published on
[crates.io](https://crates.io/crates/jbig2-decoder/0.3.2) and as GitHub Release
[`v0.3.2`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.2) from
`release/0.3`. It backports five Verus-verified x86_64 PDFium performance
optimizations from `main` (#270–#274 via PRs #275 and #276): 7-bit mode and
2-level 9-bit / 4-leading-zero MMR run-length LUTs (#270), packed LPS/QE
renormalization tables with inline conditional-exchange renorm, 1-byte
non-`0xFF` `byte_in` refill, and a Template 3 no-skip packed-byte fast loop
(#271), zero-slicing `CollectivePatternDictionary` halftone decoding (#272),
compile-time 8-bit prefix LUTs for Annex B standard tables A–O, `1..=8`-bit
custom/symbol-ID LUT attachment, hoisted pure-Huffman symbol dictionary loops
with `&mut MmrScratch` reuse, and fast `u32` OR/XOR narrow glyph blitting
(#273), plus direct-to-page pure-Huffman text rendering, O(1) pristine
full-page swap, and zero-reparse `EmbeddedPolicy::BestEffort` (#274).

Whole-crate pinned Verus verifies `1,871` obligations (`0` errors), `829`
directly verified production functions, and the same `20` reviewed limitations
with zero `unsafe` code and zero runtime-proof divergences; runtime LLVM
coverage is `93.90%` lines / `88.39%` regions / `87.07%` branches.

Rust 1.88.0 MSRV, the dependency-free runtime, strict/compatibility/RGB8
semantics, 65 semantic groups / 510 contrasts (balanced across 16 CI shards
under the unchanged 1,050-second guard), and the unpublished image companion
remain unchanged.

## Published 0.3.1 performance maintenance release

`jbig2-decoder` **[0.3.1](release-0.3.1.md)** is published on
[crates.io](https://crates.io/crates/jbig2-decoder/0.3.1) and as GitHub Release
[`v0.3.1`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.1) from
`release/0.3` (`bd7d4935`). It packages all eight Verus-verified decoder
performance optimizations backported from `main` (#247–#254 via #256 and #258):
1-byte packed `ArithmeticContext` with 128-entry probability tables (#247),
single-shot `leading_zeros()` renormalization and 3-register cached MQ fast
paths (#248, #254), safe `split_at_mut` direct packed-byte generic and
refinement decoders with 8-pixel MPS/LTP skips (#249, #250), operator- and
alignment-specialized bitmap composition (#251), compact `HuffmanTable` with
`.rodata` `const` Annex B standard tables A–O, linear bucket placement,
inlined multi-path `BitReader::read_bits`, exact segment-type pre-reservation
(#252), and document-scoped `GenericContexts` scratch reuse across generic,
pattern, and halftone segments plus pristine-page `XOR` direct decode (#253).

All runtime, spec, proof, and test bytes on `v0.3.1` match accepted
`release/0.3` commit `1dda8845f4ccf9d71648a4ca55c9c381efd82228` (byte-identical
to `main` `8a82866a4fd373098df6a5a99b055b9c5ec379ff`). Whole-crate pinned Verus
verifies 1,732 obligations (0 errors), 799 directly verified production
functions, and the same 20 reviewed limitations with zero `unsafe` code and
zero runtime-proof divergences; runtime LLVM coverage is 93.58% lines / 88.21%
regions / 86.43% branches.

Rust 1.88.0 MSRV, the dependency-free runtime, strict/compatibility/RGB8
semantics, 65 semantic groups / 510 contrasts, and the 1,050-second guard
remain unchanged. The image companion remains separate and unpublished.
Subsequent proof-only and traceability work on `main` (`0.4.0-dev`, PRs
#260–#267) completed external validation approval
([#135](https://github.com/microsoft/jbig2_rs/issues/135)). Explicit scope and
trust boundaries (not an Annex F conformance certificate, encoding out of
scope, standard-library/allocator/callback boundaries) remain documented in
[verification limitations](verifier-limitations.md).

## Published 0.3.0 release scope

`jbig2-decoder` **[0.3.0](release-0.3.0.md)** is published on
[crates.io](https://crates.io/crates/jbig2-decoder/0.3.0) and as GitHub Release
[`v0.3.0`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.0) from
`release/0.3`. It includes strict decoder corrections, explicit byte-slice
standalone compatibility, a limited separate generic RGB8 profile and the
retained owned-halftone/identity-export improvements, verified at `1,532`
obligations, `750` directly verified functions, and the same `20` reviewed
limitations. Consumers targeting the 0.3 line should use `0.3.1` or later.

## 0.2.0 scope

The 0.2.0 release includes the fixed-width Huffman aggregate-dictionary
correction from #173 and stronger selected contracts for symbol IDs, reusable
contexts, decoded metadata, globals and references. Compared with 0.1.2,
application obligations increase from 1,287 to 1,314 and semantic contrasts
from 357 to 494. These are bounded contract and sensitivity results, not
percentages of standards coverage or complete decoded-output proofs.

Rust 1.88.0 remains the runtime MSRV and the crate has no runtime dependencies.
The early-release warning and partial-Verus/conformance limitations below
remain in effect. The [versioned release](https://github.com/microsoft/jbig2_rs/releases/tag/v0.2.0)
records the final source, registry checksum and publication evidence.

## Initial 0.1.0 release evidence

`jbig2-decoder` 0.1.0 is published on
[crates.io](https://crates.io/crates/jbig2-decoder/0.1.0).
Its Rust import is `jbig2_decoder`, its runtime MSRV is Rust 1.88.0, and it has
no normal dependencies.

Versioned archives and validation receipts are available in
[GitHub releases](https://github.com/microsoft/jbig2_rs/releases).
The table below records the initial 0.1.0 release; later patches have their own
source revisions and archive checksums.

This is an early bi-level decoder release with **partial Verus coverage**,
not full JBIG2 or Annex F profile 1 conformance. It is not yet suitable for
untrusted production documents. Colour is unsupported and encoding is deferred.

## Reproducible release identity

| Item | 0.1.0 value |
|---|---|
| Source commit | `ace4fae35afc4e17830d339cc61484e64d2d5870` |
| Tag | [`v0.1.0`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.1.0) |
| Registry archive SHA-256 | `bd5b195921364f39d316fe9b91a9edbd44a836f6fbe9aa300a9b3269e28a444a` |
| Registry archive inventory | 153 files |
| Runtime package/import | `jbig2-decoder` / `jbig2_decoder` |

The registry checksum, downloaded archive, packaged Git identity and runtime,
documentation and license bytes were checked against this source. A fresh
Cargo home fetched `jbig2-decoder = "=0.1.0"` from the registry, then ran the
Rust 1.88 exact-output consumer offline. The check used no local path override
and also confirmed that internal validation hooks are not exported.

Later source or documentation changes do not modify that immutable archive.
The release notes describe version-specific limitations.

## Validation results for 0.1.0

| Check | Result and scope |
|---|---|
| Whole Verus build | 1,287 application obligations, zero errors and a nonempty production library |
| Native function accounting | 642 directly verified declarations and 20 explicit standard-library/callback limitations; no native assumptions, forwarders, divergences or incomplete functions |
| Contract sensitivity | 49 semantic groups / 357 compiling strong/weaker contrasts; 174 detected native mutations |
| Native tests | 514 library/integration tests and one doctest passed; 14 microbenchmarks remained ignored |
| Audit tooling | 632 tests passed |
| Runtime coverage | 11,647 / 12,776 lines and 2,265 / 2,640 branch outcomes; aggregate and per-file floors passed |
| Distribution | Linux, Windows and macOS with MSRV/stable: extracted tests, fresh consumers and compiler safety controls passed |
| Publication rehearsal | Six actual Cargo dry runs completed verification and explicitly aborted upload |
| Generated fuzzing | 65,451,779 executions in the source-bound smoke campaign |
| Official corpus | Two bitmap passes, seven expected strict rejections and one unsupported colour case |

These results describe this release, not every later checkout. Each run binds
its source, tests, tools and raw artifacts. Counts are not a percentage of
normative requirements or proof of every decoded-output property.

## Evidence

The [GitHub release](https://github.com/microsoft/jbig2_rs/releases/tag/v0.1.0)
contains:

- [Release evidence index](https://github.com/microsoft/jbig2_rs/releases/download/v0.1.0/release-evidence.json).
- [Release attestation](https://github.com/microsoft/jbig2_rs/releases/download/v0.1.0/release-attestation.json).
- [Registry and fresh-consumer verification](https://github.com/microsoft/jbig2_rs/releases/download/v0.1.0/registry-verification.json).
- [Archive checksum](https://github.com/microsoft/jbig2_rs/releases/download/v0.1.0/registry-archive.sha256).
- [Fuzz report](https://github.com/microsoft/jbig2_rs/releases/download/v0.1.0/fuzz-report.json).

Retained machine records preserve their original source revisions. Current-head
CI and archive checks are separate from those historical record identities.
An attestation is not a certificate of complete functional verification.

## What remains outside the results

- Complete standard-to-model correspondence, exhaustive requirement enumeration
  and end-to-end output/caller/lifecycle proofs.
- Universal panic freedom, allocator usable-size bounds and a formal bound on
  total process memory.
- Exhaustive coding/template/resource combinations and all failure paths.
- Representative PDF-corpus latency guarantees; hosted timing and RSS
  observations are informational.

See [verification limitations](verifier-limitations.md),
[runtime coverage](runtime-coverage.md), the
[validation guide](../validation/README.md) and the
[development roadmap](open-source-readiness-plan.md).
