# Phase 2.31 — Blood 0.0.30 runtime capability audit

Phase 2.31 asked one question: **which of the capabilities a real HTTP(S) download engine needs does
the pinned compiler and its standard library actually provide, on Linux, Windows and macOS?** It is an
audit, not an implementation. Nothing in this phase opens a socket, resolves a name, writes a file or
schedules work outside its own tests, and no product code changed.

The answer is evidence-based and split by capability. Ten capabilities are **verified by tests that
compiled and ran on all three runners**; two are **partially supported**; none are fabricated, and the
gaps are named in §6 rather than papered over. The proofs live in a new tests-only workspace member,
`bloodflow.audit`, so the evidence is reproducible with one command and cannot drift from the code it
claims about.

## 1. Method

An audit finding is a claim about the *pinned toolchain* (`blood 0.0.30`, store vintage
`#0a10e4f8`), so each claim had to be produced by that toolchain, not by reading another language's
standard library or assuming an API from a familiar name.

1. **Source of truth, in order:** the compiler's own `v0.0.30` tree (`std/`, `pkg/`, `docs/guide/`,
   read through the GitHub contents API), then the vendor's own tests for the API in question, then a
   proof in this repository. An API that appeared only in a guide was treated as unverified until a
   test ran it.
2. **No test doubles as evidence.** A proof wires the *machine* layer for its capability
   (`std.sys.Net.Live`, `std.sys.Dns.Live`, `std.sys.SystemFs`, `std.tasks.PoolTasks`), so the calls
   reach the kernel — `socket(2)`/`bind(2)`/`listen(2)`/`connect(2)`/`accept(2)`/`send`/`recv` on POSIX
   and Winsock2 on Windows — through real descriptors and real files. `std` also ships deterministic
   doubles (`std.sim.net`, `std.sys.Dns.Memory`, `std.sys.Poll.Test`); they are excellent for unit
   tests and are deliberately *not* used here, because a simulated socket proves the shape of an API
   and not that the OS answers it.
3. **Local-only traffic.** Every socket proof binds an ephemeral port on `127.0.0.1`; the resolver
   proof asks the machine's own `localhost`. No proof needs outbound access, a certificate, or a
   server in the internet, so the suite is reproducible on a runner without external network and
   cannot go red because a third party is down.
4. **Capabilities are declared, not assumed.** `bloodflow.audit` declares
   `caps: [.Clock, .Env, .Fs, .Net, .Scheduler]`; a proof reaching for a host call outside that set is
   refused at `blood check` rather than passing by accident.
5. **Classification.** *Verified* = a proof executed and passed on all three platforms in the CI matrix.
   *Partially supported* = the mechanism exists in the pinned toolchain but this repository neither
   compiled nor ran it, or the vendor itself labels it unaudited. *Unavailable* = no API exists.
   *Unknown* = can be neither confirmed nor refuted from the evidence collected here. No capability is
   called "verified" on source reading alone.

## 2. Evidence

The proofs are ten tests in `blood/bloodflow/audit/src/`, run by the existing three-platform workflow
(`.github/workflows/blood-ci.yml`, unmodified: same three jobs, same steps, same checksum
verification, no `continue-on-error`).

