# Phase 2 plan — a production Blood HTTP/HTTPS engine

Phase 1 built the seam. Phase 2 fills it: one real provider, `bloodflow.engine.Http`, that implements
the contract Phase 1 fixed and is measured against the same conformance cases the fixture passes
today.

**Phase 2.1 has landed:** the request contract, its deterministic validation and the provider
capability declaration, with no transport at all. [`phase2-http-foundation.md`](phase2-http-foundation.md)
records exactly what it shipped and what it deliberately left out.

**Phase 2.2 has landed:** the download's own lifecycle — seven states, eleven declared transitions
and one deterministic validator, with no execution at all. [`phase2-download-state.md`](phase2-download-state.md)
records the table, the refusals and the seam it leaves to the phase that runs transfers.

**Phase 2.3 has landed:** the download's progress measurement — bytes received, an optional total,
and an exact integer permille that refuses inconsistent data instead of clamping it. No byte is
read, written or timed. [`phase2-progress-model.md`](phase2-progress-model.md) records the numeric
rules and the seam it leaves to `TaskSnapshot.progress_permille`.

**Phase 2.4 has landed:** the download metadata model — an identifier, a display name, the Phase 2.1
request carried whole, an optional content type and an optional suggested file name, with the
request's own rules borrowed rather than restated. [`phase2-metadata-model.md`](phase2-metadata-model.md)
records the fields, the rule order and why there is no timestamp.

**Phase 2.5 has landed:** the in-memory collection of download records — add, find, remove, contains
and count, with duplicates refused and lookups answering instead of failing. It is a value: every
mutation returns a new collection. [`phase2-collection-model.md`](phase2-collection-model.md) records
the API, the refusal messages and why nothing is scheduled, executed or persisted.

**Phase 2.6 has landed:** deterministic queue ordering inside the same collection — zero-based
contiguous positions, append at the end, move to a position, remove without disturbing the rest — with
no scheduler, no priority and no execution. [`phase2-queue-ordering.md`](phase2-queue-ordering.md)
records the position convention and the invariants.

**Phase 2.7 has landed:** download priority — three descriptive levels, `Normal` by default, updatable
without touching the queue, the state, the progress or the metadata. No sorting, no scheduling and no
preemption. [`phase2-priority-model.md`](phase2-priority-model.md) records the rules and the seam it
leaves to a future priority-ordering phase.

**Phase 2.8 has landed:** `priority_ordered` — an explicit read that answers the queue in `High`,
`Normal`, `Low` order, stable inside each level, leaving the queue and its positions exactly as they
were. Still no scheduler: the view is a question, not a policy. [`phase2-priority-ordering.md`]
(phase2-priority-ordering.md) records the guarantees.

**Phase 2.9 has landed:** `cancel` — a domain-level state transition to `Cancelled`, decided by Phase
2.2's own transition table, preserving metadata, priority, progress and queue position, and refusing
terminal states with `invalid_state`. No socket, worker, thread or file is touched.
[`phase2-cancellation-model.md`](phase2-cancellation-model.md) records the rules and the
already-cancelled answer.

**Phase 2.10 has landed:** `DownloadFailure` — seven categories with stable snake_case codes, an
optional retry classification that nothing acts on, and `fail`, which attaches a context to a record by
transitioning it to `Failed` through the existing table. A record is failed if and only if it carries a
usable context. No error is detected, no socket is read and no retry exists.
[`phase2-failure-model.md`](phase2-failure-model.md) records the rules.

**Phase 2.11 has landed:** `RetryPolicy` — a budget of attempts, an on/off switch and a pure `decide`
that answers whether a failed download may be retried and why, in nine stable reason codes. It reuses
Phase 2.10's classification instead of restating it, and it executes nothing: no retry, no timer, no
backoff, no scheduling. [`phase2-retry-policy.md`](phase2-retry-policy.md) records the rules.

**Phase 2.12 has landed:** `IntegrityMetadata` — an optional expected checksum, an optional calculated
one, and a declared status that must equal the one they imply. Algorithms and digests are opaque text
and are compared exactly; no hash is computed, no file is read and no security claim is made.
[`phase2-integrity-model.md`](phase2-integrity-model.md) records the rules and the one status rule
that replaces five.

