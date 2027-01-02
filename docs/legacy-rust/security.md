# Security and safety notes

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

This is an implementation and validation reference, not a completed security
audit. The Phase 3 implementation baseline at commit `b93877a` passed CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285),
but real-network transfers, failure-path recovery and hands-on graphical
acceptance remain outstanding.

## Implemented safeguards

- **Source and protocol validation:** BitTorrent input is restricted to v1
  magnet/metainfo handling. Metainfo reads are bounded to 16 MiB; unsupported
  v2/hybrid input is not accepted as a supported Phase 3 source.
- **Output-path containment:** torrent filesystem storage validates path
  components and rejects absolute paths, traversal and platform-prefix escapes
  beneath the selected download directory.
- **HTTP finalization:** temporary files use validated paths and non-overwriting
  atomic finalization. URL credentials are redacted from diagnostics.
- **SQLite persistence:** repository queries use bound parameters. File contents
  are not stored in SQLite; metadata and resume state are stored separately.
- **Dependency pinning:** `Cargo.lock` pins the build. The local zbus patch and
  `librqbit-utp` source revision are documented in [Dependencies](dependencies.md).
- **Focused zbus backport:** RUSTSEC-2026-0724 is addressed in the vendored zbus
  5.19.0 source with regression tests. CI checks the path source explicitly; no
  advisory is ignored. The advisory job still reports six allowed
  unmaintained-crate warnings.

## Remaining risks and incomplete coverage

- Upstream unresolved-metadata deletion in `librqbit` still contains an
  `expect` panic hazard at `crates/librqbit/src/session.rs:1465` in the pinned
  source. BloodFlow has a guard and reconciliation logic, but that behavior has not
  been exercised in a real-network recovery test.
- Persistence tests do not yet fully cover companion-cleanup failure paths or
  metadata rollback. Successful migrations and ordinary metadata tests do not
  establish crash atomicity.
- Paused startup recovery and session reconciliation have automated coverage,
  not a demonstrated interrupted real-swarm transfer/restart test.
- The configured seeding ratio and duration are not currently enforced as
  terminate conditions. Do not treat them as a completed seeding policy.
- `max_peer_connections` is an upstream default **per-torrent** limit, not a
  strict global cap across all torrents. Runtime connection-setting changes do
  not reconfigure existing handles; see [Configuration](configuration.md).
- Native notifications use `notify-rust`; tracing remains a diagnostic
  fallback. A successful build does not prove desktop notification delivery,
  and the connection token must remain outside logs and shared settings.
- Native path, rename and window behavior varies by OS and filesystem. Windows,
  Ubuntu and macOS Intel CI do not cover every filesystem or macOS arm64.

For executable checks and the manual acceptance boundary, see
[Testing and acceptance](testing.md).
