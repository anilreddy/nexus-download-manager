# Phase 2.11 — the retry policy model

Phase 2.11 adds `RetryPolicy`: a budget of attempts, an on/off switch, and one pure function that
answers whether a failed download may be retried — with the reason. **It evaluates eligibility and
nothing else.** No retry is executed, no timer is started, no delay is computed, no work is scheduled,
and no download changes state as a consequence of a decision.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.11 actually shipped.

## 1. What exists

| Concern | Where |
| --- | --- |
| Budget | `bloodflow.http.RetryPolicy { enabled, max_attempts, attempts }` |
| Defaults | `enabled = true`, `max_attempts = 0`, `attempts = 0` — a caller that states no policy gets no retries |
| Constructors | `RetryPolicy.none()`, `RetryPolicy.at_most(max_attempts)` |
| Budget-only question | `RetryPolicy.permits(p)` — enabled **and** attempts below the maximum |
| Full question | `RetryPolicy.decide(p, record)` → `RetryDecision` |
| Validation | `RetryPolicy.issues(p)`, `RetryPolicy.validate(p)` |
| Reasons | `RetryDecision.reason(d)` — nine stable snake_case codes |

There is no attempt increment helper, no timer, no backoff curve, no scheduler hook and no persistence.
An attempt is spent by whoever made one; this type only answers about a budget it is handed.

## 2. Eligibility rules, in the order they are checked

| Order | Question | Denial reason code |
| --- | --- | --- |
| 1 | is the policy usable? | `retry_policy_invalid` — `attempts` above `max_attempts` |
| 2 | is it switched on? | `retry_disabled` |
| 3 | is the download finished for good? (`completed`, `cancelled`) | `retry_state_terminal` |
| 4 | is it failed at all? | `retry_state_not_failed` |
| 5 | does it carry a failure context? | `retry_failure_missing` |
| 6 | does the failure permit a retry? | `retry_failure_not_retryable` / `retry_failure_unclassified` |
| 7 | is budget left? | `retry_budget_exhausted` |
| 8 | — | `retry_allowed` |

The order is fixed so that two callers with the same inputs always get the same answer and the same
reason. It is also ordered by informativeness: a policy that was never usable is reported before a
switch, and a failure that will not improve is reported before budget, because spending an attempt on
it would be pointless.

Step 6 **reuses Phase 2.10's classification and adds no rule of its own**:

| `DownloadFailure.retryable` | Decision |
| --- | --- |
| `Some(true)` | permitted by the failure — the budget decides |
| `Some(false)` | `retry_failure_not_retryable` |
| `None` (no opinion, the default) | `retry_failure_unclassified` — denied |

Denying `None` is the one judgement this phase makes, and it is deliberately conservative: only an
explicit permission is a permission. The two denials stay separate so a caller can tell "the failure
said no" from "the failure never said anything".

Step 7 is where `max_attempts = 0` lands, and where a policy whose count has reached its maximum stops.
The count is never clamped, reset or repaired: a policy above its maximum is *invalid*, and its
decision says so rather than pretending to have a budget.

## 3. What a decision does not do

- it does not mutate the policy, the record, the attempt count or anything else;
- it does not transition a download — `Failed` stays `Failed`, and the decision is not a licence to
  change it;
- it does not execute a retry, wait, back off, schedule, notify or log;
- it does not touch the queue: positions, priority and order are not even read.

"No automatic state transitions" is the whole point: a caller decides what to do with `Allowed`, and
this build has nothing that does it for them.

## 4. Validation

`RetryPolicy.issues` reports exactly one defect — `attempts > max_attempts` — as
`invalid_argument: the retry attempt count 4 exceeds the maximum of 3`, not retryable. Negative counts
are unrepresentable because the fields are `u64`, which is the other half of the same rule, and
"do not silently reset invalid attempt counts" is why validation exists at all: a repaired policy would
hide the arithmetic bug that produced it.

## 5. What this phase does not do

No actual retry execution, no retry timers or delays, no exponential backoff, no queue scheduling, no
background worker, no HTTP or torrent execution, no network or filesystem operation, no automatic state
transition, no persistent retry history, no database, no UI, no external dependency.

## 6. Tests

`bloodflow/http/src/retry_tests.blood`, 15 cases:

- enabled policy allowing while budget remains, and a disabled one always denying (including with a
  zero budget);
- a zero budget: valid, permits nothing, denies `retry_budget_exhausted`;
- allowed below the maximum, denied at it;
- an attempt count above the maximum: the exact validation message, the `retry_policy_invalid` decision,
  and the policy's numbers left as they were;
- a retryable classification permitting (`ServerFailure`, `StorageFailure`, `UnknownFailure`), a
  non-retryable one denying, and an unclassified one denying with its own reason;
- `Completed` and `Cancelled` records rejected as terminal;
- a queued record and one held in a collection both reported `retry_state_not_failed`;
- a `Failed` record without a context reported `retry_failure_missing`;
- all nine reason codes, and `is_allowed` for both answers;
- a decision leaving the policy and the record equal to fresh copies of themselves, with the attempt
  count and the state untouched;
- repeated decisions agreeing, on the same record and on an equal one.

Workspace total: **251 tests** (236 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.10 were confirmed merged and green before this phase began; the merged tip was `f06e239`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