**Phase 2.13 has landed:** `DownloadSnapshot` — a read-only value holding one record's identifier,
metadata, state, measurement, priority, queue position, failure, integrity and optional retry budget,
taken through `DownloadCollection.snapshot` or `DownloadRecord.snapshot`. No mutating operation exists,
an invalid record produces no snapshot, and no clock is read.
[`phase2-snapshot.md`](phase2-snapshot.md) records the guarantees and their limits.

**Phase 2.14 has landed:** `DownloadEvent` — seven typed variants (created, state changed, progress
changed, priority changed, cancelled, failed, completed) carrying only the change, validated by
borrowing the lifecycle table, the progress rules and the failure rules. No bus, no subscriber, no
queue, no history, no timestamp and no sequence number.
[`phase2-event-model.md`](phase2-event-model.md) records the variants and the borrowed rules.

**Phase 2.15 has landed:** `DownloadCommand` — eight typed variants (add, remove, pause, resume, cancel,
change priority, move in queue, request retry) validated against a collection without touching it.
Eligibility is borrowed from the lifecycle table, the queue-position rule from the collection, and retry
permission from Phase 2.11's decision. No handler, no executor, no dispatcher, no side effect.
[`phase2-command-model.md`](phase2-command-model.md) records the rules.

**Phase 2.16 has landed:** `CommandResult` — seven outcome categories, a stable code each, a message,
the affected identifier, an optional snapshot and the structured error it reuses. One success agreement
and one snapshot identity rule are the whole validation. Nothing executes a command; the contract exists
for the executor a later phase will write.
[`phase2-command-result.md`](phase2-command-result.md) records the rules.

**Phase 2.17 has landed:** the central domain invariant check — `DownloadRecord.invariant_issues`,
`DownloadCollection.invariant_issues` and `DownloadSnapshot.queue_invariant_issues`. It borrows every
rule a field type already owns and adds exactly one of its own: a completed download must have received
every expected byte. Everything the model cannot yet state is written down rather than guessed.
[`phase2-invariants.md`](phase2-invariants.md) records the rules and the gaps.

**Phase 2.18 has landed:** the command handler foundation — `handle_add`, `handle_remove` and
`handle_change_priority`, each answering the Phase 2.16 result and the collection to use from then on.
Validation runs before anything is applied, and a refusal hands back the queue it was given. No other
command is handled, and nothing leaves memory.
[`phase2-handler.md`](phase2-handler.md) records the rules.

**Phase 2.19 has landed:** the lifecycle handlers — `handle_pause`, `handle_resume` and
`handle_cancel` — driven entirely by Phase 2.2's transition table through the collection's own
`pause`, `resume` and Phase 2.9's `cancel`. State changes in memory, and nothing else changes: progress,
metadata, priority and position are preserved, and no transfer is interrupted because there is none.
[`phase2-lifecycle.md`](phase2-lifecycle.md) records the rules.

**Phase 2.20 has landed:** the Blood pipeline is one matrix workflow over `ubuntu-latest`,
`windows-latest` and `macos-latest`, each installing the same pinned compiler, verifying it against the
release manifest, and running the identical check sequence. A platform's verdict is its own job's
verdict; nothing is conditional, and no cache can flatter a runner.
[`phase2-ci.md`](phase2-ci.md) records the matrix, the platform-specific choices and the limits.

**Phase 2.21 has landed:** the last two in-memory handlers — `handle_move_in_queue` and
`handle_request_retry`. A queue move reuses Phase 2.6's `move_to` and changes order only: positions stay
contiguous, survivors keep their order, and priority is never consulted. A retry request borrows Phase
2.11's decision, spends exactly one attempt and answers with the spent budget in the snapshot; it applies
**no state transition**, because Phase 2.2 declares `failed` terminal, and it invents none.
[`phase2-queue-retry.md`](phase2-queue-retry.md) records both, and the limitation.

**Phase 2.22 has landed:** verification, not behaviour — fourteen end-to-end domain scenarios in
`bloodflow/http/src/integration_tests.blood` that join the modules the unit suites test one at a time, with the
collection's invariant report and the snapshot-versus-queue check run after every mutation. No production
file changed, no test was weakened, and the domain needed no correction.
[`phase2-integration.md`](phase2-integration.md) records the groups, the cross-module interactions and the
scenarios the domain cannot support yet.

