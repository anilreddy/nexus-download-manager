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
- GitHub Actions jobs for formatting, Clippy, tests and release builds on
  Windows, Ubuntu and macOS.

## Validation status

| Check | Status |
|---|---|
| Official GPUI Kit, GPUI, SQLx and tracing source API inspection | Reference source inspected and used to resolve CI API mismatches |
| Workspace manifest/target metadata | Passed with Cargo 1.99.0 using `cargo metadata --no-deps` (7 members) |
| Pinned Rust formatting | Passed in GitHub Actions with Rust 1.100.0 on Windows, Ubuntu and macOS |
| Pinned Rust dependency resolution and compilation | Passed in GitHub Actions on all three operating systems |
| `cargo test --workspace --all-targets` | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Clippy with warnings denied | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Release build | Passed in GitHub Actions on Windows, Ubuntu and macOS |
| Windows graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Linux graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| macOS graphical UI | Build and tests passed in CI; manual UI validation remains pending |
| Screenshots | Not captured |

GitHub Actions run `52136322789` passed the formatting, Clippy, test and release
checks on Rust 1.100.0 for all three operating systems. The sandbox still cannot
resolve crates.io dependencies directly, so these results are CI results rather
than a claim of a successful local build. Graphical interaction validation,
platform-specific notification validation, benchmarks and screenshots remain
outstanding.

## Outstanding work

1. Generate and review `Cargo.lock` for reproducible local and release builds.
2. Launch the native app in a graphical environment; test every visible
   interaction and both themes.
3. Capture validated screenshots and complete the platform matrix, including
   native notification behavior where applicable.
4. Review dependency advisories and add reproducible release artifacts only
   after validation.
5. Later phases: real transfer engines, resumption, networking and progress
   event integration. None of those behaviors is implemented here.
