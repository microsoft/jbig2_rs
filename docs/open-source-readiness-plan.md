# Development roadmap

`main` develops unpublished 0.4 (`0.4.0-dev`). The published 0.3.x production
line ([0.3.1](release-0.3.1.md)) is maintained on `release/0.3`. Protected
`release/0.2` maintains 0.2.x; `release/0.1` continues to maintain 0.1.x.
Relevant decoder correctness fixes are assessed individually for cherry-picking
with their tests. Proof-only progress stays on `main` unless it is needed to
validate a selected functional maintenance fix.

The [support matrix](../config/support-matrix.json) defines supported,
unsupported and deferred behavior. The [release validation](publication-readiness.md)
page describes measured results across release lines and their limits.

## Completed milestone: readiness for external validation (#135)

The external-validation readiness milestone
([#135](https://github.com/microsoft/jbig2_rs/issues/135)) is **complete and
approved** on `main` (PRs #260–#267):

- **Consistent code-contract baseline:** `1,797` Verus obligations (`0`
  errors), `799` verified production functions (`856 / 860` = `99.5%`
  non-trait verified `Exec` functions contracted, `0` storage-valid-only
  baseline contracts, `0` literal-true postconditions), and `20` explicitly
  reviewed I/O/callback/formatting limitations.
- **100% clause-level normative enumeration:** `318` requirements (`246`
  functional, `72` state preservation, `0` safety-only) paired with
  `validation/traceability/clause-coverage.json` accounting for `241 / 241`
  numbered clauses across ITU-T T.88 (08/2018) and ITU-T T.6 (1988).
- **Compiler inventory, MIR reachability & validator handoff:** Native compiler
  inventory (`1,487` callable/abstract identities), expanded Verus inventory
  (`1,897` functions), MIR public-entry reachability across all `70` public API
  entries (`tools/collect_reachability.py`), and the SHA-256-bound handoff
  assembler (`tools/build_validator_handoff.py`).

See [statement traceability](spec-traceability.md) and
[#135](https://github.com/microsoft/jbig2_rs/issues/135).

## Longer-term deeper functional-proof coverage

The [ledger](../validation/traceability/requirements.json) and
[clause-coverage matrix](../validation/traceability/clause-coverage.json)
connect all applicable T.88/T.6 clauses to source, contracts, models, proofs
and exact tests. Deeper end-to-end raster and stream theorems remain
longer-term assurance work:

- Complete arithmetic integer/IAID and Huffman/MMR caller/output composition.
- Generic/refinement template, prediction, reference alignment and full
  pixel-level raster equivalence semantics.
- Dictionary imports/exports, aggregation, text placement, pattern/halftone
  outputs and pixel-level page composition.
- Globals, reference resolution, retention/discard, intermediate-region
  lifetime, multipage and stripe lifecycle guarantees.

Progress requires stronger source-bound contracts and executable evidence,
not merely more verified-function counts. Existing assumptions, preconditions
and standard-library/callback boundaries must remain explicit.

## Test and resource coverage

- Expand independently checked valid/minimal examples across coding modes,
  templates, page organization and resource interactions.
- Exercise critical malformed/truncated-input and allocation-failure paths.
- Review uncovered runtime paths and extend mutation sensitivity.
- Distinguish impossible or invariant-excluded branches from tested branches;
  do not remove them from reported denominators without explanation.
- Keep aggregate/per-file coverage floors and report changed-line coverage.

Generated test inputs need clear provenance and independent expected results.
Agreement between two calls to the same implementation is not an output oracle.
See [runtime coverage](runtime-coverage.md) and
[validation](../validation/README.md).

## Performance and memory characterization

Current gates check exact output, deterministic quota boundaries and isolated
allocation controls. Timing and RSS on shared CI hosts are observations, not
latency or memory guarantees.

Further work includes broader workloads, stable paired measurements on isolated
hosts, internal-phase attribution and allocator overhead/usable-size analysis.
Keep requested allocation payloads, vector capacity and process RSS distinct.
See [performance reproduction](../validation/README.md#basehead-performance).

## Maintenance requirements

- Keep a single executing Rust source tree for native and proof builds.
- Preserve typed errors, fallible allocation and configured resource guards.
- Enforce the 800-line budget per handwritten Rust source, model, proof and
  test file through responsibility-based modules.
- Keep runtime dependencies empty and proof/development tools out of the crate.
- Require fresh source/test/tool-bound verification and regression evidence.
- Retain reproducible first-party fuzz inputs and failure replay.
- Keep benchmark and conformance expectations separate from runtime behavior;
  do not add recovery heuristics solely to match an external decoder.

## Releases

Each release needs current quality checks, an audited actual archive, native
platform/toolchain tests, exact downstream behavior and accurate claims.
Immutable registry artifacts and source tags must remain tied to their
checksums. Release instructions are in [RELEASING.md](../RELEASING.md).
