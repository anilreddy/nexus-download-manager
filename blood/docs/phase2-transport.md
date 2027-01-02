# Phase 2.23 — HTTP transport interface foundation

Phase 2.23 states what a transport is asked and what it answers. It adds one workspace member,
`bloodflow.transport`, holding types and rules only. **No transport is implemented**: there is no socket,
no TLS session, no HTTP client, no DNS lookup, no redirect, no cookie jar, no proxy, no connection
pool and no worker. The only layer compiled in refuses every request with `provider_unavailable`.

The phase is therefore *interface only*: nothing in this tree can execute a request, and nothing
claims to.

## 1. What was added

| File | Contents |
| --- | --- |
| `blood/bloodflow/transport/package.blood` | the member: `name: "bloodflow.transport"`, `caps: []`, `test_caps: []`, deps on `bloodflow.core` and `bloodflow.http` |
| `blood/bloodflow/transport/src/method.blood` | `HttpMethod` (`Get`, `Head`), `as_str`, `as_http_str`, `parse`, `unsupported` |
| `blood/bloodflow/transport/src/header.blood` | `Header`, `Headers`, `Header.issues`, `Headers.issues`, `Headers.find`, `is_token`, `equals_ci`, `has_control_byte` |
| `blood/bloodflow/transport/src/status.blood` | `StatusCode`, `MIN/MAX_STATUS_CODE`, `ok`, `issues`, `class_str`, `is_success`, `is_informational`, `allows_body` |
| `blood/bloodflow/transport/src/request.blood` | `TransportRequest` (`method`, `protocol`, `source_uri`, `headers`), `of`, `with_header`, `issues`, `validate`, `is_usable` |
| `blood/bloodflow/transport/src/response.blood` | `TransportResponse` (`status`, `headers`, `content_length`, `content_type`), `issues`, `validate`, `is_ok`, `is_media_type` |
| `blood/bloodflow/transport/src/transport.blood` | `TransportOutcome`, `TransportResult`, its constructors and readers, `HttpTransport` service, `HttpTransport.Absent` layer, `absent_error` |
| `blood/bloodflow/transport/src/request_tests.blood` | 12 tests |
| `blood/bloodflow/transport/src/response_tests.blood` | 8 tests |
| `blood/bloodflow/transport/src/transport_tests.blood` | 8 tests |
| `blood/bloodflow/http/src/request.blood` | one extraction: `HttpRequest.uri_issues` is now a public function and `HttpRequest.issues` runs it — no behaviour change |
| `blood/workspace.blood` | `bloodflow/transport` added as the eighth member |

28 tests, 3 suites. The workspace ledger moves from 422 tests / 34 suites to **450 tests / 37
suites**.

## 2. The contract

### Request

```blood
pub struct TransportRequest {
    pub method: HttpMethod,          // Get, Head — a closed set
    pub protocol: bloodflow.core.Protocol,  // Http, Https — core's type, not a copy
    pub source_uri: str,
    pub headers: Headers,
}
```

There is **no body field**, because both methods are bodyless. A body arrives in the phase that
models a method which carries one, together with that method — not as an empty optional no operation
may fill.

### Response

```blood
pub struct TransportResponse {
    pub status: StatusCode,
    pub headers: Headers,
    pub content_length: Option<u64> = .None,
    pub content_type: Option<str> = .None,
}
```

`content_length` and `content_type` duplicate what `headers` may also state, on purpose: a transport
that has already parsed `Content-Length` states the number once, and the domain does not have to
learn how a header list folds to read it. The pair is validated against the status (§4).

### Answer

```blood
pub enum TransportOutcome { Responded, Failed }

pub struct TransportResult {
    pub outcome: TransportOutcome,
    pub response: Option<TransportResponse> = .None,
    pub error: Option<bloodflow.core.EngineError> = .None,
}
```

The shape mirrors `bloodflow.engine.CommandResult` — an outcome value beside an optional error — because
the workspace has one convention for answers. Blood 0.0.28 has no payload enum in this codebase to
copy (`Outcome`, `ErrorCode`, `Protocol`, `State`, `Command` and `IntegrityState` are all unit
variants), so the two payloads are carried in fields and their exclusivity is *checked* rather than
merely promised: `TransportResult.issues` reports a result that carries both, neither, or the wrong
one for its outcome.

### Operation

```blood
pub service HttpTransport default HttpTransport.Absent {
    fn submit(request: TransportRequest) -> TransportResult
}
```

One operation, synchronous, describing one exchange. There is no `open`, no `read`, no `close`, no
`poll` and no progress callback: a caller that wants bytes receives them from a provider in a later
phase, and no operation here can produce any.

**Error contract** — every layer must honour it:

