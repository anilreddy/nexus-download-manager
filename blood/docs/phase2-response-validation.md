# Phase 2.25 — HTTP response validation and download compatibility

Phase 2.25 decides whether one HTTP response is a usable answer for one download. It is a **pure
function layer**: it reads a `bloodflow.core`/`bloodflow.http` request, the method an exchange used, and a
`TransportResponse`, and it answers with a categorised verdict plus the metadata a download would keep.

It downloads nothing. There is no request execution, no body streaming, no socket, no TLS, no DNS, no
file, no checksum, no redirect, no retry and no worker. The response it reads came from a caller or
from the Phase 2.24 mock; nothing here can obtain one.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/transport/src/compat.blood` | new: `ResponseKind`, `ResponseCheck` (`issues`, `evaluate`, `is_accepted`, `expected_bytes`, `initial_progress`, `to_metadata`), `kind_of`, `unexpected_refusal`, the `Content-Disposition` parser |
| `blood/bloodflow/transport/src/compat_tests.blood` | new: 18 tests |
| `blood/bloodflow/transport/package.blood` | documentation only: `ResponseCheck` named in the module list |

Nothing else changed: the transport contract, the request and response types, the mock transport and
every earlier suite are untouched. No workflow was added or edited, and `blood-ci.yml` is unchanged.

## 2. The status-code policy

`kind_of(status)` is the whole policy, and it is a table rather than a configuration:

| status | category |
| --- | --- |
| `200 OK`, `206 Partial Content` | `.Downloadable` |
| `400`–`499` | `.ClientError` |
| `500`–`599` | `.ServerError` |
| everything else | `.Unexpected` |

`.Unexpected` covers `1xx`, `3xx`, the rest of the `2xx` family (`201`, `202`, `203`, `204`, `205`,
`207`, `208`, `226`) and any code outside `100..=599`. The reasons are stated in the code and in the
refusals:

- a `3xx` is refused as `unsupported_capability` — the response is legal, this build simply does not
  follow redirects, and pretending a redirect were a download would hide that;
- a `1xx` is refused as `invalid_argument` — an informational status cannot complete anything;
- a `204` is refused as `invalid_argument` — it carries no body;
- every other unexpected status is refused as `invalid_argument` naming the rule: only `200` and `206`
  carry a downloadable body.

`.ClientError` and `.ServerError` are **categories, not refusals**: `refusal` stays empty, because the
category already says the download failed, and mapping each status to an `ErrorCode` would be product
policy this phase does not own. A caller decides with `is_accepted` and reports the category.

## 3. Validation rules

`ResponseCheck.issues(request, method, response)` reports, in this fixed order:

1. **the response's own issues** — `TransportResponse.issues` from Phase 2.23: an impossible status
   code (`700`), a header that is not a header, a bodyless status that states a length, a content type
   that is not a media type. This layer restates none of those rules;
2. **the method** — a `HEAD` response carries headers and no body, so it cannot complete a download,
   whatever its status says;
3. **the status policy** — the refusals described in §2, applied only when the status code itself is
   valid so a bad code is reported once, by its own rule;
4. **the content length** — for a `.Downloadable` response only; see §4;
5. **the content disposition** — a stated file name that is not a plain file name is refused; see §5.

`evaluate` runs the same function and adds the classification and the metadata:
`ResponseCheck { kind, status, length, content_type, suggested_filename, refusal }`. `refusal` is the
first issue, so it can never be a reason the list does not contain.

`ResponseCheck.is_accepted(check)` is the single decision: `kind is .Downloadable` **and** no refusal.
A `404` is not accepted however tidy its headers are, and a `200` with an impossible media type is not
accepted either.

Everything is pure and total, so the same three inputs always produce the same verdict, the same issue
list and the same messages — which is what the determinism test checks twice.

## 4. Content-length compatibility

- A response that states a length keeps it in `length`; a response that states none leaves it absent.
  **An unknown length is preserved as unknown**: it is never filled from the request, guessed or
  estimated.
- When the response states a length **and** the request states an expectation, they must be equal.
  A disagreement is `.SourceChanged` — the resource is not the one that was measured — with the message
  `the response states N bytes but the request expected M bytes`. It is not retryable: repeating the
  same exchange cannot change what the source holds.
- `0` is a valid stated length. A zero-byte entity is a complete download of zero bytes, and Phase 2.3
  already defines that case (`Progress` reports `1000` permille for a zero total). The request's *own*
  expectation is still refused at zero by Phase 2.1, which is a different question.
- Length comparison applies to `.Downloadable` responses only. Comparing lengths while reporting a
  `503` would invent a conflict the download does not have.

`ResponseCheck.expected_bytes(check, request)` names the total a progress record should carry: the
response's stated length when it stated one, otherwise the request's expectation, otherwise nothing.
`ResponseCheck.initial_progress(check, request)` is that total as `bloodflow.core.Progress.initial`, so a
download starts at `0` of the number these rules produced — Phase 2.3's model, not a second one.

## 5. Filename handling and its security boundary

Only the `filename` parameter of `Content-Disposition` is read. The parameter name is matched ignoring
ASCII case, at the start of the value or after `;`/space; its value may be quoted or a bare token; the
disposition type, `size`, `creation-date` and every other parameter are ignored.

The boundary, in order:

1. **`filename*` is never decoded.** The RFC 5987 form is percent-encoded text; this contract will not
   turn it into a path, so a response offering only `filename*` contributes no suggestion at all.
2. **The extracted bytes are copied into a fresh string** — never aliased into the header — and then
   judged by `bloodflow.core.is_safe_filename`, the same rule a request's own file name must pass. A name
   with a separator (`sub/dir.bin`), a traversal (`../../etc/passwd`), a Windows device name
   (`CON.txt`), a control byte, a leading dot or a trailing space is **dropped, not repaired**.
3. **A name that is present but not usable is a refusal**, not silence: `refusal` becomes
   `invalid_argument: a content-disposition file name must be a plain file name`, so `is_accepted` is
   false and no caller can mistake the response for permission to write that path.
4. **A suggestion never becomes the destination.** `ResponseCheck.suggested_filename` is a name only.
   It is never joined with the request's directory, never used when the request already fixed a name,
   and never written anywhere. The precedence is Phase 2.4's, unchanged:
   `DownloadMetadata.preferred_filename` returns the request's name first and the suggestion second.

`ResponseCheck.to_metadata(check, request, task_id, display_name)` is the bridge to the Phase 2.4
model: the caller's identifier and display name, the request unchanged, and the two facts the response
contributed. It owns no rule — `bloodflow.http.DownloadMetadata.issues` validates the result with the same
rules any other metadata must pass.

## 6. Tests (18 new, 1 suite)

| Test | Case |
| --- | --- |
| a valid successful response is downloadable and accepted | successful response, all four metadata fields preserved |
| a 206 partial content response is downloadable, and its length is preserved | the second accepted status |
| a client error is a category, not a download | `404`, `403`: `.ClientError`, no invented refusal |
| a server error is a category, not a download | `503`: `.ServerError`, empty issue list |
| an impossible status code is refused by the transport contract's own rule | `700` reuses Phase 2.23's message verbatim |
| an unexpected status is refused with the reason, and redirects are not followed | `301`, `204`, `201`, `100` |
| a missing content length stays unknown and is never invented | unknown preserved; progress falls back to the request |
| a valid content length becomes the total a progress record carries | response length wins over the expectation |
| an expected length that disagrees with the response is a conflict | `.SourceChanged`, both numbers in the message |
| a zero content length is a complete empty download, not a contradiction | `0` accepted, `Progress.is_complete` true |
| a missing content type is allowed and a stated one is preserved | optional media type both ways |
| invalid content metadata is refused by the rule that owns it | bad media type, bad header name, bodyless-with-length |
| a HEAD response cannot complete a download, whatever its status says | method compatibility |
| a content-disposition file name is a suggestion, and a safe one is kept | quoted, unquoted and mixed-case forms |
| a suggested file name is never a path | traversal, nested path, device name, `filename*`, empty name |
| the request's own file name always wins over the suggestion | Phase 2.4 precedence through `to_metadata` |
| response validation is deterministic and repeatable | two evaluations compared field by field |
| a response from the mock transport is validated like any other | Phase 2.24 integration: `200`, `503`, and a transport failure |

## 7. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok picked=482 executed=482 passed=482 failed=0 skipped=0 refused=0` |
| windows-latest | `ok picked=482 executed=482 passed=482 failed=0 skipped=0 refused=0` |
| macos-latest | `ok picked=482 executed=482 passed=482 failed=0 skipped=0 refused=0` |

