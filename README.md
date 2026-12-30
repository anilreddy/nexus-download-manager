# NEXUS Download Manager

A desktop download manager for Windows, macOS and Linux, built with Rust and GPUI.

NEXUS supports HTTP/HTTPS downloads and BitTorrent v1 transfers in one application.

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

NEXUS is currently in beta. Please report problems through [GitHub Issues](https://github.com/anilreddy/nexus-download-manager/issues). Include your operating system and steps to reproduce the issue.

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

## License

See [LICENSE](LICENSE).