| # | Proof (test name) | File | What it exercises on the host |
| - | --- | --- | --- |
| 1 | `Net.Live binds, listens, connects and carries bytes over loopback TCP` | `src/network_tests.blood` | `socket`/`bind`/`listen`, `connect` with a deadline slot, `accept`, `send`, `recv` into a byte buffer, `close` on all three descriptors |
| 2 | `recv_upto appends chunk-sized reads into one body under a per-read cap` | `src/network_tests.blood` | incremental body reads with a caller-owned accumulator and a 4-byte per-read cap |
| 3 | `a non-blocking socket answers WouldBlock instead of stalling the reader` | `src/network_tests.blood` | `O_NONBLOCK` on a connected socket; `IoKind.WouldBlock` instead of a parked thread |
| 4 | `Dns.Live resolves the machine's own loopback name through the OS resolver` | `src/network_tests.blood` | `getaddrinfo` on the host (`WSAStringToAddress`-side Winsock on Windows) |
| 5 | `SystemFs publishes a body by durable atomic replace and reads it back` | `src/storage_tests.blood` | `Fs.write` (sibling temp file + `fsync` + atomic rename + parent-dir sync), `read_text`, `stat`, `exists` |
| 6 | `a streamed part file is closed, then renamed into its final name` | `src/storage_tests.blood` | `Fs.open`/`write_all`/`size`/`close`, then `rename` over the final name |
| 7 | `std.path renders both flavors on the host that runs it` | `src/storage_tests.blood` | `join_in`/`normalize_in` for `Posix` *and* `Windows`, `host_flavor`, `target_os` |
| 8 | `the host temp directory exists and is a directory` | `src/storage_tests.blood` | the host temp directory (`TMPDIR`, `TEMP`/`TMP` on Windows) is real |
| 9 | `PoolTasks runs forks on OS threads and joins return each child's value` | `src/scheduling_tests.blood` | `scope`/`fork`/`Task.join` on the work-stealing OS-thread pool |
| 10 | `with_timeout cancels work that is still blocked at its deadline` | `src/scheduling_tests.blood` | `with_timeout(50 ms)` over a 5 s sleep: `std.tasks.Timeout`/`Cancelled`, not a 5 s wait |

### 2.1 Recorded run

Workflow run `53084284613` (PR head `565797d`; the proofs landed in `fc5996c`, run `53083924698` —
both runs green on all three runners, `blood-ci.yml` unchanged):

| Runner | Compiler | Test verdict |
| --- | --- | --- |
| `ubuntu-latest` | `blood 0.0.30 (#b47e811c, store vintage #0a10e4f8)` | `picked=592 executed=592 passed=592 failed=0 skipped=0 refused=0` |
| `windows-latest` | `blood 0.0.30 (#29ac5249, store vintage #0a10e4f8)` | `picked=592 executed=592 passed=592 failed=0 skipped=0 refused=0` |
| `macos-latest` | `blood 0.0.30 (#76630ce8, store vintage #0a10e4f8)` | `picked=592 executed=592 passed=592 failed=0 skipped=0 refused=0` |

Before this phase the workspace ran 582 tests; the ten proofs are the delta, and `executed` equals
`picked` on every platform, so none of them was skipped. `load`, `check`, `lint`, `test`,
`run bloodflow.app.main`, both `run bloodflow.conformance.main` runs (with the determinism diff) and
`build bloodflow.app.main` all passed on all three runners, so adding the member disturbed nothing.

Reproduce:

```sh
cd blood
blood load . && blood check && blood lint && blood test
```

## 3. Capability matrix

Twelve capabilities were in scope. "Verified" means proven on all three platforms by §2.

