# NEXUS Download Manager

> **Current scope: Phase 3 — HTTP/HTTPS and BitTorrent.** The native Rust/GPUI
> application implements single-stream and segmented HTTP/HTTPS transfers,
> including pause, resume, retry, cancellation and recovery. The Phase 3
> BitTorrent adapter uses a pinned `rqbit` integration with strict v1
> metainfo/magnet parsing, persistent metadata and paused startup recovery.
> The Phase 3 CI baseline passed on Windows, Ubuntu and macOS Intel. Real-network
> BitTorrent transfer and hands-on graphical acceptance remain outstanding.

NEXUS is a modular, cross-platform desktop download manager built with Rust,
GPUI Kit, Tokio and SQLite. It includes dark/light/system appearance, download
queue and live progress, speed and ETA, configurable concurrency and speed
limits, safe file naming, and persistent transfer metadata.

## HTTP/HTTPS implementation (Phase 2)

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
- Magnet metadata resolution before managed-torrent creation and a guard against
  the upstream unresolved-metadata deletion panic.
- SQLite persistence for torrent files, pieces, trackers and original metainfo.
- Paused recovery for interrupted tasks without automatically starting active
  transfers; terminal records remain available for retry/cancel operations.
- Session reconciliation, companion-file cleanup, per-task recovery isolation,
  rollback safeguards and strict output-path validation.
- Runtime torrent speed-limit settings and aggregate HTTP/BitTorrent speeds.

## Validation status

PR #6, **Add Phase 3 BitTorrent engine and recovery validation**, is open against
`main`; it has not been merged or released. CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
passed completely for implementation commit `b93877a`:

- Ubuntu, Windows and macOS Intel jobs passed.
- The locked-dependency advisory scan passed. It reported six allowed
  unmaintained-crate warnings; a clean scan does not resolve those warnings.
- Ubuntu's automated native graphical smoke passed startup, visible-window,
  nonempty-screenshot, close-handling and exit-code checks. Earlier Phase 2
  smoke timings remain historical, not current performance benchmarks.

The historical Phase 1/2 runs `52150149734`, `52225771649`, `52232253155` and
`52203719540` passed, but they validate earlier Phase 1/2 code rather than this
BitTorrent revision. Successful CI and mock-server tests do not replace
hands-on desktop acceptance.

Real BitTorrent swarm transfer, real-network benchmarks, hands-on graphical
acceptance with reviewed screenshots, macOS arm64 validation, and
merge/release sign-off remain outstanding. See [testing status](docs/testing.md),
[build report](docs/build-report.md), [performance notes](docs/performance.md)
and [Phase 3 implementation status](docs/torrent-engine.md#implementation-and-validation-status).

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

GitHub Actions runs these checks on Windows, Ubuntu and macOS Intel in the
current Phase 3 workflow. Release candidates still require a separate release
review; CI success is not merge or release sign-off.

## Phase boundaries

**Included in Phase 2:** real HTTP/HTTPS transfer, streaming, ranges,
segmentation, pause/resume/cancel, retries, recovery, persistence, speed
limits, UI integration and automated tests.

**Included in Phase 3:** pinned `rqbit` BitTorrent v1 engine integration, magnet
and metainfo parsing, persistent torrent metadata, paused recovery and UI routing.

**Not included:** BitTorrent v2/hybrid input, HTTP web seeds, browser extensions,
automatic updates and cloud sync. Known engine limitations and validation items
are listed in [docs/http-engine.md](docs/http-engine.md) and
[docs/torrent-engine.md](docs/torrent-engine.md).

## License

See [LICENSE](LICENSE).