| Situation | Answer |
| --- | --- |
| the request is not usable | `.Failed` with its first `TransportRequest.issues` entry (`invalid_argument`, `unsupported_protocol`) |
| this build carries no transport | `.Failed` with `provider_unavailable` |
| the peer refused, dropped or timed out | `.Failed` with `network` |
| TLS could not be established or was rejected | `.Failed` with `tls` |
| the transport itself is broken | `.Failed` with `provider_fault` |

A transport never answers `.Responded` for a request it did not complete, and the first row is
decided before anything is opened. The last three rows are the vocabulary a *future* provider will
use; Phase 2.23 produces only the first two.

## 3. Semantic decisions

- **GET and HEAD only.** The set is closed, so an unsupported method is unrepresentable; text enters
  through `HttpMethod.parse`, which is exact — `"get"`, `" POST"` and `"POST"` are all refused — and
  `HttpMethod.unsupported` turns such text into an `invalid_argument` that names what was attempted.
- **HTTP and HTTPS.** The protocol is `bloodflow.core.Protocol`, so a transport and a download request
  cannot disagree about what `https` means. `Protocol.requires_tls` is the existing answer to "does
  this need TLS", and Phase 2.23 neither provides nor claims one.
- **Status codes are numbers, not a closed enum.** `100..=599` is valid; `0`, `99` and `600` are
  refused with `invalid_argument`. `class_str` reads the class off the first digit, and `allows_body`
  is `false` for `1xx`, `204` and `304` — the three cases HTTP states a body must not follow.
- **Headers are a list, not a map.** A name may repeat, order is meaningful and the transport never
  reorders what it was given. A name is an RFC 7230 token; a value may not be empty, may not begin or
  end with a space and may not contain a control byte. Lookup (`Headers.find`) folds case, because
  that is the wire rule; the caller's spelling is preserved in the list.
- **`Headers` carries no `std.Eq`/`std.Show`.** A `Vec` field has neither, so the type offers `len`
  and `at` — the same accessors `ShutdownReport` uses — and comparison happens header by header. This
  is the compiler's rule, not a choice: every `Vec`-holding type in this workspace (including
  `ShutdownReport`, which predates this phase) is derive-free for the same reason.
- **No capability is needed.** `caps: []` and `test_caps: []`: the member reads no file, opens no
  socket, reads no clock and spawns no task. That is what makes its rules testable off-line and
  identical on Linux, Windows and macOS.

## 4. Validation, and the one rule that is borrowed

`TransportRequest.issues` asks the request contract, it does not restate it. Phase 2.23 extracted
`HttpRequest.uri_issues(protocol, uri)` out of `HttpRequest.issues` — the *same* function body, now
callable — and both callers run it:

- empty URI → `invalid_argument` "source URI must not be empty";
- a protocol that is not HTTP(S) → `unsupported_protocol` "this engine accepts only http and https
  requests";
- then at most one verdict from `std.url.parse_view` and this package's scheme policy: not a URL, a
  scheme that is not http/https, a scheme that disagrees with `protocol`, or a missing host.

`HttpRequest.issues` keeps its order and its messages unchanged (its 11 existing tests still pass),
so a transport and a download request cannot drift apart about what a usable source is. A
`BitTorrent` request therefore reports the two issues it always did — "only http and https" and
"must start with http:// or https://" — and the transport test asserts exactly that instead of a
convenient single message.

The remaining rules are new, because nothing in `http` describes a header, a status code or a media
type:

| Rule | Refusal |
| --- | --- |
| header name is a token | `invalid_argument` "a header name must be a token: …" |
| header name is not empty | `invalid_argument` "a header name must not be empty" |
| header value is not empty | `invalid_argument` "a header value must not be empty" |
| header value has no leading/trailing space | `invalid_argument` "a header value must not begin or end with a space" |
| header value has no control byte | `invalid_argument` "a header value must not contain a control byte" |
| status code in `100..=599` | `invalid_argument` "the HTTP status code N is not a status code: it must be 100..=599" |
| a bodyless status states no length | `invalid_argument` "a 204 response must not state a content length" |
| content type is `type/subtype` | `invalid_argument` "a content type must be a media type: type/subtype" |

Every one is `invalid_argument` and not retryable: repeating a malformed request cannot make it well
formed. Validation is pure and total — no network, no file, no clock, no configuration — so the same
input always produces the same issues in the same order, which is exactly what the determinism test
runs twice.

`TransportResult.issues` adds the coherence rules: `.Responded` must carry a response and no error,
`.Failed` must carry an error and no response, and a carried response must pass
`TransportResponse.issues`. Those are `invalid_state`, because only a layer builds a result.

## 5. Tests (28 new, 3 suites)

`request_tests.blood` (12): a valid GET; a valid HEAD; a header added with `with_header` keeps its
position; HTTP and HTTPS URIs both accepted with their protocol preserved; the method parser and the
unsupported-method refusal; the five malformed-source refusals, message for message; a non-HTTP
protocol reported exactly as the request contract reports it; valid headers accepted; invalid names;
invalid values (empty, leading space, trailing space, control byte); list order preserved with issues
in position order; determinism — the same request validated twice yields the same codes, messages and
retryability, and `validate` fails with the first of them.

