# Phase 2 plan: first real Blood HTTP slice

## Goal

Implement the smallest honest HTTP-only Blood transfer slice while Rust HTTP/HTTPS and BitTorrent remain production defaults. Phase 2 may not claim HTTPS, durable recovery, browser/remote availability, or general-purpose downloading until their separate gates pass.

## Non-goals

- HTTPS or Blood TLS in production
- BitTorrent
- replacing Rust queue/scheduling, SQLite, GPUI, bridges, notifications, or release packaging
- mid-task provider fallback
- transparent migration of existing Rust tasks
- arbitrary redirects, authentication, proxies, cookies, compression, or content decoding in the first slice
- benchmark-driven promotion before correctness and cleanup gates

## Proposed first vertical slice

Use a deterministic local fixture service started by tests and bound to loopback. The first supported request is plain HTTP `GET` for a known fixed byte body with:

- app-assigned task/request UUIDs;
- no credentials or URL user-info;
- fixed maximum response size;
- `Content-Length` required;
- no redirect;
- `identity` content encoding;
- an app-authorized temporary output descriptor/path design approved before implementation;
- explicit start, pause/cancel cooperation, status and true byte statistics;
- SHA-256 comparison supplied by the fixture test, without claiming TLS or production crypto review;
- atomic finalization only after size/integrity success.

Tests must own the fixture server and require no internet access.

## Work packages and gates

### 2.1 Contract and persistence envelope

1. Add provider ID and contract version to an app-owned task envelope in a separately reviewed migration.
2. Bound and version resume metadata.
3. Define atomic ordering among provider checkpoint, file sync/rename, and SQLite commit.
4. Reject startup recovery when provider/version is unavailable; never open the file with Rust as an automatic fallback.
5. Add event-gap tests proving status snapshots recover correctness.

**Gate:** crash injection at every durable boundary leaves one unambiguous owner and no duplicate writer.

### 2.2 Output authority

Prefer a host-opened handle/capability over an unrestricted path if the Blood process API can support it safely on each target. If a path is unavoidable:

- canonicalize and authorize in Rust;
- create a task-scoped private staging directory;
- reject symlinks/reparse points and traversal at every reopen;
- use exclusive creation and bounded filenames;
- never send database, config, token, or release-key paths;
- define Windows and Unix semantics independently.

**Gate:** traversal, symlink/reparse, overwrite, race, disk-full, permission, and cancellation tests pass on each claimed platform.

### 2.3 Bounded HTTP implementation

Implement request parsing/streaming with explicit ceilings for headers, body, redirects (initially zero), connections, in-memory buffers, retries, and timeouts. Validate status, length, ranges, validators, and content encoding. Separate retryable network failures from source change and malformed response errors. Do not log URLs with query/user-info.

**Gate:** malformed, truncated, oversized, slow, early-close, wrong-length, and cancellation fixtures leave no running writer and return stable errors.

### 2.4 Pause and resume

Start with single-stream checkpointing. A successful pause means the worker has stopped writing and the checkpoint needed to resume is durable. Resume requires a strong validator; file length alone is never trusted. Source changes reset or fail according to explicit policy.

**Gate:** repeated pause/resume, cancellation during each I/O phase, stale validators, and crash/restart preserve fixture bytes exactly.

### 2.5 Rust routing spike

Add an explicit developer-only provider selection for newly created fixture tasks. Selection occurs before output reservation and is persisted. Unsupported protocols and production URLs fail before create. Existing UI/browser/remote flows continue choosing Rust unless a narrowly scoped test harness opts in.

**Gate:** default builds and configuration cannot create a Blood task; unavailable Blood never silently changes a task's provider.

### 2.6 Cross-platform execution

- Keep Linux x86-64 as the first implementation target.
- Add Windows x86-64 only after an official checksum-verifying setup path and process/file cleanup tests run there.
- Add macOS arm64 only with a NEXUS arm runner.
- Keep macOS Intel Rust-only unless an official, executed Blood path exists.

**Gate:** claim support per executed target, not source compatibility.

### 2.7 Performance and resources

Against the same fixture and runner class, record at least five post-warm-up samples for wall time, CPU, peak RSS, bytes written, throughput, pause latency, initialization, and command round trips. Exercise small files, 8 MiB parity with Phase 0, bounded high concurrency, and a larger stream that exceeds memory ceilings. Publish all samples and median.

**Gate:** correctness, bounded memory, cleanup, pause latency, and crash behavior pass before throughput is considered. Do not optimize the Phase 1 command protocol without evidence that it matters.

## Security review before HTTPS

HTTPS is a later gate. It requires an approved TLS implementation, certificate/hostname validation tests, trust-store behavior per OS, protocol/cipher policy, proxy/auth redaction, redirect policy, dependency provenance, advisory response, and an independent review. Until then, Blood capabilities report `production_tls = false`, and `https` is rejected.

## Exit criteria

Phase 2 is complete only if one real, bounded HTTP fixture transfer passes independent process, output, lifecycle, persistence, recovery, integrity, malformed-input, and cleanup tests on every claimed target; Rust remains default; no release workflow silently packages Blood; limitations and measurements identify the exact commit and runner; and no fake download status or bytes are emitted.
