<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/icons/nexus-mark-dark.svg">
  <source media="(prefers-color-scheme: light)" srcset="assets/icons/nexus-mark-light.svg">
  <img alt="NEXUS Download Manager — layered N identity" src="assets/icons/nexus-mark-light.svg" width="112" height="112">
</picture>

**A native HTTP/HTTPS and BitTorrent downloader for Windows, macOS and Linux.**

NEXUS is a modular desktop download manager built with Rust, GPUI Kit, Tokio
and SQLite. It combines a dense Classic workspace with live transfer details,
persistent metadata, and restrained platform-native materials.

[![CI](https://github.com/anilreddy/nexus-download-manager/actions/workflows/ci.yml/badge.svg?branch=arena%2F00eb42ea-nexus-download-manger)](https://github.com/anilreddy/nexus-download-manager/actions/workflows/ci.yml)
[![Phase 3 toolchain](https://github.com/anilreddy/nexus-download-manager/actions/workflows/phase-3-toolchain.yml/badge.svg?branch=arena%2F00eb42ea-nexus-download-manger)](https://github.com/anilreddy/nexus-download-manager/actions/workflows/phase-3-toolchain.yml)
[![License](https://img.shields.io/github/license/anilreddy/nexus-download-manager?label=license&color=0A0A0A&labelColor=E6F321)](LICENSE)

[Current UI work](https://github.com/anilreddy/nexus-download-manager/pull/9) ·
[UI audit](docs/ui-audit.md) · [Features](#features) ·
[Validation](#validation-status) · [Quick start](#quick-start)

![NEXUS Option E application icon](assets/icons/nexus-app-icon-256.png)

**Brand identity:** Option E — the layered N mark, used consistently in the desktop executable, installers, macOS app bundle, Linux desktop integration and repository artwork. See [brand assets](assets/icons/README.md).

## Features

- Native HTTP/HTTPS transfers with redirect limits, TLS validation and URL
  credential redaction.
- BitTorrent v1 `.torrent` files and magnet links through the pinned `rqbit`
  integration, with persistent metadata and paused startup recovery.
- Single-stream and segmented HTTP transfers, bounded concurrency, independent
  segment retries, pause, resume, retry, cancellation and recovery.
- Live progress, speed, ETA and aggregate engine throughput in a dense table.
- SQLite-backed task, settings and torrent metadata persistence.
- Safe file naming, validated destination paths, non-overwriting atomic
  finalization and strict torrent output-path checks.
- Dark, light and System appearance controls, with a compact Classic Dense
  layout and a separate Overview.
- Windows 11 Mica and macOS blurred/translucent panel treatments; Linux keeps
  opaque surfaces.

See [HTTP engine design](docs/http-engine.md),
[BitTorrent engine design](docs/torrent-engine.md) and the
[configuration reference](docs/configuration.md).

## Classic Dense and platform materials

**Classic Dense** is the default workspace: a compact sidebar, summary metrics
and a table with filename, protocol, status, size, progress/speed and actions.
**Overview** provides metric cards and an explicitly labeled mock activity
chart. Demo rows are always distinguished from saved records.

The interface retains dark and light themes. Windows 11 uses GPUI Kit's Mica
backdrop; macOS uses its blurred backdrop with translucent panels. GPUI Kit
1.1.0 does not expose a separate native Liquid Glass variant, so the macOS
treatment is Liquid Glass-inspired rather than a claim of native macOS 26
Liquid Glass.

## Interface screenshot

The Ubuntu UI smoke job captures `nexus-linux.png` from the running application
and uploads it as `nexus-linux-ui-<run-id>`. You can retrieve the capture from
the [latest CI run](https://github.com/anilreddy/nexus-download-manager/actions)
and review it before using it as visual acceptance evidence.

The development sandbox could not download the Azure-hosted artifact (the
redirect failed with `EOF`), so no screenshot is embedded or represented as
reviewed here. Windows and macOS screenshot captures remain pending. See
[Screenshot provenance](docs/screenshots/README.md) for the artifact details.

## Phase 2: HTTP/HTTPS implementation

- Streaming writes and validated byte ranges.
- ETag/Last-Modified resume validators and safe temporary paths.
- Global and per-download speed limits.
- GPUI controls for adding, pausing, resuming, retrying and cancelling
  downloads.

## Phase 3: BitTorrent implementation

- Validated BitTorrent v1 `.torrent` files, file URLs and magnet sources.
- Magnet metadata resolution before managed-torrent creation and a guard
  against the upstream unresolved-metadata deletion panic.
- SQLite persistence for torrent files, pieces, trackers and original metainfo.
- Paused recovery for interrupted tasks without automatically starting active
  transfers; terminal records remain available for retry/cancel operations.
- Session reconciliation, companion-file cleanup, per-task recovery isolation,
  rollback safeguards and strict output-path validation.
- Runtime torrent speed-limit settings and aggregate HTTP/BitTorrent speeds.

## Validation status

PR #6, **Add Phase 3 BitTorrent engine and recovery validation**, was merged
into `main`. The current Classic Dense/interface work is tracked by
[PR #9](https://github.com/anilreddy/nexus-download-manager/pull/9).

Historical implementation commit `b93877a` passed CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
on Ubuntu, Windows and macOS Intel, including the locked-dependency advisory
scan and Ubuntu's native graphical startup/close smoke. The advisory scan
reported six allowed unmaintained-crate warnings; a clean scan does not resolve
those warnings.

For the current interface branch, the badges above show the live status. CI
success does not replace hands-on desktop acceptance or release sign-off.

Real BitTorrent swarm transfer, real-network benchmarks, hands-on graphical
acceptance with reviewed screenshots, macOS arm64 validation, native Liquid
Glass validation and release validation remain outstanding. See
[testing status](docs/testing.md), [build report](docs/build-report.md),
[performance notes](docs/performance.md) and the
[Phase 3 implementation status](docs/torrent-engine.md#implementation-and-validation-status).

## Download

- [View the v0.1.0-beta.1 pre-release](https://github.com/anilreddy/nexus-download-manager/releases/tag/v0.1.0-beta.1)
- [Download the beta source archive](https://github.com/anilreddy/nexus-download-manager/archive/refs/tags/v0.1.0-beta.1.zip)
- [Download the current branch source](https://github.com/anilreddy/nexus-download-manager/archive/refs/heads/arena/00eb42ea-nexus-download-manger.zip)

The beta release is a **pre-release** and currently has no uploaded binary
assets. Build the application using the instructions below; release-package
validation remains pending.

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
current workflow. Release candidates still require a separate release review;
CI success is not merge or release sign-off.

## Phase boundaries

**Included in Phase 2:** real HTTP/HTTPS transfer, streaming, ranges,
segmentation, pause/resume/cancel, retries, recovery, persistence, speed
limits, UI integration and automated tests.

**Included in Phase 3:** pinned `rqbit` BitTorrent v1 engine integration, magnet
and metainfo parsing, persistent torrent metadata, paused recovery and UI
routing.

**Included in Phase 4:** additive queue/organisation/scheduling persistence,
schedule runtime and settings controls, browser transport and desktop
submission plumbing, persistent duplicate suppression and native notification
adapters. Browser and native-notification behavior still requires the manual
acceptance steps in [docs/testing.md](docs/testing.md).

**Not included:** BitTorrent v2/hybrid input, HTTP web seeds, automatic updates
and cloud sync. Known engine limitations and validation items are listed in
[docs/http-engine.md](docs/http-engine.md) and
[docs/torrent-engine.md](docs/torrent-engine.md).

## License

See [LICENSE](LICENSE). NEXUS icon artwork is original to this repository and
is distributed under the same license.
