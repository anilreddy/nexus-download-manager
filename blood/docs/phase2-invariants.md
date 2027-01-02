# Phase 2.17 — the central domain invariant check

Phase 2.17 adds one place where the domain's cross-field agreement is asked for: `invariants.blood`,
in `bloodflow.http`.

**It validates and nothing else.** It repairs nothing, executes no command, schedules no download,
publishes no event, writes no file, opens no socket, reads no clock and touches no database. It is a
pair of functions over values that already exist.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md).

## 1. What it adds

| Entry point | Checks |
| --- | --- |
| `DownloadRecord.invariant_issues(r)` / `validate_invariants(r)` | one record, end to end |
| `DownloadCollection.invariant_issues(c)` / `validate_invariants(c)` | every record in the queue, in queue order |
| `DownloadSnapshot.queue_invariant_issues(s, c)` / `validate_queue_invariants(s, c)` | a snapshot against the queue that holds it |

Three entry points, one idea: a record must add up, a queue must be the sum of its records, and a view
must describe the thing it views. Each answers a deterministic `Vec<EngineError>` in a fixed order, and
each has a `fails` form that refuses with the first issue — the convention every other validator in
this workspace already follows.

## 2. The rules it owns

Exactly one record rule, because exactly one cross-field rule was missing:

| Rule | Message | Why no other type can state it |
| --- | --- | --- |
| a `Completed` record whose total is known must have arrived in full | `a completed download must have received every expected byte` | it spans `state` and `progress`, which do not know about each other |

Four queue rules, because a position is the one thing a record cannot know about itself:

| Order | Rule | Message |
| --- | --- | --- |
| 1 | the queue holds the download the snapshot names | the collection's own `not_found` refusal |
| 2 | the stated position is the position the queue holds | `the snapshot position is not the position the queue holds` |
| 3 | the stated state is the record's state | `the snapshot state is not the state of the download it names` |
| 4 | the stated priority is the record's priority | `the snapshot priority is not the priority of the download it names` |

Every refusal is `invalid_argument` and not retryable, except rule 1, which reuses the collection's
`not_found` refusal rather than inventing a second way to say "no such download". Nothing is repaired:
a snapshot that claims the wrong position is reported, not rewritten.

## 3. The rules it borrows

No rule is restated. Each is run from the type that owns it:

| Invariant | Enforced by |
| --- | --- |
| identifier and display name are valid | `DownloadMetadata.issues` |
| source URI, protocol, destination and expected length satisfy the request contract | `HttpRequest.issues`, through `DownloadMetadata.issues` |
| received bytes are valid and do not exceed a known total | `Progress.issues` |
| a `Failed` record carries a valid context; a healthy one carries none | `DownloadFailure.issues` + `DownloadRecord.issues`' state/context rule |
| integrity status matches the checksums, `verified`/`mismatch` included | `IntegrityMetadata.issues` (Phase 2.12's rules, unchanged) |
| attempt counts are within the budget | `RetryPolicy.issues` |
| queue positions address records | `DownloadCollection.add` / `move_to` and `position_refusal` |

Order of a record report: metadata, progress, integrity, failure context, then the completion rule —
that is `DownloadRecord.issues`' documented order, with this phase's rule last. Order of a snapshot
report: identity, position, state, priority, then any retry policy.

## 4. Invariants the model cannot yet state

Written down rather than guessed:

- **Metadata against the original request.** There is nothing to compare: `DownloadMetadata` *holds*
  the `HttpRequest` rather than copying its fields, so a disagreement is unrepresentable. The request's
  own rules are run; no second copy exists to drift.
- **Terminal states and the transition table.** `validate_transition` is the single table and it runs
  at mutation time. A record carries one state field, so no second copy of a state exists inside it to
  disagree with. The completion rule above is the one terminal-state cross-check the model supports.
- **Queue positions inside a collection.** A position is the record's index in the collection's one
  ordered vector, so positions are contiguous and unique by construction, and out-of-range requests
  are refused by the collection. The failable half of the position invariant is the snapshot rule,
  where the caller supplies the position.
- **Priority changes and positions.** `set_priority` rewrites one field and leaves order alone, and
  `priority_ordered` is a read. "Priority does not silently change position" is therefore checked
  where it can be observed: a snapshot must still state the position the queue holds.
- **Retry eligibility.** Eligibility is a question answered by `RetryPolicy.decide` from the failure's
  own classification, not a property to be validated. Restating the decision here would be a second
  opinion, so this phase validates the policy and leaves the decision to Phase 2.11.
- **Completion with an unknown length.** Nothing measured the total, so there is no completion rule to
  apply: an unknown length stays unknown, and a `Completed` record of unknown size is accepted.
- **A record-level retry field.** A record has none — the budget belongs to the caller (Phase 2.11) and
  a snapshot carries it only when a caller attaches one. That is why the policy rule lives on the
  snapshot check.

## 5. Why the collection check is an aggregator

`DownloadCollection.invariant_issues` reports per-record issues in queue order and adds no rule of its
own: `add` already refuses invalid records and duplicates, so a queue built through the public API is
always coherent. It exists so a caller holding a queue can confirm that in one call instead of
trusting it — and so the one rule that `add` cannot see, the completion rule, is still reported for a
queue. That rule is exactly why the collection check is not vacuous: a record in `Completed` with a
short measurement passes `add` (which runs the field rules) and is caught here.

## 6. Tests

`bloodflow/http/src/invariants_tests.blood`, 23 cases:

- a valid **queued**, **downloading**, **paused**, **completed** and **failed** record each report
  nothing, and `validate_invariants` accepts them;
- a completed download of unknown length is accepted, because nothing measured the total;
- invalid request metadata (empty display name; empty source URI) is reported through the domain check;
- invalid progress — received bytes above the total — is reported, not retryable;
- a `Failed` record without a context, and a healthy record carrying one, are both reported;
- a completed download that arrived short is reported, and the single-failure form agrees with the
  list's first entry;
- invalid integrity metadata (declared `verified` over two different checksums) is reported;
- a record with five simultaneous defects reports all five in the fixed order metadata → progress →
  integrity → failure context → completion;
- validation changes neither the record nor the queue nor the snapshot, and repeated validation returns
  identical messages, codes and `describe()` text;
- a queue of valid downloads reports nothing; a queue reports its records' issues in queue order;
- a snapshot the queue agrees with reports nothing; a snapshot of a download the queue does not hold is
  refused with the collection's own `not_found`;
- a snapshot position that is not the held position — invented, and absent — is reported;
- a priority change does not move the download, the priority view still answers in priority order, and
  a snapshot claiming another priority or another state is reported;
- an over-drawn retry policy makes the snapshot disagree with the queue, and one within its budget does
  not.

Workspace total: **338 tests in 30 suites** (315 / 29 before).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.16 were confirmed merged and green before this phase began; the merged tip was `99aad82`.
No other package was modified, nothing in `main` was touched, and no Rust file was read or written.

## 8. What this phase does not do

No repair of invalid records, no command execution, no scheduling, no HTTP or torrent execution, no
network operation, no filesystem operation, no persistence, no database, no event publishing, no UI, no
background processing and no external dependency. Every function here takes values and returns values.