`response_tests.blood` (8): a valid `200` with a length and a media type; the optional pair omitted;
impossible status codes (`0`, `99`, `600`) with `100` and `599` accepted; classes, `is_success` and
`allows_body` read off the code; a bodyless status that states a length refused while `Some(0)` and a
missing length are accepted; the media-type rule (`text/plain`, `text/plain; charset=utf-8` accepted;
`plain`, `/plain`, `text/`, `""` refused); response headers obeying the request-header rules; a `404`
that is coherent but not a success, and `validate` failing with the code's message.

`transport_tests.blood` (8): the absent transport refusing a usable request with
`provider_unavailable` and a coherent result; the same request answered the same way twice; an
unusable request refused as unusable — before the absent provider is mentioned; a success result
carrying only its response; a failure result carrying only its error; `network` and `tls` and
`provider_fault` keeping the engine's existing vocabulary; incoherent results (neither payload, both
payloads, the wrong payload) reported as `invalid_state`; a carried response validated with its
result.

## 6. What the phase verified about Blood 0.0.28

Compiler: `0.0.28` (`#de7e0ab5` linux, `#43475fb3` macOS, `#905363dd` windows), pinned by
`blood/workspace.blood`.

Settled by compiling, in this phase:

- a `pub service` with a struct argument and a struct return, with a `pub layer` implementing it and
  a `provide { HttpTransport.Absent }` scope supplying it (the pattern `bloodflow.engine` uses);
- `@derive(std.Eq, Copy, Show)` on a struct with a `u64` field, and `std.Ord` on a unit enum;
- **no** derive on a struct holding a `Vec` — the compiler's rule, and the reason `Headers` offers
  `len`/`at` instead of `std.Eq`;
- `mut` at the call site for a `mut` parameter (`Headers.push(mut list, header)`), and `move`/clone
  where a view must become owned;
- `str.byte(i)` for byte-level rules, `for i in 0..n` indexing, and `return` inside a loop — but no
  `break`, which this workspace has never used;
- `if`-chains instead of integer-literal `match` patterns, and a bound local instead of a
  parenthesised range start.

Not used, because 0.0.28 offers nothing verifiable for it in this workspace: no payload enum
variant (hence `TransportResult`'s fields), no trait objects (hence the `service`), and no async,
socket or TLS API worth naming.

## 7. Results

| Platform | Job | Tests | Result |
| --- | --- | --- | --- |
| ubuntu-latest | [Blood foundation · ubuntu-latest](https://github.com/anilreddy/BloodFlow/actions/runs/52918901181) | `listed=0 picked=450 executed=450 passed=450 failed=0 skipped=0 refused=0` | `load`, `check`, `lint`, `test`, `bootstrap`, conformance and `build` all passed |
| windows-latest | [Blood foundation · windows-latest](https://github.com/anilreddy/BloodFlow/actions/runs/52918901181) | 450/450 | all passed |
| macos-latest | [Blood foundation · macos-latest](https://github.com/anilreddy/BloodFlow/actions/runs/52918901181) | 450/450 | all passed |

`blood lint` is clean: no warnings, so no advice to suppress. The two earlier red runs on this
branch were authoring defects in the new files, both fixed at the root: `mut`-at-call-site and
view-to-owned conversions in `Headers.push`, `TransportResult.response`/`failure` and the test
helpers, and one mistyped method argument in the ftp test.

## 8. Known limitations

- **No networking, and none implied.** `HttpTransport.Absent` is the only layer; every usable request
  is refused with `provider_unavailable`. No socket, TLS session, DNS lookup, redirect, cookie,
  proxy, pool, stream, retry, worker or external library exists in this phase.
- **No body support.** GET and HEAD are bodyless; a method with a body needs the body field, and no
  operation could fill it yet.
- **Content-type parameters are not validated.** `text/plain; charset=utf-8` is accepted on the
  strength of its media type; the parameters are left to the caller, and no charset, encoding or
  language is inferred.
- **`content_length` is duplicated from `headers`.** A transport must keep the two consistent; this
  phase states the number and validates it against the status, but cannot compare it with a header
  list it never folds.
- **Nothing consumes the contract yet.** `bloodflow.engine` does not depend on `bloodflow.transport`: wiring
  a provider into the engine is a later phase, and this one deliberately leaves the download domain
  unaware of it.
- **`TransportResult` is not a payload enum.** The two payloads live in fields with checked
  exclusivity, because 0.0.28 support for payload variants is unverified in this codebase.

Only in-memory domain records change in this phase — nothing is downloaded, no file or directory is
touched, no worker or thread is created, no network call is made and no persistence exists.
