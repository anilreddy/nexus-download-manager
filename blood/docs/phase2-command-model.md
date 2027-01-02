# Phase 2.15 — the typed download command model

Phase 2.15 adds `bloodflow.http.DownloadCommand`: eight typed variants describing what a caller wants to
change, and one pure function that says whether the collection could accept it.

**Commands are declarative data.** Nothing handles, executes, dispatches or applies one. There is no
handler, no executor, no dispatcher, no event bus, no worker, no HTTP request, no download, no file
operation, no scheduling, no retry execution, no persistence and no external dependency.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.15 actually shipped.

## 1. The variants

| Brief | Variant | Fields |
| --- | --- | --- |
| `AddDownload` | `Add` | `record` |
| `RemoveDownload` | `Remove` | `id` |
| `PauseDownload` | `Pause` | `id` |
| `ResumeDownload` | `Resume` | `id` |
| `CancelDownload` | `Cancel` | `id` |
| `ChangeDownloadPriority` | `ChangePriority` | `id`, `priority` |
| `MoveDownloadInQueue` | `MoveInQueue` | `id`, `position` |
| `RequestDownloadRetry` | `RequestRetry` | `id`, `policy` |

`Add` carries the whole `DownloadRecord`, because that is what the collection appends and because a
caller may want to add a record with a non-default priority or in-flight progress. Every other command
carries the identifier plus the single parameter it needs — nothing more, so nothing has to be ignored
later.

`DownloadCommand.target(cmd)` answers the identifier for every variant, including `Add`, where it is the
record's own id.

## 2. Validation rules

`DownloadCommand.issues(cmd, collection)` returns every reason the command could not be applied, in a
stable order: **the identifier first, then the variant's rules**. `DownloadCommand.validate` refuses with
that first issue. Both are pure: they read the collection (a value) and return a list.

| Rule | Where it comes from |
| --- | --- |
| identifier | `bloodflow.core.TaskId.is_nil` — the identifier type's own promise |
| `Add` | `record.issues()` (metadata, progress, integrity, failure consistency), then `conflict` if the id is held |
| `Remove` | `not_found` when the id is not held |
| `Pause` | `DownloadState.validate_transition(state, paused)` — the lifecycle table |
| `Resume` | `DownloadState.validate_transition(state, downloading)` — the same table |
| `Cancel` | `DownloadState.validate_transition(state, cancelled)` — which is what refuses terminal states |
| `ChangePriority` | only that the download is held; a `Priority` is a closed enum, so an invalid priority is unrepresentable |
| `MoveInQueue` | the id must be held and `position < count` — the same position rule a move applies |
| `RequestRetry` | `RetryPolicy.issues` first, then `RetryPolicy.decide` — Phase 2.11's decision, not a second opinion |

Consequences worth naming: pausing a *paused* download is refused with
`invalid_state: a download cannot move from paused to paused`; cancelling a completed one with
`invalid_state: completed is terminal and cannot become cancelled`; moving to `count` with
`invalid_argument: queue position must be less than the number of downloads`; and a retry that Phase 2.11
denies with `invalid_state: a retry is not permitted: retry_budget_exhausted` (or
`… retry_failure_not_retryable`), while an unusable policy reports its own
`invalid_argument: the retry attempt count 9 exceeds the maximum of 3`.

## 3. One rule, one place

Three of the refusals the commands need already existed inline inside the collection's mutations. Rather
than restate them, this phase gave them names and pointed the existing sites at them:

| Constructor | Value |
| --- | --- |
| `DownloadCollection.duplicate_refusal()` | `conflict: a download with this identifier is already in the collection` |
| `DownloadCollection.missing_refusal()` | `not_found: no download with this identifier is in the collection` |
| `DownloadCollection.position_refusal()` | `invalid_argument: queue position must be less than the number of downloads` |

`add`, `remove`, `set_priority`, `move_to`, `cancel`, `fail` and `moved` now name those values instead of
rebuilding them. Behaviour is identical — the same code and the same message, asserted by the existing
suites — and a command that reports "not found" cannot drift from the mutation that would.

## 4. What this phase does not do

No command handler, executor or dispatcher; no event bus, background worker, HTTP request, actual
download, file operation, queue scheduling, retry execution, persistence, database, UI control or
external dependency. Nothing produces a command automatically, and nothing applies one: a caller decides,
and this model's job ends at "coherent" or "here is why not".

## 5. Tests

`bloodflow/http/src/command_tests.blood`, 15 cases:

- all eight variants constructed, each naming its download through `target`;
- a valid `Add` accepted; a duplicate refused as `conflict` with the exact message and `describe()`; an
  `Add` of an invalid record refused by the record's own rule;
- a valid `Remove` accepted, and a missing one refused `not_found`;
- every command about a missing download — remove, pause, resume, cancel, priority, retry — reporting the
  same `not_found`;
- pause eligibility: a downloading record accepted, a paused one refused (`paused to paused`), a queued
  one refused (`queued to paused`);
- resume eligibility: a paused record accepted, a queued one refused (`queued to downloading`);
- cancellation: a downloading record accepted, a completed one refused (terminal), a cancelled one
  refused (terminal);
- priority change: `Low` and `High` both accepted for a held download; a nil identifier reports the
  identifier issue first and `not_found` second;
- queue move: positions `0` and `2` accepted on a three-record queue, `3` refused with the exact message,
  and an unknown download with position `99` reporting `not_found` then `invalid_argument`;
- retry: allowed with a retryable failure and budget left; refused as `retry_budget_exhausted` when the
  count is at the maximum; refused with the policy's own message when the count exceeds it; refused as
  `retry_failure_not_retryable` when the failure says no;
- validation of five commands leaving the collection's count, order, positions, states and members
  untouched;
- repeated validation: the same command twice and against an equal collection agreeing on message, code
  and `describe()`, and `validate` refusing with exactly the first issue.

Workspace total: **304 tests** (289 before this phase).

## 6. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.14 were confirmed merged and green before this phase began; the merged tip was `371269b`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
