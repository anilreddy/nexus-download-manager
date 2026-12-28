# Architecture

## Scope

NEXUS Phase 1 is a native metadata and settings application. It does **not**
download files. The HTTP and Torrent crates contain protocol identifiers and
future interfaces only; they contain no sockets, requests, trackers, DHT, peer
connections, magnet resolution, or piece verification.

## Crate boundaries

| Crate | Responsibility | Must not do |
|---|---|---|
| `nexus-core` | Domain models, validation, configuration, events, queue/scheduler contracts, statistics | Open a database or own a GPUI entity |
| `nexus-platform` | Async filesystem and notification adapters, application path discovery | Perform transfers |
| `nexus-storage` | SQLx SQLite connection options, migrations, repositories, settings and task persistence | Depend on GPUI or access user secrets |
| `nexus-ui` | GPUI entities, semantic themes, navigation, reusable rows, screens and command snapshots | Block the UI thread or perform I/O directly |
| `nexus` (`crates/nexus-app`) | Native application startup and the Tokio storage worker | Mix rendering and persistence logic |
| `nexus-http`, `nexus-torrent` | Protocol contracts for later engine implementations | Implement network behavior in Phase 1 |

## UI-to-storage path

`NexusView` owns a GPUI `Entity` of visible state and receives `UiSnapshot`s
through a single-slot Tokio watch receiver. Its bounded `UiCommandSink` uses `try_send` for
commands. A dedicated Tokio runtime runs on a named `nexus-storage` thread.
That worker exclusively owns `SqlitePool`, serializes settings and task
commands, and sends the resulting snapshots back to GPUI. Shutdown uses an
independent watch signal, then closes the pool; it cannot be blocked behind a
full command queue.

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
persists metadata only; it does not claim that a transfer started.

### Startup and notification scope

`start_minimized` and `launch_at_login` are persisted user preferences only in
Phase 1. They do not change native window visibility or operating-system
auto-start registration; those integrations remain follow-up work. The
notification port currently has a tracing-only sink. It does not deliver a
native operating-system notification, and no native notification behavior is
claimed as validated.

## Observability and errors

`tracing-subscriber` reads `RUST_LOG` when present; otherwise the saved logging
preference is applied at startup (default `info`). Storage failures retain
error details in logs and produce short, non-sensitive UI errors. `thiserror`
defines domain and adapter errors; `anyhow` handles application startup and
worker orchestration. No `unsafe` code is used in NEXUS crates.

## Future engine contracts

`DownloadEngine`, `EngineEvent`, queue and scheduler types describe lifecycle
boundaries for a later implementation. They are interfaces, not a simulated
downloader. A future engine must implement lifecycle transitions and events
before any transfer behavior is enabled.
