# Dependency reference

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

Dependencies are pinned in `Cargo.lock`; the workspace uses Rust 1.100.0 (or a
compatible newer stable toolchain). Phase 3 CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
passed on commit `b93877a`, including its locked-dependency advisory scan. The
scan reported six allowed unmaintained-crate warnings, so this is not a claim
that every dependency is maintained or warning-free.

## Principal direct dependencies

| Dependency | Workspace use | Phase 3 note |
| --- | --- | --- |
| `tokio` | Async runtime, filesystem, synchronization and signals | Shared runtime across application and engines. |
| `sqlx` `0.9.1` | Async SQLite persistence | Bundled SQLite; migrations `0001`–`0003` provide settings, HTTP resume and torrent metadata. |
| `reqwest` `0.12` | HTTP/HTTPS clients | TLS uses `rustls`; HTTP and BitTorrent metadata retrieval remain separate paths. |
| `librqbit`, `librqbit-core`, `librqbit-bencode` `9.1.0` | BitTorrent v1 protocol engine and metainfo | Exact versions are pinned in `nexus-torrent`; no BitTorrent v2/hybrid support is claimed. |
| `gpui-kit` `1.1.0` | Native application-facing UI facade | Its matching GPUI component/assets line is pinned at the workspace level; do not add a competing GPUI facade. |
| `serde`, `toml`, `uuid` | Configuration, serialization and identifiers | Configuration uses bounded, validated defaults. |

The root workspace manifest is authoritative for features and versions. The
crate manifests under `crates/*/Cargo.toml` show which crates consume each
dependency.

## Focused patches

### Local zbus security backport

`vendor/zbus/zbus` patches registry `zbus` `5.19.0` through the root
`[patch.crates-io]` entry. The maintained GPUI/AccessKit dependency line still
requires zbus 5, while its zbus 6 migration is not released. The patch addresses
RUSTSEC-2026-0724 with focused received-message decoding changes and regression
tests. A separate zbus 6.10.0 registry package remains in the lockfile.

`cargo-audit` scans registry sources, not this local path package. CI therefore
checks the lockfile source explicitly, runs the backport tests and does not hide
the patch with an advisory ignore. See [Security](security.md) and
[`vendor/zbus/BACKPORT.md`](../../vendor/zbus/BACKPORT.md).

### Live torrent rate-limit backport

`vendor/rqbit` contains the library crates from `rqbit` `v9.1.0` (commit
`4309d38769ef93f6ee4f01a1ab147009a197fa8f`). The focused backport stores one
shared limiter per managed torrent and exposes live rate updates, including
after pause/resume. The root patch entries keep BloodFlow's direct bencode/core
dependencies on the same crate identities. See
[`vendor/rqbit/BACKPORT.md`](../../vendor/rqbit/BACKPORT.md); the Apache-2.0 license
is retained in that directory.

The locked registry `zbus` and `zvariant` packages are `6.10.0` and `5.15.2`
respectively, covering RUSTSEC-2026-0740 and RUSTSEC-2026-0741. The zbus 5
path backport is still tested separately; no advisory is ignored.

### `librqbit-utp` source revision

The root manifest pins `librqbit-utp` to upstream commit
`f119a999657d66fe2c2322613428241ce8a69f23`. That revision changes the `ringbuf`
requirement to the maintained 0.5 line and updates its lockfile; the uTP
implementation is unchanged. The resolved registry lock currently selects
`ringbuf` `0.5.3`.

## Validation boundary

A successful lockfile/advisory job does not prove runtime safety, dependency
compatibility on every platform, or real-network behavior. Keep dependency
updates reproducible and rerun the cross-platform checks after changing the
lockfile. macOS arm64 and hands-on graphical acceptance remain unvalidated.
