# jbig2-decoder 0.3.0

Published on [crates.io](https://crates.io/crates/jbig2-decoder/0.3.0) and as
GitHub Release [`v0.3.0`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.0)
from `release/0.3`. Consumers targeting the 0.3 line should use the subsequent
[0.3.1 performance maintenance release](release-0.3.1.md).

`0.3.0` is not an Annex F conformance certificate, and encoding remains outside
scope. Full external validation readiness ([#135](https://github.com/microsoft/jbig2_rs/issues/135))
was subsequently completed and approved on `main`.

## Changes from 0.2.2

### Strict decoding corrections

- Validate the complete generic-region header before scanning an unknown-length
  coding body; adaptive-coordinate bytes are not delimiters (#191).
- Select fresh or prescribed retained dictionary probability contexts from the
  actual flags and references, with retained-model validation (#192).
- Decode one-pattern halftones without initializing nonexistent gray planes,
  preserving geometry and resource checks (#193).
- Construct custom Huffman ranges using the Annex B.2 stop-at-or-above-high
  procedure, without clamping, wrapping or moving the declared upper base (#194).
- Accelerate proved non-progressing dictionary cycles to the same eventual
  work-limit/overflow error, without a new repetition cutoff or relaxed limits
  (#215/#216, implemented through #220).

### Explicit standalone compatibility

The byte-slice `Decoder::decode_with_policy` and context equivalent accept an
explicit `DecodePolicy::Compatibility` and return complete output with recovery
diagnostics. Existing default, reader and sink behavior remains strict;
embedded policy remains independent.

Only the documented bounded exceptions apply: witnessed page-end association
or closure, validated observed page count, exact final CR LF, selected reserved
syntax and independently certified final text-strip termination. No partial
bitmap, guessed resource, cross-segment entropy or implicit strict-failure retry
is returned. See the [complete allowlist](standalone-compatibility.md) and
[per-report dispositions](compatibility-0.3.md).

### Separate generic-region RGB8 output

`Decoder::decode_rgb` and `decode_rgb_with_policy` return separate
`DecodedColourDocument` / `RgbBitmap` values with actual RGB channels.
The [limited profile](generic-colour-0.3.md) covers supported sequential,
known-height generic regions, default colours and supported RGB palettes.
It does not add colour to existing bi-level, reader, context, sink or image
companion APIs, and is not general colour-extension support.

### Retained performance work

The accepted #241 runtime reuses established validity across privately owned
halftone probability banks and transfers all-new identity-order symbol exports
without redundant deep copies. Other resource/export paths retain their checked
behavior and original accounting.

The [original N2/LLVM24/PDFium receipt](../tools/pdfium-qualification/runs/pr241-121bee27-n2/README.md)
records its exact historical source and workloads. Results are not universal
speedup guarantees or fresh measurements of a later release archive.
Previously published 0.2.2 optimizations are not new 0.3 improvements.

The broader performance investigations do not authorize shipping their
prototypes. In particular #238's opt-in prepared-global implementation remains
experimental and unmerged: its controlled repeated-request gains did not
produce useful reuse or material document-level gain in the actual PDFium
assessment. No process-global or document cache is added by this release.
The [canonical document assessment](https://github.com/microsoft/jbig2_rs/tree/e0f2031ac6c34a35faade027d5d939367fe1c36d/tools/pdfium-qualification/runs/document-prepared-20261125)
traced 143 PDFs with zero productive prepared-resource reuses. Its calibration
limitations remain explicit; it is not a blanket performance qualification.

## Compatibility, validation and publication boundary

- The core runtime has no normal dependencies and retains Rust 1.88.
- Packed bi-level pixels remain one for black and zero for white; existing
  typed errors, policies and logical resource limits remain explicit.
- The separate `jbig2-image` companion remains unpublished. Its existing
  single-page bi-level scope is not silently expanded.
- Existing proof, semantic/native sensitivity, coverage, fuzz, output/resource
  and actual-package distribution checks remain mandatory. No proof count is a
  percentage of standard coverage or a complete decoded-output theorem.
- The 0.3.0 release verified `1,532` obligations, `750` directly verified
  production functions, and `20` reviewed limitations. Subsequent work on
  `release/0.3` shipped [`v0.3.1`](release-0.3.1.md) (`1,732` obligations,
  `799` verified functions), and `main` completed and closed
  [Issue #135](https://github.com/microsoft/jbig2_rs/issues/135) following
  external validator approval.
- Official release artifacts and registry receipts are published under the
  [`v0.3.0`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.0) and
  [`v0.3.1`](https://github.com/microsoft/jbig2_rs/releases/tag/v0.3.1) GitHub
  Releases.

The 0.2 and 0.1 maintenance lines remain independent. Selected fixes require
their own minimal backport, tests and source-bound qualification.
