# Phase 0 implementation audit

This is a source audit of baseline `d87da37816ef82ca008f119e5a74776eea1df58c`, not a restatement of older phase documentation. The inspected tree contains ten Rust workspace crates, vendored `rqbit` and `zbus` patches, browser extension sources, scripts, and cross-platform workflows. Static inventory found approximately 32,523 relevant source lines and 214 Rust `#[test]`/`#[tokio::test]` attributes. Those counts are not test results.

## Responsibility map

| Area | Current owner | Observed implementation | Migration boundary |
|---|---|---|---|
| Domain and engine abstraction | `nexus-core` | Typed protocols, tasks, lifecycle status, resume/torrent metadata, settings, bounded engine events, queues, schedules, rules, bandwidth allocation, retry and speed helpers | Keep language-neutral concepts; do not expose Rust layout or Tokio types across a future boundary |
| HTTP/HTTPS transfer | `nexus-http` | `reqwest` with rustls, safe redirect policy, probing, streaming, adaptive ranges, retry, nested limits, durable checkpoints, pause/resume/cancel/recovery, SHA-256 hint verification | First experimental Blood candidate, one narrow slice at a time; Rust remains default |
| BitTorrent/magnets | `nexus-torrent` plus pinned `librqbit 9.1.0` | v1 magnet/metainfo validation, trackers/DHT/peer wire/pieces/upload delegated to `librqbit`; NEXUS adds persistence, lifecycle, limits, recovery, and guarded storage | Keep in Rust for Phase 1; no credible simple Blood replacement exists |
| Persistence | `nexus-storage` | SQLx, bundled SQLite, WAL, `FULL` synchronous mode, four-connection file pool, seven additive migrations, transactional task/resume/torrent/queue/rule repositories | Keep behind Rust repositories; no Blood SQLite access or schema changes |
| Orchestration | `nexus-app` | Dedicated Tokio worker thread, engine registry/router, startup recovery, one-second queue/schedule tick, UI commands, event projection, settings, backup/restore lifecycle | Remains authoritative policy and provider-selection layer |
| Desktop UI | `nexus-ui` / GPUI Kit | Bounded command sink and latest-value watch snapshots; UI renders persisted/demo tasks separately | No migration; consume stable app snapshots only |
| Browser bridge | `nexus-browser`, `nexus-app::browser`, `browser-extensions` | Authenticated IPv4 loopback API, strict payload/body bounds, extension-origin CORS, persistent deduplication, rule application; extension never reads request headers | No direct engine binding; continue through app orchestration |
| Remote management | `nexus-remote`, `nexus-app::remote` | Optional, disabled and loopback-only by default; token auth, rate limiting, bounded bodies/pages, SSE hub, backup/rules APIs | No direct engine binding; continue through app orchestration |
| Platform and file paths | `nexus-platform` | OS data paths, native notifications, filename/destination validation, unique final paths and same-directory rename | Keep in Rust until equivalent behavior is proven on all filesystems |
| Diagnostics/maintenance | `nexus-maintenance` | Rotating owner-only redacted log, bounded event index, user-created export, SQLite integrity/backup/rollback restore, signed update staging | Keep in Rust; do not send secrets or native errors over a prototype ABI |
| Build/test/release | Cargo workspace and `.github/workflows` | Rust 1.100, edition 2024, unsafe forbidden, format/Clippy/tests/release builds on Windows, Ubuntu, macOS Intel; Linux benchmarks, UI smoke, zbus check; advisory scan | Blood checks must be isolated and non-blocking until all gates pass |

## Current architecture and lifecycle

### Engine interface

`DownloadEngine` currently exposes `protocol`, `create_task`, `inspect`, `pause`, `resume`, per-task rate-limit set/get, `cancel`, and `shutdown`. It has no distinct `start` operation:

- HTTP and torrent `create_task` start immediately unless the task is `Paused` or `Queued`.
- `resume` is also the start path for `Pending`, `Queued`, `Paused`, and retryable `Failed` tasks.
- `WorkerEngines` aliases `Https` to the registry's single `HttpEngine` entry.
- The registry supports one engine per protocol, not parallel providers for one protocol.

This implicit create/start coupling is the main contract issue to resolve before coexistence. It must not be copied into a language boundary.

### HTTP/HTTPS

Observed behavior includes:

- URL and redirect validation, including refusal of HTTPS-to-HTTP downgrade.
- HEAD probing with ranged-GET fallback, filename extraction, ETag/Last-Modified, range support, content length, `Content-MD5`, and optional `X-Checksum-Sha256` capture.
- Direct streaming for unknown/no-range bodies and adaptive segmented transfer for eligible resources. Adaptive work uses 1–32 workers, host-learned budgets, global/per-task/queue token buckets, safe `Content-Range` checks, and server-rejection backoff.
- Direct, uniquely reserved outputs for new downloads and compatibility with legacy `.part` paths. Segmented files are preallocated and written through positioned file handles.
- Five-second SQLite checkpoints plus periodic `sync_all`; pause and shutdown request cooperative interruption, sync file data, and persist resumable state.
- Recovery revalidates size and validators, discards inconsistent partial state, and restores active records as paused.
- Optional SHA-256 verification uses `X-Checksum-Sha256`. `Content-MD5` is stored but deliberately not trusted or verified.

Older `docs/http-engine.md` claims there is no checksum verification; source has since added the optional SHA-256 path. The implementation, not that stale statement, is authoritative.

### BitTorrent

The adapter intentionally supports BitTorrent v1 only. It rejects v2/hybrid metadata and web seeds. Metainfo reads are bounded, paths and trackers are validated, duplicate/non-UTF-8/traversal/symlink/reserved-name cases are rejected, and output uses guarded positioned I/O.

