# HTTP engine design (Phase 2)

> **ARCHIVED — describes the retired Rust implementation.**
>
> Active development of BloodFlow is the Blood workspace in [`blood/`](../../blood/workspace.blood).
> This document is kept as a historical record: it is not maintained, and it describes no shipped
> feature. See [`LEGACY-RUST.md`](../../LEGACY-RUST.md) for what was archived and where it lives.

## Scope

`nexus-http` implements real HTTP/HTTPS transfers. BitTorrent remains a
Phase 3 concern and is not implemented here.

## Components

| Module | Responsibility |
|---|---|
| `url` | Validate HTTP/HTTPS URLs; redact credentials for logs; redirect safety (no HTTPS-to-HTTP downgrade) |
| `filename` | Content-Disposition parsing (RFC 5987 `filename*` first, then `filename`), URL fallback, Unicode |
| `range` | Content-Range parsing/validation and Content-Length parsing |
| `limiter` | Shared token-bucket limiters for global, per-download and queue-assigned rates, with live rate changes |
| `client` | reqwest client (rustls, TLS validation never disabled), HEAD probe with ranged-GET fallback, redirect policy |
| `engine` | DownloadEngine implementation: lifecycle, retries, single-stream and segmented transfers, pause/resume/cancel, persistence and recovery |

## Lifecycle and transfer behavior

- Probing, verifying and finalizing map to the domain `Initializing` state.
- Retry attempts keep the task in `Downloading`; retry count is persisted.
- Pause checks are cooperative, then flushes/syncs and persists progress.
- Resume re-probes and compares saved ETag, or Last-Modified when ETag is
  unavailable. A changed resource restarts from zero.
- Interrupted active tasks are recovered as Paused. Missing or inconsistent
  partial-file state is reset rather than trusted.
- A global semaphore bounds downloads; segment workers are bounded per task.
- Single-stream and segmented workers share the task's queue limiter, so a
  queue allocation covers all segments rather than multiplying by segment count.
- Progress events are throttled and emitted through a bounded non-blocking
  event channel.

## Probing and filenames

HEAD is attempted first; on 405/501 the client uses a ranged GET
(`bytes=0-0`). The probe records total size, ETag, Last-Modified,
`Accept-Ranges`, `Content-MD5` and a filename from Content-Disposition or
the URL. `Content-MD5` is currently stored as metadata only; it is not verified
against the completed file and must not be treated as proof of integrity.

## Single-stream

Response bodies are read as bounded chunks and written incrementally. The file
is flushed periodically and synced at completion and pause. A Range request
resumes from the validated partial-file length. A 200 response to a ranged
request, or a 416, restarts from zero. A 206 response is checked against the
requested range.

## Segmented

Segmentation is eligible only when the server advertises byte ranges, size is
known and at least twice the configured minimum segment size, and more than
one segment is configured. Boundaries are contiguous, non-overlapping and
cover the file. The temp file is preallocated; each segment opens its own file
handle and seeks to its start offset. Segment retries are independent. If
range support is unavailable, the engine falls back to single-stream.

## Finalization and safety

- TLS validation remains enabled (reqwest rustls default verifier).
- Redirects are limited and HTTPS-to-HTTP downgrade is refused.
- Only HTTP/HTTPS URLs are accepted; URL credentials are not written to logs.
- Filenames are sanitized and joined with safe path handling.
- Partial files are stored in the destination directory with task-specific
  names; finalization avoids silently overwriting an existing file.
- Network data is streamed; the engine does not buffer whole files in memory.

## Known limitations

- No checksum verification against a server-provided digest. Content-MD5 is
  retained for diagnostics only; byte counts and range validation do not
  provide cryptographic integrity.
- No pre-flight disk-space estimate; allocation/write errors surface failures.
- Proxy configuration is limited to environment-variable behavior; no
  per-download proxy setting.
- The global concurrent-download limit is fixed at engine construction and
  applies after restart when changed.
- UI controls are covered by command-level tests, but manual graphical
  interaction acceptance remains outstanding.
- Real-network throughput, peak memory and cross-platform performance
  baselines have not been established.

See [testing](testing.md), [configuration](configuration.md) and
[performance](performance.md) for release acceptance details.
