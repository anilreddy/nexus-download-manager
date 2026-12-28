# Dependencies

| Dependency | Purpose | Phase 1 note |
|---|---|---|
| GPUI Kit 1.1.0 | Native GPUI application, components, icons and theme integration | Uses GPUI Kit's re-exported GPUI; no competing GPUI dependency |
| Tokio | Async runtime, bounded MPSC commands, watch snapshots/shutdown, async filesystem and pool tasks | Runtime is owned by the storage worker thread |
| SQLx 0.9.1 | Async SQLite pool, migrations, typed queries and transactions | Runtime + SQLite + macros + migrate features |
| Serde / serde_json | Domain serialization and configuration representations | No network serialization in Phase 1 |
| TOML | Validated application configuration | Settings are also persisted in SQLite |
| tracing / tracing-subscriber | Structured logs and `RUST_LOG` filtering | Detailed errors stay in logs |
| anyhow / thiserror | Startup context and typed domain/adapter errors | No panic-based error flow in production paths |
| UUID | Stable task identifiers | Random UUIDs for saved metadata |
| async-trait | Object-safe future engine/platform interfaces | Contracts only for engine traits |
| tempfile | Isolated test directories | Development dependency only |
| zbus 5.19.0 (local backport) | D-Bus transport used by the Linux GPUI/AccessKit dependency chain | Vendored security patch; see [Security and data handling](security.md) |

Version requirements and feature flags are centralized in the root
`Cargo.toml`, except for the standalone manifest of the vendored zbus package.
GPUI Kit's own dependency graph determines its compatible GPUI and native
graphics versions. `Cargo.lock` is committed and was accepted by Cargo 1.100.0
in CI run `52149107142`; the advisory scan reported 888 locked dependencies.

The root `[patch.crates-io]` entry replaces only zbus 5.19.0 with the reviewed
local source in `vendor/zbus/zbus`. It does not replace zbus 6.9.0, which remains
in the lockfile for other consumers. The maintained GPUI/AccessKit releases
still require zbus 5, and their zbus 6 migrations were not released when this
backport was prepared. The patch is not an audit exception; its source and
regression tests are checked separately because `cargo-audit` scans registry
sources only.

The SQLx migration checksum is stabilized with `.gitattributes` (`*.sql text
eol=lf`) because cross-platform SQLx migration hashing can otherwise differ.
