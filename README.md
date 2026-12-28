# NEXUS Download Manager

> **Phase 1 scope:** a native Rust/GPUI application shell for download metadata,
> settings and persistence. It does not download files or implement network
> transfer engines.

NEXUS is a modular desktop application foundation built with Rust, GPUI Kit,
Tokio and SQLx. It includes a dark/light native interface, sidebar navigation,
a clearly labeled demonstration dashboard, reusable download rows, an Add
Download metadata flow, persistent settings, and a dedicated asynchronous
storage worker.

## Current validation status

PR #2 validation run
[#43](https://github.com/anilreddy/nexus-download-manger/actions/runs/52150149734)
passed formatting, Clippy, workspace tests, release builds, the locked
dependency scan, and the Ubuntu zbus regression and native graphical smoke
steps on Rust 1.100.0. The latest main-branch run
[#44](https://github.com/anilreddy/nexus-download-manger/actions/runs/52203719540)
was still in progress at the time of this update. **This checkout has not been
compiled or tested locally**: the development sandbox could not resolve
crates.io dependencies. Manual graphical interaction review, Windows/macOS
screenshots, and validation on each shipped OS version remain pending. See
[the build report](docs/build-report.md) and
[cross-platform validation](docs/cross-platform.md).

## Quick start (after installing prerequisites)

Install Rust 1.100.0 or a compatible newer stable toolchain, plus the native
prerequisites for your OS. Then:

```sh
git clone <your-fork-url> nexus
cd nexus
cargo run -p nexus
```

The application reads `config.toml`, stores settings and saved task metadata in
SQLite, and keeps demonstration records in memory only. `NEXUS_DATA_DIR` can
redirect application data for isolated testing. Add Download stores metadata;
it never starts an HTTP request or BitTorrent networking operation.

## Documentation

- [Architecture](docs/architecture.md)
- [Dependencies](docs/dependencies.md)
- [File map](docs/file-map.md)
- [Build, test and outstanding-work report](docs/build-report.md)
- [Cross-platform prerequisites and matrix](docs/cross-platform.md)
- [Testing plan](docs/testing.md)
- [Performance and shutdown](docs/performance.md)
- [Security and data handling](docs/security.md)
- [Contributing](CONTRIBUTING.md)

## Development checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
```

The GitHub Actions workflow runs these checks and release builds on Windows,
Ubuntu and macOS. Passing CI on one operating system does not validate the
others.

## Phase boundaries

Included: native UI foundation, domain models, validated configuration,
SQLite migrations/repositories, asynchronous application wiring, tests and
observability.

Excluded from Phase 1: HTTP transfers, range requests, multi-segment downloads,
actual resumption, BitTorrent networking, magnet resolution, DHT, peers,
trackers, piece verification, browser extensions, automatic updates and cloud
sync. Future engine interfaces are contracts only.

## License

See [LICENSE](LICENSE).
