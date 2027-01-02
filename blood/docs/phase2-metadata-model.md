# Phase 2.4 — the download metadata model

Phase 2.4 adds what a download *is*, as opposed to what it is doing: an identifier, a name a human
sees, the request that will be executed, and two facts a source may state about the result. **It
touches nothing.** No socket, no header read, no response parse, no file opened or created, no MIME
detection, no filename extracted from a live response, no clock read, no database, no serialization
format. Every rule is a statement about a value that is already in memory.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.4 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Metadata | `bloodflow.http.DownloadMetadata` | identifier, display name, the request, two optional facts; `Copy`-free but immutable and comparable |
| Identity | `task_id: bloodflow.core.TaskId` | the same newtype the engine contract and `TaskSnapshot` use |
| Transport facts | `request: bloodflow.http.HttpRequest` | Phase 2.1's request, carried whole — not copied field by field |
| Content type | `content_type: Option<str>` | opaque text; no MIME parsing |
| Suggested name | `suggested_filename: Option<str>` | what the source offered; checked with `bloodflow.core.is_safe_filename` |
| Name precedence | `DownloadMetadata.preferred_filename(m)` | requested name first, suggestion second, nothing third |
| Validation | `DownloadMetadata.issues(m)`, `DownloadMetadata.validate(m)` | Phase 2.1's convention: report everything, fail with the first |

## 2. Reused domain types

| Type | From | Why it is reused and not re-declared |
| --- | --- | --- |
| `HttpRequest`, `Destination` | Phase 2.1 (`bloodflow.http`) | the protocol, source URI, destination and expected length have one definition and one rule set |
| `bloodflow.core.TaskId` | Phase 1 (`bloodflow.core.ids`) | one identity vocabulary; the nil check is the existing `TaskId.is_nil` |
| `bloodflow.core.EngineError`, `ErrorCode` | Phase 1 (`bloodflow.core.errors`) | no second error model; every refusal is `invalid_argument` and not retryable |
| `bloodflow.core.is_safe_filename` | Phase 1 (`bloodflow.core.request`) | a suggested name is a name, and the platform rules are already written |
| `HttpRequest.issues` | Phase 2.1 | the request's rules are *run*, never restated |

Nothing from Phase 2.2 (`DownloadState`) or Phase 2.3 (`Progress`) appears in the metadata, on
purpose: a record does not own a lifecycle or a measurement, and mixing them would make a stored
value stale by construction.

## 3. Rules, in the order `issues` reports them

| # | Rule | Code | Message |
| --- | --- | --- | --- |
| 1 | the identifier is the nil UUID | `invalid_argument` | `download identifier must not be nil` |
| 2 | the display name is empty | `invalid_argument` | `display name must not be empty` |
| 3 | a stated content type is empty | `invalid_argument` | `content type must not be empty when stated` |
| 4 | a stated suggested file name is not a plain file name | `invalid_argument` | `suggested file name is not a plain file name` |
| 5–9 | whatever `HttpRequest.issues` reports, in its own order | as Phase 2.1 decides | `source URI must be a valid URL`, `destination directory must not be empty`, `expected content length must be greater than zero when stated`, … |

Rules 1–4 belong to this model. Rules 5–9 are **borrowed**: the request contract owns them, and this
model calls it. That is the answer to "consistency between the metadata and the original request
contract" — there is nothing to keep consistent, because the metadata does not hold a second copy of
the URI, the destination or the expected length. Their consistency is structural, not validated.

None of these codes is retryable: a malformed record never becomes correct by being retried.

**Empty optional values.** An absent optional field is `None`; a *stated* one must carry something
(`content type must not be empty when stated`, and an empty suggested name fails the file-name rule
because `is_safe_filename` rejects zero-length names). `None` and `Some("")` are therefore different
values with different meanings, and only one of them is valid.

## 4. Two names, one precedence rule

A request may fix the output file name; a source may suggest one. They are allowed to differ, and
the difference is not an error, because a suggestion is not a claim. The decision is stated once:

```
request.destination.filename   ->   wins
suggested_filename             ->   fallback when the request left the name open
neither                        ->   no name yet; the provider will have to ask or derive one
```

`preferred_filename` is the only place that ordering lives, and it returns an owned `str` copy
rather than a reference, so a caller cannot accidentally hold metadata open.

## 5. Why there is no creation time

`bloodflow.core` has no deterministic time type. The only clock in the workspace is the `.Clock` host
capability declared by `bloodflow.runtime` and `bloodflow.session`, and `bloodflow.http` declares no capability
at all — by design, so the contract cannot reach a host service by accident. Adding a timestamp here
would mean either reading a clock inside a pure validator (making validation depend on when it ran)
or inventing a time abstraction this phase does not need. The field is omitted, and this sentence is
the record of why. A later phase that owns a clock adds the field where the clock lives.

## 6. What this phase does not do

No HTTP networking, no header retrieval, no response parsing, no file creation, inspection or
writing, no MIME detection or validation, no filename extraction from a live response, no download
execution, no persistence or serialization, no database integration, no UI, no torrent metadata, no
retry or resume behaviour, no external dependency. A content type is treated as opaque text: nothing
here decides whether `application/gzip` is real, because that would need either a table this phase
does not have or a request this phase must not make.

## 7. Tests

`bloodflow/http/src/metadata_tests.blood`, 13 cases:

- **valid complete metadata** and **valid metadata with every optional field absent**;
- **a nil identifier** refused with the exact message and `describe()` text;
- **an empty display name** refused;
- **an invalid source URI** refused by the request contract, with the test asserting that the
  metadata reports exactly the request's own issues — proof that the rules are borrowed, not
  restated;
- **an invalid destination** and **a non-positive expected length** refused by the same borrowed
  rules (content-length consistency);
- **valid optional metadata** accepted, and **empty or unsafe optional metadata** refused;
- **name precedence** — a contested suggestion loses to the request, a suggestion fills an open
  name, and neither gives nothing;
- **every problem reported once, in the documented order** (seven issues, index by index);
- **structural equality** — equal metadata compares equal, and a different name or content type does
  not;
- **stable errors** — the same invalid metadata produces the same code, message and `describe()`
  twice.

Workspace total: **163 tests** (150 before this phase).

## 8. Verification

The existing `.github/workflows/blood-ci.yml` was reused unchanged: workspace `load`, `check`,
`lint`, the whole test suite, both program entries twice for byte-identical determinism, and
`build`, on `ubuntu-24.04` with the pinned Blood `0.0.28` toolchain.

Phase 2.1, 2.2 and 2.3 were confirmed merged and green before this phase began; the merged tip was
`076088a`. No other package was modified.
