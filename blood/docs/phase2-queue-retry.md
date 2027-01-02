# Phase 2.21 — queue movement and retry requests, in memory

Phase 2.21 adds the last two in-memory command handlers: `handle_move_in_queue` and
`handle_request_retry`. Both extend `bloodflow/http/src/handler.blood`, both answer the Phase 2.16
`CommandResult` beside the collection to use from then on, and neither leaves memory.

| Handler | Command | Effect |
| --- | --- | --- |
| `DownloadCommand.handle_move_in_queue` | `MoveInQueue { id, position }` | reorders the queue, in memory |
| `DownloadCommand.handle_request_retry` | `RequestRetry { id, policy }` | spends one retry attempt, in memory |

**Nothing here transfers anything.** No HTTP request, no socket, no file, no database, no timer, no
backoff, no scheduler, no background worker and no new dependency. A moved record is a description of a
queue position, and an accepted retry is a counted acknowledgement — not a running download.

## 1. Queue movement

`handle_move_in_queue` runs, in this order:

1. the command must be a `MoveInQueue` — anything else is `internal_failure`, unexplored;
2. [[DownloadCommand.issues]] — the nil-identifier rule (Phase 2.15), then a missing download
   (`not_found`, Phase 2.5), then a position at or past the count
   (`invalid_argument: queue position must be less than the number of downloads`, Phase 2.6);
3. [[DownloadRecord.invariant_issues]] — Phase 2.17's domain check, so an incoherent record is refused
   rather than carried to a new place;
4. `DownloadCollection.move_to` — Phase 2.6's move, re-run rather than restated;
5. the accepted answer: success and the snapshot of the moved record, whose `position` is the one the
   resulting queue holds.

The rules are borrowed, not duplicated: step 2 asks the collection's own question, step 4 is the
collection's own move, and a refusal in step 4 would mean the two disagreed — a bug, reported as
`internal_failure`, with the original queue handed back.

**Order and nothing else changes.** A move reads and writes positions only:

| Property | After a move |
| --- | --- |
| the moved record's identifier, metadata, state, progress, priority, integrity, failure | unchanged |
| every other record | byte-for-byte the record it was |
| survivors' relative order | unchanged |
| positions | zero-based and contiguous, one record per position |
| priority | not consulted, never re-sorted |

"Priority is not consulted" is a rule, not an accident: a `High` record that sits last stays last when
somebody else moves, and ordering by importance remains the explicit read
`DownloadCollection.priority_ordered`. A move to the position a record already holds succeeds and rebuilds
the same queue, which is what makes repeating a move predictable.

## 2. Retry requests

`handle_request_retry` runs, in this order:

1. the command must be a `RequestRetry` — anything else is `internal_failure`;
2. [[DownloadCommand.issues]] — the nil-identifier rule, a missing download, then Phase 2.11:
   `RetryPolicy.issues` first and `RetryPolicy.decide` second;
3. [[DownloadRecord.invariant_issues]] — Phase 2.17's check;
4. the accepted answer: **one attempt spent**, the record unchanged, the spent budget attached to the
   snapshot through `DownloadSnapshot.with_retry`.

Eligibility is Phase 2.11's, borrowed whole. Each denial keeps its own stable reason code:

| Situation | Outcome | Message |
| --- | --- | --- |
| no such download | `not_found` | `no download with this identifier is in the collection` |
| nil identifier | `validation_rejected` | `a download command needs a task identifier that is not nil` |
| attempt count above the maximum | `validation_rejected` | `the retry attempt count 9 exceeds the maximum of 3` |
| policy switched off | `invalid_state` | `a retry is not permitted: retry_disabled` |
| record `completed` or `cancelled` | `invalid_state` | `a retry is not permitted: retry_state_terminal` |
| record not `failed` | `invalid_state` | `a retry is not permitted: retry_state_not_failed` |
| failure says no | `invalid_state` | `a retry is not permitted: retry_failure_not_retryable` |
| failure has no opinion | `invalid_state` | `a retry is not permitted: retry_failure_unclassified` |
| budget spent | `invalid_state` | `a retry is not permitted: retry_budget_exhausted` |

An over-drawn policy is **reported, not repaired**: silently clamping it to its maximum would hide the
arithmetic bug that produced it.

## 3. Retry state-transition semantics — and the limitation

**No state transition is applied, because Phase 2.2's table declares none.**

