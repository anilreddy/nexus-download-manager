# BloodFlow Download Manager

**Powered by Blood.**

A desktop download manager for Windows, macOS and Linux, built with Rust and GPUI.

BloodFlow supports HTTP/HTTPS downloads and BitTorrent v1 transfers in one application.

## Features

- HTTP and HTTPS downloads with resume support.
- Segmented downloads with independent retries.
- BitTorrent v1 downloads from torrent files and magnet links.
- Pause, resume, retry and cancel controls.
- Download progress, speed and estimated time remaining.
- Saved tasks and settings, with recovery after restarting the app.
- Dark, light and system appearance options.

## Download

Visit the [GitHub Releases](https://github.com/anilreddy/nexus-download-manager/releases) page for available builds.

BloodFlow is currently in beta. Please report problems through [GitHub Issues](https://github.com/anilreddy/nexus-download-manager/issues). Include your operating system and steps to reproduce the issue.

## Build from source

Install a recent stable Rust toolchain and the native build dependencies required by GPUI for your operating system.

```sh
git clone https://github.com/anilreddy/nexus-download-manager.git
cd nexus-download-manager
cargo run -p nexus
```

To build an optimized executable:

```sh
cargo build --workspace --release
```

## Development checks

Run these before submitting a change:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace --all-targets
```

## Documentation

- [Blood engine migration Phase 0](docs/blood-migration/README.md)
- [HTTP/HTTPS engine](docs/http-engine.md)
- [BitTorrent engine](docs/torrent-engine.md)
- [Configuration](docs/configuration.md)
- [Testing guide](docs/testing.md)

## Coming from NEXUS

BloodFlow is the same application under a new name. Nothing you already have moves: the data
directory keeps its name, `nexus.db` keeps its name, `NEXUS_DATA_DIR` still points at your data, and
an existing configuration file keeps the `application.name` it was written with. The package names an
installed updater already looks for (`NEXUS-<version>-<platform>.<ext>`, `NEXUS.exe`,
`Contents/MacOS/NEXUS`) are unchanged for this release, so update checking keeps working.

What changed is what the product is called and how it looks: the window title, the sidebar, onboarding,
the About line, the download engine's user agent, the browser extension titles and descriptions, the
icons, and these documents. The full list — and every reference the rename deliberately left in place
— is in [the branding migration record](blood/docs/phase2-branding-bloodflow.md).

## License

See [LICENSE](LICENSE).
