# Phase 2.26 — HTTP download engine execution foundation

Phase 2.26 adds the first layer that *orchestrates*: it takes one download record, validates it, submits
one `GET` through an injected transport, validates the response, and answers with a domain-level
execution result. It is the seam between the domain and the transport contract.

It runs against the Phase 2.24 mock transport only. There is no real transport in this workspace: no
socket, no TLS, no DNS, no HTTP client, no response body, no file, no clock, no worker and no retry. An
`Accepted` result means "the response may be used for this download" — never that anything was
transferred.

## 1. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/transport/src/fetch.blood` | new: `FetchConfig`, `FetchOutcome`, `FetchResult` (constructors, `issues`, `is_coherent`, `validate`), `FetchConfig.policy_issue`, `HttpFetch.run` |
| `blood/bloodflow/transport/src/fetch_tests.blood` | new: 15 tests |
| `blood/bloodflow/transport/package.blood` | documentation only: `HttpFetch` named in the module list |

Nothing else changed: the transport contract, the mock, the response-validation layer, the domain and
every earlier suite are untouched. No workflow was added or edited.

## 2. Engine API and execution flow

```blood
pub fn HttpFetch.run(
    record: bloodflow.http.DownloadRecord,
    config: FetchConfig,
) -> FetchResult needs { HttpTransport }
```

Blood's `needs` is the injection point: the function names the service it uses, and the caller supplies
the layer. In this phase every test supplies the mock:

```blood
provide { HttpTransport.Mock } {
    MockControl.register_response(request, response)?
    let result = HttpFetch.run(record, FetchConfig.default())
}
```

The flow, in order, and it is the whole of it:

1. **validate the request.** `bloodflow.http.DownloadMetadata.issues(record.metadata)` — one call that runs
   Phase 2.1's request rules, Phase 2.4's metadata rules and the file-name rule. A refusal returns
   `InvalidRequest` and the transport is **never called**.
2. **submit.** One `GET` — `TransportRequest.of(.Get, protocol, source_uri)` from the record's own
   request. `GET` because a run asks for the whole resource; a `HEAD` probe is a different operation no
   phase has needed. The record's destination is not sent: a transport moves bytes, it does not decide
   where they land.
3. **read the transport result.** A `Failed` answer is propagated unchanged — category, message and
   retryability — and no response is claimed.
4. **validate the response.** Phase 2.25's `ResponseCheck.evaluate(record.metadata.request, .Get,
   response)`, so the expected length and the fixed file name compared are the caller's own.
5. **apply the engine's policy** (below) — the only rule this module adds.
6. **classify**, and return.

Nothing in the flow can write: the record is a value read from the caller, there is no collection
parameter, no path, no clock and no worker. A failed run therefore cannot leave a download half-changed —
there is nothing to change — and one run cannot affect an unrelated record.

### Configuration

```blood
@derive(std.Eq, Copy, Show)
pub struct FetchConfig {
    pub accept_partial: bool = true,
    pub require_known_length: bool = false,
}
```

Two knobs, and both defaults are the response contract's own behaviour, so `FetchConfig.default()`
accepts exactly what `ResponseCheck` accepts. `accept_partial` exists so a later phase that adds ranges
does not have to change this default; `require_known_length` lets a caller demand a stated size (progress
needs one) without this phase making that demand for everybody. The policy applies only where the
contract already accepted the response: a `404` is not made worse by configuration, and an unexpected
status is refused by the rule that owns it.

## 3. Execution result

```blood
@derive(std.Eq, std.Ord, Copy, Show)
pub enum FetchOutcome { Accepted, RejectedResponse, InvalidRequest, InvalidResponse, TransportFailure }

