# Phase 2.12 — the download integrity metadata model

Phase 2.12 adds `IntegrityMetadata`: an optional expected checksum, an optional calculated one, and a
declared verdict that must agree with what the two checksums imply.

**Nothing is hashed, read, parsed or downloaded.** No SHA, no BLAKE, no crypto library, no file access,
no HTTP response handling, no verification that runs by itself, and no security claim: this phase is
data and deterministic validation.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of what
Phase 2.12 actually shipped.

## 1. What exists

| Concern | Where |
| --- | --- |
| One checksum | `bloodflow.http.Checksum { algorithm, value }` — both opaque text |
| Verdict | `bloodflow.http.IntegrityStatus` — `NotAvailable`, `Pending`, `Verified`, `Mismatch`, `Failed` |
| The model | `IntegrityMetadata { expected, calculated, status }` |
| Constructors | `IntegrityMetadata.none()`, `IntegrityMetadata.expecting(checksum)` |
| Implied verdict | `IntegrityMetadata.decided_status(m)` |
| Validation | `Checksum.issues` / `.validate`, `IntegrityMetadata.issues` / `.validate` |
| Field | `DownloadRecord.integrity: IntegrityMetadata = IntegrityMetadata.none()` |

Integrity is a field of the record, not of `bloodflow.core.Progress`. How far a download has got and
whether its bytes are what they should be are different questions with different answers, and folding
them together would let one hide the other.

## 2. Supported versus merely represented algorithms

**No algorithm is supported. Any non-empty identifier is represented.** `algorithm` is a label the
caller chooses — `"sha256"`, `"blake3"`, `"md5"`, or a provider's own name. Naming one here asserts
nothing about this workspace: there is no hashing code anywhere in it, so accepting the label
`"sha256"` is exactly as meaningful as accepting `"sha256x"`.

That is the honest arrangement the brief asks for. A whitelist would be worse in both directions — it
would imply that listed algorithms are implemented, and it would reject identifiers a future phase
needs before that phase exists. The model therefore validates the *shape* (non-empty) and never the
*name*, and it does not offer constructors such as `Checksum.sha256(...)` that would suggest otherwise.

Values are opaque too: hex, base64 or anything else the caller holds. Nothing decodes or normalises
them, and comparison is exact text equality on both fields — the deterministic representation. Two
checksums agree exactly when their algorithm and value strings are identical; no case folding, no
trimming, no locale. A caller that wants case-insensitive hex must normalise before constructing, and
that decision stays where it can be seen.

## 3. Validation rules

One statement about one checksum, and one rule about the pair.

| Defect | Error |
| --- | --- |
| empty algorithm | `invalid_argument: the checksum algorithm is empty` |
| empty value | `invalid_argument: the checksum value is empty` |
| declared status ≠ implied status | `invalid_argument: the integrity status <declared> does not match the checksums, which imply <implied>` |

Checks run in a fixed order — the expected checksum's issues, then the calculated checksum's, then the
status rule — so the first refusal is always the same for the same input. Neither refusal is retryable,
because none of them becomes correct by asking again.

`decided_status` is total, so the status rule is a single comparison rather than five special cases:

| expected | calculated | implied |
| --- | --- | --- |
| none | none | `not_available` |
| none | some | `failed` — nothing to compare against |
| some | none | `pending` |
| some | some, same algorithm, equal values | `verified` |
| some | some, same algorithm, different values | `mismatch` |
| some | some, different algorithms | `failed` — the values are not comparable |

Consequences worth naming:

- `verified` cannot be claimed without a measurement, or over a mismatch, or across two algorithms;
- `mismatch` cannot be claimed over values that agree;
- a measurement with no expectation is `failed`, never `verified`;
- nothing is repaired — a wrong status is reported, not overwritten, so the evidence that the
  declaration was wrong survives.

## 4. Missing versus empty

An absent expectation is `.None`. An empty one is a `Checksum` whose value is `""`, which fails
validation with `the checksum value is empty`. The two are different values and different answers:
collapsing them would let a caller "verify" against nothing and record a success. Because an empty
algorithm and an empty value are both refused, an empty `Checksum` can never stand in for "no checksum".

## 5. What this phase does not do

No SHA or other hash calculation, no file reading or writing, no filesystem access, no HTTP response
processing, no download execution, no automatic integrity verification, no cryptographic library, no
security claim, no persistent integrity history, no database, no UI, no torrent verification, no
external dependency. `Verified` means two strings matched; what produced them is outside this model.

## 6. Tests

`bloodflow/http/src/integrity_tests.blood`, 14 cases:

- no checksum at all: `not_available`, no issues, implied `not_available`;
- an expected checksum alone: `pending`, no issues, implied `pending`, with both the constructor and a
  hand-written literal;
- matching values: `verified`, no issues;
- differing values: `mismatch`, no issues;
- an empty algorithm — exact message, code and non-retryable flag, both on a bare checksum and inside a
  record's metadata;
- an empty value, and both empty (two issues, in order);
- different algorithms: implied `failed`, and the exact refusal for claiming `verified`, plus an honest
  `failed` being accepted;
- `verified` claimed without a measurement, and claimed over nothing at all;
- `mismatch` claimed over equal values, and over a single checksum;
- a measurement with no expectation: `failed` is accepted, `verified` is refused;
- absent versus empty expectation, distinguished by both status and message;
- the refusals as structured errors — two issues in a stable order, `describe()` text, `InvalidArgument`,
  not retryable;
- repeated validation agreeing on messages, codes and implied status, and agreeing across an equal
  record built separately;
- a record carrying `verified` metadata: valid, preserved through a priority update, with the default
  `not_available` on a record that states nothing.

Workspace total: **265 tests** (251 before this phase).

## 7. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`, `lint`,
the whole test suite, both program entries twice for byte-identical determinism, and `build`, on
`ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phases 2.1–2.11 were confirmed merged and green before this phase began; the merged tip was `a86e22a`.
No other package was modified, and nothing in `main` or the Rust implementation was touched.