**Phase 2.23 has landed:** the transport interface, and nothing behind it. A new member,
`bloodflow.transport`, states the request (method, protocol, source URI, headers), the response (status,
headers, optional content length, optional content type), the answer (a response or a structured
`EngineError`) and one operation — `HttpTransport.submit` — whose only compiled layer refuses every
request with `provider_unavailable`. The URI rule is not restated: `HttpRequest.uri_issues` was extracted
from `HttpRequest.issues` and both contracts run it. There is no socket, no TLS, no client, no DNS, no
redirect, no cookie, no proxy, no pool, no stream, no retry and no worker; the member declares no
capability at all. [`phase2-transport.md`](phase2-transport.md) records the types, the validation table
and the capabilities 0.0.28 does not offer.

**Phase 2.24 has landed:** a deterministic in-memory transport that satisfies that contract.
`HttpTransport.Mock` answers only from registered responses and failures, refuses an unusable request
before it looks for an answer, reports an unregistered request as `invalid_state` rather than inventing
a response, records every submission, resets on demand, and keeps its state inside one
`provide { HttpTransport.Mock }` scope so tests cannot leak configuration into each other.
`MockControl` is its sealed test-only surface. No production type changed, no socket, file, clock or
capability is involved, and 14 new tests cover matching, preservation, failure simulation, determinism,
reset and isolation. [`phase2-mock-transport.md`](phase2-mock-transport.md) records the API, the match
key and the limits.

**Phase 2.25 has landed:** the rules that decide whether a response is usable for a download.
`ResponseCheck` reads one `TransportResponse` against one `bloodflow.http.HttpRequest` and the method used,
and answers with a category (`downloadable`, `client_error`, `server_error`, `unexpected`), the metadata
the response contributed, and the first reason it may not be used. The status policy is a stated table —
`200` and `206` only — and it reuses Phase 2.23's response rules rather than restating them; the
content-length comparison is `.source_changed` and never invents a total; a `Content-Disposition` file
name is a suggestion that must pass `bloodflow.core.is_safe_filename` and can never become a path. The
bridge to Phase 2.3 progress and Phase 2.4 metadata is two small functions, and neither model gained a
second rule. No body is read, no request is made and no file is touched.
[`phase2-response-validation.md`](phase2-response-validation.md) records the policy and the limits.

**Phase 2.26 has landed:** the first orchestration layer. `HttpFetch.run` takes one
`bloodflow.http.DownloadRecord` and one `FetchConfig`, validates the record through the domain's own rules,
submits a single `GET` through an injected `HttpTransport`, validates the response with Phase 2.25's
`ResponseCheck`, and answers with a `FetchResult` in Phase 2.16's shape — five outcomes, a stable code, a
message that is the error's message, the check when a response was received, and the error when something
failed. The transport is injected with `needs`/`provide`, so the engine names the service and never a
layer, and the mock is the only one that answers today. Nothing is transferred: an accepted run says the
response may be used, never that a download finished, and the record comes back exactly as it went in.
[`phase2-fetch.md`](phase2-fetch.md) records the flow, the policy knobs and the limits.

**Phase 2.27 has landed:** the response body as data instead of a promise. `BodyChunk` carries bytes with
`std.bytes.Bytes` and a position, `BodyStream` counts them with Phase 2.3's `Progress` and nothing else,
and every attempt answers with a `ChunkResult` whose `stream` is the body after the attempt — unchanged
when the attempt was refused. Ordering, duplicates, zero-length chunks, oversized chunks, a stated total
that would be exceeded, and a completion declared too early are all stated refusals, and completion is
explicit: reaching the expected length does not finish a body, calling `complete()` does. `BodySink` is
the storage-neutral consumer contract, with an absent default and an in-memory sink a test can read back.
No socket, no file: the phase processes chunks in memory only.
[`phase2-body-stream.md`](phase2-body-stream.md) records the rules and the limits.

**Phase 2.28 has landed:** the storage contract, with no storage in it. `bloodflow.storage` is the ninth
member and declares no capability: `StorageTarget` is Phase 2.4's destination plus the plain file name and
an explicit `Refuse`/`Replace` policy, `StorageSession` walks `NotOpened → Opened → Writing → Finalized`
(or `Aborted`, or `Failed`), and every attempt answers with a `StorageResult` that carries the session
afterwards and the error exactly when the attempt was refused. Writing is allowed only after an open,
finalization only from `Writing`, an aborted or failed destination accepts nothing further, and a failed
destination can never report a finished download. Destination validation is the request contract's own
rule — extracted into `Destination.issues` so there is one implementation — plus the workspace's single
cross-platform name rule, and no path is parsed or rewritten. `StorageSink` is the port a writer for
Linux, macOS or Windows will provide; today `StorageSink.Absent` refuses every operation that would need a
file. [`phase2-storage-contract.md`](phase2-storage-contract.md) records the rules and the limits.

