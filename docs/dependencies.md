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

Version requirements and feature flags are centralized in the root
`Cargo.toml`. GPUI Kit's own dependency graph determines its compatible GPUI
and native graphics versions. A lockfile must be generated and reviewed with
Cargo before a reproducible release; no `Cargo.lock` currently exists.

The SQLx migration checksum is stabilized with `.gitattributes` (`*.sql text
eol=lf`) because cross-platform SQLx migration hashing can otherwise differ.
