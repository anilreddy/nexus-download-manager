# Phase 1 storage compatibility

## 1. What Phase 1 does

Phase 1 **opens no database, writes no migration and changes no schema.** `bloodflow.core.StorageConfig`
exists so a start-up can validate and report the storage settings a migrated build will use:

| Field | Default | Validation |
| --- | --- | --- |
| `database_path` | `""` (use the platform application-data location) | empty or a path; the path is not opened in Phase 1 |
| `checkpoint_interval_ms` | `2000` | `250..=60000` |
| `verify_on_complete` | `true` | — |

`BLOODFLOW_DATABASE_PATH` overrides `database_path` through `bloodflow.session.from_env`, so the value a future
Blood storage layer receives is already configurable, validated and reportable. The path is
configuration, not a secret: it may be logged, unlike a credential.

There is no `bloodflow.storage` package. Creating one now would be an empty package whose only content
is a promise: the Blood SQLite surface (`.Db` capability, a database package) has not been
assessed for production use, and the Phase 0 decision is that persistence is the last thing to move
because a mistake there is unrecoverable user data.

## 2. The existing schema, which is not up for negotiation

The Rust product owns the database today:

- SQLite opened with WAL journalling, `synchronous = Full`, `busy_timeout = 5s`, a pool of 4;
- migrations applied by `sqlx::migrate!` from `crates/nexus-storage/src/migrations` — an ordered,
  checksummed chain of eight files (`0001_initial` … `0008_strict_network`);
- repositories for tasks, settings, browser submissions, remote rules and adaptive resume state.

Any Blood storage layer must produce **byte-compatible** databases: same tables, same columns,
same types, same migration table and checksums. A Blood writer that adds a column the Rust reader
does not expect is a downgrade hazard; a Blood writer that rewrites a migration is unrecoverable.

## 3. Compatibility plan

| Step | Phase | Gate before proceeding |
| --- | --- | --- |
| 1. Assess Blood's SQLite surface (`.Db` capability, the `pkg/bsqlite` package, its statement API and its transaction limits) | 2 (research only) | written assessment with the exact API surface and failure modes |
| 2. Read-only port: a Blood tool that opens the existing database, reads task rows and prints them | 3 | never writes; runs against a copy of a real database |
| 3. Repository port behind a flag: Blood writes tasks, Rust reads them, and the reverse | 3 | crash-ordering tests (kill between every write pair), WAL behaviour, `busy_timeout` parity, and a Rust↔Blood interleaving replay |
| 4. Single-owner handover: one process owns the file at a time, enforced at start-up | 3 | a second opener refuses instead of corrupting; lock behaviour verified on all hosts |
| 5. Migrations become Blood's responsibility | 4 | the full chain replays from an `0001`-era database to current with identical checksums |

Hard rules for every step:

- **No destructive migration, ever** — no `DROP`, no column removal, no table rewrite, no in-place
  schema upgrade that cannot be rolled back by keeping the previous file.
- **No silent repair.** A corrupt database is reported, never truncated "to recover".
- **Backups before upgrades**, and an upgrade that fails leaves the previous file intact.
- Phase 1 ships none of this; it ships the contract and the configuration the steps need.

## 4. What the foundation already guarantees to a future storage layer

- `TaskId` is canonical text, so a stored identifier parses back into an equal `TaskId`
  (`ids_tests.blood` asserts the round trip).
- `State` is a stable snake_case vocabulary, so a stored state string does not depend on the enum's
  declaration order.
- `TaskSnapshot.revision` is the monotonic counter a storage layer reconciles against; the event
  bus is explicitly not a source of truth, so a missed event can never be persisted as state.
- `EngineError.code` is stable text, so a failure stored today is readable by tomorrow's build.