**Phase 2.29 has landed:** the first storage implementation, in memory. `StorageSink.Memory` answers with
the contract's own results — it re-implements no lifecycle rule, so the states, messages and error codes
are Phase 2.28's — and only adds where the bytes went: accepted chunks are appended to a `std.bytes.Bytes`
in arrival order, a refused one is never kept, and finalization makes the content readable through
`StorageControl` while an abort or a failure makes it unreadable without discarding the bytes. It is also
the first place `OverwritePolicy` does anything: a finalized destination is a `conflict` for a `Refuse`
target, is replaced on purpose for a `Replace` one, and a second destination in the same scope is refused
rather than silently discarding the first. Each `provide` scope is its own store, so tests never share
bytes. [`phase2-memory-storage.md`](phase2-memory-storage.md) records the API, the accounting and the
limits.

**Phase 2.30 has landed:** the first phase in which a byte moves — a byte of a simulated transfer. The new
`bloodflow.pipeline` member joins the components the earlier phases built and adds no rule of its own: a record
is validated by `bloodflow.http.DownloadMetadata.issues`, the destination is described by Phase 2.28's
`StorageTarget` and opened through `StorageSink`, the exchange is Phase 2.26's single `HttpFetch.run` — so
the request rules, the response rules and the status classification stay where they already live — the body
is Phase 2.27's `BodyStream`, which orders the chunks, counts the bytes and refuses an overshoot, and the
bytes go to Phase 2.29's `StorageSink.Memory`. What the phase owns is the order and the typed answer:
`PipelineResult` carries the category, the final `Progress`, the accepted chunk count, the response check
and the last storage answer, and a failure is data rather than a thrown value. Storage is finalized only
after the body model accepted the body as complete, and every stop after the destination was opened
abandons it first, so a failed run can never be finalized later and partial bytes are never exposed as
content. `Completed`, `EmptyBody` (a zero-byte body the contract cannot finalize) and nine failure
categories are told apart. The transport is the mock and the storage is memory: no socket, no TLS, no DNS,
no file. [`phase2-pipeline.md`](phase2-pipeline.md) records the flow, the failure table and the limits.

## 1. Goal and non-goals

**Goal:** a Blood download provider that transfers real HTTP(S) bytes — single-stream and
ranged/segmented, resumable from a checkpoint, cancellable within a deadline, honest about its
statistics — and that can be selected next to the Rust engine without changing a single caller.

**Non-goals for Phase 2:** BitTorrent; database writes; the desktop window; installer changes;
making Blood the default provider.

## 2. What Phase 1 already gives this phase

- `bloodflow.engine.DownloadEngine` — the contract, unchanged by Phase 2 except for the additions in
  §5.
- `CommandResult` with `Applied` / `AlreadyApplied` / `Accepted` / `Rejected`, so an asynchronous
  accept is expressible without inventing a second answer type.
- `ShutdownReport` with per-task `Settlement`, so a shutdown that leaves a worker writing bytes is
  a contract violation rather than a judgement call.
- `bloodflow.runtime.Bus` (bounded, lossy, counted) and `TaskSnapshot` as the authoritative state.
- The deterministic harness pattern: `DownloadEngine.Memory` + `MemoryControl`, and
  `Clock.Fixed` + counter identifiers, which the conformance suite already drives.

## 3. Base: what Blood provides, and what must be assessed first

| Candidate | Status | First task |
| --- | --- | --- |
| `pkg/http` (client and server) | ships in v0.0.28 | read its API and limits; record what it does **not** do (ranges, redirects, connection reuse, timeouts, body streaming) |
| `std.sys.Net` | the socket layer under `pkg/http` | confirm it can be reached with `.Net` only, and that a connection can be cancelled |
| `pkg/tls` | ships in v0.0.28, unaudited | Phase 0 rule: Blood TLS never carries production traffic until it passes a security review. Not usable to claim HTTPS |
| `std.sys.Fs` | file, checkpoint writes | confirm partial-file writes are durable before a checkpoint is recorded |
| `std.tasks` | workers, cancellation, deadlines | confirm `scope` + `CancelToken` semantics under the native runtime, not only the VM |