| # | Capability | Linux | Windows | macOS | Classification | Basis |
| - | --- | --- | --- | --- | --- | --- |
| 1 | TCP socket create + communicate | ✅ | ✅ | ✅ | **Verified** | Proof 1: `std.sys.Net` (`Net.Live`), `std.os.Fd` |
| 2 | DNS resolution | ✅ | ✅ | ✅ | **Verified** | Proof 4: `std.sys.Dns.resolve` (`Dns.Live`, `getaddrinfo`) |
| 3 | HTTP request/response | — | — | — | **Partially supported** | `pkg/http` `Client` exists in the pinned tree (§4.1); never adopted or run here |
| 4 | TLS / HTTPS | — | — | — | **Partially supported** | `pkg/tls` + `tls.awslc` exist; vendor-labelled *early pre-alpha, unaudited*; never run here (§4.2) |
| 5 | Byte buffers / binary | ✅ | ✅ | ✅ | **Verified** | Proofs 2, 5, 6: `std.bytes.Bytes`, `std.bytes.of_str`, `Vec<u8>`, byte-slice writes |
| 6 | Streaming bodies + chunk processing | ✅ | ✅ | ✅ | **Verified** | Proof 2: `recv_upto(fd, mut into, max)` with caller-owned accumulation |
| 7 | Filesystem create/write/read/finalize | ✅ | ✅ | ✅ | **Verified** | Proofs 5, 6: `SystemFs` atomic publish, streamed part file, rename |
| 8 | Cross-platform paths | ✅ | ✅ | ✅ | **Verified** | Proofs 7, 8: `std.path` `PathFlavor`, `join_in`, `normalize_in`, `host_flavor`, host temp dir |
| 9 | Cancellation / interruption | ✅ | ✅ | ✅ | **Verified** | Proof 10 (`with_timeout` deadline) + proof 3 (would-block seam) |
| 10 | Concurrency / async | ✅ | ✅ | ✅ | **Verified** | Proof 9: `std.tasks` `PoolTasks`, `scope`/`fork`/`Task.join` |
| 11 | FFI | — | — | — | **Partially supported** | `std`'s own `extern service` bindings ran on all three platforms (proofs 1, 5–8); a *package-local* `ffi` block was not attempted |
| 12 | Linux + Windows + macOS compatibility | ✅ | ✅ | ✅ | **Verified** | The identical suite is green on all three runners in one run |

Two clarifications that matter for planning:

- **"Async" does not mean futures.** Blood has no `async`/`await`, no event loop object and no
  promise type. Its concurrency model is *OS threads* (`std.tasks.PoolTasks`, `fork`/`join`,
  `par_map`) plus a *readiness poller* (`std.sys.Poll`: `open`/`register`/`wait(timeout_ns)`/`close`,
  backed by epoll on Linux, kqueue on macOS and IOCP on Windows) and cooperative cancellation
  (`CancelToken`, `with_timeout`, scope-bound cancellation). An engine built on these primitives is
  thread-per-wait plus a poller, and that is what the verified capabilities support.
- **FFI is not needed for the engine's host access.** Everything above reaches the OS through `std`,
  whose own bindings are `extern service`s into libc/Winsock (`std.os.Libc`, `std.sys.Net.Live`,
  `std.sys.SystemFs`). Those bindings executed on all three platforms, so the FFI machinery is
  demonstrably sound; a package-local `ffi` block additionally needs `allow_ffi` (and a `Grant` when
  fetched) and buys nothing here.

## 4. The two partial capabilities in detail

### 4.1 `pkg/http` — a real client exists, and this repository has not adopted it

Read at tag `v0.0.30` (source-level evidence only; never compiled or run here):

- `pkg/http/package.blood`: `caps: [.Clock, .Fs, .Net, .Process, .Random, .Scheduler]`, deps
  `html`, `schedule`, `tls`, `tls.io`; its manifest header states *"Blood's cryptography and TLS are
  EARLY PRE-ALPHA and UNAUDITED. Do not use them in production."*
- `http.Client` is a `shareable` service with `get/post/put/patch/delete/head/execute`,
  `open(req) -> OpenedResponse` for streaming bodies (`read_body`/`close_body`) and
  `execute_all(reqs, max_in_flight)`. `Client.Live` needs
  `std.sys.{Net, Clock, Poll, Random, TlsRoots}`, `http.HostLookup` and `tls.Tls`; `Client.Stub`
  exists for tests. Wrapper layers `Redirects`, `Retry`, `Decompress`, `Cookies`, `BaseUrl`,
  `Bearer` sit on top, and `http.DnsLookup`/`LiteralLookup`/`HostLookup.Cached(ttl)` cover resolution.
- HTTP/2, H/3 and the server side live in `pkg/http/h2`, `pkg/http/h3` and `pkg/http/server`.

