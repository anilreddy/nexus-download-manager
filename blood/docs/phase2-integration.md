# Phase 2.22 — end-to-end domain integration scenarios

Phase 2.22 is verification only: it adds no product behaviour and no production code. Fourteen scenarios
drive the domain the unit suites test one module at a time, end to end, through the public API — request,
metadata, record, collection, queue, priority, lifecycle, failure, retry, integrity, snapshot, removal —
and check the collection's own invariant report plus the snapshot-versus-queue check after every mutation.

**Scope:** the in-memory domain layer only. No HTTP client, no TCP or TLS, no network request, no
download execution, no file read or write, no checksum calculation, no storage, no database, no worker, no
concurrency, no UI, no torrent, no packaging change and no dependency. Nothing in this phase can move a
byte or touch a disk, because nothing in the workspace can.

## 1. Files

| File | Change |
| --- | --- |
| `blood/bloodflow/http/src/integration_tests.blood` | **new** — fourteen scenarios, ten groups, and the scenario builders they share |
| `blood/docs/phase2-integration.md` | this record |
| `blood/docs/README.md`, `blood/docs/phase2-plan.md` | totals and the 2.22 entry |

No production file changed. No existing test changed. No test was skipped, weakened or made conditional.

## 2. How the suite is organised

The repository has one testing convention — `test "…" { … }` in a `namespace bloodflow.http` source file,
discovered by `blood test` — so this phase adds a file, not a framework. Tests are grouped by the **prefix
of their title**, so a red run names the part of the lifecycle that broke before any log is opened:

| Group | Tests | What it proves |
| --- | --- | --- |
| `request and metadata` | 2 | a valid HTTPS request becomes metadata, a record, a `queued` download at `Normal` priority, and its snapshot; a request the contract refuses never becomes one |
| `collection and queue` | 1 | five downloads keep insertion order, and moves to the last, first and a middle position keep positions contiguous |
| `priority behaviour` | 1 | a priority change rewrites one field, never moves a download, and the priority view is an explicit read |
| `lifecycle transitions` | 2 | pause → resume → cancel keep progress and metadata; every terminal state refuses every further move |
| `cancellation` | 1 | cancelling a paused record in a mixed queue leaves the other record byte-identical |
| `failure and retry` | 2 | an eligible failure spends exactly one attempt and keeps its context; a non-retryable failure, a spent budget and an over-drawn policy are refused |
| `integrity` | 2 | expected, pending, verified, mismatched and undecidable checksums are *stated*, never computed; an inconsistent status is refused and cannot be held |
| `snapshot consistency` | 1 | a snapshot describes the queue that produced it; a stale position, a stale priority and a vanished download are all reported |
| `command handlers` | 1 | all eight command variants answered through their handlers, including a refusal that leaves the queue untouched |
| `cross-module invariants` | 1 | a long mixed session — add, prioritise, move, fail, retry, remove — leaves one coherent queue with agreeing snapshots |

Scenario A (create and manage), B (queue management), C (lifecycle), D (failure and retry), E (integrity)
and F (removal and collection consistency) from the phase brief map onto these groups; F is covered by the
`collection and queue` and `command handlers` scenarios, which remove a record, assert the closed position,
assert every surviving record unchanged and assert lookup behaviour for the removed identifier
(`find` → `None`, `contains` → `false`, `snapshot` → `None`, a second removal → `not_found`).

## 3. What every scenario asserts

- **public answers only** — `HandledCommand.result` (outcome, code, message, snapshot, error) and
  `HandledCommand.collection`; never a private helper's return value;
- **the queue still holds together** — `DownloadCollection.invariant_issues` is empty after every mutation,
  which re-runs each record's own rules (metadata, progress, integrity, failure/state agreement plus the
  completion rule);
- **the snapshot agrees with the queue** — `DownloadSnapshot.queue_invariant_issues` is empty, so the
  position, state and priority a result reports are the ones the collection holds;
- **a refusal changes nothing** — `same_queue` compares the returned collection with the one handed in,
  record by record, in queue order;