`librqbit` owns swarm discovery, tracker/DHT, peer-wire, piece scheduling and verification, and upload. NEXUS owns task mapping, saved metainfo, session reconciliation, limits, state projection and storage policy. Startup sanitizes the upstream session, removes known terminal companions, validates destinations, and forces restored handles paused before NEXUS recovery.

The configured seeding ratio and duration are not enforced. `seeding_time_secs` is reported as zero, and a completed task becomes terminal to the NEXUS monitor even if the upstream handle can seed. This is a current feature gap, not work for the Blood prototype.

### Scheduling and concurrency

The app runs queue and schedule reconciliation every second. Queue starts are deterministic by priority/position, respect global and per-queue concurrency, assign a nonzero queue rate before start, and avoid interpreting a zero allocation as an unlimited engine rate. HTTP has a fixed construction-time global task semaphore; live settings update several limits but not that semaphore. Torrent checks active handles against `max_concurrent_torrents` before start/resume.

### SQLite and recovery

SQLite uses bound queries, foreign keys, WAL, a five-second busy timeout, and bundled SQLite. Migrations are additive and store task state, HTTP validators/segments, normalized torrent metadata, queues/organisation/schedules, browser deduplication, rule audit/notification overrides, and adaptive HTTP fields. Unsigned Rust `u64` values are checked before conversion to SQLite `INTEGER`.

There is deliberate dual state during a transfer: an in-memory engine snapshot plus periodically durable SQLite state. Startup recovery treats SQLite and files as untrusted input and revalidates them. A future Blood provider must not open the database independently; two writers with different lifecycle rules would make this duality worse.

### App communication, browser and remote bridges

The desktop UI sends commands over bounded MPSC (capacity 32) and receives latest-only watch snapshots. Engine events share a bounded channel (capacity 256). Browser and remote handlers call `WorkerEngines`, never protocol implementations directly. Browser requests are authenticated on IPv4 loopback and headers are currently rejected by the desktop handler; authenticated/cookie download forwarding is therefore not implemented. Remote management is disabled by default and requires explicit approval for non-loopback binding.

### Errors and diagnostics

Core errors are typed, but many adapter/storage/upstream failures are flattened into `EngineError::Internal(String)`. Diagnostics redact URLs, authorization-like values, paths and tokens before owner-only rotation/export; panic hooks record redacted crash events. Engine shutdown errors are commonly logged or ignored while the worker closes, so the UI does not have a durable shutdown-result acknowledgement.

## Findings that matter to migration

| Severity | Finding | Evidence and consequence | Phase 0 disposition |
|---|---|---|---|
| High | Blood cannot be a production TLS provider under its own official guidance | Blood v0.0.28 calls its crypto/TLS unaudited and says not to use them in production | Preserve Rust reqwest/rustls; Blood HTTP remains laboratory-only |
| High | Create and start are coupled | Both engines auto-start most created tasks; queue start calls `resume` | Stable contract separates `create` and `start`; existing Rust gets an adapter |
| High | Persistence is embedded in concrete engines | HTTP and torrent implementations call `DownloadRepository` directly | Do not let Blood access SQLite; define host-owned persistence before migration |
| Medium | Engine events have inconsistent backpressure | HTTP ignores `try_emit` failure; torrent monitor awaits `emit` on the same bounded bus; full and closed are one error | Events are advisory in the new contract; status snapshots are authoritative and revisioned |
| Medium | Partial startup recovery errors can be hidden from the user | Router logs per-task errors but returns success when any task recovered | Add a structured recovery report before provider coexistence |
| Medium | `resume_on_startup` is effectively a notice flag | It is copied into HTTP config but never read there; app recovery always restores active tasks paused and only gates a warning on the setting | Clarify/remove the no-op behavior in normal Rust work, separately from migration |
| Medium | Integrity models are disconnected | HTTP verifies only an optional server SHA-256 hint; Phase 4 organisation integrity state is persisted but not driven by engine completion | Contract carries integrity outcome explicitly; user-supplied digest policy remains app-owned |
| Medium | Torrent seeding policy is incomplete | Ratio/duration are validated settings but unenforced; seeding time is always zero | Keep torrent migration out of Phase 1 |
| Medium | Cross-platform Blood support does not align with NEXUS validation | NEXUS validates macOS Intel; official Blood compiler release is macOS arm64, while Windows is experimental | Require an explicit target decision and per-target ABI proof |
| Low | Documentation has drifted | HTTP checksum and torrent live-rate behavior in source exceed older docs | These Phase 0 documents pin source/revisions and mark observations |
| Low | Browser task publication can be dropped under command pressure | `try_send(TaskCreated)` result is ignored; event reconciliation usually repairs it | Do not use UI command delivery as an engine correctness channel |

No finding justifies removing a working Rust engine. Several justify keeping the coexistence boundary at the app worker and delaying FFI.

## Test and platform audit

The repository has unit and integration coverage for domain transitions, range parsing, retries, HTTP local transfers, persistence/recovery, storage safety, torrent metadata/session handling, scheduling, browser/remote auth, diagnostics, backup/update logic, and UI state helpers. The exact baseline CI run is recorded in [validation.md](validation.md).

Current CI builds and tests Windows x86-64, Ubuntu 24.04 x86-64, and macOS 15 Intel. Linux additionally exercises the graphical startup/close smoke test and HTTP loopback benchmark. There is no macOS arm64 NEXUS CI leg, no controlled real BitTorrent swarm benchmark, and no current cross-platform CPU/RSS/disk benchmark.
