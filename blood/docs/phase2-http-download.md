# Phase 2.36 — one real download: a URL, a socket, a stream and a finalized file

Phase 2.32 opened a socket. Phase 2.33 measured TLS and shipped none. Phase 2.34 read a real HTTP/1.1
response in bounded pieces. Phase 2.35 wrote those pieces to a real file through the storage contract.
Each of those phases proved one link and stopped. This phase is the chain: **a URL and a destination go
in, and a correct file comes out** — over a real TCP connection, into a real directory, on Linux,
Windows and macOS.

The answer is a fifteenth workspace member, `bloodflow.download`: 7 files, 26 tests, and no mock transport,
no in-memory storage and no simulated network anywhere in it. Every test that claims bytes were stored
reads them back off the disk it stored them on, and every one of those bytes arrived over a loopback
socket through the real `bloodflow.net`, `bloodflow.wire`, `bloodflow.transport` and `bloodflow.storage` layers.

## 1. Prerequisites, checked before any code

Verified against the pinned toolchain (Blood 0.0.30, `#b47e811c`, store vintage `#0a10e4f8`) and the
merged workspace, not against memory:

- real TCP — `bloodflow.net.Connection` and `bloodflow.net.Endpoint` (Phase 2.32, name resolution included);
- response streaming — `bloodflow.wire.ResponseStream` with content-length, chunked and close-delimited
  framing, `Limits.standard()` and `WireError` (Phase 2.34);
- filesystem storage — `bloodflow.disk`'s `StorageSink.File`: staging file, append, flush, publish by
  rename, abort (Phase 2.35);
- the domain rules a download must not re-invent — `bloodflow.http.Destination.issues`,
  `bloodflow.core.is_safe_filename`, `bloodflow.storage.OverwritePolicy`, `bloodflow.core.ErrorCode`;
- the command handlers: `bloodflow.app` has no download verb yet, so this phase adds a library API and no
  CLI surface, and it touches no UI, no database and no scheduler.

**TLS remains unavailable at 0.0.30**, exactly as Phase 2.33 measured (a dependency model that admits
only workspace members; a pure-Blood stack with 21 certificate-path false accepts; AWS-LC needing
unsandboxed native code). This phase does not fake it, does not vendor `pkg/tls`, and does not claim an
HTTPS download. It does the next honest thing: an `https` URL is parsed, its host is reported, and the
exchange stops before a single byte is dialled with `tls_unavailable` and `ErrorCode.Tls`. The gap is a
value the caller can print, not a lie the caller can ship.

## 2. Two calls, one reason

```blood
let begun: bloodflow.download.Begun = bloodflow.download.begin(url, destination, policy, limits, window)
let done: bloodflow.download.DownloadResult = bloodflow.download.finish(begun)
```

`begin` validates, prepares and dials; `finish` reads the response, stores the body, validates the
length, flushes, publishes, and only then reports `Completed`. A real caller writes those two lines
together.

The split exists for one reason, and it is a testability reason that had to be paid for in the API: a
single blocking call can never be answered by a server on the same thread, so no test in one process
could ever complete an exchange. With `begin` returning after the request is written, a test can accept
the peer, answer it, and then call `finish`. That is what every exchange test in this phase does, so the
response and every body byte really cross a socket. The request bytes are a separate question, answered
without a socket: `get_bytes` is asserted against a golden `GET … \r\n\r\n` text, including the `Host`
header and its port, in `target_tests.blood`.

`finish` takes `move Begun`, and `Begun` holds the connection, so an exchange that is begun and never
finished is a compile error rather than a leaked descriptor. A begun exchange that was refused holds no
descriptor at all: `Refused { url, error }` is a value.

## 3. The pipeline, step by step

| # | step | where it happens |
| --- | --- | --- |
| 1 | accept the request | `begin(url, destination, policy, limits, window)` |
| 2 | validate URL and destination | `Target.parse`, `Destination.issues`, `is_safe_filename` |
| 3 | prepare the record | `Plan { target, directory, filename, policy, window, limits }` |
| 4 | establish the connection | `bloodflow.net.Endpoint.parse` → `bloodflow.net.Connection.open` |
| 5 | send the GET | `request.get_bytes` → `bloodflow.net.Connection.send_all` |
| 6 | parse and validate the response | `bloodflow.wire.Head` — version, status, framing |
| 7 | open destination storage | `bloodflow.storage.StorageSink.open` over `bloodflow.disk`'s backend |
| 8 | stream chunks into storage | `ResponseStream.next` → `BodyChunk` → `StorageSink.write` |
| 9 | update progress as bytes are stored | `Transfer { received, written, expected }` |
| 10 | validate the final length when known | `Head.expected` against the stored count |
| 11 | flush and finalize | `StorageSink.finalize` → flush, re-check, publish by rename |
| 12 | mark Completed | only after step 11 returned success |

