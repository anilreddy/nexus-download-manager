# Phase 2.10 — the download failure context model

Phase 2.10 adds a reason a download carries when it has failed: a category, a stable machine-readable
code, a human description and an optional retry classification. It also adds `fail`, which moves a
record to `Failed` through the existing lifecycle table and attaches that reason in the same rebuild.

**Nothing detects a failure.** There is no HTTP error handling, no socket, no TLS, no filesystem, no
retry, no backoff, no worker and no logging — this phase is the vocabulary a caller uses when it
already knows what went wrong.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.10 actually shipped.

## 1. What exists

| Concern | Where |
| --- | --- |
| Categories | `bloodflow.http.FailureCategory` — seven variants, closed, `Copy`, comparable, `Show` |
| Codes | `FailureCategory.as_str(c)` — the stable snake_case code per category |
| Context | `DownloadFailure { category, code, description, retryable }` |
| Canonical constructor | `DownloadFailure.of(category, description)` — code taken from the category |
| Validation | `DownloadFailure.issues()`, `DownloadFailure.validate()` |
| Field | `DownloadRecord.failure: Option<DownloadFailure> = .None` |
| State change | `DownloadCollection.fail(c, id, failure)` |

The failure model is its own type rather than a reuse of `bloodflow.core.EngineError`. `EngineError` says
what a *call* could not do — it carries an `ErrorCode`, which this package already uses for refusals —
and it answers "why was I refused?". A failure context answers a different question: "why is this
download dead?", it outlives the call that produced it, and it must be comparable and printable as
part of a record. Reusing `EngineError` would have meant a record holding a validation error and a
caller unable to tell the two apart.

## 2. Categories and codes

| Category | Code | Means |
| --- | --- | --- |
| `InvalidRequest` | `invalid_request` | the download could never have started — the request itself is wrong |
| `InvalidDestination` | `invalid_destination` | the download could never have started — nowhere to put the bytes |
| `NetworkFailure` | `network_failure` | the peer did not deliver |
| `ServerFailure` | `server_failure` | the peer answered, and the answer was a refusal |
| `StorageFailure` | `storage_failure` | a local write did not land |
| `CancelledOperation` | `cancelled_operation` | work stopped on purpose, and that counts as not finishing |
| `UnknownFailure` | `unknown_failure` | the cause did not fit any of the above |

The codes are part of the contract: a log line, a test and a caller match on them, so they do not move
when a message is reworded. `DownloadFailure.of` derives the code from the category, which is why a
canonical context cannot claim one category and code as another; a caller that needs a different code
states one with a struct literal, and that is the only way to disagree.

## 3. Validation rules

A context is checked for exactly two things, in this order:

| Empty | Result |
| --- | --- |
| code | `invalid_argument: the failure code is empty` |
| description | `invalid_argument: the failure description is empty` |

Emptiness is the only defect that can be named: a code is opaque text and a description is prose, so
this model does not second-guess either, and neither refusal is retryable — an empty string never
becomes non-empty by asking again.

`retryable: Option<bool>` is optional on purpose. `Some(true)` says a retry might have helped,
`Some(false)` says it would not, and `None` — the default — says this failure has no opinion. **No retry
exists in this build**: the field records a judgement and nothing acts on it.

## 4. Attaching a context

`fail(c, id, failure)` performs one rebuild that sets `state: .Failed` **and** `failure: .Some(...)`
together, so the two can never disagree. The order of checks is:

1. the identifier must be held — otherwise `not_found`, the collection's established answer;
2. the context must be valid — otherwise its own `invalid_argument`;
3. the move `state → Failed` must be declared by Phase 2.2's table — otherwise `invalid_state`.

Step 3 is not a new rule: `Preparing` and `Downloading` may fail because the table says so; `Queued`,
`Paused`, `Completed`, `Failed` and `Cancelled` may not, and the refusal names both ends
(`a download cannot move from queued to failed`, `completed is terminal and cannot become failed`).
Failing a download that has already failed is refused, so the first context is kept rather than
replaced. Every refusal is not retryable.

The record keeps its identifier, metadata, progress, priority and queue position: only `state` and
`failure` change, and only here.

## 5. Consistency between state and context

`DownloadRecord.issues()` — the rule set `add` already validates against — now ends with the
consistency check it owns:

| Record | Issue |
| --- | --- |
| not `Failed`, with a context | `invalid_argument: only a failed download carries a failure context` |
| `Failed`, without a context | `invalid_argument: a failed download needs a failure context` |
| `Failed`, with an unusable context | the context's own issue, e.g. `the failure code is empty` |

So a record is failed **if and only if** it carries a usable context, and because `add` validates,
an inconsistent record cannot enter a collection. A healthy record's `failure` is `None`, which is why
every earlier phase's records still read correctly.

## 6. What this phase does not do

No actual HTTP error handling, no network request execution, no socket or TLS operation, no filesystem
error handling, no automatic retry, no retry scheduling or backoff, no worker management, no background
task, no logging infrastructure, no telemetry, no persistent failure history, no database, no UI
notification, no torrent failure handling, no external dependency. A record with a context says why it
is dead; nothing reads that context to decide anything.

## 7. Tests

`bloodflow/http/src/failure_tests.blood`, 14 cases:

- all seven categories and all seven codes, checked through both `as_str` and `of`;
- a valid context: category, code, description, `retryable is .None`, no issues;
- an empty code refused, and an empty description refused, each with its exact message; both empty
  yields two issues in a stable order;
- the retry classification as `Some(true)`, `Some(false)` and `None`, none of which affects validity;
- attaching a context to a downloading record: state `Failed`, context readable, record issues empty;
- a context refused for a `Completed` record (terminal) and for a `Queued` one (undeclared move),
  with the validator's own messages;
- all three consistency failures: a healthy record with a reason, a failed record without one, a failed
  record with an empty code;
- metadata, identifier, progress and permille preserved across a failure;
- queue order and all three positions preserved, priority `High` preserved, and the neighbour left
  `Queued` with no context;
- an empty code and an empty description refused *before* anything changes — the record is still
  `Downloading` with no context afterwards;
- a missing identifier `not_found`;
- failing twice refused as terminal, the first context kept;
- two identical collections failing identically produce equal records and equal refusals.

Workspace total: **236 tests** (222 before this phase).

One fixture in `cancellation_tests.blood` changed: a `Failed` record used to be forged directly, which
the new consistency rule forbids, so it is now reached through `fail`. The Phase 2.9 assertions are
unchanged.

## 8. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.9 were confirmed merged and green before this phase began; the merged tip was `9501c55`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
