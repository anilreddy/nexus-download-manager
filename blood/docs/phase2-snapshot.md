# Phase 2.13 — the immutable download record snapshot

Phase 2.13 adds `bloodflow.http.DownloadSnapshot`: a value that holds what one download looked like at the
moment it was taken — its identifier, metadata, state, measurement, priority, queue position, failure,
integrity and, when a caller supplies one, its retry budget.

It is **read-only in memory and nothing else.** No serialization, no JSON, no binary form, no file
export, no persistence, no network, no event, no observer, no history, no automatic snapshots and no
download execution.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.13 actually shipped.

## 1. The snapshot

| Field | Type | Source |
| --- | --- | --- |
| `id` | `bloodflow.core.TaskId` | `metadata.task_id` |
| `display_name` | `str` | `metadata.display_name` |
| `source_uri` | `str` | `metadata.request.source_uri` |
| `destination` | `Destination` | `metadata.request.destination` — reused, not restated |
| `state` | `bloodflow.core.DownloadState` | the record's state |
| `received` | `u64` | `progress.received` |
| `expected_length` | `Option<u64>` | `progress.expected` |
| `priority` | `Priority` | the record's priority |
| `position` | `Option<u64>` | the collection's position, when taken through one |
| `failure` | `Option<DownloadFailure>` | the record's context, when it has one |
| `integrity` | `IntegrityMetadata` | the record's integrity metadata |
| `retry` | `Option<RetryPolicy>` | a caller's budget, attached explicitly |

Every domain type is the one an earlier phase owns. Nothing is duplicated, so nothing can disagree:
there is no second `Destination`, no copy of the state enum, no snapshot-only progress type. The only
two fields the record cannot supply are `position`, which belongs to the collection, and `retry`, which
belongs to the caller — both are explicit `Option`s, and absent stays absent.

## 2. How a snapshot is taken

| Entry point | Position | Retry |
| --- | --- | --- |
| `DownloadCollection.snapshot(c, id)` | the position it holds | `.None` |
| `DownloadRecord.snapshot(r)` | `.None` — a record does not know its queue | `.None` |
| `DownloadSnapshot.with_retry(s, policy)` | unchanged | `.Some(policy)` |

Both constructors answer `Option<DownloadSnapshot>`. `None` means one of two things, and only two: the
identifier is not held, or the record is not valid.

**An invalid record produces no snapshot.** The check is the record's own `issues()` — the same list
`add` validates — so a `Failed` record without a reason, a record whose integrity status contradicts its
checksums, or metadata that fails Phase 2.4's rules cannot be dressed up as an observation. Returning a
struct anyway would have made "apparently valid" the default, which is exactly what the brief forbids.

No clock is read, no queue is consulted beyond the caller's own, and no provider is involved: the same
record and position always produce an equal snapshot.

## 3. Read-only, and what that actually means

**What is enforced.** The type has no mutating method, and this package offers none: no `set_state`, no
`advance`, no `cancel`, no `attach`, no function that takes a snapshot and writes back into a record or
a collection. `with_retry` returns a *new* snapshot and leaves its argument as it was — the original is
untouched, and that is the whole interaction.

**What is not enforced, and is not claimed.** Blood has no private fields here that would make the
struct unforgeable, and a caller can always build a new value with a struct literal — including one that
copies a snapshot and changes a field. That is not a hole in the guarantee; it is what a value *is*. The
guarantee this phase makes is the one value semantics can make: no operation of this package mutates a
snapshot or reaches through it, so a snapshot stays a faithful record of the moment it was taken.

## 4. Independence, precisely

The collection is already a value type — every mutation returns a new collection and leaves the old one
alone — which is what makes snapshot independence real rather than aspirational:

- take a snapshot of a queued record;
- `cancel` or `fail` the collection;
- the new collection reports the new state, and the snapshot taken earlier still reports `queued`,
  with no failure context, at the position it had.

Both are separate values, so nothing had to be deep-copied by hand and nothing can alias. The one thing
a snapshot cannot survive is a caller deliberately rebuilding it field by field — again, a value, not a
lock. This limitation is stated rather than papered over.

## 5. What this phase does not do

No database persistence, no JSON or binary serialization, no file export, no API endpoint, no UI, no
event broadcasting, no observer infrastructure, no automatic snapshots, no snapshot history, no
networking, no filesystem operation, no download execution, no external dependency.

## 6. Tests

`bloodflow/http/src/snapshot_tests.blood`, 12 cases:

- a queued record: identifier, display name, source URI, destination, `queued` state, zero received,
  stated expected length, `Normal` priority, position `0`, no failure, `not_available` integrity, no
  retry;
- a downloading record: `downloading`, 250 of 1000 bytes, position preserved;
- a completed record: final state, no failure context;
- a failed record: state, the 90 bytes it had received, and the whole context — category, code,
  description and `Some(true)` retry classification;
- absent optionals: no expected length, no position on a bare record, no failure, no retry;
- priority and position: `High` at position 1, neighbours `Normal` at 0 and 2;
- integrity: a `verified` pair preserved with its algorithm and value, and still valid;
- taking a snapshot changes nothing: count, all three positions and the queue order identical
  afterwards, and the record still valid;
- independence: a snapshot taken before a cancellation or a failure still reports the earlier state and
  no failure context, while the new collection reports `cancelled` and `failed`;
- determinism: two snapshots of the same record are equal, an equal collection yields an equal
  snapshot, and a bare record's snapshot differs only by its absent position;
- invalid records: a `Failed` record without a context and one whose integrity status contradicts its
  checksums both yield `None`, and an unknown identifier yields `None`;
- retry attachment: `with_retry` yields a snapshot carrying the budget, the argument keeps `retry`
  absent, and every other field is identical.

Workspace total: **277 tests** (265 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.12 were confirmed merged and green before this phase began; the merged tip was `8127739`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