The assessment is deliverable 1 of Phase 2, and it is a written document with signatures quoted,
not a summary.

## 4. Milestones

| # | Milestone | Exit criteria |
| --- | --- | --- |
| M1 | `bloodflow.engine.Http.Skeleton`: initialize, create, start, cancel, status, statistics, shutdown — no bytes yet, one worker that immediately completes a zero-byte body | all Phase 1 conformance tests run against it, unchanged, with `DownloadEngine.Memory` removed from the file |
| M2 | Single-stream GET with a loopback test server (`pkg/http` server in-process, byte-range scripted) | deterministic tests for: content length, chunked body, truncation, connection reset, 404/500, redirect chain, timeout, and cancel mid-stream; no test reaches a public host |
| M3 | Ranges + segments: probe `Accept-Ranges`, plan segments, N workers through one `scope` | one worker per task invariant proven; segment boundaries and remainder bytes covered by scripted ranges; `max_connections` honoured |
| M4 | Resume + integrity: checkpoint file, SHA-256 verification, retry with backoff, `pause(deadline_ms)` durability | kill -9 between every write pair leaves a resumable or cleanly-failed task, never a corrupt output; retry respects the category's retryability |
| M5 | Production gates: statistics parity, rate limiting, shutdown settlement under load, benchmark against `nexus-http` | recorded numbers on every supported host; `ShutdownReport` complete with no live worker; a second `initialize` returns the same identity |

## 5. Contract additions Phase 2 must justify

Any change to `bloodflow.engine` is a contract version bump (`CONTRACT_MAJOR`/`CONTRACT_MINOR`), and
`ProviderInfo.is_compatible` already refuses an unknown major. Anticipated additions, each added
only when a test needs it:

1. A checkpoint identity: what a provider must be able to say about resumable state
   (`checkpointed`, `not_resumable`) — `Settlement` covers shutdown; per-task state may need a
   parallel notion.
2. A progress-hint channel for workers: today the session polls `status`; a worker may need to
   *push* (`std.sync.Channel`), which changes who owns the bus.
3. A source-revalidation answer: `resume` revalidates `ETag`/`Last-Modified`, so the provider needs
   a rejection reason that says "the source changed" — `ErrorCode.SourceChanged` already exists for
   exactly this.

## 6. TLS decision (blocking for HTTPS)

Three options, in order of preference; the decision must be recorded before any HTTPS claim:

1. **Platform TLS through a reviewed FFI boundary** (SChannel/Secure Transport/OpenSSL): keeps
   validation in audited code, at the cost of FFI and a per-host validation matrix.
2. **`pkg/tls` after a security review**: removes FFI, requires the review to be real (constant
   time, certificate chain validation, ALPN, no fallback) and recorded.
3. **HTTPS stays in Rust**: legitimate and honest; the Blood provider advertises `https: false`,
   and `Capabilities.is_production_ready` already treats "HTTP only, no TLS" as the only
   production-ready combination it will claim.

Until a decision exists, `bloodflow.engine.Http` must report `https: false` and refuse an `https`
registration with `UnsupportedProtocol`. A silent downgrade to plain HTTP is never acceptable.

## 7. Test strategy (Phase 1's rules, carried forward)

- Deterministic: loopback `pkg/http` server with scripted bodies and faults; `Clock.Fixed`;
  counter identifiers; `Tasks = Deterministic` where the scheduler is under test.
- Independent of public hosts: no test downloads from the internet, ever.
- Fixture-driven faults: truncation, stalls, connection reset, wrong digest, changed `ETag`,
  slow-drip body, oversized headers.
- Crash tests are process-level (spawn, kill, restart) and assert on files, not on logs.
- Every conformance case in `docs/blood-migration/engine-contract.md` runs against
  `DownloadEngine.Http` before Phase 2 closes.

## 8. What Phase 2 must not do

- Must not make Blood the default provider, and must not ship Blood bytes to users behind no flag.
- Must not write to the production database; checkpoint files are engine-owned side files until the
  storage phase lands.
- Must not remove or modify `nexus-http`; the Rust engine is the rollback path.
- Must not claim HTTPS, Windows or Intel macOS support that has not been recorded as verified.
