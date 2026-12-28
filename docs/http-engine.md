# HTTP engine design (Phase 2)

## Scope

`nexus-http` implements real HTTP/HTTPS transfers. BitTorrent remains a
Phase 3 concern and is not implemented here.

## Components

| Module | Responsibility |
|---|---|
| `url` | Validate http/https URLs; redact credentials for logs; redirect safety (no https→http downgrade) |
| `filename` | Content-Disposition parsing (RFC 5987 `filename*` first, then `filename`), URL fallback, Unicode |
| `range` | `Content-Range` parsing/validation, `Content-Length` parsing |
| `limiter` | Token-bucket speed limiter (global + per-download), live rate changes |
| `client` | reqwest client (rustls, TLS validation never disabled), HEAD probe with ranged-GET fallback, redirect policy with configurable limit |
| `engine` | `DownloadEngine` implementation: lifecycle, retries, single-stream and segmented transfers, pause/resume/cancel, persistence, recovery |

## Lifecycle

Domain states are the eight Phase 1 states. Engine phases map onto them:

- Probing, verifying, finalizing → `Initializing`
- Retry loop → stays `Downloading` (retry count persisted)
- Pause → flush + sync, then `Paused`
- Resume → `Initializing` (re-probe) → `Downloading`
- `Failed` → retry is a recovery operation that resets the task to
  `Queued` directly; the domain transition table keeps `Failed`
  terminal for ordinary transitions.

## Probing

HEAD first; on 405/501, a ranged GET (`bytes=0-0`). The probe records
total size, ETag, Last-Modified, `Accept-Ranges`, `Content-MD5` (stored
for reporting only, never trusted as sole integrity proof) and the
filename (Content-Disposition, then URL).

## Single-stream

Streaming `chunk()` reads (64 KiB network chunks), bounded writes,
flush every 1 MiB, `sync_all` at end and on pause. A `Range` header
resumes from the validated partial-file length. A 200 response to a
ranged request, or a 416, restarts from zero. Any 206 response is
validated against the requested range, including a 206 to an
un-ranged request.

## Segmented

Eligible only when the server advertises `Accept-Ranges: bytes`, the
size is known and at least twice the minimum segment size (default
1 MiB), and more than one segment is configured. Boundaries are
computed by `segment_boundaries` (contiguous, non-overlapping, cover
the file). The temp file is preallocated with `set_len`; each segment
opens its own file handle and seeks to its start offset, so writers
never overlap. Segments retry independently with the same backoff
policy. Any segment failure after retries fails the download; saved
segment progress lets a later resume continue the remaining segments.
Files that are too small, servers without range support, and any
segment error that indicates ranges are unsupported fall back to
single-stream.

## Pause / resume

Pause is cooperative: the stream/segment loops check a flag per chunk,
then flush, sync, persist progress and land in `Paused`. Resume
re-probes and compares validators with `ResumeMetadata::matches`
(ETag first, else Last-Modified): a changed resource restarts from
zero. The partial file length is reconciled with recorded progress;
a missing or oversized partial file also restarts the download.

## Finalization

Completion requires every byte written, flushed and synced, and the
downloaded count equal to the known total (when known). The temp file
is renamed onto the final path (`atomic_finalize`); an existing file
is never silently overwritten — `unique_final_path` appends ` (1)`,
` (2)`, … The temp file lives in the destination directory as a
hidden `.filename.<id>.part` file and is removed on cancel when
`delete_temp_on_cancel` is set (default true).

## Scheduling and limits

A semaphore bounds global concurrent downloads. Segment concurrency
is bounded per download. Progress events are throttled to one per
250 ms (plus segment-completion and final events) and persisted at
most every 5 s during a transfer. Speed limits use token buckets
(global shared across all streams of all downloads; per-download
created per run). Retries use exponential backoff with up to 25%
jitter, capped at 30 s, for network errors and 429/5xx responses
only. The event channel is bounded (256); progress emission uses
`try_emit` so a slow consumer never blocks a transfer.

## Security

- TLS validation is never disabled (reqwest rustls, default verifier).
- Only http/https URLs; redirects limited and https→http refused.
- Filenames are sanitized (last path segment only, no separators,
  control characters, or Windows-reserved device names) and joined
  with `safe_join`, which refuses `..` components.
- Credentials in URLs are used for Basic auth only and never logged
  (`redacted_url`).
- Error messages shown in the UI never contain paths or credentials.
- No whole-file buffering: network chunks are written as they arrive.

## Limitations (honest)

- No proxy configuration beyond reqwest's environment-variable proxy
  support; no per-download proxy setting.
- No checksum verification against a server-provided digest
  (`Content-MD5` is stored, not verified); integrity rests on byte
  counts and range validation.
- No SSE/WebSocket or bandwidth reporting beyond the engine's own
  speed tracker.
- Disk-space is checked only by preallocation/write failure; there is
  no pre-flight free-space query (no portable std API).
- The global concurrent-download limit is fixed at engine
  construction; changing it in Settings applies after restart.
  Segment count, speed limits and retry policy apply live.
- UI interaction (clicking Pause/Resume in the native window) has not
  been manually validated in a graphical environment; the wiring is
  covered by command-level tests only.
