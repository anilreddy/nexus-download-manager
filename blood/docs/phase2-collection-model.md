# Phase 2.5 — the in-memory download collection

Phase 2.5 adds the domain representation for holding several downloads at once: one record type, one
collection, five operations and two refusals. **Nothing is scheduled, executed or persisted.** No
queue, no worker, no timer, no network, no file, no database, no global state: the collection is a
value that lives exactly as long as the caller keeps it.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.5 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Record | `bloodflow.http.DownloadRecord` | `metadata` (Phase 2.4), `state` (Phase 2.2), `progress` (Phase 2.3), composed not restated |
| New record | `DownloadRecord.initial(metadata)` | state = `queued`; progress starts at zero against the request's expected length |
| Record rules | `DownloadRecord.issues(r)`, `DownloadRecord.validate(r)` | metadata issues first, then progress issues |
| Collection | `bloodflow.http.DownloadCollection` | private `Vec<DownloadRecord>`, insertion order |
| Empty value | `DownloadCollection.empty()` | no records, no capacity claim, nothing hidden |
| Add | `DownloadCollection.add(c, r)` | returns a **new** collection; refuses duplicates and invalid records |
| Find | `DownloadCollection.find(c, id)` | `Option<DownloadRecord>` — absence is an answer |
| Remove | `DownloadCollection.remove(c, id)` | returns a **new** collection; `not_found` when absent |
| Contains | `DownloadCollection.contains(c, id)` | `bool` |
| Count | `DownloadCollection.count(c)` | `u64` |

Nothing else was added: no iteration API, no ordering API, no filtering, no sorting, no batching, no
capacity tuning. `index_of` is private — it exists so the three lookups share one scan, not as a
eighth operation.

## 2. Value semantics, and why

`add` and `remove` return a new collection and leave the one they were given untouched.

- A refused mutation cannot leave a half-applied change behind: the failure happens before any new
  collection exists.
- No caller can observe another caller's writes, because there is no shared mutable cell anywhere —
  the package still declares no capability.
- "Removing one record must not modify other records" becomes structural rather than a promise: the
  result is built by copying every surviving record into a fresh vector.
- Every operation is a pure function of its arguments, so the same sequence always produces equal
  collections.

The cost is one copy per mutation. A model with no scheduling, no workers and no I/O can afford it,
and the phase that owns scheduling is the right place to decide whether a mutable store is worth the
aliasing rules it brings. Phase 1's `TaskSnapshot` follows the same instinct: values are authoritative,
not shared state.

## 3. Refusals, and what a missing record means

| Situation | Result |
| --- | --- |
| `add` with an invalid record | fails with the **record's own first issue** — `invalid_argument`, e.g. `download identifier must not be nil` (metadata) or `received bytes must not exceed the expected total` (progress) |
| `add` with an identifier already held | fails `conflict`: `a download with this identifier is already in the collection` |
| `find` / `contains` with an identifier not held | `.None` / `false` — no failure |
| `remove` with an identifier not held | fails `not_found`: `no download with this identifier is in the collection` |

Validation runs **before** the duplicate check, so an invalid record is reported as invalid rather
than as a duplicate — the cause a caller can act on. A duplicate is never an overwrite: the stored
record survives untouched, and a test asserts exactly that.

The asymmetry between `find` and `remove` is deliberate and follows the engine contract: a lookup that
finds nothing is an answer, while a command that names an unknown task is a caller mistake. `find`
therefore answers `Option`, and `remove` fails `not_found`. No code in either refusal is retryable.

## 4. What the collection does not do

No queue positions, no scheduling, no ordering guarantees beyond "insertion order is preserved by the
copy", no filtering or sorting, no automatic execution, no workers or background tasks, no
persistence or serialization, no database, no filesystem, no retry or resume, no HTTP, no torrent
records, no UI, no external dependencies. It holds records and answers questions about them.

## 5. Where this lives, and why

The collection sits in `bloodflow.http`, beside the metadata it stores, because a record's identity comes
from `DownloadMetadata` and its request is Phase 2.1's `HttpRequest`. Moving it to `bloodflow.core` would
mean moving the metadata there first — a decision for a phase that needs the collection to be
provider-neutral, not something to pre-empt with a third package.

## 6. Tests

`bloodflow/http/src/collection_tests.blood`, 12 cases:

- **empty collection** — count zero, no containment, `find` is `None`;
- **one record added** — counted, contained, and looked up equal to what went in;
- **several records added** — count three, each findable, the middle one equal to its input;
- **duplicate identifier** — `conflict` with the exact code, message and `describe()` text, the count
  unchanged and the stored record still the original (not overwritten);
- **invalid record** — a nil identifier and an overshooting progress measurement, each refused with
  the message the model that owns the rule states, and the collection left empty;
- **missing lookup** — `None` and `false`, count unchanged, not a failure;
- **removal of an existing record** — count drops to two, the removed identifier is gone, and the
  original collection still holds three (value semantics);
- **removal of a missing record** — `not_found` with exact code, message and `describe()`;
- **count before and after mutations** — `0 → 1 → 2 → 1 → 0`;
- **removal preserving unrelated records** — the survivors compare equal to their originals and keep
  their `queued` state;
- **re-adding a removed identifier** — succeeds, and the new record is the one found;
- **deterministic operations** — the same sequence twice yields equal collections and equal refusals.

Workspace total: **175 tests** (163 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and `build`,
on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.4 were confirmed merged and green before this phase began; the merged tip was `281ac04`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
