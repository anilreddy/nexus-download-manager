# Phase 2.16 — the typed command result model

Phase 2.16 adds `bloodflow.http.CommandResult`: the answer a command will one day get, defined now so the
contract exists before anything can answer.

**It defines outcomes and nothing else.** No command executor, handler or dispatcher, no event
publishing, no download execution, no networking, no filesystem operation, no retry execution, no queue
scheduling, no persistence, no telemetry, no UI notification and no external dependency.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.16 actually shipped.

## 1. The result

| Field | Type | Notes |
| --- | --- | --- |
| `outcome` | `CommandOutcome` | seven categories, closed |
| `code` | `str` | stable, machine-readable, derived from the outcome by both constructors |
| `message` | `str` | human-readable; for a rejection it **is** the error's message |
| `id` | `Option<TaskId>` | the affected download, when there is one |
| `snapshot` | `Option<DownloadSnapshot>` | only for a success, and only about `id` |
| `error` | `Option<EngineError>` | the existing structured error, carried rather than summarised |

There is no timestamp, no execution id and no correlation id: the model has no deterministic time
abstraction, and inventing a run identifier here would be a promise nothing keeps.

## 2. Categories and stable codes

| Category | Code | Means |
| --- | --- | --- |
| `Success` | `success` | the command was accepted |
| `ValidationRejected` | `validation_rejected` | the command was incoherent before anything was looked up |
| `NotFound` | `not_found` | no such download |
| `Conflict` | `conflict` | the request collides with what is already held |
| `InvalidState` | `invalid_state` | the download's lifecycle forbids it |
| `PolicyRejected` | `policy_rejected` | a policy — the retry budget, say — refuses |
| `InternalFailure` | `internal_failure` | something outside the caller's control stopped the work |

The categories exist to be told apart. A missing identifier is not a lifecycle problem, and a spent
retry budget is neither; a caller that cannot distinguish the three cannot react correctly, which is why
they are separate categories rather than one `Rejected` with a message.

## 3. The two constructors

| Constructor | Fills |
| --- | --- |
| `CommandResult.succeeded(id, snapshot)` | `success` code, "the command was accepted", the id, the optional snapshot, **no error** |
| `CommandResult.rejected(outcome, id, error)` | the outcome's code, the error's message, the optional id, **no snapshot**, the error |

Both derive what they can — code from outcome, message from error — so a canonical result cannot
contradict itself. A caller that needs something else builds a literal and validation says whether it
holds together.

## 4. Validation

`CommandResult.issues` reports, in a stable order: the code, the message, the agreement between outcome
and code, the agreement between outcome and error, then the snapshot.

| Defect | Error |
| --- | --- |
| empty code | `invalid_argument: the result code is empty` |
| empty message | `invalid_argument: the result message is empty` |
| success whose code is not `success` | `a successful result must report the success code` |
| rejection whose code is `success` | `a rejected result must not report the success code` |
| success carrying an error | `a successful result must not carry a failure` |
| snapshot on a rejection | `only a successful result carries a snapshot` |
| snapshot without an identifier | `a result with a snapshot must name the affected download` |
| snapshot of another download | `the snapshot does not belong to the affected download` |

Nothing is repaired: a rejection dressed as a success is reported, not re-categorised, because rewriting
it would lose the evidence that the caller got it wrong. Every refusal is `invalid_argument` and not
retryable — a malformed result never becomes well formed by asking again — and the structured error is
never duplicated: a rejection's message *is* the error's message, and the error itself is carried.

## 5. What this phase does not do

No command executor, handler or dispatcher, no event publishing, no download execution, no networking, no
filesystem operation, no retry execution, no queue scheduling, no persistence, no database, no telemetry,
no UI, no external dependency. Nothing in this package returns a `CommandResult`: the type exists so an
executor can, and `CommandResult.succeeded` is not a claim that anything ran — it is a value a caller
constructs when it has something to report.

## 6. Tests

`bloodflow/http/src/result_tests.blood`, 11 cases:

- all seven categories and their exact codes, plus `is_success` for both answers;
- a success carrying the snapshot it produced: code, message, id, snapshot, no error, validation clean,
  and the snapshot's own `id` matching;
- a success with no snapshot at all;
- a validation rejection: the error's message and details carried, code from the outcome, validation
  clean;
- the four rejection categories side by side — `not_found`, `conflict`, `invalid_state`,
  `policy_rejected`, `internal_failure` — each with its own code and message, none claiming success;
- an empty code refused with the exact message and non-retryable flag;
- an empty message refused, and both empty yielding two issues in a fixed order;
- snapshot identity: another download's snapshot refused, and a snapshot with no identifier refused;
- a success carrying a failure refused, a rejection reporting `success` refused, and a success with an
  empty code refused first;
- a snapshot on a rejection refused;
- value equality, and repeated validation agreeing on message, code and `describe()`, with `validate`
  refusing with exactly the first issue.

Workspace total: **315 tests** (304 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.15 were confirmed merged and green before this phase began; the merged tip was `6d3ed64`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