@derive(std.Eq, Show)
pub struct FetchResult {
    pub outcome: FetchOutcome,
    pub code: str,      // FetchOutcome.as_str(): stable snake_case
    pub message: str,
    pub id: bloodflow.core.TaskId,
    pub check: Option<ResponseCheck> = .None,
    pub error: Option<bloodflow.core.EngineError> = .None,
}
```

The shape is Phase 2.16's `bloodflow.http.CommandResult`: a category beside the code it reports, a message
that cannot disagree with the error it carries, and the payload each category produces. The five
categories are the five answers this phase owes:

| category | when | carries |
| --- | --- | --- |
| `Accepted` | the response is usable | the check |
| `RejectedResponse` | the source answered `4xx` / `5xx` | the check |
| `InvalidRequest` | the record refused validation; the transport was not called | the error |
| `InvalidResponse` | a response arrived and a rule refused it | the check and the error |
| `TransportFailure` | the transport reported a failure | the error |

`FetchResult.issues`/`validate` hold a result to its own shape, as Phase 2.16 does: the code must match
the outcome, the message must be non-empty and must be the error's message when there is one, an accepted
result must carry an accepted check and no error, a rejected response must carry a client or server
category and no invented error, and the two failure categories that never saw a response must not carry
one.

## 4. Transport injection

The dependency is explicit in three places and nowhere else: the `needs { HttpTransport }` on
`HttpFetch.run`, the `provide { HttpTransport.Mock }` the caller writes, and the `HttpTransport.submit`
call in between. The engine knows the *service*, not the layer: it never names `Absent` or `Mock`,
never checks which one it has, and holds no transport state. A program that provides nothing still
compiles, and every run then fails with `provider_unavailable` through the `Absent` default — a stated
refusal, not a silent no-op.

## 5. Error propagation

| what happened | what the caller sees |
| --- | --- |
| malformed record | `InvalidRequest` with that rule's first `EngineError` (Phase 2.1/2.4 vocabulary) |
| transport failure | `TransportFailure` with the transport's `EngineError`, unchanged |
| transport answered nothing coherent | `TransportFailure` with `invalid_state: the transport answer carried neither a response nor a failure` |
| `4xx` / `5xx` | `RejectedResponse` with the check — **no invented error code** |
| unexpected status, bad metadata, length conflict, unsafe name, `HEAD` | `InvalidResponse` with the check and the refusing rule |
| configuration policy | `InvalidResponse` with this engine's own `invalid_argument` |

Nothing is re-wrapped, re-worded or re-coded: an error that arrives is the error that leaves, which is
why a test can compare the transport's own failure with the result's byte for byte. The two
`invalid_state` failures above exist for the impossible case a layer breaks the contract, and they say so.

## 6. Tests (15 new, 1 suite)

| Test | Case |
| --- | --- |
| a valid GET run against the mock transport is accepted, and claims no transfer | accepted response; message states nothing moved |
| a valid HTTPS run submits a GET for the record's own source | HTTPS execution; the submitted request is inspected |
| an invalid request is rejected before the transport is invoked | submission count stays 0 |
| a successful response is accepted, and the record is untouched | record equality before/after; state and progress unchanged |
| a client error response is a rejected response, with no invented error | `404` |
| a server error response is a rejected response | `503` |
| a transport failure is propagated unchanged | configured `network` failure, code/message/retryability preserved |
| an unregistered request is a transport failure, not a fake response | the mock's `invalid_state` |
| a response that fails validation is an invalid response, with the rule that refused it | unsafe content-disposition name |
| an unexpected response is an invalid response | `301` |
| a length the request did not expect is an invalid response | `.source_changed` |
| the configuration is the only policy the engine adds | `require_known_length`, `accept_partial` |
| each run submits exactly one request, and repeated runs agree | invocation count 2, results equal |
| one run's outcome does not depend on an earlier unrelated run | interleaved record A/B/A |
| an incoherent execution result is refused | Phase 2.16 discipline on the new shape |

## 7. Results

| Platform | Result |
| --- | --- |
| ubuntu-latest | `ok picked=497 executed=497 passed=497 failed=0 skipped=0 refused=0` |
| windows-latest | `ok picked=497 executed=497 passed=497 failed=0 skipped=0 refused=0` |
| macos-latest | `ok picked=497 executed=497 passed=497 failed=0 skipped=0 refused=0` |

Workspace load, `blood check`, `blood lint`, the focused engine suite, the full unit and integration
suite, application bootstrap, deterministic conformance and the build all pass on all three runners, and
`blood lint` reports no warnings. Ledger: 482 tests / 39 suites → **497 tests / 40 suites**.

Two red runs on the branch were authoring defects in the new test file, both fixed at the root: one
assertion that asked for a "success" helper this phase does not have, and a validation-failure case that
tried to register a response the mock (correctly) refuses — the mock only accepts responses the transport
contract accepts, so the case now uses an unusable `Content-Disposition` name, which registers and is
then refused by the compatibility rules. That is a documented property of the mock, not a workaround.

Compiler: Blood **0.0.28** (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

## 8. Known limitations

- **Mock transport only.** `HttpTransport.Absent` and `HttpTransport.Mock` are the only layers in this
  workspace; nothing here can reach a network, and no real transport is claimed.
- **No bytes.** A run submits one request and reads metadata. No body is requested, received, streamed,
  measured or written; there is no resume, no range, no redirect following, no retry and no worker.
- **No completion claim and no state change.** `Accepted` is about the response, not the download. The
  record is read and returned as it was: the engine deliberately does not move it to `downloading`, does
  not touch `DownloadCollection`, and does not record the check anywhere. Wiring that is a later phase.
- **No `4xx`/`5xx` to `ErrorCode` mapping.** A rejected response carries its category and status; which
  domain failure a `403` becomes is product policy a later phase owns.
- **One operation, one method.** `GET` only; a `HEAD` probe, a ranged `GET` and a resumed `GET` are
  different operations and none is modelled.
- **The engine lives beside the transport contract.** `bloodflow.transport` is the only package that may
  depend on both `bloodflow.http` and the transport service, so `fetch.blood` sits there rather than in a
  member of its own; it is a separate module that names only the service, never a layer.
- **Nothing consumes it yet.** `bloodflow.engine` and the application still do not drive `HttpFetch`;
  `bloodflow.session` and the two program roots are unchanged.

## 9. Scope confirmation

The engine currently uses the mock transport only and does **not** perform actual networking, stream
response bodies, write files or complete real downloads. No socket, TCP, TLS, DNS, HTTP client,
streaming, file creation, persistence, range request, resume, redirect following, authentication, cookie,
proxy, connection pool, concurrent worker, retry execution, background scheduling, UI integration or
external dependency was added. The member still declares `caps: []` and `test_caps: []`.