Workspace load, `blood check`, `blood lint`, the focused compatibility suite, the full unit and
integration suite, application bootstrap, deterministic conformance and the application build all pass
on all three runners, and `blood lint` reports no warnings. Ledger: 464 tests / 38 suites →
**482 tests / 39 suites**.

Four red runs on the branch were authoring defects in the new files only, each fixed at the root: a
duplicate test name shared with Phase 2.23's suite, `move` conventions in the new fixture helper, a
wrong `Progress` expectation in a test, and a message the test quoted without its final word. No
assertion was weakened, nothing was skipped and no production file was touched to make a test pass.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 8. Known limitations

- **Metadata only.** No body is read, measured or kept: the verdict describes what a response claims
  about itself, never what its bytes are. A truncated or corrupt body is invisible to this phase.
- **No status-to-error mapping.** `4xx` and `5xx` are categories; which `ErrorCode` a download reports
  for a `403` is a later phase's decision, deliberately not invented here.
- **Redirects are not followed.** A `3xx` is refused as `unsupported_capability`; the `Location` header
  is not read, and no redirect chain exists to validate.
- **Content-Disposition is read narrowly.** Only `filename`, only in the ISO-8859-1 form; `filename*`
  is not decoded, and no other parameter is interpreted. A server that sends only the encoded form
  contributes no suggestion.
- **No `Content-Length` cross-check against headers.** The response type duplicates the value out of
  the header list by design; this layer validates the stated number, not the consistency of a header
  list it never folds.
- **No ranges, no encoding, no `Content-Range`.** `206` is accepted as a download status; whether the
  bytes match the requested range is outside this contract.
- **Nothing consumes it yet.** `bloodflow.engine` still does not depend on `bloodflow.transport`: wiring an
  HTTP provider — and deciding how a download records a rejected response — remains a later phase.

## 9. Scope confirmation

This phase validates HTTP response metadata only. No real networking, no response-body streaming, no
filesystem operation and no actual downloading was introduced: no socket, no TLS, no DNS, no HTTP
client, no redirect, no authentication, no cookie, no proxy, no pool, no retry execution, no worker, no
checksum, no file or directory is created, read or written, and no external dependency was added. The
package still declares `caps: []` and `test_caps: []`.
