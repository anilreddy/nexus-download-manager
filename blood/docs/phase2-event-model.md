# Phase 2.14 — the typed download domain-event model

Phase 2.14 adds `bloodflow.http.DownloadEvent`: seven typed variants describing meaningful changes in a
download's life, each carrying only what the change needs.

**Events are data.** Nothing publishes, dispatches, broadcasts, subscribes to, queues, stores, replays
or observes them. There is no bus, no dispatcher, no observer, no message queue, no websocket, no
notification, no history and no external dependency.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.14 actually shipped.

## 1. The variants

| Brief | Variant | Fields |
| --- | --- | --- |
| `DownloadCreated` | `Created` | `id` |
| `DownloadStateChanged` | `StateChanged` | `id`, `previous`, `next` |
| `DownloadProgressChanged` | `ProgressChanged` | `id`, `previous`, `next` |
| `DownloadPriorityChanged` | `PriorityChanged` | `id`, `previous`, `next` |
| `DownloadCancelled` | `Cancelled` | `id`, `state` |
| `DownloadFailed` | `Failed` | `id`, `failure` |
| `DownloadCompleted` | `Completed` | `id`, `state` |

Every variant names its download, as `bloodflow.core.TaskId` — the identifier type the rest of the model
already uses, not a fresh one. Payloads are the existing types: `DownloadState`, `Progress`, `Priority`,
`DownloadFailure`. Nothing is restated, so an event cannot disagree with the model it describes.

`Cancelled` and `Completed` carry the state they recorded (`cancelled`, `completed`). That one word is
what makes them checkable on their own — the brief asks for exactly that check — and it is not a copy of
the record: everything else is a lookup away.

**No timestamp and no sequence number.** The model has no deterministic time abstraction anywhere, so an
event cannot honestly say when it happened, and a counter invented here would make every process
disagree about what "third" means. A caller that needs order keeps it.

## 2. Where they live

`bloodflow.http`, next to the record, not `bloodflow.core`. Three payloads — `Progress`, `Priority`,
`DownloadFailure` — are declared here or in this package, and `bloodflow.core` must not depend on
`bloodflow.http`. They are domain data either way: nothing in the runtime, the engine or a program root
touches them.

## 3. Validation rules

`DownloadEvent.issues` returns every reason an event is not well formed, in a stable order: **the
identifier first, then the variant's own rule**. `DownloadEvent.validate` refuses with that first issue.

| Rule | How |
| --- | --- |
| identifier | `bloodflow.core.TaskId.is_nil` — the identifier type already says no task may use the all-zero id |
| `StateChanged` | `bloodflow.core.DownloadState.validate_transition(previous, next)` — the lifecycle table, borrowed whole |
| `ProgressChanged` | `bloodflow.core.Progress.issues` on `previous`, then on `next` — the measurement rules, borrowed whole |
| `PriorityChanged` | none: a `Priority` is a closed enum, so an invalid priority is unrepresentable |
| `Failed` | `DownloadFailure.issues` — an empty code or an empty description is refused |
| `Cancelled` | the recorded state must be `cancelled` |
| `Completed` | the recorded state must be `completed` |
| `Created` | none beyond the identifier |

Only the last two rules are new in this phase, and each is a single comparison of a closed enum. Every
other check delegates, so a state move refused by an event is refused with the *same* message and code a
direct `validate_transition` call produces: `invalid_state: completed is terminal and cannot become
downloading`, `invalid_argument: received bytes must not exceed the expected total`,
`invalid_argument: the failure code is empty`.

A failure event cannot lack a context at all: `Failed` holds a `DownloadFailure`, not an `Option`, so the
only way to be wrong is to carry an unusable one. Refusals are never retryable, and nothing is repaired.

## 4. What this phase does not do

No event bus, dispatcher, subscriber, observer, message queue, websocket, notification, event
persistence, replay, history, background processing, networking, filesystem operation, download
execution, UI integration or external dependency. `Created` is not emitted when a record is added, and
no operation of this package produces an event: a caller builds one when it knows what changed, and
validation answers whether it is coherent.

## 5. Tests

`bloodflow/http/src/event_tests.blood`, 12 cases:

- all seven variants constructed, each naming its download through `DownloadEvent.record`, each with no
  issues;
- a valid state change (`queued → preparing`, `downloading → paused`), with `validate` accepting;
- an invalid state change: a terminal move and a skipped stage, each refused with the lifecycle table's
  own message and code;
- a valid progress change; an overrun refused with `received bytes must not exceed the expected total`,
  and the same rule reported when the *previous* measurement is the impossible one;
- priority changes — raised, relaxed and unchanged — all accepted, because an invalid priority cannot
  be written down;
- a failure event with a valid context; one with an empty code and one with an empty description, each
  refused with the context's own message;
- a completion event that records `completed` (accepted) and one that records `downloading` (refused);
- a cancellation event that records `cancelled` (accepted) and one that records `paused` (refused);
- the nil identifier refused for `Created`, `Completed` and `Failed`, with the exact message;
- ordering: an event that is wrong twice reports the identifier rule first and the variant rule second,
  with the exact `describe()` text;
- value equality: equal events compare equal, different priorities compare unequal, and equal failure
  events compare equal;
- repeated validation: the same event validated twice reports the same message, code and `describe()`,
  and an equal event built separately agrees.

Workspace total: **289 tests** (277 before this phase).

## 6. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.13 were confirmed merged and green before this phase began; the merged tip was `525101f`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
