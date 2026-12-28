# Phase 2 build/test and outstanding-work report

## What Phase 2 implements

- Real HTTP/HTTPS download engine in `nexus-http` (see
  `docs/http-engine.md`): reqwest/rustls client, HEAD probing with
  ranged-GET fallback, redirect limits with https→http refusal,
  Content-Disposition/URL filename derivation, safe filenames and
  atomic finalization, single-stream and segmented transfers, pause /
  resume / cancel with ETag/Last-Modified revalidation, retry with
  exponential backoff and jitter, token-bucket speed limits, and
  SQLite-backed persistence and startup recovery (migration
  `0002_phase2_resume.sql`, additive only).
- 18 integration tests against a local mock HTTP server, 14 HTTP unit
  tests, a storage test for resume metadata/segments, and 2 benchmark
  tests (see `docs/performance.md` for measured numbers).
- UI wiring: Add Download starts a real transfer; download rows show
  live speed/ETA and Pause/Resume/Retry/Cancel buttons; the dashboard
  shows total live throughput; Settings exposes segments, retries and
  recovery preferences. The application worker owns the engine and
  forwards throttled progress snapshots to the view.
- Configuration reference in `docs/configuration.md`.

## Phase 2 local validation (2026-12-28, Rust 1.100.0, Linux sandbox)

| Check | Status |
|---|---|
| `cargo test -p nexus-core -p nexus-platform -p nexus-storage -p nexus-http` | Passed (core 27, platform 5, storage 5 incl. resume round-trip, http lib 14, http integration 18, benchmarks 2) |
| `cargo test -p nexus-ui --lib` | Passed (10) — required installing `libxkbcommon-x11` from the Ubuntu archive; `apt-get update` stalled in this sandbox |
| `cargo fmt --all -- --check` | Passed |
| `cargo clippy -p nexus-core -p nexus-platform -p nexus-storage -p nexus-http --all-targets -- -D warnings` | Passed |
| `cargo test --workspace --all-targets` | Passed, exit 0 — core 27, http lib 14, http integration 18, benchmarks 2, storage 5, platform 5, ui lib 10, plus app 1 and torrent 1 (two 0-test binaries also reported ok) |
| `cargo build --workspace --release` | Passed — `target/release/nexus` built (49.5 MB, 4m 31s on this sandbox) |
| Cross-platform CI (Windows/Linux/macOS) | Not run locally; the GitHub Actions workflow is unchanged and must run on the PR |

## Not verified locally

- Manual UI interaction in a graphical environment (clicking
  Pause/Resume in the native window). The wiring is covered by
  command-level tests only.
- Windows and macOS builds/tests; Linux only, locally.
- Performance on real networks: loopback benchmarks only.
- One sandbox-only fix was needed to link the UI tests locally:
  `libxkbcommon-x11.so.0` was installed from the Ubuntu archive and
  the `libxkbcommon-x11.so` linker symlink was created by hand
  (the `libxkbcommon-x11-dev` package did not install cleanly).
  This is a local environment quirk, not a code change; CI
  installs its own system dependencies.

# Phase 1 build/test and outstanding-work report

## What is implemented in source

- Modular Cargo workspace with core, platform, storage, HTTP/torrent contracts,
  UI and native application crates.
- Domain task/protocol/status models, validation, queue/scheduler/event
  contracts, statistics and typed TOML configuration.
- SQLx SQLite pool configuration, embedded migrations, settings/task
  repositories, transaction support and persistence tests.
- GPUI Kit native application shell, semantic dark/light themes, nine sidebar
  destinations, dashboard, downloads list, settings and Add Download metadata
  flow. Demo and saved records are separate.
- Dedicated Tokio storage worker, bounded command/snapshot channels, structured
  logging, generic UI errors and graceful shutdown.
- GitHub Actions jobs for formatting, Clippy, tests, release builds and a locked
  dependency advisory scan on the supported CI targets.
- A committed lockfile and a focused, documented local zbus 5.19.0 security
  backport for the Linux D-Bus dependency chain.

## Validation status

| Check | Status |
|---|---|
| Official GPUI Kit, GPUI, SQLx and tracing source API inspection | Reference source inspected and used to resolve CI API mismatches |
| Workspace manifest/target metadata | Passed with Cargo 1.99.0 using `cargo metadata --no-deps` (7 members) |
| Committed lockfile and patched-source checks | Passed in CI run #43 |
| Pinned Rust formatting | Passed in GitHub Actions with Rust 1.100.0 on Windows, Ubuntu and macOS |
| Pinned Rust dependency resolution and compilation | Passed in GitHub Actions on all three operating systems |
| `cargo test --workspace --all-targets` | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Vendored zbus security regression tests | Passed in the Ubuntu job of run #43 |
| Clippy with warnings denied | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Release build | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Locked dependency advisory scan | Passed with no vulnerabilities and five allowed unmaintained warnings |
| Windows graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Linux graphical UI | Automated native smoke passed; screenshot artifact generated; visual review pending |
| macOS graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Repeatable performance baseline | Not established; one Linux startup/shutdown observation only |

PR #2 validation run
[#43](https://github.com/anilreddy/nexus-download-manger/actions/runs/52150149734)
passed formatting, Clippy, tests, release builds, lockfile checks and the
dependency advisory scan on Rust 1.100.0. The Linux smoke measured a
visible-window startup of 1050 ms and shutdown after the close request of
284 ms in that run; these are single-run observations, not a cross-platform
performance baseline.

The latest main-branch run
[#44](https://github.com/anilreddy/nexus-download-manger/actions/runs/52203719540)
was still in progress when this report was updated. Its security job had passed;
the Ubuntu release build, Windows tests/build and macOS Clippy/tests/build were
still running. Recheck run #44 for the final result.

The development sandbox cannot resolve crates.io dependencies directly, so
these are GitHub Actions results rather than a claim of a successful local
build.

## Remaining validation outside remote repository automation

1. Manually exercise dark, light and System appearance, all nine sidebar
   destinations, Add Download validation, settings persistence, saved metadata
   persistence, error handling and clean shutdown in a graphical desktop
   session.
2. Visually review the Linux CI screenshot and capture validated Windows and
   macOS screenshots on real desktop sessions.
3. Obtain repeatable startup, shutdown, frame-time, database-lock and
   interaction measurements on each supported OS before claiming a performance
   baseline.
4. Review the remaining unmaintained dependency warnings and any future
   upstream zbus 5 backport/release; do not hide advisories with ignores.

These checks require actual desktop sessions and visual inspection; a passing
compile, unit-test suite or headless CI job must not be described as completing
them.

## Later phases (not Phase 1 completion criteria)

Real HTTP transfers, range requests, multi-segment downloads, actual
resumption, BitTorrent networking, magnet resolution, DHT, peers, trackers,
piece verification and transfer progress integration remain future-phase work.
The current HTTP and torrent crates expose contracts/protocol identification
only.
