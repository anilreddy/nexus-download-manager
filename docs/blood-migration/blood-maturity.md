# Blood maturity assessment

Assessment date: 2026-12-30. This report distinguishes repository evidence from locally executed evidence.

## Revisions inspected

- Official repository: <https://github.com/anomalyco/blood>
- Latest release observed: [`v0.0.28`](https://github.com/anomalyco/blood/releases/tag/v0.0.28), published 2026-12-30, tag/target `c3b7430d145ebedb7248e0b92a86780d14c8c211`
- Current `dev` observed after the release: `9ca4140d830f4156a996405667dd38dd7c425660`
- Release assets exist for Linux x86-64, Linux arm64, macOS arm64, and experimental Windows x86-64, plus a checksum manifest.

The release tag was cloned and source-inspected. The binary and checksum assets could not be downloaded to completion in the audit sandbox, so no Blood command was executed. Claims below are therefore marked **source-inspected**, not runtime-verified.

## Official maturity statement

Blood's own README and security policy say:

- it is **early pre-alpha**;
- there is no backward compatibility before 1.0;
- the ownership checker has known gaps and can accept unsafe programs;
- its cryptography and TLS are unaudited and must not be used in production;
- Windows support is experimental throughout 0.x.

These warnings dominate the migration decision. A broad production engine migration would be inappropriate even though the repository exposes many relevant APIs.

## Capability matrix

| Capability | Official implementation observed | Verification level | NEXUS assessment |
|---|---|---|---|
| Compiler/tooling | `blood` supports load/check/lint/test/build/run/profile/bench, language server, incremental stores, sanitizers, native/Wasm output, and toolchain pins | Source/docs only | Promising workflow, but unusable here until a checksum-verified compiler executes |
| Standard library | Large `std` tree with bytes, collections, time, tasks, synchronization, filesystem, network, poll, process, crypto and test services | Source-inspected; 681 `.blood` files in `std` at the release checkout | Broad enough for experiments; surface size is not stability or correctness evidence |
| Ownership/safety | Compile-time owner/view checker, linear values, explicit `move`/`mut`, no GC/lifetime syntax | Compiler/tests/docs inspected | Design is relevant, but official known gaps prevent a production safety claim |
| Errors | Typed `fails { ... }`, propagation with `?`, catch, traps for unrecoverable/runtime failures | Docs and code examples inspected | Suitable concepts for a typed engine error model; traps crossing FFI need special handling |
| Structured concurrency | Scoped `fork`, `all`, `race`, `race_ok`, timeout, cancellation tokens, task pool, deterministic VM layer, bounded parallel helpers | `std.tasks` docs/source inspected | Good fit for segmented-work experiments; cancellation limitations must be tested, not assumed |
| Networking | `std.sys.Net`, DNS, sockets, pollers, cancellation-aware waits, TCP/UDP and platform PALs | Source-inspected | Sufficient low-level surface for a prototype; no NEXUS runtime proof |
| HTTP | First-party `pkg/http`: HTTP/1.1 and HTTP/2, streaming, redirects, retries, limits, pooling/reactor, client fakes; HTTP/3 is a separate package area | Source/docs inspected | Relevant, but download-manager semantics such as validator-aware range recovery still need implementation/conformance tests |
| TLS | Pure-Blood TLS 1.3 packages and optional AWS-LC-related packages | Source-inspected; officially unaudited and prohibited for production | Hard blocker for production HTTPS. Do not replace rustls |
| Filesystem/streaming | `std.sys.Fs` includes open/close, positioned `read_at`/`write_at`, truncate, sync, metadata, atomic/durable writes; test layers exist | Source-inspected | Relevant primitives exist; crash durability and Windows semantics need fixture tests |
| FFI | Manifest-declared symbols, `extern service`, `@export`, `@c_fn`, C headers, static/shared library output, callbacks, opaque handles, trap query API | Docs and C-host/C-library examples inspected | Most plausible eventual integration, but not selected until a compiler and target matrix pass |
| Cross-compilation | Linux x64/arm64 glibc, Linux musl, macOS arm64/x64, Windows x64/arm64, Wasm and Apple/Android targets with different output limits | Targets/source inspected | Target support is asymmetric; macOS x64 has no release compiler and no CI/staticlib, Windows is experimental |
| Testing/debugging | Unit tests, parameterized/property tests and shrinking, deterministic service layers, model checking package, replay, trace, fuzz, ASan/TSan/UBSan, self-profile | Source/docs only | Strong experimental ergonomics; NEXUS needs a small checked-in conformance suite once tooling works |
| Dependencies/packages | `package.blood`, workspaces, lockfile, official/Git/path deps, capabilities/grants, FFI allowlists, SHA-256 native archives; no central registry | Source/docs inspected | Pin exact compiler and lockfile; capability controls are not a sandbox |
| Cryptography/security | Pure Blood and native-backed packages, vectors and constant-time checks | Officially unaudited with documented coverage gaps | Not acceptable for NEXUS production TLS/checksum trust decisions |
| Production readiness | Explicitly pre-alpha, unstable, known safety gaps | Official project statement | **Not production-ready for a download engine** |

## Toolchain and target details relevant to NEXUS

### Official host requirements

The v0.0.28 README lists:

- Linux x86-64: glibc 2.27+, Clang 16+, Haswell/Zen or newer (or `BLOOD_CPU=generic`);
- Linux arm64: glibc 2.27+, Clang 16+;
- macOS: Apple silicon, macOS 15+, Xcode command-line tools;
- Windows 10/11 x86-64: experimental, with separate bootstrap/install guidance.

The Linux release script starts from an executable Blood seed and says its default two-job build keeps peak memory under roughly 8 GiB. Source bootstrap is therefore not a bootstrap from C/Rust alone.

### Output asymmetry

- Linux glibc x64/arm64 can emit executable, shared library, static library, hot-reload library and IR.
- macOS arm64 can emit static/shared libraries; macOS x64 is cross-compile-only, has no official CI or release compiler, and no static library output.
- Windows x64 can emit executable/shared/hot-reload library and IR, but is experimental and has no static library output.

If NEXUS eventually integrates in process, a C-compatible **shared library** is the only documented library shape common to the current Linux x64, Windows x64, macOS arm64, and macOS x64 target rows. That observation is not an ABI decision; it merely rules out assuming one static-library path works everywhere.

## HTTP suitability gap analysis

Blood exposes more than a toy HTTP client: a reactor, streaming HTTP/1.1 bodies, redirects, retries, response limits, pooling, HTTP/2, fakes, deadlines and cancellation. However, NEXUS needs behavior beyond a generic request API:

- reliable range probing and strict `Content-Range` validation;
- ETag/Last-Modified validator rules across restarts;
- segmented positioned writes with durable checkpoints;
- global, host, per-download and queue bandwidth/concurrency policy;
- path reservation and no-overwrite finalization on three OS families;
- exact pause/cancel/shutdown semantics;
- integrity verification and recovery of corrupted metadata/files;
- stable errors and state snapshots across a provider boundary.

No official Blood API was found that provides this complete download-engine behavior. It would have to be built and tested. Phase 0 therefore does not claim that `pkg/http` is a drop-in replacement for `nexus-http`.

## BitTorrent suitability

The official Blood tree contains networking and cryptographic primitives, but no audited, production-equivalent replacement for the pinned `librqbit` swarm engine was identified. Reimplementing trackers, DHT, peer wire, choking, piece scheduling, verification, storage, resume and upload would violate the incremental-migration requirement. BitTorrent remains Rust-only.

## Security conclusion

Blood may be evaluated for deterministic, non-secret, HTTP-over-local-fixture experiments. It must not terminate production TLS, parse untrusted torrent traffic as the default provider, own release/update verification, or become the sole path for user data while the official warnings remain.

A later prototype may use the existing Rust network/TLS stack behind a narrow callback only if measurements prove that doing so is simpler than leaving the HTTP engine in Rust. Phase 0 does not add that complexity.

## Tooling blocker

The sandbox met Blood's Linux CPU/glibc/disk baseline but had only about 3.8 GiB RAM, no swap, and no Blood, Clang, CMake, Rust, or Cargo. Official release archive and checksum downloads both ended with EOF at GitHub release-asset delivery. The tag/source clone succeeded, but source compilation requires an existing Blood seed and substantially more memory for the documented release path.

Consequently:

- no `blood/nexus-blood-engine` directory is created;
- no Blood syntax or manifest is guessed;
- no Blood build/test result is claimed;
- installation must be retried in Phase 1 on a normal runner using the official setup action or checksum-verified release assets.
