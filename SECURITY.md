<!-- BEGIN MICROSOFT SECURITY.MD V1.0.0 BLOCK -->

## Security

Microsoft takes the security of our software products and services seriously, which
includes all source code repositories in our GitHub organizations.

**Please do not report security vulnerabilities through public GitHub issues.**

For security reporting information, locations, contact information, and policies,
please review the latest guidance for Microsoft repositories at
[https://aka.ms/SECURITY.md](https://aka.ms/SECURITY.md).

<!-- END MICROSOFT SECURITY.MD BLOCK -->

## Supported versions

The `0.3.x` series (maintained on `release/0.3`) is the current published
production line on crates.io and receives security and maintenance fixes. The
`0.2.x` (`release/0.2`) and `0.1.x` (`release/0.1`) maintenance lines remain
available for targeted backports as needed. `main` is the unpublished
`0.4.0-dev` development line.

Always use the latest patch release on your supported release line and review
the scope and trust boundaries below.

## Reporting a vulnerability

Report suspected security vulnerabilities privately using the Microsoft
Security Response Center (MSRC) process at
[https://aka.ms/SECURITY.md](https://aka.ms/SECURITY.md). Do not attach
proprietary documents, purchased standards, or non-redistributable test assets.

Microsoft follows Coordinated Vulnerability Disclosure (CVD) as described at
[https://aka.ms/SECURITY.md](https://aka.ms/SECURITY.md). Reporters receive
acknowledgment and status updates through MSRC so that a fix can be prepared
and published before public disclosure (typically coordinated within a 90-day
disclosure window where practicable).

## Security posture

`jbig2-decoder` (`0.3.x`) is ready for integration into consumer products
(including PDF engines and document pipelines processing untrusted standalone
or embedded JBIG2 streams) under application-appropriate
[`Limits`](src/limits.rs).

JBIG2 input is always treated as hostile. Crate-authored production code has
zero runtime dependencies and enforces `#![forbid(unsafe_code)]`. The decoder
returns typed failures rather than panicking on malformed input, using checked
arithmetic and explicit limits for dimensions, offsets, lengths, references,
allocations, retained state, and work.

These guarantees operate within explicit scope and trust boundaries: this is
not an Annex F profile 1 conformance certificate, and compiler-generated
derives, standard-library internals, compiler codegen, allocator RSS/OOM
behavior, caller-provided `Read`/`PageSink` callbacks, and Rust/Verus/vstd
toolchains remain trust boundaries. See
[verification limitations](docs/verifier-limitations.md) and the
[threat model](docs/threat-model.md).

The threat model includes:

- decompression bombs and excessive page dimensions;
- integer overflow in strides, offsets, and segment lengths;
- cyclic, missing, duplicate, and pathological reference graphs;
- malformed arithmetic, Huffman, and MMR streams;
- symbol-dictionary and refinement amplification;
- CPU amplification and non-progressing loops;
- confusion between PDF global and page segment streams;
- out-of-bounds bitmap reads and writes.

Unsupported syntax must produce a typed error. Malformed input, unsupported
features, resource exhaustion, allocation failure, and I/O failure are
distinct failure classes.
