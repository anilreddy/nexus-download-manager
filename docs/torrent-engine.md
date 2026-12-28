# BitTorrent engine design (Phase 3)

## Scope

The `nexus-torrent` crate adapts the pinned `librqbit` 9.1.0 integration to the
NEXUS download-engine contract. It supports BitTorrent v1 `.torrent` files,
HTTP(S) `.torrent` URLs, `file:` URLs and v1 magnet links. BitTorrent v2 and
hybrid input and HTTP web seeds are rejected rather than silently misinterpreted.
Metainfo downloads and local reads are bounded at 16 MiB.

NEXUS owns task identity, lifecycle state, SQLite snapshots, event delivery and
output-path validation. `librqbit` owns peer discovery, the peer wire protocol,
piece scheduling and piece verification. The storage adapter rejects unsafe or
duplicate output paths and never materializes padding entries as user files.

## Persistence and recovery

Migration `0003_torrent_metadata.sql` adds normalized torrent metadata, file,
piece and tracker tables. Original metainfo bytes are stored when available so
a saved task can be reconstructed without fetching its source again. Loading
validates indices, offsets, sizes, paths, piece hashes and the metadata invariant
checks before returning it to the engine.

Before `rqbit` loads its session file, NEXUS removes known terminal/cancelled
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
unresolved magnet;
NEXUS checks metadata first and returns a controlled error for that case instead
of invoking the panic path.

Runtime speed-limit changes update the session limiter and future torrents.
Existing upstream handles retain their original limiter configuration.

## Validation status

Parser, storage, lifecycle and session-reconciliation unit coverage is present.
CI status is tracked in [testing status](testing.md). A real-swarm transfer and
hands-on graphical acceptance remain required; unit tests and the launch smoke
test do not claim either.
