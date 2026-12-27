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
| Committed lockfile and patched-source checks | Passed in CI run `52149107142` |
| Pinned Rust formatting | Passed in GitHub Actions with Rust 1.100.0 on Windows, Ubuntu and macOS |
| Pinned Rust dependency resolution and compilation | Passed in GitHub Actions on all three operating systems |
| `cargo test --workspace --all-targets` | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Vendored zbus security regression tests | Passed in the Ubuntu job of run `52149107142` |
| Clippy with warnings denied | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Release build | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Locked dependency advisory scan | Passed with no vulnerabilities and five allowed unmaintained warnings |
| Windows graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Linux graphical UI | Automated native smoke and timing check passed; manual interaction review remains pending |
| macOS graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Screenshots | Linux CI artifact generated; visual review and Windows/macOS captures pending |

GitHub Actions run `52149107142` passed the formatting, Clippy, test, release,
lockfile and advisory checks on Rust 1.100.0. The sandbox still cannot resolve
crates.io dependencies directly, so these results are CI results rather than a
claim of a successful local build. The Linux smoke measured a visible-window
startup of 1050 ms and shutdown after the close request of 284 ms in that run;
these are single-run observations, not a cross-platform performance baseline.

## Outstanding work

1. Launch the native app in a graphical environment; test every visible
   interaction and both themes, and review the generated screenshots.
2. Capture validated screenshots and complete the platform matrix, including
   native notification behavior where applicable.
3. Obtain repeatable performance measurements on each supported OS before
   claiming a production performance baseline.
4. Review the remaining unmaintained dependency warnings and any future
   upstream zbus 5 backport/release; do not hide advisories with ignores.
5. Later phases: real transfer engines, resumption, networking and progress
   event integration. None of those behaviors is implemented here.