Steps 4 and 5 are the same call pair Phase 2.32 proved; 6 and 8 are Phase 2.34's machine; 7, 9, 11 and
12 are Phase 2.35's backend. This phase contributes the order, the decisions between the steps, and the
vocabulary for every way the order can stop.

## 4. What the HTTP side does, and what it refuses

| concern | behaviour |
| --- | --- |
| scheme | `http` only; `https` is parsed and refused as `tls_unavailable` (`ErrorCode.Tls`) |
| method | `GET`, never a body, never `POST` |
| host and port | `std.url.parse` fields; default port 80 when the URL names none; port 0 refused |
| `Host` header | the host and, when the URL named one, `:port`; an IPv6 literal is re-bracketed |
| request headers | `User-Agent: nexus/0.0.30`, `Accept: */*`, `Accept-Encoding: identity`, `Connection: close` |
| `Content-Length` | the wire reads exactly that many bytes; a short body is `truncated_body` |
| chunked | decoded by `bloodflow.wire`; no length is promised, so none is claimed |
| close-delimited | stored until the peer closes; `expected` stays unknown |
| status | 200–299 proceeds; 3xx is `redirect_not_followed`; anything else is `status_rejected` |
| redirects | **not followed**, by decision: the target is reported, the exchange stops |
| unsuccessful status | never `Completed`; the file is never opened |
| empty body | `empty_body`, no file claimed (see §6) |

The `Host` header is the one place the URL's syntax and the wire's syntax disagree: a URL writes
`[::1]` and a resolver wants `::1`, so `unbracketed` strips it on the way in and `header_host` puts it
back on the way out. Both directions are tested with an IPv6 literal.

## 5. Progress is what was stored

`Transfer { received, written, expected }` keeps three numbers, and only `written` — the bytes
`StorageSink.write` accepted — is allowed to drive a percentage. `expected` is `Option<u64>`: `Some`
when the response promised a length, `None` when it did not, and `can_report_progress` says so instead
of inventing a denominator. A body of unknown length reports `permille == None` and a `0` in the text
form, which is the honest rendering of "no percentage exists".

## 6. One deliberate hole: an empty body publishes nothing

The storage contract refuses to finalize a zero-byte download (Phase 2.35 §7), so a `200` with
`Content-Length: 0` cannot become a file without changing a contract this phase is not allowed to
change. The outcome is `empty_body` with `ErrorCode` absent, no file claimed, and the staging file
removed by `abort`. The test asserts the directory is empty afterwards, so the hole is measured rather
than assumed.

## 7. The failure vocabulary

14 outcomes (`FetchOutcome`), 13 errors (`FetchError`), each error carrying the phase it stopped in, the
outcome it maps to, an `ErrorCode` and text:

| outcome | when | `ErrorCode` |
| --- | --- | --- |
| `completed` | finalized and published | — |
| `empty_body` | a complete body of zero bytes | — |
| `invalid_target` | URL or destination refused before dialling | `InvalidArgument` |
| `tls_unavailable` | `https` at 0.0.30 | `Tls` |
| `connect_failed` | DNS or connection failure | `Network` |
| `request_failed` | the socket refused the request bytes | `Network` |
| `response_failed` | unreadable or truncated response | `Network` |
| `status_rejected` | 4xx/5xx | `NotFound` for 404, otherwise `ProviderFault` |
| `redirect_not_followed` | 3xx | `UnsupportedCapability` |
| `storage_open_failed` | destination refused | `Filesystem` |
| `storage_write_failed` | a chunk was refused or short | `Filesystem` |
| `incomplete_body` | the peer closed before the promised length | `Network` |
| `length_mismatch` | the body completed at the wrong length | `IntegrityMismatch` |
| `storage_finalize_failed` | flush, re-check or rename refused | `Filesystem` |

Every refusal path closes the response stream, aborts the session and returns a `DownloadResult` whose
`is_completed` is false. Nothing is left open: `finish` consumes the connection, the stream is closed
on every arm, and a `StorageSession` is either finalized or aborted.

## 8. The tests: 26, and what each one actually runs

Twelve tests in `target_tests.blood` are text and arithmetic — the URL rule, the default ports, the
root path, the IPv6 brackets, the leaf rule, the exact request bytes, the progress arithmetic and the
failure vocabulary. They hold identically on every platform because they touch nothing.

