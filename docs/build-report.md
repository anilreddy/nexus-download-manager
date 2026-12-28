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
