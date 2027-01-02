# Configuration reference (Phase 3)

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

Settings are stored in two places: `config.toml` in the application
directory is the fallback, and `UserSettings` persisted in SQLite is
authoritative once the application has run. Invalid values are rejected
with a typed error; the application falls back to safe defaults and
reports the problem instead of starting with an invalid configuration.

## Downloads

| Setting | Type | Default | Valid range | Notes |
|---|---|---|---|---|
| `downloads.default_directory` | path | platform Downloads folder | existing or creatable directory | Empty means platform default |
| `downloads.max_concurrent_downloads` | u8 | 5 | 1–64 | Fixed at engine construction; changing it applies after restart |
| `downloads.max_segments_per_download` | u8 | 4 | 1–16 | 1 = single-stream only; applies live to new downloads |
| `downloads.min_segment_size_bytes` | u64 | 1,048,576 | ≥ 65,536 | Files smaller than twice this are never segmented |
| `downloads.global_speed_limit_bps` | u64 | 0 | any | 0 = unlimited; applies live |
| `downloads.per_download_speed_limit_bps` | u64 | 0 | any | 0 = unlimited; applies live to new downloads |
| `downloads.connect_timeout_secs` | u64 | 10 | 1–300 | Applies at engine construction |
| `downloads.request_timeout_secs` | u64 | 300 | 1–86,400 | Applies at engine construction |
| `downloads.max_redirects` | u8 | 5 | 0–20 | https→http downgrades are always refused |
| `downloads.max_retries` | u32 | 3 | 0–10 | Applies live; only network errors and 429/5xx are retried |
| `downloads.retry_base_delay_ms` | u64 | 500 | any | Exponential backoff base; capped at 30 s with up to 25% jitter |
| `downloads.delete_temp_on_cancel` | bool | true | — | Remove the `.part` file when a download is cancelled |
| `downloads.resume_on_startup` | bool | true | — | Interrupted active downloads are restored as Paused at startup |

## BitTorrent

| Setting | Type | Default | Valid range | Behavior |
|---|---|---|---|---|
| `torrent.max_peer_connections` | u32 | 512 | 1–4,096 | Default upstream peer limit; not a global cross-torrent connection cap |
| `torrent.max_connections_per_torrent` | u32 | 64 | 1–256 | Per-torrent limit used for newly added torrents |
| `torrent.max_concurrent_torrents` | u32 | 4 | 1–64 | Maximum active BloodFlow transfers; new and resumed transfers check this limit |
| `torrent.max_upload_speed_bps` | u64 | 0 | any | 0 = unlimited; session limiter and future torrents |
| `torrent.max_download_speed_bps` | u64 | 0 | any | 0 = unlimited; session limiter and future torrents |
| `torrent.enable_dht` | bool | true | — | DHT at session construction; changes apply after restart |
| `torrent.enable_trackers` | bool | true | — | Tracker discovery at session construction; changes apply after restart |
| `torrent.disk_io_concurrency` | u32 | 4 | 1–32 | Upstream torrent initialization concurrency; changes apply after restart |
| `torrent.seeding_ratio_per_mille` | u32 | 2000 | 0–1,000,000 | Reserved; ratio-based stopping is not enforced yet |
| `torrent.seeding_duration_secs` | u64 | 0 | any | Reserved; duration-based stopping is not enforced yet |

`max_peer_connections` is passed to upstream as the session's **default
per-torrent** peer limit; it is not a global cap across all torrents.
`max_connections_per_torrent` is supplied when resolving a magnet and adding a
new torrent. At runtime, changing either connection setting does not rewrite
existing upstream handles.

Speed-limit changes update the session limiter and future torrents. Existing
upstream handles retain the speed-limiter configuration they received when
added. See [BitTorrent engine design](torrent-engine.md) for recovery and
lifecycle limitations.

## Performance

| Setting | Type | Default | Valid range |
|---|---|---|---|
| `performance.max_ui_update_interval_ms` | u64 | 250 | 16–5,000 |

Progress events are emitted at most once per 250 ms per download
(plus segment-completion and final events) and persisted at most
every 5 s during a transfer, regardless of this setting; the setting
controls how often snapshots reach the UI.

## Example `config.toml`

```toml
[downloads]
default_directory = "/home/anil/Downloads"
max_concurrent_downloads = 3
max_segments_per_download = 4
min_segment_size_bytes = 1048576
max_retries = 3
delete_temp_on_cancel = true
resume_on_startup = true

[performance]
max_ui_update_interval_ms = 250

[torrent]
max_concurrent_torrents = 4
max_connections_per_torrent = 64
max_download_speed_bps = 0
max_upload_speed_bps = 0
enable_dht = true
enable_trackers = true
disk_io_concurrency = 4
```
