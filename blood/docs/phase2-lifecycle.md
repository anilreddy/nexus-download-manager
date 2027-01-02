# Phase 2.19 — the lifecycle command handlers

Phase 2.19 extends `handler.blood` with three more handlers: `handle_pause`, `handle_resume` and
`handle_cancel`. Each validates a Phase 2.15 command against Phase 2.2's transition table, applies one
in-memory state change, and answers a Phase 2.16 `CommandResult` with the collection to use from then on.

**These are domain state changes and nothing else.** No request is paused, resumed or aborted, no socket
is closed, no worker or thread is signalled, no task is cancelled, no file is touched. A paused record is
a *description* of a download, not a stopped transfer — this build has none to stop.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md).

## 1. The three handlers

| Handler | Command | Applies | Transition allowed |
| --- | --- | --- | --- |
| `DownloadCommand.handle_pause` | `Pause { id }` | `DownloadCollection.pause` | `downloading` → `paused` |
| `DownloadCommand.handle_resume` | `Resume { id }` | `DownloadCollection.resume` | `paused` → `downloading` |
| `DownloadCommand.handle_cancel` | `Cancel { id }` | `DownloadCollection.cancel` (Phase 2.9) | `queued`, `preparing`, `downloading`, `paused` → `cancelled` |

`pause` and `resume` join `cancel` in `collection.blood`, so a state change is an atomic collection
operation like any other: one record is replaced in place by a priv `restated` rebuild that copies every
other record through in its existing order. Positions therefore cannot move — only the `state` field of
one record changes.

## 2. The order, and where each rule comes from

Every handler runs the same four steps as Phase 2.18, borrowing rather than restating:

1. **recognise the command** — `paused_id`, `resumed_id`, `cancelled_id`; another kind answers
   `internal_failure` (`the pause handler was given a command it does not handle`) and the queue is
   returned untouched.
2. **`DownloadCommand.issues`** (Phase 2.15) — the nil-identifier rule, the missing-download refusal and,
   for all three commands, `bloodflow.core.DownloadState.validate_transition`. The transition table is the
   one table: the messages are its own, and so is the `invalid_state` code.
3. **`DownloadRecord.invariant_issues`** (Phase 2.17) — the held record must hold together before it is
   transitioned. A lifecycle command can neither create nor repair an invalid record, so this is a guard:
   it refuses rather than carrying one forward.
4. **apply** — the collection's own operation, which runs the same table a second time. A refusal there
   is a bug, reported as `internal_failure` rather than swallowed.

## 3. Allowed and rejected transitions

| Command | State | Answer |
| --- | --- | --- |
| pause | `downloading` | success, state `paused` |
| pause | `queued` | `invalid_state`: `a download cannot move from queued to paused` |
| pause | `paused` | `invalid_state`: `a download cannot move from paused to paused` |
| pause | `completed` | `invalid_state`: `completed is terminal and cannot become paused` |
| resume | `paused` | success, state `downloading` |
| resume | `queued` | `invalid_state`: `a download cannot move from queued to downloading` |
| resume | `downloading` | `invalid_state`: `a download cannot move from downloading to downloading` |
| resume | `cancelled` | `invalid_state`: `cancelled is terminal and cannot become downloading` |
| cancel | `queued`, `preparing`, `downloading`, `paused` | success, state `cancelled` |
| cancel | `completed` | `invalid_state`: `completed is terminal and cannot become cancelled` |
| cancel | `failed` | `invalid_state`: `failed is terminal and cannot become cancelled` |
| any | unknown identifier | `not_found`: `no download with this identifier is in the collection` |

No transition is added, removed or reworded here: the table in `bloodflow/core/src/download.blood` is the
single source, and `DownloadState.can_transition_to` is the only thing that decides.

## 4. What is preserved, and what is not touched

| Field | After pause, resume or cancel |
| --- | --- |
| metadata (identifier, name, request, content type) | unchanged |
| progress (received, expected) | unchanged — how far a download has got does not depend on whether it is running |
| priority | unchanged |
| integrity | unchanged |
| failure context | stays absent: a cancellation is a state, not a failure |
| queue position | unchanged, and every other record keeps its place |
| state | the one field that changes |

A success carries the snapshot the resulting collection holds, so it reports exactly the state that is
now recorded. A refusal carries the collection it was handed, record for record — there is nothing to
roll back because nothing was applied.

## 5. Tests

`bloodflow/http/src/lifecycle_tests.blood`, 23 cases:

- pausing a downloading download pauses it, and the snapshot reports `paused`;
- pause refused from `queued`, from `paused` and from `completed`, each with the table's own message and
  the queue unchanged;
- resuming a paused download resumes it, and the snapshot reports `downloading`;
- resume refused from `downloading`, from `queued` and from `cancelled`;
- cancelling `queued`, `preparing`, `downloading` and `paused` downloads each cancels it;
- cancel refused for `completed` and for `failed`, with the table's own terminal messages;
- every lifecycle command refuses a missing identifier the same way, `not_found`, queue unchanged;
- a pause leaves progress, metadata, priority, integrity, failure context and position equal;
- a resume keeps progress, metadata and a `High` priority intact;
- a cancel keeps the record and adds no failure context, with position unchanged;
- a returned snapshot equals the resulting queue's own snapshot, for pause and for cancel;
- every refused lifecycle command leaves the queue exactly as it was, compared record by record;
- each handler refuses a command of another kind with `internal_failure`;
- repeated lifecycle commands answer identically, accepted and refused;
- a lifecycle command touches only the download it names: the other two records compare equal and the
  queue order is unchanged.

Workspace total: **377 tests in 32 suites** (354 / 31 before).

## 6. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.18 were confirmed merged and green before this phase began; the merged tip was `f748add`.
No other package was modified, nothing in `main` was touched, and no Rust file was read or written.

## 7. Known limitations

- `preparing` is not reachable from any handler yet: nothing in this build moves a download out of
  `queued`. A `preparing` record can only be constructed directly, which is why the cancel tests build one
  that way.
- The Phase 2.17 guard in step 3 cannot fire through the collection's public API today — `add` refuses
  the records it would catch. It is kept because carrying a broken record forward is worse than refusing
  it, and because a later phase may add a mutation that bypasses `add`.
- The `internal_failure` branch after step 4 is likewise unreachable: the collection runs the same table
  the handler already ran. It is reported rather than unwrapped.
- Nothing outside `bloodflow.http` calls these handlers, and no wiring decides *when* a pause or cancel is
  asked for. That ordering belongs to a phase that owns a session, and no such phase exists yet.
- There is no batch form: one command per call, no transaction spanning commands.