Why it is not "verified" here: it is a *fetched* package, and this workspace has no fetched
dependency and no `package.lock` today. Adopting it means adding `deps` + `caps` + `Grant`s,
locking and fetching packages in CI (a new, network-dependent CI input), and inheriting a dependency
whose TLS half the vendor itself calls pre-alpha. Phase 2.31 was not authorised to add dependencies,
so the honest classification is *partially supported*: the mechanism exists, our code does not use it.

### 4.2 TLS/HTTPS — mechanism present, no audited backend

- `pkg/tls`: TLS 1.3 (RFC 8446) + X.509 path validation (RFC 5280), **sans-I/O, pure Blood**, header
  *"EARLY PRE-ALPHA and UNAUDITED. Do not use in production."* `caps: [.Fs]` only because
  `TrustStore.system()` requests `std.sys.TlsRoots`.
- `pkg/http/tls`: a pure-Blood `http.tls.Live` bridge onto `pkg/tls/io`, zero FFI — the least invasive
  route to HTTPS if the pure-Blood stack is accepted as-is.
- `pkg/tls/awslc`: AWS-LC backend over a C11 memory-BIO shim and pinned static archives from
  `anomalyco/awslc` (`v5.19.0-1`). Consumers must opt in with
  `Dep { name: "tls.awslc", allow_ffi: true, caps: [.Fs, .Random] }` and
  `provide { tls.awslc.Sys, tls.awslc.Live }` at an authorised root. It is statically linked native
  code — Blood does not sandbox it — and it needs a C toolchain on every platform that builds it.
- Trust stores: `std.sys.TlsRoots` (`TlsRoots.Live`) with platform readers
  (`std/sys/pal/win/tls_roots.blood`, `std/sys/darwin_tls_roots.blood`). None of this was exercised.

So HTTPS is *possible* on this toolchain and *unproven*: there is no audited crypto/TLS backend in
0.0.30, and both routes to one carry a vendor "do not use in production" label over some part of the
stack. That is a project decision, not a technical unknown, and it is stated here rather than
discovered halfway through a transport phase.

## 5. Architecture decision

**Recommended: build the transport on the verified `std` primitives (native Blood), and treat TLS as a
separate, explicitly-gated decision. Do not adopt `pkg/http` as the engine's transport yet.**

| Option | What it costs | What it buys | Verdict |
| --- | --- | --- | --- |
| **A. In-repo HTTP over `std`** (`Net` + `Dns` + `Poll` + `tasks` + `SystemFs`) | We own HTTP/1.1: request serialisation, status/header parsing, chunked decoding, `Content-Length` framing, one request per connection at first | Only verified capabilities; no fetched dependency; no unaudited crypto for plaintext HTTP; the existing `bloodflow.transport`/`bloodflow.storage` contracts stay the seam | **Recommended for the first real transfer** |
| **B. Adopt `pkg/http`** (`http.Client`) and implement `bloodflow.transport.HttpTransport` over it | Four fetched deps (`html`, `schedule`, `tls`, `tls.io`) + `package.lock` + `Grant` wiring + network fetch in CI; unaudited TLS half; vendor churn across toolchain bumps | h1 and h2, redirects, retry, decompression, cookies, pooling, `max_in_flight` for free | Re-evaluate after a TLS decision; not now |
| **C. FFI to a platform stack** (SChannel / Secure Transport / OpenSSL) | A C dependency and `allow_ffi` on all three platforms; unaudited by this project | Mature TLS | Rejected: strictly more risk than B's TLS half, with no capability A lacks |

Trade-offs and platform constraints accepted by option A:

- **Blocking I/O needs a thread.** `std.sys.Net` operations are blocking; a deadline needs either
  `connect(addr, timeout)` (verified to exist), a non-blocking descriptor plus `Poll.wait`, or a
  `PoolTasks` worker per connection. The engine's first cut should use one connection per worker
  thread, not a hand-rolled reactor: `Poll` is available but unproven here (see §6).
