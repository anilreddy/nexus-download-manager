# Phase 2.2 — the HTTP download state model

Phase 2.2 adds the domain representation of a download's lifecycle: seven states, eleven declared
transitions, and one deterministic validator. **It executes nothing.** No socket is opened, no TLS
is negotiated, no file is created, no byte is requested, no worker is started, no timer is read and
no queue is scheduled. The model says *where a download is* and *which moves are legal*; every
effect belongs to a later phase.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.2 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| State vocabulary | `bloodflow.core.DownloadState` | seven variants, `Copy`, no payload |
| Initial state | `DownloadState.initial()` | `queued`, the only state a download is created in |
| Transition predicate | `DownloadState.can_transition_to(from, to)` | total, pure, two arguments and nothing else |
| Transition validator | `DownloadState.validate_transition(from, to)` | fails with `bloodflow.core.EngineError`; no other failure type |
| Terminality | `DownloadState.is_terminal(s)` | `completed`, `failed`, `cancelled` |
| Diagnostics | `DownloadState.as_str(s)` | stable snake_case text |
| Reused Phase 1 types | `bloodflow.core.EngineError`, `bloodflow.core.ErrorCode` | no second error model; refusals use the existing `invalid_state` category |

`bloodflow.core` declares no capability and depends on nothing, so the state model cannot reach a host
service by accident. The HTTP contract (`bloodflow.http`) is untouched by this phase.

## 2. The states

| State | Meaning |
| --- | --- |
| `queued` | created and waiting; nothing has been prepared yet |
| `preparing` | the engine is getting ready to transfer (resolving, opening, negotiating) |
| `downloading` | bytes are being transferred |
| `paused` | stopped by the caller, resumable |
| `completed` | the transfer finished successfully — terminal |
| `failed` | the transfer ended in a failure — terminal |
| `cancelled` | the caller abandoned the download — terminal |

## 3. The transition table

| From | Allowed to | Why |
| --- | --- | --- |
| `queued` | `preparing`, `cancelled` | a waiting download either starts preparing or is dropped |
| `preparing` | `downloading`, `failed`, `cancelled` | preparation either succeeds, fails, or is abandoned |
| `downloading` | `paused`, `completed`, `failed`, `cancelled` | a transfer pauses, finishes, fails, or is abandoned |
| `paused` | `downloading`, `cancelled` | a paused download resumes or is dropped |
| `completed` | — | terminal |
| `failed` | — | terminal |
| `cancelled` | — | terminal |

Eleven edges in total, and **no others**. In particular:

- no state transitions to itself;
- no state skips a stage (`queued → downloading`, `preparing → paused`, `paused → completed` and
  `paused → failed` are all refused);
- no state moves backwards (`downloading → preparing`, `paused → queued` are refused);
- `queued` is never re-entered — it is an entry state only.

## 4. Refusals

Every refusal is the existing `bloodflow.core.EngineError` with `ErrorCode.InvalidState`, which
`ErrorCode.is_retryable` answers `false` for: an undeclared move is a caller mistake, and repeating
it cannot succeed. The message names both ends of the refused move.

| Kind | Code | Message |
| --- | --- | --- |
| undeclared move between live states | `invalid_state` | `a download cannot move from queued to downloading` |
| any move out of a terminal state | `invalid_state` | `completed is terminal and cannot become downloading` |

The validator is **pure and stateless**: it answers whether a move is *allowed*, not whether it has
already happened. Two consequences are deliberate and tested:

- the same pair always produces the same answer and the same error, byte for byte;
- a caller that tracks a current state must pass the state it actually holds — the model keeps no
  history, no global, no clock and no counter.

## 5. Relationship to `bloodflow.core.State`

Phase 1 already fixed a lifecycle vocabulary, `bloodflow.core.State`, from the Phase 0 engine contract.
It is **not** replaced, merged or renumbered here, and the two are deliberately different:

| | `bloodflow.core.State` | `bloodflow.core.DownloadState` |
| --- | --- | --- |
| whose lifecycle | a provider task, as the engine contract reports it | the download itself |
| transients | names them (`initializing`, `pausing`, `cancelling`) | does not model them |
| `failed` | **not** terminal: a task may be retried with `resume` | **terminal**: the download is over |
| driven by | `Command` + `State.allows` | one move, one call to `validate_transition` |
| used by | the engine contract, the fixture, the session | Phase 2's HTTP download model |

This is a real seam, not an oversight, and Phase 2.2 stops at it: mapping a download's state onto
the provider task states, and deciding how a provider-reported `failed` interacts with a resumable
task, belongs to the phase that actually runs transfers. Nothing in this phase claims the two line
up.

## 6. What this phase does not do

No HTTP request, networking, TCP or TLS. No file creation or writing. No download execution, no
pause/resume execution. No retry, no redirect, no range, no worker, no queue, no scheduler, no
persistent storage, no UI or desktop integration, no torrent support, no external dependency. There
is no `seal`, `lock` or guard type, because a validator the caller must remember to invoke is
honest about what it is; a state machine that stores its own state would be execution.

## 7. Tests

`bloodflow/core/src/download_tests.blood`, 13 cases:

- **initialization** — a download is created `queued`, and only `queued` is an entry state;
- **diagnostics** — all seven states keep one stable name;
- **every valid transition** — the four live sources are each driven over exactly their allowed
  targets, asserting both the predicate and the validator agree;
- **self-transition** — every one of the seven states refuses its own state;
- **skipping a stage** — ten undeclared forward jumps refused;
- **moving backwards** — every backwards move refused, with `paused → downloading` accepted as the
  control;
- **terminal behaviour** — all three terminal states refuse all seven targets, and the four live
  states are asserted non-terminal;
- **repeated attempts** — the same refused pair produces the same error twice, and a repeated
  accepted pair is accepted twice;
- **stable structured errors** — `invalid_state` code, `retryable` false, exact message and exact
  `describe()` text for both refusal kinds.

Workspace total: **139 tests** (126 before this phase).

## 8. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and
`build`, on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phase 2.1's request contract was confirmed present and green before this phase began, and no other
package was modified.