`DownloadState.can_transition_to(.Failed, …)` is `false` for all seven states: `failed` is terminal for a
download, by an explicit Phase 2.2 decision ("a failed download is finished, and starting it again is a new
download rather than a move of this one"). A retry therefore cannot return a record to `queued`,
`preparing` or anything else without **inventing** a transition. This handler invents nothing: the
transition validator is not bypassed — it is simply never asked to do the impossible, and the test suite
asserts that all seven moves out of `failed` are refused with `failed is terminal and cannot become …`.

What that means concretely:

- **the record is unchanged** by an accepted request: same state, same progress, same metadata, same
  priority, same integrity, same queue position;
- **the failure context is preserved, not cleared.** This is the internally consistent choice: a record
  carries a failure context exactly when it is `Failed` (Phase 2.5's record rule), so clearing the context
  while remaining failed would produce the contradiction `DownloadRecord.issues` refuses
  (`a failed download needs a failure context`). The context also remains the reason the next attempt is
  worth making, and the reason a caller can say why the last one stopped;
- **what changes is the answer.** Exactly one attempt is spent and the resulting budget travels in the
  snapshot's `retry` field — Phase 2.13's designated place for a caller's budget, since Phase 2.11 keeps
  the budget with the caller and a record has no attempt field. Feeding that budget back into a second
  request is judged by `RetryPolicy.decide` and refused as `retry_budget_exhausted` once it is spent,
  which makes "exactly one attempt per accepted request" **observable** rather than merely claimed;
- **re-queueing a failed download is a new download.** A caller that wants the bytes again removes the
  record and adds it. A later phase that decides a failed download may return to the queue will change the
  *table* — a state-model decision with its own validation — not this handler.

A missing failure context is unreachable here rather than unhandled: a `Failed` record without one cannot
be held at all. `DownloadCollection.add` refuses it with `a failed download needs a failure context`, and
`RetryPolicy.decide` answers `.NoContext` for such a record at the policy level. Both are tested directly.

## 4. Atomicity

The collection is a **value**, and every rule runs before anything is applied:

- a refused command returns the collection it was given, so there is no partial move, no half-spent
  retry and no disturbed position anywhere;
- a queue move applies exactly one collection operation, which rebuilds the queue in place, so unrelated
  records are copies of themselves and positions cannot be updated one at a time;
- an accepted retry applies **no** collection operation at all, so it cannot disturb a record, a
  position or an attempt count that belongs to someone else;
- repeated identical inputs produce equal results: the same command against equal collections answers an
  equal `CommandResult` and an equal collection, and replaying a move to the position it already holds
  rebuilds the same queue.

## 5. Tests

`blood/bloodflow/http/src/queue_retry_tests.blood` adds **31 tests**, all in memory and none needing a
network, a clock or a file:

**Queue movement (16)** — first to last, last to first, into the middle, to the position a record already
holds, four records re-seated to the front with contiguity asserted record by record, survivors' relative
order, every record's fields unchanged, priority not reordering, a failed record keeping its context, a
position past the end, a missing identifier (with a valid position and with an invalid one — the
identifier is reported first), a nil identifier, a repeated move, and a wrong-kind command. Refusals hand
back the queue they were given.

**Retry (15)** — an eligible failed download, exactly one attempt spent (the returned budget refused as
`retry_budget_exhausted`, and a replay of the original policy spending one again), the policy switched
off, a non-retryable failure, a failure with no opinion, a spent budget, an invalid attempt count, a queued
record and a completed one, a missing identifier, a failure context that cannot be absent, all seven
terminal moves out of `failed`, metadata/priority/position/failure preservation, a refusal leaving the
collection unchanged, determinism, and a wrong-kind command.

Workspace total: **408 tests in 33 suites** (377 / 32 before).

## 6. Verified on three platforms

The existing `.github/workflows/blood-ci.yml` matrix ran the whole pipeline — load, check, lint, the full
test suite, the bootstrap program, the deterministic conformance program twice, and the build — on all
three runners against this phase's commit:

| Platform | Compiler | Tests | Build |
| --- | --- | --- | --- |
| ubuntu-latest | `blood 0.0.28 (#de7e0ab5)` | `picked=408 executed=408 passed=408 failed=0` | `app` |
| windows-latest | `blood 0.0.28 (#905363dd)` | `picked=408 executed=408 passed=408 failed=0` | `app.exe` |
| macos-latest | `blood 0.0.28 (#43475fb3)` | `picked=408 executed=408 passed=408 failed=0` | `app` |

No platform-specific code was needed: the new handlers use no filesystem, process, environment or
platform capability, and the workspace still declares `caps: []`.

## 7. What this phase does not do

No retry is executed, no backoff computed, no timer armed, no download scheduled, no request sent, no file
touched, no history persisted, no database contacted, no UI added, no dependency fetched — and no Rust
code or workflow changed. A moved record is a position; an accepted retry is a spent attempt and an answer.