- **Windows** routes sockets through Winsock2 (`std/sys/pal/win/net.blood`): `SO_REUSEPORT` does not
  exist there (`ENOPROTOOPT`), `Poll.Live` is IOCP-based, and paths use drive letters, `\` and
  `\\?\` verbatim prefixes — all handled by `std.path` (proof 7).
- **macOS** is kqueue-backed; the CI runner is arm64 only, so x86_64 macOS is *untested* rather than
  supported.
- **Linux** is epoll-backed with optional io_uring paths that `std.sys.Caps` probes at runtime
  (`Yes`/`No`/`Denied`) instead of assuming a kernel version; a container's seccomp policy shows up as
  `Denied` and falls back cleanly.
- **Determinism constraint.** `bloodflow.app` and `bloodflow.conformance` must keep printing identical bytes
  (the workflow diffs two runs). Real networking must therefore arrive in a *separate* member with its
  own opt-in entry point, never wired into those two programs.

## 6. Blockers for real HTTP/HTTPS

Ordered by what actually blocks what. Nothing below was worked around or simulated in this phase.

| # | Blocker | Consequence | Evidence |
| - | --- | --- | --- |
| B1 | No HTTP in `std`; `pkg/http` is a fetched package with four deps | HTTP means either writing it (option A) or adopting a dependency chain this workspace does not have | §4.1 |
| B2 | No audited TLS backend; `pkg/tls`/`pkg/http/tls` are vendor-labelled *pre-alpha, unaudited*, and `tls.awslc` is statically linked C | HTTPS cannot be called production-ready on 0.0.30, whichever route is taken | §4.2 |
| B3 | No `package.lock`, no fetched dependency, no fetch step in CI | Adopting `pkg/*` changes the CI's inputs (network fetch + pinning) and must be a deliberate, separate change | `.github/workflows/blood-ci.yml`, `blood/workspace.blood` |
| B4 | Trust-store readers (`std.sys.TlsRoots.Live`, Win/Darwin readers) never exercised | Certificate validation on Windows/macOS is an unknown, not a capability | §4.2 |
| B5 | Cancelling an *in-flight* socket read via `CancelToken` was not proven (only deadline-over-sleep and the would-block seam) | A "cancel pauses the byte stream instantly" claim is not yet backed | §2 proofs 3, 10 |
| B6 | `std.sys.Poll` readiness was not proven directly (no proof constructs a poller) | The reactor option stays unproven; the thread-per-connection option avoids it | §3 |
| B7 | Durability variants (`std.os.SyncMode`, `Fs.sync`, `Fs.write_durable`) were not pinned down | Only `Fs.write`'s built-in durable path is proven; explicit `fsync` control is not | §2 proof 5 |
| B8 | HTTP/2, ALPN, redirects, auth, cookies, proxies and connection pooling are outside this phase's scope | Not audited at all; no claim made | phase scope |

## 7. Recommended implementation sequence

Each step uses only capabilities marked **Verified** above, and each ends at a stop point:

1. **Plaintext HTTP/1.1 GET over `std`, in a new member.** `Dns.Live` → `Net.listen`-free client
   `Net.connect(addr, timeout)` → `send` request bytes → `recv_upto` loop into a `Bytes` buffer →
   parse status/headers/`Content-Length` → feed the existing `BodyStream`/`StorageSink` contracts.
   No new host capability, no dependency, no TLS.
2. **Storage finalize through the verified path.** `.part` file via `Fs.open`/`write_all`, `Fs.close`,
   then `rename` into place (proof 6), with the in-memory sink still the default in the existing
   pipeline so Phase 2.30 is untouched.
3. **Deadlines and cancellation.** `connect` timeout, per-read `Poll.wait` or worker-thread timeout,
   `with_timeout` budgets and a scope `CancelToken`; add the missing proofs from B5/B6 *first*, then
   build on them.
4. **Chunked transfer-encoding** (`Transfer-Encoding: chunked`) as pure logic over `recv_upto` — no new
   capability, so it can be unit-tested without a socket.
5. **TLS decision gate.** Audit one backend end-to-end (pure-Blood `pkg/tls` via `pkg/http/tls`, or
   `tls.awslc` with `allow_ffi`) with the same three-platform proof discipline, in its own phase, with
   the dependency and CI changes reviewed on their own. HTTPS starts only after that gate passes.
6. **HTTP/2, pooling and the wrapper features** (`pkg/http` option B) only if the product needs them;
   revisit once TLS is settled.

## 8. Unresolved limitations of this audit

- **`Poll` itself is unproven** (B6). The would-block proof shows the *seam* a poller waits on; it does
  not show that `Poll.Live` returns the right events on all three backends.
- **Explicit durability is unproven** (B7). `Fs.write` publishes durably (its own temp+`fsync`+rename
  path ran), but `Fs.sync` with an explicit `std.os.SyncMode` and `Fs.write_durable` were not pinned.
- **In-flight cancellation is unproven** (B5).
- **No proof of `par_map`/`par_for`, `std.sync.{Channel, Mutex, Shared, Atomic}`** — not needed for the
  first transfer, so not padded in.
- **TLS, HTTP, HTTP/2 and the `pkg/*` tree were never compiled** — their rows are source-level
  reasoning about the pinned release, and are labelled as such.
- **Platform coverage is the hosted runners only**: Linux x86_64, Windows x86_64, macOS arm64.
  macOS x86_64 and Linux arm64 are untested, not supported.
- **Desktop UI, mobile and WASM are out of scope**, and `std.sys.Net` fails `ENOSYS` on WASM by design.

## 9. Language constraints discovered while writing the proofs

Useful for whoever writes the first transport, because each cost a round of CI:

1. **A failure must be handled at the call site.** Calling a `fails { … }` function without `?`,
   `try`/`catch` or `??` is rejected at check time (`unhandled_failure`), even inside a test body —
   inside a `test` block `?` is enough, because it fails that test with the error.
2. **A linear `std.os.Fd` must be consumed on every exit path.** A `?` between `open` and `close`
   leaves a path where the descriptor is unconsumed (`linear_not_consumed`); the fix is
   `errdefer std.sys.Fs.close_quiet(move fd)` around the work, then one fallible `close(move fd)?`.
3. **`provide { std.sys.Net.Live }`-style blocks are enough for tests** — a proof does not need the
   umbrella `std.sys.Host` layer, and providing the narrow layer keeps the evidence attributable to one
   capability.
4. **Doc-commented proofs are cheap**: the whole member is ten tests, one helper and two manifests, and
   it added no measurable time to the matrix.

## 10. Files changed

| File | Change |
| --- | --- |
| `blood/bloodflow/audit/package.blood` | new: `bloodflow.audit`, `caps`/`test_caps` = `.Clock, .Env, .Fs, .Net, .Scheduler`, no deps, no product code |
| `blood/bloodflow/audit/src/network_tests.blood` | new: proofs 1–4 (TCP, chunked reads, would-block, DNS) |
| `blood/bloodflow/audit/src/storage_tests.blood` | new: proofs 5–8 (durable publish, part-file finalize, path flavors, temp dir) |
| `blood/bloodflow/audit/src/scheduling_tests.blood` | new: proofs 9–10 (pool fork/join, deadline cancellation) |
| `blood/workspace.blood` | `bloodflow/audit` registered as the eleventh member, with a one-line responsibility |
| `blood/docs/blood-capability-audit.md` | this report |
| `blood/docs/README.md` | index entry for this report |

No existing phase was edited: `bloodflow.pipeline` and its 23 tests, the contracts in `bloodflow.{core,http,
transport,storage,session,engine,app,conformance}`, the workflow and the pinned toolchain are exactly
as they landed. Nothing in this phase is wired into `bloodflow.app` or `bloodflow.conformance`, and no Rust
file was touched.
