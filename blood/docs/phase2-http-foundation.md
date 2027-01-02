# Phase 2.1 — the HTTP engine foundation

Phase 2.1 is the smallest honest increment towards a production HTTP/HTTPS engine: the request
contract, its deterministic validation, and the provider's capability declaration. **It transports
nothing.** No socket is opened, no TLS is negotiated, no file is created, no byte is requested, and
no worker is started. Everything below is a statement about shape and policy, testable off-line.

The phase plan it belongs to is [`phase2-plan.md`](phase2-plan.md); this document is the record of
what Phase 2.1 actually shipped.

## 1. What exists

| Concern | Where | Notes |
| --- | --- | --- |
| Request model | `bloodflow.http.HttpRequest` | protocol, source URI, destination, optional expected length. Immutable: no command mutates a request, a command carries it |
| Destination | `bloodflow.http.Destination` | a directory and an optional file name; a stated name is checked with Phase 1's `bloodflow.core.is_safe_filename` |
| Validation | `HttpRequest.issues`, `HttpRequest.validate` | pure, total and ordered; `issues` reports everything, `validate` fails with the first |
| Provider declaration | `bloodflow.http.HttpCapabilities` | identity, per-protocol support, resume, range requests, concurrent ceiling |
| Honesty rule | `bloodflow.http.CapabilityLevel` | `Unsupported` / `Declared` / `Verified`; only `Verified` becomes a claim |
| Reused Phase 1 types | `bloodflow.core.Protocol`, `bloodflow.core.EngineError`, `bloodflow.core.ErrorCode`, `bloodflow.core.Capabilities`, `bloodflow.core.ProviderInfo`, `bloodflow.core.is_safe_filename` | no second error model, no second protocol enum, no second capability struct |

The package declares **no capability** and depends only on `bloodflow.core`, so the HTTP contract cannot
reach a host service by accident, and the application lifecycle cannot leak into it.

## 2. Validation rules, in the order `issues` reports them

| # | Rule | Code | Message |
| --- | --- | --- | --- |
| 1 | the source URI is empty | `invalid_argument` | `source URI must not be empty` |
| 2 | the selected protocol is not HTTP(S) — e.g. BitTorrent | `unsupported_protocol` | `this engine accepts only http and https requests` |
| 3 | the URI is not a URL at all | `invalid_argument` | `source URI must be a valid URL` |
| 4 | the URI scheme is neither `http` nor `https` | `unsupported_protocol` | `source URI must start with http:// or https://` |
| 5 | the URI scheme disagrees with the selected protocol | `invalid_argument` | `protocol does not match the source URI scheme` |
| 6 | the URI names no host | `invalid_argument` | `source URI must name a host` |
| 7 | the destination directory is empty | `invalid_argument` | `destination directory must not be empty` |
| 8 | a stated file name is not a plain file name | `invalid_argument` | `requested file name is not a plain file name` |
| 9 | a stated expected length is zero | `invalid_argument` | `expected content length must be greater than zero when stated` |

Rules 3–6 are mutually exclusive: a non-empty URI produces at most one of them, so a malformed
source is reported once by cause instead of several times by symptom. Rule 6 is the contract's own
policy — Blood's parser accepts an empty host by design.

None of these codes is retryable (`bloodflow.core.ErrorCode.is_retryable`), which is the point: a
malformed request never becomes a retry loop. An omitted expected length is valid — most servers
answer with a length, and a caller that does not know it must not be forced to guess.

HTTPS is *well-formed* here and **not** supported: rules 4–5 accept the scheme, and the capability
declaration keeps `https` at `declared`, because Blood's TLS is unaudited and Phase 0 forbids it
carrying production traffic.

### The validation boundary

This package does not implement a URI parser. It calls **`std.url.parse_view`**, which Blood 0.0.28
ships as a strict, zero-allocation RFC 3986 slice parser, and then applies its own policy on top. The
split matters, so it is stated exactly:

