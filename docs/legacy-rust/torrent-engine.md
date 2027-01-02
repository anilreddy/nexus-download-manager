# BitTorrent engine design (Phase 3)

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Scope

The `nexus-torrent` crate adapts the pinned `librqbit` 9.1.0 integration to the
BloodFlow download-engine contract. It supports BitTorrent v1 `.torrent` files,
HTTP(S) `.torrent` URLs, `file:` URLs and v1 magnet links. BitTorrent v2 and
hybrid input and HTTP web seeds are rejected rather than silently misinterpreted.
Metainfo downloads and local reads are bounded at 16 MiB.

BloodFlow owns task identity, lifecycle state, SQLite snapshots, event delivery and
output-path validation. `librqbit` owns peer discovery, the peer wire protocol,
piece scheduling and piece verification. The storage adapter rejects unsafe or
duplicate output paths and never materializes padding entries as user files.

## Persistence and recovery

Migration `0003_torrent_metadata.sql` adds normalized torrent metadata, file,
piece and tracker tables. Original metainfo bytes are stored when available so
a saved task can be reconstructed without fetching its source again. Loading
validates indices, offsets, sizes, paths, piece hashes and the metadata invariant
checks before returning it to the engine.

Before `rqbit` loads its session file, BloodFlow removes known terminal/cancelled
entries and their companion metainfo/bitfield files so they cannot be recreated
by the upstream restoration pass or reused as stale piece state. Unknown legacy
entries are retained and forced paused instead of being deleted blindly.
Startup recovery never starts an active transfer automatically. Missing
nonterminal torrents are added paused; restored active handles are paused;
completed and failed records remain saved when no handle can be restored.
Saved metainfo is checked against the stored info hash before use.

## Lifecycle safeguards

Magnet metadata is resolved with a list-only request before a managed torrent is
created. Cancellation and retry delete upstream handles without deleting files.
Task deletion is refused when upstream cancellation fails so the saved task is
not orphaned. The pinned upstream deletion implementation can panic for an
unresolved magnet. BloodFlow checks metadata first and returns a controlled error
for that case instead of invoking the panic path.

BloodFlow's focused `librqbit` backport shares one limiter between managed and live
torrent state. Runtime queue-rate changes therefore update existing active
handles as well as future torrents; the limiter composition includes BloodFlow's
session cap and the assigned queue share. Queue rates are derived from the
persisted queue on each resume, not saved as independent unlimited defaults.
Connection-limit changes are not applied retroactively to existing handles.

## Implementation and validation status

Parser, storage, lifecycle and session-reconciliation unit coverage is present.
For PR #6's implementation baseline commit `b93877a`, CI run
[`52264319285`](https://github.com/anilreddy/nexus-download-manager/actions/runs/52264319285)
passed Ubuntu, Windows, macOS Intel and the locked-dependency advisory scan.
The PR is open against `main`, not merged or released.

The Ubuntu native smoke passed application startup/window/close checks only; it
does not create, pause, resume or delete a torrent. A controlled real-swarm
transfer and restart test, hands-on graphical acceptance with reviewed
screenshots, real-network benchmarks and macOS arm64 validation remain
outstanding. Unit tests and CI do not establish those behaviors. See
[testing status](testing.md) for the full acceptance boundary.
