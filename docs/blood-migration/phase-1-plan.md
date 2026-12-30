# Concrete Phase 1 plan

Phase 1 is a feasibility and contract-conformance phase, not a production engine rewrite.

> Implementation note (2026-12-30): execution narrowed the Phase 1 deliverable to a real lifecycle/protocol foundation and explicitly prohibited fake or real transfer behavior. The no-network range/file primitive and first C ABI smoke proof below are therefore deferred, not simulated. The implemented supervised process decision, validation, platform limits, and Phase 2 gates are recorded in [phase-1-report.md](phase-1-report.md).

## Exit criteria

Phase 1 is complete only when:

- an official checksum-verified Blood compiler is pinned and executable on a supported development/CI runner;
- an isolated Blood workspace checks and tests without affecting the Rust workspace;
- the language-neutral contract has a Rust adapter and deterministic conformance tests;
- one Blood no-network transfer primitive passes fixture tests;
- one cross-language ABI smoke proof passes on agreed target runners, if FFI remains justified;
- Rust is still the default, all current Rust checks pass, and no release package contains Blood by default;
- limitations and measured results are updated without extrapolation.

## Work packages

### P1.1 — Reproduce and pin Blood tooling

1. Use the official `anomalyco/blood` setup action or release archive for `v0.0.28` (or a deliberately reviewed newer release).
2. Verify the archive against official `SHA256SUMS.txt` before extraction.
3. Record `blood --version`, host OS/arch, Clang/lld versions and exact compiler SHA.
4. Run a generated hello project's `blood check`, `blood test`, and native build.
5. Pin `toolchain: "0.0.28"` in an isolated workspace only after those commands pass.
6. Cache outside the repository and keep generated compiler/store artifacts ignored.

Stop if the official pre-alpha warnings worsen, the compiler cannot run reproducibly, or platform requirements conflict with supported NEXUS targets.

### P1.2 — Decide the macOS target matrix

NEXUS currently validates macOS Intel while the official Blood host release is macOS arm64. Choose and document one of:

- add macOS arm64 NEXUS validation and keep Intel Rust-only;
- prove official cross-compilation of the Blood shared library from arm64 to macOS x64 and test it on an Intel runner;
- defer Blood on macOS entirely.

Do not imply Intel support from an arm64 build.

### P1.3 — Add contract adapters in Rust

Create an internal app-facing contract module with explicit create/start separation and snapshot/revision semantics. Wrap the existing Rust HTTP engine first; wrap torrent only enough to prove the contract can represent it. Do not remove `DownloadEngine` or change database schema.

Conformance tests use local deterministic fixtures and deliberately drop/coalesce events. The adapter must prove that dormant create does not start, and that current queue `resume` behavior maps to explicit `start`.

### P1.4 — Create the isolated Blood workspace

Only after P1.1 passes, create:

```text
blood/nexus-blood-engine/
  README.md
  package.blood
  src/
  tests/
  benchmarks/
```

Requirements:

- not a Cargo workspace member;
- no production feature activation;
- no copied secrets, database files or release keys;
- exact compiler pin and lockfile;
- capability ceiling no broader than the first fixture needs;
- tests use memory/fake services before host network/filesystem;
- README records commands and unsupported behavior.

### P1.5 — Implement one non-network vertical slice

Start with a deterministic range planner/checkpoint validator, not HTTPS:

- split a known length into contiguous non-overlapping ranges;
- validate bounded progress/checkpoint input;
- model pause/cancel transitions;
- stream deterministic fixture bytes into an authorized temporary file or memory filesystem;
- compute/compare SHA-256 only if using an approved implementation for test integrity; do not claim production crypto.

This proves language ergonomics, ownership, cancellation and file APIs without trusting Blood TLS.

### P1.6 — Benchmark the slice honestly

Use the methodology in [benchmarks.md](benchmarks.md). Compare the same fixture, storage, build mode and runner. Record wall time, CPU, peak RSS, bytes written, throughput and digest. At least five measured repetitions follow one warm-up; publish all samples and median, not a hand-picked best value.

No promotion threshold is based solely on loopback speed. Correctness, pause latency, crash recovery and memory bounds are gates.

### P1.7 — Prove the narrow ABI only if still needed

Preferred proof: one shared library exports only version/capability and a pure range-planning function. Generate the C header with Blood tooling. Rust validates every pointer, length, discriminant and returned buffer. Run repeated load/call/failure tests with sanitizers where available.

Do **not** put URLs, paths, file descriptors, callbacks, network clients, database handles or task workers across the first ABI. A successful pure-function proof is evidence for a later decision, not permission to migrate transfers.

### P1.8 — Provider selection spike

Behind a compile-time developer feature plus runtime opt-in:

- enumerate provider/version/capabilities;
- select before fixture task creation;
- expose provider ID in diagnostics/status;
- fail back to no experimental task if unavailable;
- keep release packaging and normal settings unchanged.

The prototype must not handle existing user tasks or durable startup recovery.

## Deferred until after Phase 1

- Production HTTPS or use of Blood TLS
- Real remote HTTP downloads
- SQLite persistence for Blood tasks
- Browser/remote exposure of Blood selection
- Installer/release changes
- Torrent protocol work
- Mid-task provider fallback
- Removing any Rust engine or dependency

## Review slices

Keep implementation reviewable in this order:

1. tooling evidence and isolated workspace;
2. Rust contract adapter and conformance tests;
3. pure Blood fixture implementation/tests;
4. benchmark evidence;
5. optional pure-function ABI proof;
6. disabled provider-selection spike.

Each slice must leave the default Rust product buildable on its own. If a Blood check cannot run, the slice documents the blocker instead of committing guessed code.

## Risk-triggered stop conditions

Stop and reassess if:

- official Blood security guidance still prohibits a component needed by the slice;
- ownership/compiler crashes occur on safe fixture code;
- the toolchain cannot be checksum-pinned or reproduced;
- Windows/macOS library loading requires release/installer changes before value is proven;
- pause/cancel cannot guarantee no writers at acknowledgement;
- the ABI grows beyond a small, auditable surface;
- benchmark correctness differs even when throughput improves.
