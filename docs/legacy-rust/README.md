# Archived documentation — the retired Rust implementation

Everything in this directory documents the Rust application that shipped the NEXUS betas. It is kept
as a record and is not maintained. Active development is the Blood workspace in
[`blood/`](../../blood/workspace.blood); the archive notice is [`LEGACY-RUST.md`](../../LEGACY-RUST.md).

Each document carries the same banner. They were moved here unchanged apart from that banner and the
repair of links that the move itself broke — no content was rewritten, and no file was deleted.

| Document | What it recorded |
| --- | --- |
| [`release-inventory.md`](release-inventory.md) | The retirement itself: both NEXUS beta releases, all 19 assets with IDs and sizes, the two tags that were kept, and the API results that confirmed the deletion. |
| [`beta-release.md`](beta-release.md) | The retired beta pipeline: two workflows that no longer exist in this repository, and the manual acceptance checklist a beta publisher had to walk. |
| [`architecture.md`](architecture.md) | Crate boundaries, the worker model, and how the GPUI shell talked to the engines. |
| [`http-engine.md`](http-engine.md) | The HTTP/HTTPS engine: segmentation, resume, retry policy, validation. |
| [`torrent-engine.md`](torrent-engine.md) | BitTorrent v1 over the backported `librqbit`, including the session-file and path safeguards. |
| [`configuration.md`](configuration.md) | The TOML configuration keys, defaults and validation of the Rust application. |
| [`cross-platform.md`](cross-platform.md) | Per-platform build requirements, packaging and the limits of each runner. |
| [`dependencies.md`](dependencies.md) | Dependency inventory, the vendored `rqbit`/`zbus` backports and the RUSTSEC reasoning behind them. |
| [`file-map.md`](file-map.md) | Which file owned which responsibility, including the two GitHub scripts. |
| [`testing.md`](testing.md) | The Rust test strategy, the fixture layout and the smoke jobs. |
| [`security.md`](security.md) | The threat notes: loopback bridge, token handling, update signing, path escapes. |
| [`performance.md`](performance.md) | Measured numbers from the Rust build and what they did and did not cover. |
| [`phase4-scheduling.md`](phase4-scheduling.md) | The scheduling and concurrency phase proposal for the Rust engine. |
| [`ui-audit.md`](ui-audit.md) | The interface audit and the icon/window findings behind the GPUI shell. |
| [`build-report.md`](build-report.md) | The captured build and test output of the final Rust state. |
| [`browser-integration.md`](browser-integration.md) | The extension-to-bridge protocol as the Rust application implemented it. |
| [`screenshots/README.md`](screenshots/README.md) | Why the repository holds no screenshots, and what an honest one would require. |

## Reading order for a port

If you are porting something to Blood, the useful pairs are `http-engine.md` with
`blood/nexus/download`, `torrent-engine.md` with the (unimplemented) torrent member's scope note, and
`configuration.md` with `blood/nexus/core/src/config.blood`. Read the Blood tests, not the Rust code,
for what the product is held to now.
