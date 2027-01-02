# Phase 2.18 — the command handler foundation

Phase 2.18 adds `handler.blood` in `bloodflow.http`: three handlers, one per command the model is ready to
apply, each answering a Phase 2.16 `CommandResult` and the collection to use from then on.

**Everything happens in memory, on a value.** No networking, no filesystem, no download, no scheduling,
no worker, no database, no event, no UI. Nothing here transfers a byte, and no result claims one moved.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md).

## 1. What a handler answers

```text
HandledCommand { result: CommandResult, collection: DownloadCollection }
```

The two travel together because a collection is a value: a handler cannot edit the queue it was handed,
so a successful command returns the new collection and a refused command returns the very collection it
was given. That is the whole atomicity story — there is no partially applied change anywhere to undo,
because there is no store to change.

| Handler | Command | Applies |
| --- | --- | --- |
| `DownloadCommand.handle_add` | `Add { record }` | `DownloadCollection.add` |
| `DownloadCommand.handle_remove` | `Remove { id }` | `DownloadCollection.remove` |
| `DownloadCommand.handle_change_priority` | `ChangePriority { id, priority }` | `DownloadCollection.set_priority` |

Pause, resume, cancel, move and retry are **not** handled. There is no dispatcher: each handler is a
typed entry point, and one handed a command of another kind answers `internal_failure` —
`the <handler> handler was given a command it does not handle` — with the queue untouched.

## 2. The order, and where each rule comes from

Every handler runs the same four steps, and each borrows its rules:

| Step | `Add` | `Remove` | `ChangePriority` |
| --- | --- | --- | --- |
| 1. right command? | `added_record` | `removed_id` | `priority_target` + `priority_value` |
| 2. command rules | `DownloadCommand.issues` (Phase 2.15): nil identifier, the record's own issues, the duplicate refusal | `DownloadCommand.issues`: nil identifier, missing download | `DownloadCommand.issues`: nil identifier, missing download |
| 3. domain invariants | `DownloadRecord.invariant_issues` (Phase 2.17) | — (nothing new to check) | — |
| 4. apply | `add` | `remove` | `set_priority` |

Step 3 is why the handler asks before it appends: `add` runs the record's field rules, but a `Completed`
record claiming to have arrived short passes those and fails Phase 2.17. The handler refuses it with
`a completed download must have received every expected byte` and the queue is untouched.

Step 4 re-validates on its own account — `add` refuses duplicates and invalid records, `remove` and
`set_priority` refuse a missing identifier — so a refusal there is a bug, reported as `internal_failure`
rather than swallowed: `the collection refused a record its own rules had accepted`. Nothing is repaired
and nothing is defaulted, at any step.

## 3. Result codes

`CommandResult`'s codes are Phase 2.16's; this phase only decides which one a refusal gets, by reading
the refusal's own error code:

| Error code | Result code |
| --- | --- |
| `not_found` | `not_found` |
| `conflict` | `conflict` |
| `invalid_state` | `invalid_state` |
| `internal` | `internal_failure` |
| anything else | `validation_rejected` |

A success is `success`, carries `the command was accepted`, and carries the snapshot the **resulting**
collection holds for the download — so the answer cannot disagree with the queue it came with. A removal
carries no snapshot: the download is gone, so a success without one is exactly right.

## 4. What a handler never touches

| Concern | Behaviour |
| --- | --- |
| unrelated records | copied through unchanged by the one collection operation |
| queue order after a removal | survivors keep their relative order and close up contiguously |
| state, progress, metadata, integrity, failure, position | untouched by a priority change, which rewrites `priority` alone |
| a refused command | the collection handed in is the collection handed back |

## 5. Tests

`bloodflow/http/src/handler_tests.blood`, 16 cases:

- adding a valid download appends it, reports `success` and returns a snapshot of the new record;
- adding to a non-empty queue places the record at the end;
- an invalid download request is refused as `validation_rejected` with the metadata's own message;
- a duplicate identifier is refused as `conflict` with the collection's own refusal;
- a `Completed` record that arrived short is refused although `add` itself would accept it;
- removing a record removes only that one, keeps the order of the rest and closes the gap;
- removing a missing record is refused as `not_found`, queue unchanged;
- a priority change rewrites the priority alone — state, progress, metadata, integrity, failure context
  and queue position all compare equal afterwards — and the snapshot reports the new level;
- a priority change for a missing record is refused as `not_found`;
- unrelated records are untouched by all three handlers;
- every refused command leaves the queue exactly as it was, compared record by record;
- the returned snapshot equals the resulting queue's own snapshot;
- a handler given another kind of command answers `internal_failure`, for all three;
- repeating a command produces an equal result and an equal queue;
- a nil identifier is refused before anything is applied;
- `HandledCommand.is_success` agrees with the result's outcome.

Workspace total: **354 tests in 31 suites** (338 / 30 before).

## 6. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.17 were confirmed merged and green before this phase began; the merged tip was `2da9c60`.
No other package was modified, nothing in `main` was touched, and no Rust file was read or written.

## 7. Known limitations

- Nothing outside this package can call the handlers yet: there is no session or engine wiring, and
  adding one is a later phase's decision.
- The `internal_failure` branch after step 4 is unreachable through the public API — the collection
  cannot refuse what the handler has already validated. It is reported rather than unwrapped because a
  silent panic would be worse than a typed answer.
- A retry budget is not a record field, so a priority change cannot preserve or disturb one.
- Handlers answer one command at a time. There is no batch, no transaction spanning commands and no
  ordering guarantee between separate calls — each call is its own value-to-value step.
