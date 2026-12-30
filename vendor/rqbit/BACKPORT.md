# Local librqbit 9.1.0 security/rate-limit compatibility patch

This directory contains the library crates from the official `rqbit` `v9.1.0`
tag (commit `4309d38769ef93f6ee4f01a1ab147009a197fa8f`). The desktop/binary
application is not included. The Apache-2.0 license is retained in `LICENSE`.

NEXUS needs to change a torrent's download budget while that torrent is active.
Upstream 9.1.0 keeps each live torrent's `Limits` private and creates a new
limiter when a paused torrent becomes live. This backport makes a focused API
change:

- store one `Arc<Limits>` on `ManagedTorrentShared`;
- reuse that limiter when constructing a live state;
- expose `ManagedTorrent::set_rate_limits` and `rate_limits` so callers can
  update active, initializing, and paused torrents without re-adding them.

The peer, tracker, piece-selection, and storage implementations are unchanged.
The root `[patch.crates-io]` entries also patch the internal library crates so
NEXUS's direct bencode/core dependencies and `librqbit` use the same crate
identities. No advisory is ignored.
