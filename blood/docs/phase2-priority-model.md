# Phase 2.7 — the download priority model

Phase 2.7 adds how important a download is to the caller: three levels, `Normal` by default, and an
update that touches nothing else. **Priority is metadata.** It does not reorder the queue, it does not
start, stop or preempt anything, and it is not read by any scheduler, because there is no scheduler in
this build.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.7 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Levels | `bloodflow.http.Priority` | exactly `Low`, `Normal`, `High`; closed enum, `Copy`, comparable, `Show` |
| Diagnostics | `Priority.as_str(p)` | `low` / `normal` / `high` |
| Field | `DownloadRecord.priority` | `Priority = .Normal` — a record that states nothing gets the middle level |
| Read | `record.priority` | the field itself; no accessor restates it |
| Update | `DownloadCollection.set_priority(c, id, priority)` | returns a new collection with one field of one record rewritten |
| Default | the field default | `DownloadRecord.initial(...)` and every copy inherit `Normal` without naming it |

There is no numeric weight, no user-facing scale, no comparison helper and no sorting function. The
smallest API that satisfies "assign, read, update" is a field plus one collection operation.

## 2. Default behaviour

`Normal` is the default because the type says so: `pub priority: Priority = .Normal`. That means

- a record created by `DownloadRecord.initial(metadata)` is `Normal`;
- a record built with a struct literal that omits the field is `Normal`;
- a record copied, moved in the queue or rebuilt by `set_priority` keeps whatever priority it had.

Nothing in the code path has to remember to set it, which is the only way a default stays consistent.

## 3. Update behaviour, and what it must not disturb

`set_priority` walks the queue and rewrites the matching record's `priority` field:

```
for i in 0..count:
    i == target -> DownloadRecord { priority, ..current }
    otherwise   -> the record unchanged
```

The result is a new collection, in the same order, with the same count. Everything else about the
record is preserved **by construction**, not by care:

| Preserved | Why it is safe |
| --- | --- |
| Identifier | it is a field of the metadata, which is copied whole |
| Metadata | the record is rebuilt from a copy of itself, so only `priority` is replaced |
| State | same reason — Phase 2.2's state is untouched |
| Progress | same reason — Phase 2.3's measurement is untouched |
| Queue position | the update walks the vector in place; no record is lifted out or re-inserted |

Missing identifiers follow the collection's existing convention: `not_found: no download with this
identifier is in the collection`, the same value `remove`, `move_to` and `add`'s duplicate check
already use, and not retryable.

Invalid priorities are **unrepresentable**. The level is a closed enum with three variants, so there is
no fourth value, no numeric range and no string to parse — nothing to reject, and nothing that can be
silently clamped. This is the same reasoning Phase 2.3 used for negative byte counts.

## 4. Priority is not order

Phase 2.6 gave the collection positions. Priority deliberately does not touch them:

- assigning `High` to the third record leaves it third;
- assigning `Low` to the first record leaves it first;
- no operation sorts by priority, and no operation is offered that would.

The declared order of the variants (`Low` < `Normal` < `High`) comes from the derive and exists for
comparison and for a stable `Show`; it is **not** consulted when the queue is built. Priority-based
ordering is a separate decision: it changes what the queue means, so it belongs to a phase that can
state the rule, test it against the position invariants and decide what happens to a task that is
already running. Pre-empting that decision here — even with a helpful "sort by priority" function —
would make every priority assignment a hidden queue mutation.

## 5. What this phase does not do

No priority-based queue sorting, no priority scheduling, no automatic queue execution, no preemption of
active downloads, no concurrent workers, no retry policy, no HTTP or torrent execution, no networking
or filesystem operations, no persistence or database, no UI controls, no external dependency. A
priority is stored, read, updated and printed; nothing acts on it.

## 6. Tests

`bloodflow/http/src/priority_tests.blood`, 11 cases:

- **default** — a record that states nothing is `Normal`, both standalone and after being added to a
  collection;
- **explicit levels** — `Low`, `Normal` and `High` each survive being added and looked up, with the
  matching `as_str` text;
- **reading** — every record in a queue reports exactly one priority;
- **updating** — one record becomes `High` while its neighbours stay `Normal`;
- **missing identifier** — `not_found` with the exact code, message and `describe()` text, collection
  unchanged;
- **position preserved** — two updates leave positions `0`, `1`, `2` and the queue order untouched;
- **state and progress preserved** — a `Downloading` record at 250 of 1000 bytes keeps its state, its
  byte count and its permille after being raised to `High`;
- **identifier and metadata preserved** — the task identifier, display name and source URI are
  identical after an update;
- **deterministic repeats** — the same update twice, an update reached from a different starting
  collection, and the same failure twice all agree.

Workspace total: **199 tests** (188 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.6 were confirmed merged and green before this phase began; the merged tip was `da7e761`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