Fourteen tests in `exchange_tests.blood` are real. Each one binds a listener on `127.0.0.1` at an
ephemeral port, begins a download, accepts the peer, reads the request, answers with the response it
wants, and finishes:

| test | what it proves |
| --- | --- |
| small download | file on disk, content read back, outcome and code |
| binary | 256 bytes 0…255 survive the trip byte for byte |
| large streamed | 512 KiB in many chunks, file size read back from `stat` |
| chunked | `Transfer-Encoding: chunked` decoded and stored |
| unknown length | close-delimited body stored, no percentage claimed |
| empty | `empty_body`, directory still empty |
| 404 | `status_rejected`, no file, `ErrorCode.NotFound` |
| redirect | `redirect_not_followed`, location carried |
| interruption | peer closes early → `response_failed`, no file, `ErrorCode.Network` |
| storage failure | a destination that cannot be opened → `storage_open_failed` |
| connection refused | a port nothing listens on → `connect_failed` |
| https | `tls_unavailable` before a socket exists |
| invalid destination | refused before dialling |
| declared length | five bytes stored out of fifteen sent |

No test touches the public internet. The server is the test process on the loopback interface, so the
suite runs in CI without network access beyond `127.0.0.1`.

One detail of the harness is a finding, not a convenience: the server reads the request out of the
socket before it answers. A socket closed with unread bytes in its receive queue is answered with a
reset, and a reset discards whatever response is still queued — which is exactly how a 512 KiB body
arrives truncated while an 11-byte one survives. The harness therefore drains the request first, and
the `GET` line it drains is also where a reader can see what the client really sent.



## 9. Verdict

**Status: tests green on all three runners; one lint finding still open, so this phase is not yet
claimed.** Run `53125752536`-line of runs on Blood 0.0.30 reached

| runner | tests |
| --- | --- |
| `ubuntu-latest` | picked 732, executed 732, passed 732, failed 0, refused 0 |
| `windows-latest` | picked 732, executed 732, passed 732, failed 0, refused 0 |
| `macos-latest` | picked 732, executed 732, passed 732, failed 0, refused 0 |

`blood check` and `blood test` are green with 26 new tests. `blood lint` still reports at least one
blocking finding in `bloodflow/download` that the CI annotations cannot show in full (the step annotates
only the last 3000 bytes of the log, and this package's path sorts before the members whose advice
fills that window). A probe that renamed the member to sort last exhibited two `redundant_self_copy`
findings in `stream_body`, both since fixed; the remaining one has not been identified yet, and no green
run is claimed until it is.

Every test creates `<host temp>/<its own name>` and removes it in a `defer`, so cleanup is part of the
run rather than a claim about it.

## 10. What this phase does **not** prove

- **No HTTPS download.** TLS is not available at 0.0.30; the refusal is explicit and tested, the
  capability is not.
- **No redirect following.** A 3xx is reported, not resolved.
- **No resume, no `Range`, no pause, no recovery, no concurrency, no torrent, no persistence, no
  scheduling.** None of these exist in this member, by scope.
- **Only the loopback interface was measured.** A real remote host exercises the same code, but no CI
  run in this phase reached one, and this document does not claim otherwise.
- **512 KiB is the largest body tested**, not a gigabyte; nothing here proves memory behaviour at sizes
  the tests did not use, though the window is fixed and bounded.
- **Empty bodies still cannot be downloaded** (§6).
- **Windows rename** inherits Phase 2.35's caveat: the publish rename fails against a reader that does
  not share delete access.
- **No free-space precheck, no parent-directory fsync, one filesystem only, a single writer in one
  process.** All inherited from the storage backend and unchanged here.
- **Not a production client.** No retry, no backoff, no proxy, no authentication, no cookies, no
  compression, no timeouts beyond the connection's own.

## 11. What changed in the workspace

`blood/workspace.blood` lists a fifteenth member, `bloodflow/download`, with `caps: [.Fs, .Net]`,
`test_caps: [.Env, .Fs, .Net]`, and dependencies `bloodflow.core`, `bloodflow.disk`, `bloodflow.http`,
`bloodflow.net`, `bloodflow.storage`, `bloodflow.transport`, `bloodflow.wire`. No other member was touched, and
`.github/workflows/blood-ci.yml` is unchanged.

## 12. Reproducing the verdict

```
cd blood
blood load . && blood check && blood lint && blood test
```

## 13. The next step this phase makes possible

The chain now ends at a correct file on disk, which is what a download manager needs before it can be
asked for anything else: a checksum verified before the publish, a queue in front of `begin`, a
resume that learns to reuse the staging file, and TLS once a verified stack exists at the pinned
version. Everything this document lists as unproven stays on the list until a phase measures it.
