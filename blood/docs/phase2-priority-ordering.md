# Phase 2.8 — priority-aware queue ordering

Phase 2.8 adds one operation: `DownloadCollection.priority_ordered`, an explicit **read** that answers
"in what order would the queue look if priority came first?" — `High`, then `Normal`, then `Low`, with
the queue's own order preserved inside each level.

The queue itself does not change. Insertion order is still `ordered`, positions are still Phase 2.6's,
and no priority change moves anything. The view exists only for the caller that asks for it.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.8 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Queue order | `DownloadCollection.ordered(c)` | unchanged: the insertion order of Phase 2.6 |
| Priority view | `DownloadCollection.priority_ordered(c)` | new: `High`, `Normal`, `Low`, stable inside a level |
| Positions | `DownloadCollection.position_of(c, id)` | unchanged, and unaffected by the view |
| Levels | `bloodflow.http.Priority` | unchanged three-level enum from Phase 2.7 |

There is no second collection, no sorted copy stored anywhere, no "priority cursor" and no cached
view: the operation allocates a vector, fills it, and returns it.

## 2. Ordering behaviour

```
for level in [High, Normal, Low]:
    for record in queue order:
        if record.priority == level: emit record
```

Three passes over the queue, one pass per level. The result is a total order over the records:
every record appears exactly once, `High` before `Normal` before `Low`, and inside a level nothing is
rearranged.

That construction is also why the ordering is **stable by design rather than by luck**: equal-priority
records are never compared with each other, so there is no comparator that could decide a tie by
display name, size, state or arrival time. Two collections with equal contents produce equal views,
and the same collection produces the same view every time.

## 3. What the view does not do

- it does not mutate the collection — the records are copies;
- it does not change any stored position — `position_of` answers exactly what it answered before;
- it does not persist — nothing is written back, and the next `ordered` call still returns insertion
  order;
- it does not schedule, execute, preempt or retry anything. There is still nothing in this build that
  runs a download.

The last point is the seam this phase deliberately keeps: a queue that reorders itself whenever a
priority changes is a policy, not a data structure, and it needs an answer for a download already in
flight. This phase answers a question and stops there.

## 4. Tests

`bloodflow/http/src/priority_order_tests.blood`, 11 cases:

- an empty collection yields an empty view;
- `High` before `Normal` before `Low`;
- `Normal` before `Low`;
- several `High` records keep their queue order, and the same for several `Normal` and several `Low`;
- a six-record mixed queue (`N H L N H L`) yields `H H N N L L` — high 2, 5; normal 1, 4; low 3, 6;
- asking for the view leaves the collection's order, count and positions identical;
- raising a record to `High` moves it into the high group of the **next** view, and relaxing the
  second record to `Low` drops it into the low group at its queue position — ahead of the low records
  that arrived after it — while the stored order is untouched;
- all six positions are unchanged after a view is taken;
- repeating the view returns an identical result, and an equal collection built separately returns an
  identical view.

Workspace total: **210 tests** (199 before this phase).

## 5. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.7 were confirmed merged and green before this phase began; the merged tip was `5e0ec3b`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
