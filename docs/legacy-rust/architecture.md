# Architecture

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Scope

BloodFlow Phase 3 implements HTTP/HTTPS and BitTorrent download engines on the
Phase 1 foundation. `nexus-http` implements single-stream and segmented HTTP
transfers, while `nexus-torrent` adapts the pinned `librqbit` engine for strict
BitTorrent v1 metainfo and magnet parsing. Both engines support lifecycle
state, persistence and paused startup recovery; see `docs/http-engine.md` and
`docs/torrent-engine.md`. These implementation statements are distinct from
current CI results and outstanding acceptance in [Testing and acceptance](testing.md).

## Crate boundaries

| Crate | Responsibility | Must not do |
|---|---|---|
| `nexus-core` | Domain models, validation, configuration, events, queue/scheduler contracts, statistics | Open a database or own a GPUI entity |
| `nexus-platform` | Async filesystem and notification adapters, application path discovery | Perform transfers |
| `nexus-storage` | SQLx SQLite connection options, migrations, repositories, settings and task persistence | Depend on GPUI or access user secrets |
| `nexus-ui` | GPUI entities, semantic themes, navigation, reusable rows, screens and command snapshots | Block the UI thread or perform I/O directly |
| `nexus` (`crates/nexus-app`) | Native application startup and the Tokio worker (storage + HTTP and optional torrent engines) | Mix rendering and persistence logic |
| `nexus-http` | HTTP/HTTPS engine: client, probing, ranges, segments, retry, pause/resume, recovery | Disable TLS validation; buffer whole files in memory |
| `nexus-torrent` | BitTorrent source/storage adapters and the `librqbit` engine lifecycle | Bypass output-path validation or persist unverified metadata |

## UI-to-storage path

`NexusView` owns a GPUI `Entity` of visible state and receives `UiSnapshot`s
through a single-slot Tokio watch receiver. Its bounded `UiCommandSink` uses `try_send` for
commands. A dedicated Tokio runtime runs on a named `nexus-storage` thread.
That worker exclusively owns `SqlitePool`, the `HttpEngine` and the optional
`TorrentEngine`, serializes settings and task commands, and sends the resulting
snapshots back to GPUI.
Engine events are forwarded into the same snapshot stream, throttled to the
UI update interval. Shutdown uses an independent watch signal, then shuts
the engine down and closes the pool; it cannot be blocked behind a full
command queue.

Database and filesystem calls are `async`; rendering never calls a repository.
The bounded command queue intentionally applies backpressure to the storage
worker rather than creating unbounded work. Snapshot replacement is coalesced
by the view; no fake transfer progress is generated. The directory editor uses
GPUI's window-aware `update_in` path to synchronize clean drafts. Dirty edits
and failed saves are preserved instead of being overwritten by a later snapshot.
Directory writes carry a UUID request ID, and the worker returns a matching
`SettingsSaveResult`; a stale snapshot cannot acknowledge a newer draft.

`InputState::set_value` deliberately does not emit `InputEvent::Change` in
GPUI Kit 1.1.0. The view therefore initializes and synchronizes input values
explicitly, and only user input events mark the directory draft dirty. UI
helpers use precise `use<>` capture bounds so Rust 2024 does not retain mutable
render-context borrows in their returned GPUI elements.

## Configuration and data

`AppConfig` loads `config.toml` and validates its application name, concurrent-task
limit and UI update interval. `UserSettings` are persisted in SQLite so the
theme and application preferences survive restart. The initial TOML file is a
fallback, not a second authoritative settings store. Invalid configuration is
reported through structured tracing and the UI uses safe defaults.

SQLite uses SQLx's bundled SQLite backend, WAL journal mode, `NORMAL`
synchronization, a five-second busy timeout, and a small pool (four connections
for file-backed databases, one for private in-memory databases) to avoid SQLite
writer contention. Migration `0001_initial.sql` creates settings, tasks and an
index. SQL statements use bind parameters. Task updates use a
transaction when a state change needs multiple rows. A malformed existing
database is reported as storage corruption; the application does not silently
destroy it.

Demo tasks are constructed in memory with `TaskOrigin::Demo` and are never
inserted into SQLite. Saved tasks use `TaskOrigin::Persisted`. Add Download
starts a real HTTP/HTTPS or BitTorrent transfer through the appropriate
engine; demo rows never start one. Phase 2 adds migration
`0002_phase2_resume.sql` (resume validators and a `download_segments` table),
and Phase 3 adds `0003_torrent_metadata.sql` for torrent metadata, files,
pieces, trackers and original metainfo without altering the HTTP schema.

### Startup and notification scope

`start_minimized` and `launch_at_login` are persisted user preferences only in
Phase 1. They do not change native window visibility or operating-system
auto-start registration; those integrations remain follow-up work. The
notification port uses a native `notify-rust` sink for operating-system
delivery, with structured tracing retained as a diagnostic fallback when a
desktop service is unavailable. Native delivery still requires manual
acceptance on each target desktop; CI compilation is not proof of delivery.

## Observability and errors

`tracing-subscriber` reads `RUST_LOG` when present; otherwise the saved logging
preference is applied at startup (default `info`). Storage failures retain
error details in logs and produce short, non-sensitive UI errors. `thiserror`
defines domain and adapter errors; `anyhow` handles application startup and
worker orchestration. No `unsafe` code is used in BloodFlow crates.

## Engine contracts

`DownloadEngine` is implemented by `HttpEngine` and `TorrentEngine`;
`EngineEvent` carries throttled progress (with speed and ETA), status changes,
errors and completion. HTTP probing/verifying/finalizing are reported as
`Initializing`; retries keep the task `Downloading`; a `Failed` task can be
retried by resetting it to `Queued` as a recovery operation. BitTorrent uses
the same task identity and event contract while `librqbit` owns peer wire
protocol, piece scheduling and verification. See `docs/http-engine.md` and
`docs/torrent-engine.md` for the full designs.
