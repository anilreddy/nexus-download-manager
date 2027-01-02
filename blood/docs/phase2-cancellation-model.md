# Phase 2.9 — the download cancellation model

Phase 2.9 adds one operation, `DownloadCollection.cancel`, which moves a download to `Cancelled`
through the lifecycle table Phase 2.2 already declared. **It is a domain-level state transition only.**
No socket is closed, no request is aborted, no worker is stopped, no partial file is cleaned up and
nothing is persisted — this build has none of those things to interrupt.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.9 actually shipped.

## 1. What exists

| Concern | Where |
| --- | --- |
| Operation | `DownloadCollection.cancel(c, id) -> DownloadCollection fails { EngineError }` |
| Target state | `bloodflow.core.DownloadState.Cancelled` — Phase 2.2's state, not a new one |
| Permission | `bloodflow.core.DownloadState.validate_transition(from, .Cancelled)` — Phase 2.2's table, reused verbatim |
| Missing identifier | `not_found: no download with this identifier is in the collection` |

There is no cancellation state, no cancellation flag, no cancel token, no registry of cancelled ids and
no second transition table. `Cancelled` already existed; the only new thing is the verb.

## 2. Transition behaviour

`cancel` finds the record, asks the existing validator whether `state → Cancelled` is declared, and
writes only the state field:

| From | Result |
| --- | --- |
| `queued` | accepted → `cancelled` |
| `preparing` | accepted → `cancelled` |
| `downloading` | accepted → `cancelled` |
| `paused` | accepted → `cancelled` |
| `completed` | refused: `invalid_state: completed is terminal and cannot become cancelled` |
| `failed` | refused: `invalid_state: failed is terminal and cannot become cancelled` |
| `cancelled` | refused: `invalid_state: cancelled is terminal and cannot become cancelled` |

Every refusal is `InvalidState`, not retryable — repeating it cannot succeed — and every message comes
from the validator, so the wording cannot drift from the table.

The record keeps its identifier, metadata, progress, priority and queue position: the update rebuilds
the queue in place, replacing only `state`, exactly as the priority update does. Nothing else in the
collection is touched, and no ordering or position moves.

## 3. Repeated cancellation

Cancelling an already-cancelled download fails, deterministically:
`invalid_state: cancelled is terminal and cannot become cancelled`. That is a deliberate choice to reuse
the validator's answer instead of special-casing "already cancelled" into a quiet success. A second
cancellation is a caller mistake, and reporting it keeps one rule for what may follow `Cancelled`
(which is nothing) rather than a second, competing rule that says "except this one". The answer depends
only on the record's state, so two identical attempts always produce the same failure.

## 4. What this phase does not do

No HTTP request interruption, no socket cancellation, no thread or task cancellation, no worker
management, no background processing, no download execution, no cleanup of partial files, no network or
filesystem operation, no persistent cancellation record, no database, no UI control, no torrent
cancellation, no external dependency. A record that says `cancelled` is a record that says `cancelled`.

## 5. Tests

`bloodflow/http/src/cancellation_tests.blood`, 12 cases:

- `queued`, `preparing`, `downloading` and `paused` records each accepted, ending in `cancelled`;
- `completed` refused with the exact code, message and `describe()` text, record untouched;
- `failed` refused the same way;
- cancelling twice: the second attempt refused as terminal, the collection unchanged;
- a missing identifier: `not_found`, with the collection unchanged;
- cancelling the middle of three records leaves the other two — and their priority — untouched;
- a `Downloading`, `High`-priority record at 400 of 1000 bytes keeps its identifier, display name,
  source URI, priority, byte count and permille after cancellation;
- the queue order and all three positions are identical before and after;
- two cancellations of the same collection produce the same record, and two refusals produce the same
  message and code.

Workspace total: **222 tests** (210 before this phase).

## 6. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.8 were confirmed merged and green before this phase began; the merged tip was `cc6c412`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
