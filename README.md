# NEXUS Download Manager

> **Current scope: Phase 2 — HTTP/HTTPS downloads.** The native Rust/GPUI
> application now performs real single-stream and segmented HTTP/HTTPS
> transfers, including pause, resume, retry, cancellation and recovery.
> BitTorrent networking remains out of scope until Phase 3.

NEXUS is a modular, cross-platform desktop download manager built with Rust,
GPUI Kit, Tokio and SQLite. It includes dark/light/system appearance, download
queue and live progress, speed and ETA, configurable concurrency and speed
limits, safe file naming, and persistent transfer metadata.

## Phase 2 implementation

- HTTP and HTTPS with validated TLS, redirect limits and URL credential
  redaction.
- Server probing, filename derivation, streaming writes and validated byte
  ranges.
- Single-stream resume and optional segmented transfers with bounded
  concurrency and independent segment retries.
- Pause, resume, cancel, exponential retry with jitter, and startup recovery
  using ETag/Last-Modified validators.
- SQLite persistence, safe temporary paths and non-overwriting atomic
  finalization.
- Global and per-download speed limits, live progress, speed and ETA.
- GPUI controls for adding, pausing, resuming, retrying and cancelling
  downloads.

See [HTTP engine design](docs/http-engine.md) and
[configuration reference](docs/configuration.md).

## Validation status

The Phase 2 pull request CI run
[#58](https://github.com/anilreddy/nexus-download-manager/actions/runs/52225771649)
passed formatting, Clippy, workspace unit/integration tests, release builds
and the locked dependency advisory scan on Windows, Ubuntu and macOS. Ubuntu
also passed the native graphical smoke test. The post-merge main run
[#59](https://github.com/anilreddy/nexus-download-manager/actions/runs/52232253155)
must be checked for its final result before treating the main branch as
verified.

Automated CI and mock-server tests do not replace hands-on desktop acceptance.
Manual interaction testing, real-network performance measurements and visual
review of desktop screenshots remain outstanding. See
[testing status](docs/testing.md), [build report](docs/build-report.md) and
[performance notes](docs/performance.md).

## Quick start

Install Rust 1.100.0 or a compatible newer stable toolchain and the native
build prerequisites for your OS.

```sh
git clone https://github.com/anilreddy/nexus-download-manager.git
cd nexus-download-manager
cargo run -p nexus
```

The application stores settings, download tasks and resume metadata in SQLite.
Set `NEXUS_DATA_DIR` to use an isolated application data directory.

## Development checks

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
cargo build --workspace --release
```

GitHub Actions runs these checks and release builds on Windows, Ubuntu and
macOS.

## Phase boundaries

**Included in Phase 2:** real HTTP/HTTPS transfer, streaming, ranges,
segmentation, pause/resume/cancel, retries, recovery, persistence, speed
limits, UI integration and automated tests.

**Not included:** BitTorrent networking, magnet resolution, DHT, peers,
trackers, piece verification, browser extensions, automatic updates and cloud
sync. Known HTTP-engine limitations and validation items are listed in
[docs/http-engine.md](docs/http-engine.md).

## License

See [LICENSE](LICENSE).
