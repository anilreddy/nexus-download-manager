# Phase 2.24 — Deterministic mock HTTP transport

Phase 2.24 implements the Phase 2.23 transport contract as a **deterministic in-memory transport**,
so a future HTTP download engine can be tested without a network. It adds one module
(`blood/bloodflow/transport/src/mock.blood`) and one suite (`mock_tests.blood`), and changes no
production type: `HttpTransport` still has exactly one operation with exactly the same signature, and
`TransportRequest`, `TransportResponse` and `TransportResult` are untouched.

It performs **no real networking**: no socket, no TLS, no DNS, no HTTP client, no redirect, no cookie,
no proxy, no pool, no stream, no worker, no file and no clock. The package declares `caps: []` and
`test_caps: []`, so the code that would need such a capability cannot be written here.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/transport/src/mock.blood` | new: `MockAnswer`, `MockState`, `MockControl`, `unmatched_request`, `HttpTransport.Mock` |
| `blood/bloodflow/transport/src/mock_tests.blood` | new: 14 tests |
| `blood/bloodflow/transport/package.blood` | documentation only: the mock is named in the module list, and the "no transport is wired" paragraph now names both layers |
| `blood/bloodflow/transport/src/transport.blood` | documentation only: the note above `HttpTransport` says Phase 2.24 adds no transport, and that the mock is test support |
| `blood/docs/phase2-mock-transport.md` | this record |
| `blood/docs/README.md`, `blood/docs/phase2-plan.md` | ledgers: 464 tests / 38 suites |

No production API changed, no test was weakened, no CI check was relaxed, and no workflow was added.

## 2. Mock transport API

```blood
pub layer HttpTransport.Mock(): HttpTransport, MockControl {
    fn submit(request: TransportRequest) -> TransportResult              // HttpTransport
    fn register_response(request: TransportRequest, response: TransportResponse) fails { … }
    fn register_failure(request: TransportRequest, error: bloodflow.core.EngineError) fails { … }
    fn reset()
    fn submission_count() -> u64
    fn submission_at(index: u64) -> Option<TransportRequest>
}
```

The shape is `DownloadEngine.Memory` + `MemoryControl` from `bloodflow.engine`: one layer provides the
service under test **and** a separate sealed control service, so `submit` answers exactly like a
transport and setup/observability live somewhere a production caller cannot reach by accident.

`MockControl` is a service declaration without a default, like `MemoryControl`: a program that never
provides `HttpTransport.Mock` cannot call it, so the control surface does not leak into a build.

Usage:

```blood
provide { HttpTransport.Mock } {
    MockControl.register_response(request, response)?   // or register_failure(request, error)?
    let answer = HttpTransport.submit(request)         // .Responded or .Failed
    assert MockControl.submission_count() == 1u64
    MockControl.reset()                                // forget answers and history
}
```

## 3. Request matching

The match key is **method + protocol + source URI** — the resource identity:

- a GET and a HEAD of the same URI are different keys, as are an `http://` and an `https://` URI, and
  two different URIs;
- headers are **not** part of the key. A request that differs only in headers matches the same answer,
  and its headers are still recorded in history, so a test can assert what a caller sent without
  having to register a separate answer per header set;
- the scan runs **from the end** of the registration list, so a later registration for the same key
  wins without rewriting a record. A fixture therefore reads top to bottom, and
  `register_response`/`register_failure` supersede each other in the order a test writes them.

Registration refuses what it could not faithfully answer, by the contract's own rules:

- a request that `TransportRequest.issues` rejects fails with that rule's first error (for example
  `invalid_argument: source URI must not be empty`), so an unusable fixture key cannot be installed;
- a response that `TransportResponse.issues` rejects fails with that rule's first error (for example
  `invalid_argument: a 204 response must not state a content length`), so the mock cannot be made to
  hand back a response no server could send.

Neither refusal is a new error type: both rethrow an existing `bloodflow.core.EngineError`.

## 4. Response and failure simulation

`submit` answers in a fixed order, and every step is pure:

1. **Record.** The request is appended to history — a transport observes what it was asked, including
   a request it refuses.
2. **Refuse what is not usable.** If `TransportRequest.issues` reports anything, the first issue is
   returned as `.Failed` (`invalid_argument` or `unsupported_protocol`, not retryable) — before any
   lookup, exactly as the contract's error table requires.
