# NEXUS Download Manager

> **Current scope: Phase 3 — HTTP/HTTPS and BitTorrent.** The native Rust/GPUI
> application performs real single-stream and segmented HTTP/HTTPS transfers,
> including pause, resume, retry, cancellation and recovery. The Phase 3
> BitTorrent adapter uses a pinned `rqbit` integration with validated v1
> metainfo/magnet input, persistent metadata and paused startup recovery.
> Phase 3 automated and graphical acceptance remains in progress.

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

See [HTTP engine design](docs/http-engine.md),
[BitTorrent engine design](docs/torrent-engine.md) and
[configuration reference](docs/configuration.md).

## Phase 3 implementation

- Validated BitTorrent v1 `.torrent` files, file URLs and magnet sources.
- Magnet metadata resolution before managed-torrent creation and safe handling
  of unresolved upstream handles.
- SQLite persistence for torrent files, pieces, trackers and original metainfo.
- Paused recovery for interrupted tasks without automatically starting active
  transfers; terminal records remain available for retry/cancel operations.
- Runtime torrent speed-limit settings and aggregate HTTP/BitTorrent speeds.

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
No full Phase 3 CI pass or graphical BitTorrent acceptance is claimed yet.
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

**Included in Phase 3:** pinned `rqbit` BitTorrent v1 networking, magnet and
metainfo validation, persistent torrent metadata, paused recovery and UI routing.

**Not included:** BitTorrent v2/hybrid input, HTTP web seeds, browser extensions,
automatic updates and cloud sync. Known engine limitations and validation items
are listed in [docs/http-engine.md](docs/http-engine.md) and
[docs/torrent-engine.md](docs/torrent-engine.md).

## License

See [LICENSE](LICENSE).
