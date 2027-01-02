# Repository file map

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

This map describes the current Phase 3 code layout. Design and validation status
are documented separately; the presence of a file does not imply that its
behavior has received real-network or hands-on graphical acceptance.

## Workspace and application

| Path | Responsibility |
| --- | --- |
| `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` | Workspace membership, pinned Rust toolchain and reproducible dependency versions. |
| `.github/workflows/ci.yml` | Cross-platform format, lint, test, build, native smoke, zbus-backport and advisory checks. |
| `.github/workflows/phase-3-toolchain.yml` | Phase 3 toolchain/job configuration; consult the workflow itself for dispatched jobs. |
| `.github/scripts/ui-smoke.sh` | Ubuntu native startup/window/screenshot/close smoke; not a BitTorrent lifecycle test. |
| `.github/scripts/zbus-backport-check.sh` | Regression checks for the reviewed local zbus security patch. |
| `crates/nexus-app/src/main.rs` | Native application entry point. |
| `crates/nexus-app/src/app.rs` | Application lifecycle and coordination. |
| `crates/nexus-app/src/engines.rs` | HTTP/BitTorrent engine ownership and per-task recovery isolation. |
| `crates/nexus-app/src/browser.rs` | Desktop browser submissions, duplicate handling and loopback listener lifecycle. |
| `crates/nexus-app/src/notifications.rs` | Preference/cooldown gating for native notifications. |
| `crates/nexus-app/src/scheduling.rs` | Due-schedule execution and queue/task action dispatch. |

## Domain, transfer and platform crates

| Path | Responsibility |
| --- | --- |
| `crates/nexus-core/src/config.rs` | TOML/user configuration, defaults and validation, including torrent limits. |
| `crates/nexus-core/src/engine.rs`, `transfer.rs` | Transfer traits, task state and common engine types. |
| `crates/nexus-core/src/queue.rs`, `scheduler.rs`, `events.rs` | Queue, scheduling and application events. |
| `crates/nexus-core/src/phase4.rs`, `phase4_schedule.rs` | Phase 4 domain, occurrence planning and queue-limit planners. |
| `crates/nexus-http/src/engine.rs`, `client.rs` | HTTP/HTTPS transfer engine and client. |
| `crates/nexus-http/src/range.rs`, `filename.rs`, `url.rs` | Range, safe filename and URL handling. |
| `crates/nexus-http/src/limiter.rs` | HTTP transfer limiting. |
| `crates/nexus-http/tests/` | Mock-server engine tests and benchmark harnesses; not real-network measurements. |
| `crates/nexus-torrent/src/source.rs` | BitTorrent v1 magnet/metainfo parsing and the 16 MiB metainfo bound. |
| `crates/nexus-torrent/src/engine.rs` | `librqbit` adapter, torrent lifecycle, recovery and session reconciliation. |
| `crates/nexus-torrent/src/storage.rs` | Filesystem storage adapter and output-path safety. |
| `crates/nexus-platform/src/` | Paths, safe paths, filesystem support and native/tracing notification sinks. |

## Persistence and UI

| Path | Responsibility |
| --- | --- |
| `crates/nexus-storage/src/database.rs` | SQLite connection and migration execution. |
| `crates/nexus-storage/src/migrations/0001_initial.sql` | Initial application settings and download schema. |
| `crates/nexus-storage/src/migrations/0002_phase2_resume.sql` | HTTP resume metadata. |
| `crates/nexus-storage/src/migrations/0003_torrent_metadata.sql` | Torrent files, pieces, trackers and metainfo tables. |
| `crates/nexus-storage/src/repository.rs` | Settings/download/torrent metadata queries. |
| `crates/nexus-storage/src/phase4.rs`, `migrations/0004_phase4.sql` | Additive queues, organisation, schedules and Phase 4 settings. |
| `crates/nexus-storage/src/migrations/0005_browser_submissions.sql` | Persistent browser duplicate-key ownership without changing task rows. |
| `crates/nexus-storage/tests/persistence.rs` | Persistence regression coverage; companion-cleanup and metadata-rollback failure coverage remain incomplete. |
| `crates/nexus-ui/src/screens/` | Add, dashboard, downloads and settings screens. |
| `crates/nexus-ui/src/components/`, `layout/`, `state/`, `theme/` | Rows, feedback, shell, UI state and appearance. |

## Documentation and vendored code

| Path | Responsibility |
| --- | --- |
| `docs/architecture.md`, `http-engine.md`, `torrent-engine.md` | Engine design and limitations. |
| `docs/configuration.md`, `dependencies.md`, `security.md` | Configuration and supply-chain references. |
| `docs/testing.md`, `cross-platform.md`, `screenshots/README.md` | Current evidence and outstanding acceptance. |
| `docs/build-report.md`, `performance.md` | Explicitly historical Phase 2 evidence, not Phase 3 benchmarks. |
| `vendor/zbus/BACKPORT.md`, `vendor/zbus/zbus/` | Focused local zbus 5.19.0 security backport and its tests. |

For implementation constraints, read [BitTorrent engine](torrent-engine.md) and
[configuration](configuration.md) alongside this map.
