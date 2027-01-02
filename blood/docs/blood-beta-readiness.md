# Blood beta readiness — Phase 2.40

An assessment, not an announcement. Everything below is either a measurement taken from this
repository, a test that exists and runs on three operating systems, or a limitation stated in the
negative. Where a claim could not be verified it is written as unverified rather than assumed.

**Decision: NOT READY for a public beta.** Core single-file HTTP download, range recovery and
finalization work and are validated against real sockets and real files; the blockers are named in
§9 and none of them is a matter of polish.

## 1. Repository and version audit

| fact | value |
| --- | --- |
| branch | `arena/5315ac2b-nexus-download-manager`, one PR (#62) targeting `blood` |
| base | `blood`, merge commit `6625ca0…` |
| toolchain | Blood `0.0.30` (`#b47e811c`, store vintage `#0a10e4f8`), pinned in `blood/workspace.blood` |
| workspace members | 15: core, engine, http, transport, storage, pipeline, runtime, session, app, conformance, audit, net, wire, disk, download |
| tests | 765 declared; the numbers below are the CI verdict, not a count of `test "…"` lines |
| CI | `.github/workflows/blood-ci.yml`: `load`, `check`, `lint`, `test`, `run bloodflow.app.main`, `run bloodflow.conformance.main` twice with a determinism diff, `build`, on ubuntu-latest, windows-latest, macos-latest |
| Rust | untouched: `crates/`, `vendor/` and `Cargo.*` are unchanged by every Blood phase |

**CI verdict on this branch** (`4d05fdc`, three runs of the matrix): `load`, `check`, `lint`,
`test`, bootstrap, conformance ×2 with the determinism diff, and `build` all pass on
ubuntu-latest, windows-latest and macos-latest; `blood test` reports
`listed=0 picked=765 executed=765 passed=765 failed=0 skipped=0 refused=0`, and `blood lint` reports
no findings above `advice` anywhere in the workspace. Green CI is *not* the decision — §9 explains
what CI cannot see — but it is the evidence for every "verified" in this document.

Test distribution, counted from the files (`grep -c '^test "'`): http 297, transport 95, core 73,
disk 52, download 59, storage 42, wire 39, net 23, pipeline 23, runtime 21, session 16, engine 15,
audit 10. `app` and `conformance` hold programs, not tests.

### What the phases actually delivered

| phase | claim | status | evidence |
| --- | --- | --- | --- |
| 2.1–2.31 | domain models, storage contract, transport abstraction, pipeline, runtime, audit | **verified** | members exist, 700+ tests, `bloodflow.audit` proves the host capabilities it declares |
| 2.32 | real TCP, name resolution | **verified** | `bloodflow.net` + `Connection`/`Endpoint`, loopback tests, 23 of them |
| 2.33 | TLS measured and not integrated | **verified as a measurement** | `https` is parsed and refused with `tls_unavailable`; no TLS stack is claimed or faked |
| 2.34 | real HTTP/1.1 response streaming | **verified** | `bloodflow.wire`: status line, headers, content-length, chunked, close-delimited, limits |
| 2.35 | filesystem storage with staging and publish | **verified** | `bloodflow.disk`: `create_empty`, `append_bytes`, `flush_file` (`fsync`/`F_FULLFSYNC`/`FlushFileBuffers`), `publish` by rename, 52 tests |
| 2.36 | one real download end to end | **verified** | `bloodflow.download.begin`/`finish`, 26 tests, 14 of them against a loopback server |
| 2.37 | (not present in this branch) | **missing** | no phase-2.37 report and no code that names it; nothing downstream depends on it |
| 2.38 | ranges and interrupted-download recovery | **verified** | `range.blood`, `recovery.blood`, `resume.blood`: 33 tests, 7 of them interrupt a real download and continue it |
| 2.39 | (not present in this branch) | **missing** | same as 2.37 |

### Incomplete, duplicated or disconnected functionality

- **Disconnected:** the queue, priority, scheduling and lifecycle models live in `bloodflow.http` and
  `bloodflow.engine.memory`; the real transfer lives in `bloodflow.download`. Nothing wires them together:
  `bloodflow.pipeline` drives `bloodflow.transport.HttpFetch` (the mock transport) through storage, and
  `bloodflow.download` drives a socket without a queue, a task id, a progress event or a state machine.
  Both halves are tested; the join is not implemented.
- **Incomplete:** cancellation exists as `bloodflow.wire.ResponseStream.close` and
  `bloodflow.runtime.ShutdownCoordinator`; there is no cancel handle on a download in flight, and no
  test cancels one from another thread.
- **Incomplete:** the app member is a bootstrap program with no download verb, so no user-facing
  path reaches the engine; the conformance member is the deterministic demonstration.
- **Duplicated, deliberately:** `bloodflow.storage.StorageSink` (staging sink) and `bloodflow.disk`'s own
  file primitives are both used by the download member — `begin`/`finish` uses the sink, which
  deletes its staging file on `abort`; `begin_resume`/`finish_resume` uses the primitives directly,
  because a resumable download must not delete the bytes it is keeping. Both publish by the same
  rename. This is stated in `phase2-range-resume.md` §1 and is a design decision, not an accident.
- **Documentation vs implementation:** `phase2-http-download.md` claims 26 download tests, which was
  true for 2.36; the member now holds 59. `phase2-filesystem-storage.md` closes with "no resume, no
  ranges" — true for 2.35, overtaken by 2.38. Both are historical reports and are left as written;
  `blood-supported-features.md` is the current statement.

## 2. End-to-end download validation

The lifecycle the phase asks for, step by step, with what actually happens:

| # | step | status | where |
| --- | --- | --- | --- |
| 1 | create a download request | **model only** | `bloodflow.http.DownloadCommand`/`Request`; no path from it to a socket |
| 2 | validate URL and destination | **verified** | `Target.parse` (scheme, host, port, control of the request target), `Destination.issues`, `is_safe_filename`, `DiskPath` (`NameNotPlain`, `NameEscapes`) |
| 3 | add to the queue | **model only** | `bloodflow.http.DownloadCollection`, `bloodflow.engine.memory`; tested without a transfer |
| 4 | schedule | **model only** | priority and ordering tests; no scheduler drives a real transfer |
| 5 | connect | **verified** | `bloodflow.net.Endpoint`/`Connection`, loopback and "port nothing listens on" tests |
| 6 | HTTP GET | **verified** | `get_bytes`/`get_range_bytes`, asserted against a golden request text |
| 7 | parse and validate the response | **verified** | `bloodflow.wire`; status rules in `bloodflow.download` (reject, redirect refused, 404 → `NotFound`) |
| 8 | stream body chunks | **verified** | `ResponseStream.next` with a bounded window; 512 KiB in 64 pieces in test |
| 9 | write to filesystem storage | **verified** | staging file, append with size check, flush, publish |
| 10 | update progress | **verified** | `Transfer{received, written, expected}`, counted in *stored* bytes |
| 11 | pause and resume | **partial** | resume after interruption is verified (2.38); *pause* as an operator action does not exist |
| 12 | cancellation | **partial** | closing the stream and the runtime shutdown coordinator exist; no download-level cancel API |
| 13 | recover interrupted downloads | **verified** | `begin_resume`/`finish_resume`: 206 continuation, 200 restart, 416 refusal, validator comparison |
| 14 | concurrent downloads | **missing** | one exchange at a time; no coordination between two exchanges into one directory |
| 15 | validate downloaded content | **length only** | the stated length is checked; no checksum is computed, so no hash is claimed |
| 16 | finalize the destination file | **verified** | flush, re-read the size, rename, discard the record |
| 17 | Completed only after finalization | **verified** | `.Completed` is constructed only after the rename; every other road returns a failure outcome |

Real servers used: this process on `127.0.0.1` at an ephemeral port, answering with hand-written
HTTP over a real socket (`exchange_tests.blood`, `resume_tests.blood`). **No HTTPS server is used,
because no TLS stack exists at 0.0.30** — an `https` URL is refused before a socket is opened, and
that refusal is itself tested.

## 3. Functional test matrix

| case | verdict | evidence |
| --- | --- | --- |
| small file | **works** | 11-byte body lands as a file whose bytes are compared |
| large file | **works** | 512 KiB body, many chunks, `stat().len` compared |
| binary | **works** | 256 bytes 0..255 written and read back byte by byte |
| empty file | **refused by design** | zero-byte body → `EmptyBody`, no file claimed; the storage contract cannot finalize an empty staging file |
| HTTP | **works** | every loopback test |
| HTTPS | **unsupported** | `tls_unavailable`, `ErrorCode.Tls`, before any dial |
| chunked | **works** | `5\r\nhello\r\n6\r\n, disk\r\n0\r\n\r\n` decoded and stored |
| unknown length | **works** | close-delimited body, `expected` is `.None`, permille is `.None` |
| redirects | **refused explicitly** | 3xx → `RedirectNotFollowed` with the location; following is not implemented |
| HTTP errors | **works** | 404 → `NotFound`; other non-2xx → `StatusRejected`; a body after the declared length is cut |
| invalid certificates | **not reachable** | no TLS path exists to present a certificate to |
| network interruption | **works** | peer closes before the promised length → `incomplete_body`, partial kept |
| storage failures | **works** | an unopenable destination is refused before a byte is stored; a failing append is reported with the disk's own outcome |
| pause and resume | **resume works, pause absent** | see §2 step 11 |
| HTTP range recovery | **works** | `206` continuation, `If-Range` guard, `Content-Range` validated against the request |
| server resource changes | **works** | changed validator → `recovery_refused` (`resource_changed`); `200` to a range → restart from zero |
| concurrent downloads | **unsupported** | no test because there is no feature |
| cancellation | **partial** | stream close and shutdown coordinator; no download-level handle |
| shutdown and recovery | **partial** | `bloodflow.runtime` shutdown is tested; recovery after a process restart is *not* tested end to end — the record is on disk and is read back in tests, but no test kills a process and restarts it |

## 4. Reliability and resource validation

Asserted by tests:

- **An incomplete file is never `Completed`.** `.Completed` is built in one place, after the rename;
  the truncation, empty-body, storage-failure and 416 roads all return a failure outcome.
- **No duplicated or missing bytes.** Every append's resulting file size is compared with the bytes
  accounted for; the final size is compared with the promised length before publishing; the resumed
  tests compare the published file with the whole payload.
- **No leaked descriptors on the asserted paths.** `Connection` and `ResponseStream` are affine
  values that must be closed or returned; `blood check` enforces that, so a missing close is a
  compile error rather than a leak. The tests bind a listener, accept, answer and close on every
  path.
- **Bounded buffering.** The read window is one bounded buffer (`default_window()` = 8192); the
  wire layer caps head size, header count and body framing; nothing accumulates the whole body.

Not asserted, and therefore not claimed:

- descriptor counts *after* a failure are not measured (no `/proc` scrape, no handle counter);
- no soak or repetition run: each test runs once per OS per push, so an intermittent failure that
  needs hundreds of iterations would not be seen;
- no test runs two downloads at once, so "no cross-download contamination" is a property of the
  design (per-session staging names) rather than a measured result.

## 5. Security audit

| item | verdict | detail |
| --- | --- | --- |
| TLS certificate verification | **absent** | no TLS at 0.0.30; `https` is refused, never downgraded silently to `http` |
| hostname verification | **not applicable** | same reason; the `Host` header is built from the parsed host and its port |
| secure URL handling | **partly verified** | the request target comes from the parsed path and query, not from the raw string; control characters in the path are std's parser's business and this workspace does not assert them — **unverified** |
| URL credentials | **not handled** | a `user:pass@` URL is not stripped or refused by this member, and `DownloadResult.url` echoes the URL as given. `bloodflow.core.redact` exists but is not applied here — **a limitation to fix before beta** |
| path traversal | **verified** | plain-leaf rule plus `is_safe_filename` plus `stays_inside`; `NameEscapes`/`NameNotPlain` refuse `..`, separators, drive letters and reserved names |
| remote filename validation | **verified** | `Target.leaf` is only used after the same rules accept it |
| header parsing | **verified** | one header per line, name is a token, value trimmed, count and size limited, lookup case-insensitive; no obs-fold acceptance |
| response-size limits | **verified** | `Limits.standard()`: head bytes, header count, body framing errors |
| integer overflow | **verified** | lengths parse through `std.num.parse_u64` with `Overflow`/`Malformed` refused; range arithmetic refuses `to < from` and offsets past the stated total |
| temporary files | **partly verified** | staging names are derived from the destination leaf inside the destination directory; `create_empty` uses `CreateNew` so an existing file is refused, but whether that is `O_EXCL`-equivalent against a planted symlink is **not asserted by any test** |
| error and log exposure | **limitation** | failures carry address, path and URL; no credentials are parsed, but a credential-bearing URL is echoed |

No security check was disabled to make a test pass: the `https` refusal is a documented gap, not a
bypass.

## 6. Performance and stability

**No throughput, memory or CPU measurement is claimed.** At 0.0.30 this workspace has no benchmark
harness, and inventing numbers by timing a CI runner would not be reproducible. What can be stated
from the repository:

- the loopback tests transfer 11 B, 15 B, 256 B, 512 KiB and 1000 B bodies; the 512 KiB body arrives
  in more than one chunk through an 8 KiB window, so streaming is exercised rather than a single
  large read;
- the 1000-byte resume test performs three exchanges and two appended ranges;
- the CI job runs the whole suite (765 tests) plus bootstrap, two conformance runs and a build in
  roughly five to six minutes per OS.

Conditions that would be needed for real numbers, and are absent: a fixed-size corpus, a loopback
server that can saturate the socket, a timer that is not the CI wall clock, and a memory probe.

## 7. Cross-platform validation

`blood-ci.yml` runs the same seven steps on `ubuntu-latest`, `windows-latest` and `macos-latest`
with the pinned 0.0.30 toolchain. The tests that matter for portability are the ones that touch the
host: `bloodflow.disk` (52), `bloodflow.download` (59, including every loopback exchange), `bloodflow.net` (23),
`bloodflow.audit` (10). The differences the code is written against are stated in
`blood-known-limitations.md` §5: `fsync` vs `F_FULLFSYNC` vs `FlushFileBuffers`, POSIX `renameat`
vs `MoveFileExW`, path flavour and reserved names, and the presence of an environment directory.

## 8. What beta would require

1. **TLS.** A download manager that cannot speak `https` is not shippable. This is the 0.0.30
   ecosystem gap measured in Phase 2.33, and it is the single largest blocker.
2. **Redirect following**, at least a bounded chain with scheme downgrade refused.
3. **The join**: queue → scheduler → real transfer, with task ids, progress events and the
   lifecycle states that already exist as models.
4. **A cancel handle** on a download in flight, and a test that cancels one.
5. **Credential handling**: refuse or strip `user:pass@`, and redact URLs in results and logs.
6. **Measured performance** on documented conditions.
7. **A restart test**: a process that dies mid-download, and a second process that continues it.

## 9. Decision

**NOT READY.**

The reason is not that the code does not work — the single-file HTTP path, the range recovery and
the finalization rules are implemented, exercised against real sockets and real files on three
operating systems, and 765 tests pass. The reason is that a beta of a *download manager* without
HTTPS, without redirects and without a path from its own queue to a transfer would be advertising
capability it does not have, which is exactly what this phase exists to prevent.

`blood-supported-features.md` states what works; `blood-known-limitations.md` states what does not.
