# Phase 2.6 — deterministic queue ordering

Phase 2.6 adds the order in which queued downloads would be considered: a zero-based position, append
at the end, move to a position, and removal that leaves the rest where they were. **Nothing runs.**
There is no scheduler, no worker, no timer, no priority, no retry policy, no network, no file, no
database and no persisted queue. Order is a property of the in-memory collection and of nothing else.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.6 actually shipped.

## 1. What exists

| Operation | Where | Behaviour |
| --- | --- | --- |
| Position | `DownloadCollection.position_of(c, id)` | `Option<u64>`, zero-based, `None` when the download is not held |
| Order | `DownloadCollection.ordered(c)` | every record, in queue order, as a copy |
| Append | `DownloadCollection.add(c, r)` | Phase 2.5's add *is* the append: the new record takes the next position |
| Move | `DownloadCollection.move_to(c, id, position)` | returns a new collection with one record re-seated |
| Remove | `DownloadCollection.remove(c, id)` | Phase 2.5's removal, which already preserves the survivors' order |
| Count | `DownloadCollection.count(c)` | `u64`, equal to the number of positions |

Two operations were **already** the right ones, and this phase documents them in queue terms rather
than adding second versions of them. That is deliberate: a separate "queue" object, or a position
field on each record, would be a second source of order that could disagree with the vector.

## 2. The position convention

Positions are **zero-based and contiguous**.

- The record at the front of the queue has position `0`; the last has position `count - 1`.
- Every position in `0..count` is held by exactly one record — never twice, never by nobody.
- A position is not data a record carries. It is the record's index in the collection's single
  ordered vector, so the only things that change it are an append, a removal or a move.
- "Assigning a stable position" therefore costs nothing and cannot drift: the identifier is the key,
  and the position is where the key currently sits.

One-based numbering was rejected because it would need a conversion at every boundary — the vector
index, the loop and the error message all speak zero-based — and a convention that appears in four
places is four chances to be off by one.

## 3. Invariants this phase enforces

| Invariant | How |
| --- | --- |
| One unique position per record | positions are indices; an index cannot repeat |
| Contiguous after an append | the new record is pushed at the end, at index `count` |
| Contiguous after a removal | survivors are copied in order, so positions close up with no gap |
| Moving preserves the relative order of everything else | two passes: collect the non-moving records in order, then fill destination slots — no sorting, no swapping |
| Order never depends on data | no comparison of display name, state, size or anything else; only the caller's requested position decides |
| A missing identifier is the established missing answer | `not_found: no download with this identifier is in the collection`, the same value `remove` reports |
| An invalid position is deterministic | `invalid_argument: queue position must be less than the number of downloads` |
| Duplicates stay rejected | `add` is unchanged: `conflict`, never an overwrite, before or after a move |
| Repeating an operation is predictable | a move to the position a record already holds rebuilds the same order and succeeds |

Positions are validated **after** the identifier: a caller that named no record is told that, not
told off about a position. Neither refusal is retryable.

There is one deliberate consequence of the contiguity rule: `position` must address a position that
will exist, so `move_to(c, id, count)` — "move to the back" — is refused. Appending is what puts a
record at the back; moving the last record to the back would be a no-op, and expressing it as
`count - 1` is unambiguous. A later phase that wants a friendlier "to the end" spelling can add it on
top of this rule rather than weakening it.

## 4. How a move is computed

```
1. find source = index_of(id)                 -> not_found when absent
2. reject position >= count                    -> invalid_argument
3. rest = records except the moved one, in order
4. for slot in 0..count:
       slot == position -> the moved record
       otherwise        -> the next record from rest
```

Two linear passes, one clone per record, no in-place shifting and no swap. `swap_remove` would have
been cheaper and would have destroyed the relative order of the survivors — which is exactly the
property this phase must keep.

## 5. What this phase does not do

No automatic scheduling, no queue execution, no concurrent workers, no priority scheduling, no retry
scheduling, no background processing, no HTTP or torrent downloads, no network or filesystem
operations, no persistent queue storage, no database, no UI drag-and-drop, no external dependency.
Priority-based ordering is excluded on purpose: the model has no notion of importance, and inventing
one now would bake a policy into a data structure.

## 6. Where it lives

The ordering lives in `bloodflow/http/src/collection.blood`, on the Phase 2.5 collection — same type, same
file, same tests. A separate queue module would have to duplicate the records or reach into the
collection's private vector, and both are worse than a longer file.

## 7. Tests

`bloodflow/http/src/collection_tests.blood` grew from 12 to 25 cases; the 13 new ones cover:

- an empty queue: no positions, empty order, and even a valid-looking position refused `not_found`;
- records joining in the order they are added, with positions `0`, `1`, `2`;
- appending leaving every existing position untouched;
- moving the first record to the end, the last record to the front, and a record into the middle;
- moving a record to the position it already holds, which returns the same order;
- invalid positions (`count`, and `99`) refused with the exact code, message and `describe()` text,
  and the collection unchanged;
- a missing identifier refused `not_found`, including when the position is also invalid (the
  identifier is reported);
- removal leaving contiguous positions `0..count-1` and the survivors' relative order intact;
- a move preserving the relative order of unaffected records;
- duplicate identifiers still refused after a move, with the order unchanged;
- repeating the same move producing the same order twice.

Workspace total: **188 tests** (175 before this phase).

## 8. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.5 were confirmed merged and green before this phase began; the merged tip was `bc66111`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
