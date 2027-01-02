# Phase 2.32 — real TCP: the `bloodflow.net` client foundation

Phase 2.32 is the workspace's first host-capability member. Everything before it was a contract, a
deterministic fixture or an audit; this phase opens sockets, resolves names and moves bytes, and it
does nothing beyond that. One TCP connection, its bytes, its failures and its lifecycle — no HTTP, no
TLS, no file, no worker, no UI, no simulated networking anywhere in the tree.

## 1. Prerequisites, checked before any code

- **Branch and toolchain.** `blood` at `0f8543c` (PR #57 merged), working branch
  `arena/5315ac2b-nexus-download-manager`, `blood/workspace.blood` pinning `toolchain: "0.0.30"`. All
  three runners reported `blood 0.0.30` (`#b47e811c` linux, `#29ac5249` windows, `#76630ce8` macos),
  store vintage `#0a10e4f8`. No 0.0.28 or 0.0.29 assumption survives anywhere in this phase.
- **Audit read first.** `blood/docs/blood-capability-audit.md` (Phase 2.31) verifies — by tests that
  ran on Linux, Windows and macOS — the exact capabilities this phase uses: `std.sys.Net` sockets,
  `std.sys.Dns` resolution, `std.bytes.Bytes` accumulation, `std.sys.IoError` classification and
  `std.os.Timespec` deadlines.
- **Nothing outside that set is used.** No `Poll` reactor, no `tasks` pool, no cancellation token, no
  filesystem, no clock: those stay unverified for this purpose (or unnecessary) and are absent by
  construction, because the package declares one capability.

## 2. The API

```
bloodflow.net.Endpoint                      validated destination (host rule + port rule)
  Endpoint.parse(host: str, port: u16) -> Endpoint fails { NetError }
  Endpoint.host(e) / Endpoint.port(e) / Endpoint.text(e) -> str|u16

bloodflow.net.NetError                      ten-variant failure vocabulary + mapping helpers
  NetError.category(e) -> str           stable snake_case family for logs and tests
  NetError.address(e) -> str            which destination failed
  NetError.detail(e) -> str             the OS name and text, or ""
  NetError.text(e) -> str               "<category>: <address> — <detail>"
  NetError.from_io(phase, address, err) / NetError.from_dns(host, port, err)

bloodflow.net.Connection                    a `linear` open connection
  Connection.open(endpoint) -> Connection needs { std.sys.Dns, std.sys.Net } fails { NetError }
  Connection.open_with_timeout(endpoint, timeout: std.os.Timespec) -> … same …
  Connection.send_all(c, bytes: [u8]) fails { NetError }
  Connection.recv_some(c, mut into: Bytes, max_bytes: u64) -> u64 fails { NetError }
  Connection.shutdown_write(c) fails { NetError }
  Connection.address(c) -> str
  Connection.close(move c)
```

Host and port are configuration, not constants: `Endpoint.parse` is the only constructor, so a caller
supplies a name or literal plus a port and either receives a validated destination or a typed refusal
(`invalid_endpoint`) before any resolver call or socket exists.

## 3. The error model

Every failure is a `NetError`, and every failure that came from the operating system keeps the C name
and `strerror` text of the code that produced it (`ECONNREFUSED (Connection refused)`, or Winsock's own
wording on Windows). Classification is by `errno` — `std.os.ECONNREFUSED` is the platform's number, so
the same sentence holds on all three platforms — never by message text.

| Variant | Category | Produced by | Underlying information kept |
| --- | --- | --- | --- |
| `InvalidEndpoint` | `invalid_endpoint` | `Endpoint.parse`: empty/whitespace/NUL/over-253-byte host, or port `0`; or a resolver `InvalidHost` | host, port, reason |
| `DnsFailed` | `dns` | resolver `NotFound`/`TemporaryFailure`/`ServerFailure`/`OutOfMemory`/`Platform` | host, resolver reason (`resolver error <EAI_*>` for platform codes) |
| `Refused` | `refused` | `ECONNREFUSED` while connecting | address + `ECONNREFUSED (…)` |
| `Timeout` | `timeout` | `ETIMEDOUT`, or `IoKind.TimedOut` (a `connect` whose deadline expired) | address + OS text |
| `Reset` | `reset` | `ECONNRESET`, `ECONNABORTED`, `EPIPE` | address + OS text |
| `Unreachable` | `unreachable` | `ENETUNREACH`, `EHOSTUNREACH` | address + OS text |
| `SendFailed` | `send` | any other error during a send | address + OS text |
| `ReceiveFailed` | `receive` | any other error during a receive, including a `max_bytes` of `0` | address + OS text |
| `PeerClosed` | `closed` | a read that reached end-of-file | address |
| `Unknown` | `unknown` | an unclassified error while connecting | address + OS text |

A failure that this layer cannot classify is still diagnosable: `.Unknown` carries the platform's own
text, so a new failure mode reads as evidence before it reads as a category.

## 4. Lifecycle and resource management

`Connection` is a **`linear struct`** holding the owning `std.os.Fd`. That single decision answers most
of this phase's lifecycle requirements at compile time rather than at run time:

- **States.** *Opening* exists only inside `open`/`open_with_timeout`. *Open* is the only state a
  `Connection` value can be in. *Closed* is reached only by `Connection.close(move c)`, which consumes
  the value, so **operating on a closed connection does not compile** — there is no `Option`, no
  `is_closed()` and no runtime guard to forget.
- **No leaked connections.** A value that is never closed does not compile either (`linear_not_consumed`),
  and every descriptor a function opens is registered with `defer`/`errdefer` immediately, so a `?` that
  exits early still closes it.
- **Failure releases resources.** A failed `open` creates no `Connection` at all: `std.sys.Net.connect`
  closes the socket it opened when the handshake fails, and this layer never stores a descriptor it did
  not get back from a successful connect. If one of several resolved addresses fails, the next is tried
  and the loop leaves nothing behind.
- **Partial sends are not the caller's problem.** `std.sys.Net.send` loops over the socket's own short
  writes on a blocking descriptor; `send_all` therefore means "all bytes queued" and reports a lost peer
  as `.Reset` rather than as a generic send failure.
- **Partial receives are the model, not an edge case.** `recv_some` is *one read*: it appends at most
  `max_bytes` to the caller's `Bytes` and answers how many landed. Nothing in this layer assumes one read
  is one message, one response or one body. The audit's §2 proof 2 is the same shape, and the test below
  reads a 24-byte body in 5-byte pieces.
- **End-of-file is a value.** A read that returns zero bytes is `PeerClosed`, not a byte count of zero,
  so "nothing yet" and "nothing ever" cannot be confused. A `max_bytes` of `0` is refused for the same
  reason: it can never distinguish the two.
- **Half-close is available.** `shutdown_write` ends our sending side and leaves reads working, which is
  how a protocol says "I am done sending" without dropping the answer.

## 5. Tests — 23, all deterministic and local

No test needs the public internet. Ten of them are pure (no socket at all); the other nine talk to a
listening socket this process binds on `127.0.0.1` at an ephemeral port — a real kernel socket that
speaks to the operating system's own TCP stack.

`src/endpoint_tests.blood` (5): name/IPv4/IPv6 literals accepted; port `0` refused; empty and
space-bearing hosts refused; the 253-byte boundary accepted and 254 refused; `65535` accepted.

`src/error_tests.blood` (9): refused classified by platform code; deadline as class and as bare errno;
reset/aborted/dead-send-side all `reset`; unreachable family; unclassified failures keep their phase;
the OS name and text survive the mapping; `PeerClosed` has no OS text; resolver answers map to `dns` or
`invalid_endpoint`; the three phases name themselves.

`src/connection_tests.blood` (9): binary round trip both ways (NUL, low bytes, `0xFF`); a 24-byte body in
5-byte reads; peer close reported as `closed`; a zero-byte cap refused; 32 open/send/close/read cycles
with a clean EOF on every peer; a released port reported as `refused`; `.invalid` reported as `dns`;
`open_with_timeout` completing under a real deadline; `localhost` resolving through the resolver and
connecting.

## 6. Cross-platform result

One workflow run, three runners, `blood-ci.yml` unchanged (same jobs, same checksum verification, no
`continue-on-error`, nothing skipped):

| Runner | Compiler | Test verdict |
| --- | --- | --- |
| `ubuntu-latest` | `blood 0.0.30 (#b47e811c)` | `picked=615 executed=615 passed=615 failed=0 skipped=0 refused=0` |
| `windows-latest` | `blood 0.0.30 (#29ac5249)` | `picked=615 executed=615 passed=615 failed=0 skipped=0 refused=0` |
| `macos-latest` | `blood 0.0.30 (#76630ce8)` | `picked=615 executed=615 passed=615 failed=0 skipped=0 refused=0` |

592 tests before this phase; the 23 above are the delta, and `executed == picked` everywhere. `load`,
`check`, `lint`, `test`, `run bloodflow.app.main`, both determinism-diffed `run bloodflow.conformance.main` runs
and `build bloodflow.app.main` all pass on all three.

Platform behaviour that the matrix covers rather than assumes: Winsock2 on Windows reports refusals and
resets with its own numbers (107/108) and its own `strerror` wording, which the classifier reads through
`std.os`'s platform constants; macOS reports 61/54 and a different `ECONNREFUSED` text; Linux 111/104.
The same assertions hold on all three, because the assertions are about categories and about TCP, not
about a particular errno value.

## 7. What is deliberately absent

No HTTP request or response parsing, no TLS, no HTTPS, no redirect, no range or resume, no
authentication, no cookie, no proxy, no connection pooling, no download execution, no filesystem
storage, no concurrency or background worker, no torrent, no UI change and no placeholder socket. The
package declares `caps: [.Net]` and `test_caps: [.Net]`, so the compiler — not a reviewer — is what
guarantees this layer cannot touch a file, a clock, the environment or a thread pool.

There is also no service seam and no test double: a socket is a value, not a policy, and a fake
`Connection` would be exactly the simulated networking this phase forbids.

## 8. Limits of this phase

- **A deadline that actually expires is not exercised.** `open_with_timeout` is proven to complete under
  a real `std.os.Timespec`, and `ETIMEDOUT` is proven to classify as `timeout` in the pure tests, but no
  test waits for a connect to time out: that needs a black-holed address, which is exactly the kind of
  "depends on the network out there" test this phase refuses to make flaky.
- **A real RST is not provoked.** `ECONNRESET`/`ECONNABORTED`/`EPIPE` are proven to classify as `reset`;
  the tests provoke a clean FIN (peer `shutdown_write`, client `close`), not an abortive close, because
  forcing a reset deterministically on three platforms needs a `SO_LINGER`-style knob `std.sys.Net` does
  not expose in 0.0.30, and a workaround would have been a simulation.
- **IPv6 is validated, not dialled.** `::1` is an accepted destination; the socket tests use IPv4
  loopback because a dual-stack listener's address family is a platform choice the tests must not assume.
- **No pooling, no non-blocking descriptors, no `Poll`.** One connection per `Connection`, blocking I/O,
  no reactor — the audit's B6 (unproven `Poll` readiness) is why.
- **No retry policy.** `NetError` says what happened; deciding whether a download may try again belongs
  to the phase that owns downloads.

## 9. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/net/package.blood` | new member `bloodflow.net`, `caps`/`test_caps` = `.Net`, no deps |
| `blood/bloodflow/net/src/endpoint.blood` | new: `Endpoint`, its validation and `host:port` text |
| `blood/bloodflow/net/src/error.blood` | new: `NetError`, `FailurePhase`, the errno and resolver mappings |
| `blood/bloodflow/net/src/connection.blood` | new: `linear struct Connection` and its six operations |
| `blood/bloodflow/net/src/endpoint_tests.blood` | new: 5 destination-rule tests |
| `blood/bloodflow/net/src/error_tests.blood` | new: 9 classification tests |
| `blood/bloodflow/net/src/connection_tests.blood` | new: 9 loopback TCP tests |
| `blood/workspace.blood` | `bloodflow/net` registered as the twelfth member, with a one-line responsibility |
| `blood/docs/phase2-tcp-networking.md` | this report |
| `blood/docs/README.md` | index entry for this report |

No existing phase was edited. The Phase 2.30 pipeline and its 23 tests, every contract member, the
drift-free `bloodflow.app`/`bloodflow.conformance` programs, the workflow and the pinned toolchain are exactly
as they landed, and `bloodflow.net` is not wired into any of them: nothing that prints today changed what it
prints. No Rust file was touched and `main` was not modified.