| `parse_view` decides | this contract decides | neither decides |
| --- | --- | --- |
| the input is a syntactically valid absolute URL; no raw space or control byte, no backslash, no invalid host/userinfo escape | the scheme must be `http` or `https` (ASCII case-insensitive, per RFC 3986 §3.1) | whether the host *exists* — no DNS, no socket |
| where the scheme, host, port, path, query and fragment begin and end | the scheme must agree with the protocol the request selected | whether the port is reachable or sensible for the scheme |
| — | the host must not be empty | whether a path or query is semantically meaningful |
| — | a stated expected length must be positive | whether the length matches what a server will send |

Deliberately **not** validated, and named here so nobody reads more into a green check:

- no resolution, no DNS, no connection, no TLS — nothing is contacted;
- no userinfo policy: a URL of the form `http://user:pass@host/` parses and is accepted today.
  Nothing in this package logs the URI, but Phase 2.2 must decide whether to refuse it, strip it before
  it reaches a provider, or keep it — that decision is not smuggled in here;
- no fragment policy, no path normalisation, no `%`-escape canonicalisation beyond what `parse_view`
  rejects, and no check that the path is non-empty (`http://host` is accepted);
- no filename derivation: `Destination.filename` is whatever the caller states, or absent.

## 3. The capability declaration

`HttpCapabilities.declared()` is the Phase 2.1 statement: provider `bloodflow.http`, version
`phase-2.1`, and `http`, `https`, `resume`, `range_requests` all at `declared` — designed and named,
not implemented. `HttpCapabilities.describe()` prints it as one line:

```
bloodflow.http/phase-2.1 http=declared https=declared resume=declared range=declared max_concurrent=5
```

`provider_info()` maps a level to the engine contract's `bloodflow.core.ProviderInfo` and turns only
`verified` into a claimed capability. In Phase 2.1 nothing is verified, so the resulting provider
information claims no transport at all — the session would see a provider that admits it cannot
transfer, instead of one that promises and fails.

Two consistency rules are enforced on the declaration itself:

- `https = verified` is refused with `tls` — no approved TLS implementation exists.
- `resume` may not be declared while `range_requests` is `unsupported`: resuming an interrupted
  HTTP transfer *is* a range request.

And the ceiling is bounded to 1…`MAX_CONCURRENT_DOWNLOADS` (5), the same number the application
configuration starts at, so a provider cannot declare more than the configuration ships with.

## 4. Tests

`bloodflow/http/src/request_tests.blood` (15 cases) and `bloodflow/http/src/capabilities_tests.blood` (10
cases) — twenty-five focused cases in the Phase 1 style (`test "…" { … }`, sibling file, no host
services). The workspace now runs 126:

- a complete HTTP request validates, and a complete HTTPS request validates;
- an empty source URI, a URI that is not a URL, a non-HTTP scheme, a BitTorrent request (protocol
  rule *and* scheme rule), a protocol/scheme disagreement and a hostless URI are each rejected with
  their named error;
- an upper-case and a mixed-case scheme are accepted, because RFC 3986 makes schemes
  case-insensitive;
- a stated expected length of 1 and of 2^53−1 are accepted, zero is rejected;
- an empty destination and an unsafe file name are rejected, a plain name and an omitted name are
  accepted;
- an omitted expected length is accepted, a zero length is rejected;
- a request with five separate faults reports all five, in the documented order, twice in a row
  identically;
- `validate` fails with the first issue the report would print, non-retryable;
- the declaration claims nothing, is per-protocol (`BitTorrent` is `unsupported`), describes itself,
  passes its own validation, refuses verified HTTPS, refuses resume-without-range, bounds the
  ceiling and refuses an empty identity;
- a fully verified declaration does become a claimed capability.

## 5. What this phase deliberately does not do

No TCP, no TLS, no HTTP client or server, no request execution, no file or partial-file writes, no
range execution, no workers or concurrency, no retries, no redirects, no cookies or authentication,
no database, no UI, no torrent code, no platform integration, no fetched package and no Rust change.

The next increment (2.2) is the transport assessment and a request executor behind the Phase 1
`DownloadEngine` contract; nothing in `bloodflow.http` needs to be redesigned for it, which is the only
claim this phase makes about the future.
