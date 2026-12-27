# File map

```text
Cargo.toml, rust-toolchain.toml, rustfmt.toml Workspace and Rust formatting/toolchain pins
crates/nexus-app/src/{main.rs,app.rs}       Native entry point and Tokio worker
crates/nexus-core/src/                     Domain, config, events, engine contracts
crates/nexus-storage/src/{database.rs,repository.rs}
crates/nexus-storage/src/migrations/       Embedded SQLite schema migrations
crates/nexus-storage/tests/persistence.rs  SQLx integration tests
crates/nexus-platform/src/                 Filesystem, notifications, paths
crates/nexus-ui/src/theme/                 Dark/light/semantic design tokens
crates/nexus-ui/src/state/                 GPUI entity, snapshots, commands, demo data
crates/nexus-ui/src/components/            Download rows and feedback states
crates/nexus-ui/src/layout/                Sidebar and application shell
crates/nexus-ui/src/screens/               Dashboard, Downloads, Settings, Add Download
crates/nexus-http/src/lib.rs               HTTP protocol contract only
crates/nexus-torrent/src/lib.rs            BitTorrent protocol contract only
docs/                                      Architecture and validation reports
assets/                                    Future application assets
.github/workflows/ci.yml                   Cross-platform automated checks
```

The workspace intentionally keeps transfer engines out of the application
dependencies in Phase 1. The UI's Add Download flow creates task metadata and
explicitly says that no transfer has started.