- **determinism** — no clock, no environment variable, no network, no filesystem, no random; the same
  inputs always produce the same answers, so a failure is reproducible by re-running.

The `integration_settled` helper is those three checks in one call, used after accepted commands.

## 4. Where the modules meet

The scenarios are deliberately cross-module rather than one-module-per-test:

| Interaction | Proven by |
| --- | --- |
| `bloodflow.core` request rules → `bloodflow.http` metadata → record → collection | `request and metadata` (valid and refused) |
| `bloodflow.http` failure context → `bloodflow.core` transition table (`downloading` → `failed`) | `failure and retry`, `cross-module invariants` |
| failure classification → `RetryPolicy.decide` → the retry handler's answer | `failure and retry` |
| Phase 2.6 positions ↔ Phase 2.7 priority ↔ Phase 2.8 priority view | `priority behaviour`, `collection and queue` |
| Phase 2.13 snapshot ↔ Phase 2.17 queue invariants | `snapshot consistency` and every `integration_settled` call |
| Phase 2.12 integrity ↔ record validation ↔ the add handler | `integrity` |
| Phase 2.18/2.19/2.21 handlers over one collection | `command handlers`, `cross-module invariants` |

## 5. Defects found and fixed

The integration scenarios found **no inconsistency in the existing implementation**: no phase-level
behaviour had to change, no assertion was relaxed and no product file was touched. Everything the earlier
phases promised held when the modules were exercised together — including the two rules most likely to
disagree across modules: that a record carries a failure exactly when it is `failed`, and that a snapshot's
position is the queue's position.

Two authoring defects in the new test file were caught by the pipeline and fixed:

| Finding | Caught by | Fix |
| --- | --- | --- |
| `convention_mismatch`: a scenario builder passed a borrowed `str` to a parameter that takes it by `move` (`DownloadFailure.of`) | `blood check` (all three runners) | the builder clones the text it forwards |
| `clone_in_loop` warning: the cross-module scenario copied the collection on every iteration of a verification loop | `blood lint` (all three runners) | the loop passes the collection to a read-borrow parameter instead, which is what the lint's own advice says |

Both were defects in test code, not in the domain; neither weakened a check, and both were fixed at the
root rather than suppressed.

## 6. Results

| Platform | Tests | Outcome |
| --- | --- | --- |
| ubuntu-latest | `picked=422 executed=422 passed=422 failed=0 skipped=0 refused=0` | success |
| windows-latest | `picked=422 executed=422 passed=422 failed=0 skipped=0 refused=0` | success |
| macos-latest | `picked=422 executed=422 passed=422 failed=0 skipped=0 refused=0` | success |

Workspace total: **422 tests in 34 suites** — 408 unit tests from Phases 2.1–2.21 plus these 14
integration scenarios. Blood compiler **0.0.28** on all three runners, and the whole pipeline (load,
check, lint, full suite, bootstrap, deterministic conformance twice, build) ran on each.

The run links for the commit this phase merged are in the pull request.

## 7. Scenarios that are not supported yet, and are not pretended to be

| Not covered | Why, and what would be needed |
| --- | --- |
| a download that actually transfers bytes | no HTTP client exists; the engine contract has no implementation in Blood, and this phase forbids one |
| progress that advances over time | no transfer produces progress; progress is a value a caller states, and the scenarios state it |
| re-queueing a failed download | Phase 2.2 declares `failed` terminal, so the transition table offers no move out of it; Phase 2.21 documents the counted-retry answer instead |
| checksum comparison against real bytes | Phase 2.12 models checksums as opaque text and computes nothing; the scenarios declare the statuses |
| persistence, restart, recovery | there is no store, no file and no database in this workspace |
| concurrency, scheduling, workers | nothing is scheduled; the collection is a value and every operation is a pure function of its input |
| the desktop UI | no UI exists in the Blood tree; the Blood work is a domain and compiler validation track |
| a temporary file or directory in a test | intentionally avoided: every scenario is in memory, so the suite behaves identically on Linux, Windows and macOS with no path, permission or cleanup concerns |
