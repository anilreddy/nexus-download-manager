# Phase 0 validation report

> Historical Phase 0 evidence. Phase 1 toolchain/runtime results are tracked in [phase-1-report.md](phase-1-report.md).

- Validation date: 2026-12-30
- NEXUS baseline: `d87da37816ef82ca008f119e5a74776eea1df58c`
- Working branch: `arena/864ea375-nexus-download-manager` (the session-managed Phase 0 branch)

## Environment

The audit sandbox was Linux x86-64 with glibc 2.36, AVX2, approximately 3.8 GiB RAM, no swap, and approximately 19 GiB free disk at inspection time.

Unavailable commands/toolchains:

- `rustc`
- `cargo`
- Blood compiler
- Clang
- CMake

This prevents honest local Rust format/Clippy/test/build/benchmark execution and Blood check/test/build execution. The absence is an environment limitation, not a repository test failure.

## NEXUS validation

### Exact baseline CI evidence

The current baseline commit already completed [CI run 52710885853](https://github.com/anilreddy/nexus-download-manager/actions/runs/52710885853) successfully:

| Job | Result |
|---|---|
| Ubuntu 24.04 · Rust 1.100.0 | Passed format, locked metadata, Clippy with warnings denied, workspace tests/all targets, HTTP benchmarks, zbus backport check, release build and native graphical smoke |
| Windows latest · Rust 1.100.0 | Passed format, locked metadata, Clippy, workspace tests/all targets and release build |
| macOS 15 Intel · Rust 1.100.0 | Passed format, locked metadata, Clippy, workspace tests/all targets and release build |
| Locked dependency advisory scan | Passed under the repository's existing policy |

This run is strong evidence for the unchanged Rust baseline. It is not a result for later documentation commits or for Blood.

The Linux job's check annotations also supplied the exact benchmark/UI values recorded in [benchmarks.md](benchmarks.md).

### Local checks possible without Rust

- Repository status and baseline/main ancestry were checked.
- `origin/main` was fetched and still resolved to the baseline commit before edits.
- Browser extension source/build logic, shell workflows and source inventories were statically inspected.
- No existing Rust implementation, dependency, migration, workflow or package file is changed by Phase 0.

### Not executed locally

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace --release
cargo test -p nexus-http --test benchmarks -- --nocapture
```

Reason: Cargo/Rust are not installed. These commands must run in PR CI. A failure there must be classified as documentation-regression, infrastructure, or pre-existing; this report must not be retroactively edited to claim a pass before output exists.

## Blood verification

### Confirmed from official Git/GitHub metadata

- Official repository: `anomalyco/blood`.
- Release `v0.0.28` exists and targets commit `c3b7430d145ebedb7248e0b92a86780d14c8c211`.
- Release publication timestamp observed: 2026-12-30T09:29:24Z.
- Assets include Linux x86-64/arm64, macOS arm64, experimental Windows x86-64, and `SHA256SUMS.txt`.
- Official `dev` was observed at `9ca4140d830f4156a996405667dd38dd7c425660` after the release.
- The release tag was cloned and its compiler, standard library, package manifests, HTTP/TLS, filesystem, task, FFI, test, target and release documentation were inspected.

### Installation attempts

1. `gh release download v0.0.28 --repo anomalyco/blood` for the Linux x86-64 archive/checksum failed with EOF from GitHub release-asset delivery.
2. `gh api` with `Accept: application/octet-stream` for the checksum asset also failed with EOF and left a zero-byte file.
3. The filesystem was searched for an existing executable Blood compiler; none was found.
4. Source bootstrap was evaluated and rejected as a valid workaround: official scripts require an executable Blood seed, Clang is absent, and the documented Linux release path targets peak memory under roughly 8 GiB while this sandbox has about 3.8 GiB and no swap.

The successful Git tag clone independently verifies source identity; it does not verify or install the release binary.

### Blood commands not executed

```text
blood --version
blood check
blood test
blood build
```

No Blood result is claimed. No experimental workspace is created because committing untested syntax/manifests would violate the Phase 0 constraints.

## Cross-platform status

| Target | NEXUS Rust evidence | Blood evidence | Combined readiness |
|---|---|---|---|
| Linux x86-64 | Baseline CI passed | Official release/source exists; not executed here | Tooling proof still required |
| Windows x86-64 | Baseline CI passed | Official release is experimental; not executed here | Experimental only |
| macOS Intel | Baseline CI passed | Cross-compile target documented; no release host binary/no Blood CI for target | Gap requiring product decision |
| macOS arm64 | No current NEXUS CI leg | Official release target | Both sides not yet validated together |
| Linux arm64 | Not a current NEXUS desktop CI leg | Official release and release CI evidence | Out of current NEXUS validated matrix |

## Deliverable validation boundary

These Phase 0 files are Markdown design/audit documents. They introduce no executable Blood code, Rust API, database schema, feature flag, dependency, package, installer or release workflow. Link and whitespace checks can be performed without a compiler; semantic Rust/Blood checks remain CI/toolchain-gated.

## Required follow-up after PR CI

Record, without rerunning unnecessarily:

- PR CI run URL and per-job conclusions;
- any Markdown/link check if the repository adds one;
- exact commit SHA tested;
- whether failures are new or pre-existing;
- Blood checks as “not configured” rather than skipped-success.