3. **Answer from the registration.** A registered response is cloned into the result **unchanged**:
   status code, every header in order, the optional content length and the optional media type. A
   registered failure is returned unchanged: same category, same message, same retryability. Nothing
   is derived, repaired, defaulted or invented.
4. **Otherwise, fail deterministically.** An unregistered request returns `.Failed` with
   `unmatched_request`: `invalid_state`, not retryable, with the message
   `no mock answer is registered for GET https://…`. `invalid_state` is the honest category — the
   request is well formed and it is the fixture's answer that is missing — and it is distinct from
   `HttpTransport.Absent`'s `provider_unavailable`, so a test can tell "no transport" from "no
   registration".

`MockState` is created with the layer (`let store = mock_store()` inside the layer body), so each
`provide { HttpTransport.Mock }` scope starts empty and dies with the block. There is **no global
mutable state**: isolation is the scoping rule itself, not a convention a test has to remember, and a
`reset()` is only needed to reuse one scope for several unrelated cases.

History is tracked because the type system supports it cleanly: `Vec<TransportRequest>` behind the
same `std.sync.Mutex` that `MemoryState` uses, exposed as a count and an `at(index)` accessor rather
than by handing out the vector (a `Vec` field has no `std.Eq`, so the list is read by position, as
`Headers` and `ShutdownReport` are).

## 5. Tests (14 new, 1 suite)

| Test | Case it covers |
| --- | --- |
| a registered GET response comes back with every field intact | successful GET registration; status, headers and both optional values preserved |
| a registered HEAD response is answered, and does not answer a GET | successful HEAD registration; method is part of the key |
| an http request and an https request are matched separately | HTTP matching, HTTPS matching, protocol is part of the key |
| the match key is the method, the protocol and the source URI | headers do not select; method, protocol and URI each do |
| an unregistered request fails deterministically without inventing a response | unmatched behaviour, twice, compared field by field |
| a configured transport failure is returned unchanged | configured failure, with code, message and retryability preserved |
| a later registration supersedes the earlier one for the same request | last registration wins, in both directions |
| reset forgets every answer and every submission | reset behaviour, including that the scope stays usable |
| history records every submission in order, with its headers | request history: count, order, header preservation |
| each provide scope has its own mock | independent mock instances |
| an unusable request is refused before the mock looks for an answer | the contract's ordering rule inside the mock |
| registration refuses an unusable request and an incoherent response | the two registration refusals |
| identical submissions against identical configuration answer identically | determinism of responses |
| a refusal and an answer are decided by the request, not by the call count | determinism across interleaved submissions |

## 6. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok listed=0 picked=464 executed=464 passed=464 failed=0 skipped=0 refused=0` |
| windows-latest | `ok listed=0 picked=464 executed=464 passed=464 failed=0 skipped=0 refused=0` |
| macos-latest | `ok listed=0 picked=464 executed=464 passed=464 failed=0 skipped=0 refused=0` |

Run: [52921500090](https://github.com/anilreddy/BloodFlow/actions/runs/52921500090) —
workspace load, `blood check`, `blood lint`, the transport and mock suites, the full unit and
integration suite, application bootstrap, deterministic conformance and the application build all
pass on all three runners. `blood lint` reports no warnings. Workspace ledger: 450 tests / 37 suites →
**464 tests / 38 suites**.

One red run on the branch was an authoring defect in the new module only — `MockState.remember` needed
`move` on the answer it hands to the vector — fixed at the root; no assertion was weakened, no test
skipped and no production file was touched to make it pass.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 7. Known limitations

- **It is a fixture, not a transport.** It never connects, never fails for a reason it did not
  register, and cannot model latency, partial bodies, chunked encoding or connection reuse, because
  the Phase 2.23 contract has no notion of any of them.
- **No body.** Registered responses carry a status, headers and metadata; there are no bytes and no
  operation that yields any. A later phase that models a body extends the contract, not this mock's
  invented fields.
- **Matching ignores headers.** Intentional, so a fixture does not need one registration per header
  set; a test that wants header-sensitive answers registers a distinct URI or asserts on history.
- **Registration is by value, not by predicate.** There is no "answer any URI" wildcard and no
  callback: a key is a method, a protocol and an exact URI. That keeps the mock's answers finite and
  reviewable.
- **One key, one answer.** A request cannot be answered twice with different responses; a test that
  needs two answers registers two URIs or two scopes.
- **Nothing consumes it yet.** `bloodflow.engine` still does not depend on `bloodflow.transport`; wiring an
  HTTP provider into the engine remains a later phase.
