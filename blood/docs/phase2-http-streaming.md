# Phase 2.34 — a real HTTP/1.1 response, read incrementally from a real socket

Phase 2.34 was asked for real HTTP/1.1 **response** parsing and incremental body streaming on the
verified TCP layer — not a downloader, not a file writer, not a simulation. It shipped as a new
workspace member, `bloodflow.wire`: a total, refusing parser for the head of a response, a bounded
byte-buffer state machine for the three body framings, and a consumer interface (a `service`) that
receives the body in order without ever holding all of it.

The numbers, before the argument: **654 tests executed, 654 passed, 0 failed, 0 refused** on
`ubuntu-latest`, `windows-latest` and `macos-latest`, `load`/`check`/`lint`/`test`/`run`/`build` green
on all three, 39 of those tests new here (§8). The 23 tests of `bloodflow.net` and the 615 that passed
before this phase still pass unchanged; nothing in 2.32's TCP layer was modified, and nothing in
2.33's TLS finding was weakened (§9).

The honest headline is a limit, and it is the same one 2.33 found: **responses are plaintext**. No TLS
exists in this build, so `https://` is out of reach until the blocker in
[`phase2-tls-foundation.md`](phase2-tls-foundation.md) is resolved. What exists is a client that, given
a connection carrying HTTP bytes, parses the head and streams the body correctly under fragmented
reads, and refuses everything else with a named error. §10 lists exactly what this is *not*.

## 1. Prerequisites, checked before any code

- **Branch and base.** `arena/5315ac2b-nexus-download-manager`, branched from `blood` at `dc78b8f`
  (PR #59 merged, 2.33 closed). One branch, one PR, `main` untouched.
- **Toolchain.** `blood/workspace.blood` still pins `toolchain: "0.0.30"`; every runner reports
  `blood 0.0.30`, store vintage `#0a10e4f8`. No 0.0.28/0.0.29 assumption survives in the new code.
- **The layer underneath, read and reused.** `bloodflow.net` (2.32): `Endpoint.parse(host, port)`,
  `linear struct Connection` with `open`, `open_with_timeout`, `send_all`, `recv_some(conn, mut into,
  max_bytes)`, `shutdown_write`, `address`, `close(move conn)`, and the ten-variant `NetError`. The
  streaming layer calls exactly two of those: `recv_some` and `close`. `recv_some` is what makes
  incremental reading possible at all — one call is one `recv`, bounded by the caller's cap, returning
  what arrived rather than what was asked for.
- **The TLS verdict, respected.** 2.33 established that 0.0.30 cannot supply a TLS implementation this
  project may safely integrate: the dependency model admits only workspace members, the pure-Blood
  stack carries 21 known certificate-path false accepts, and the AWS-LC backend needs unsandboxed
  native code and third-party prebuilt archives. 2.34 therefore ships **no** TLS, no `bloodflow.tls`
  member, no HTTPS transport, no placeholder, and does not touch the 2.33 document's conclusions.
- **The audit, consulted rather than repeated.** `blood-capability-audit.md` §4.2 recorded HTTP as
  *partial*: sockets, DNS, chunked reads and deadlines proven; nothing above the byte stream. 2.34 is
  the first phase to put HTTP itself on top of that.
- **APIs from the pinned sources, not from memory.** Every name used here was read out of the
  `v0.0.30` tag tree: `std.bytes` (`Bytes`, `find`, `find_byte`, `view_of`, `view_range`, `consume`,
  `push_bytes`, `eq_ignore_ascii_case`), `std.text` (`split`, `splitn`, `lines`, `trim_matches`,
  `find_sub_in`, `from_utf8_lossy`, `with_capacity`, `push_u64`, the `is_ascii_*` family) and
  `std.sys.Net` (`listen`, `local_port`, `accept`, `send`, `shutdown_write`, `close_quiet`).
- **Three platforms, one workflow.** The existing `.github/workflows/blood-ci.yml` matrix, unchanged in
  shape: `load` → `check` → `lint` → `test` → two provable `run`s → `diff` → `build`, failing closed.

## 2. The head: parsed once, into one bounded buffer

`ResponseStream.open(conn, limits)` reads until the four-byte `\r\n\r\n` terminator has arrived, then
parses. The read loop keeps *every* byte it read: anything past the terminator is the body's first
bytes and is carried into the stream, so a server that writes its head and its body in one `send` loses
nothing (proven by a test).

| Element | Accepted | Refused as |
| --- | --- | --- |
| Status line | `HTTP/1.x SP 3-digit SP reason`, reason may be empty, exactly the two spaces required | `malformed` (`.StatusLine`) |
| Version | `HTTP/1.1`, `HTTP/1.0` | `unsupported_version` |
| Status code | 100–999, exactly three digits | `malformed` (`.StatusLine`) |
| Reason | any valid UTF-8, kept verbatim | — |
| Field line | `name ":" OWS value OWS`; name is RFC 7230 `tchar` plus digits, non-empty | `malformed` (`.HeaderLine`) |
| Field value | visible ASCII, space and tab; no control bytes | `malformed` (`.HeaderLine`) |
| Obsolete line folding | — | `malformed` (`.HeaderLine`) |
| Head encoding | valid UTF-8 | `malformed` (`.Head`) |
| Terminator | `\r\n\r\n`, every line `\r\n` | `malformed` (`.Head`) / `truncated_head` if the peer closes first |

Header names are matched without regard to ASCII case (`Headers.get`, `Headers.count`,
`Headers.all`, all built on `std.bytes.eq_ignore_ascii_case`), the values are kept in arrival order,
and repeats are preserved rather than merged — a `Set-Cookie`-style repeat survives, and two
`Content-Length` fields are a refusal unless they agree (below).

`Content-Length` is parsed digit by digit with an overflow guard: at every digit the parser asks
whether `value > (U64_MAX - digit) / 10`, and refuses with `invalid_content_length` rather than wrapping.
A `+`, a space, a sign, a hex digit or an empty value is a refusal, not a zero.

## 3. Framing: decided once, from a table that has no "maybe"

The framing is a value, `Framing`, decided when the head is parsed and never re-litigated:

| Head says | Framing | Body ends when |
| --- | --- | --- |
| `1xx`, `204`, `304` (status forbids a body) | `Empty` | immediately, at the head |
| `Transfer-Encoding: chunked` only | `Chunked` | the `0` chunk and its trailer section |
| `Content-Length: n` only | `Length { length: n }` | `n` bytes have been delivered |
| neither, or `Connection: close` | `CloseDelimited` | the peer closes, cleanly |
| `chunked` together with `Content-Length` | refused: `conflicting_framing` | — |
| any other transfer coding (`gzip`, `identity`, `chunked, gzip`, …) | refused: `unsupported_transfer_encoding` | — |
| two `Content-Length` fields that disagree | refused: `conflicting_framing` | — |

Two decisions are worth stating because they are where implementations usually cheat.

**A forbidden body wins over everything.** A `304 Not Modified` that carries `Content-Length: 12` has
no body (RFC 7232 §4.1); the layer reports `Empty` and reads nothing. This is not politeness — reading
twelve bytes that will never arrive is how a client hangs.

**There is no "read until the close" for HTTP/1.1 with a length.** A missing framing is
`close-delimited`, which is correct, but the layer *never guesses* a length from what arrived. A body
of unknown length is reported as unknown (`Head.expected` answers `.None`), and the consumer learns the
length only when the peer closes.

The parser never repairs. A line that is not what the grammar allows is refused with the phase that
found it and the text that arrived; nothing is trimmed, guessed, or defaulted into validity. That is
the whole reason the error list is as long as it is: every refusal names a thing a peer may not do.

## 4. Limits: four numbers, all of them the caller's

```text
Limits { max_head_bytes: 65536, max_headers: 128, max_chunk_line: 8192, max_body_bytes: 0 }
```

`0` means "no bound" for `max_body_bytes` only — the body's length belongs to the peer and a caller
that wants streaming-forever may say so. Every other bound of zero is refused with `invalid_limits`,
because a head limit of zero bytes cannot accept a status line and refusing the configuration is
clearer than refusing every response.

The head limit is enforced *while reading*: the reader refuses as soon as the buffer passes
`max_head_bytes` without a terminator, so a server that never sends a blank line cannot make this
process grow without bound. The chunk-line limit does the same for chunk sizes and trailer lines.

## 5. The body: one read window, one piece, never a whole body

`ResponseStream` is a `linear struct`: it owns the connection, the leftover buffer, the framing and the
running total, and it must be **consumed**. `next` and `close` take `move self`, and `next` hands the
stream back in every one of its three answers:

```text
pub enum Pull {
    Chunk  { stream, length },   // `length` bytes were appended to the caller's buffer
    End    { stream, total },    // the body ended; `total` is the cumulative byte count
    Failed { stream, error },    // the body failed; the stream is unusable and must be closed
}
```

That shape is deliberate. A linear value cannot be "read from" by a method that borrows it, so the
consumer cannot accidentally keep reading a stream it failed on, and cannot forget to close it: the
compiler refuses the program. `Pull.Failed` still returns the stream — with its phase set to
`Unusable` — so there is exactly one exit path, and `close` is the only thing that releases the socket.

The state machine has nine phases (`Unusable`, `Done`, `Empty`, `Length`, `ChunkSize`, `ChunkData`,
`ChunkCrlf`, `ChunkTrailer`, `CloseDelimited`) and one invariant: **a piece is delivered only when
bytes are actually present**. Every loop iteration either makes progress or fails.

- **Fixed length.** Leftover bytes are delivered first, then `recv_some` is asked for
  `min(cap, remaining)`; the phase carries `left` so the last piece cannot overrun the promised length.
- **Chunked.** `ChunkSize` reads a line (hex digits, optional `;`-parameters ignored), `ChunkData`
  delivers up to `left` bytes, `ChunkCrlf` requires the two bytes back, `ChunkTrailer` validates each
  trailer line as a field line and discards it, and a `0` chunk ends the body. A chunk size that does
  not fit in `u64` is refused, and the hex parser guards the shift the same way the decimal parser
  guards the multiply.
- **Close-delimited.** Bytes are delivered as they arrive; a clean peer close (`NetError.PeerClosed`)
  with zero bytes pending is a normal `End`. A read failure that is not a close is `read_failed`.

Bounded memory is the point, so the numbers are fixed: `READ_WINDOW = 8192` is the most one `fill`
call can read into a buffer the package owns, the leftover buffer holds what arrived past the head plus
at most one window, and the piece delivered to the caller is capped by the caller's `max_bytes`. The
package never allocates in proportion to the body: a 64 KiB body streamed through a 4 KiB cap is
constant memory, and a test does exactly that.

**Never assume one read is one chunk, and never assume one chunk is one read.** The tests force both
directions: a body read with a 3-byte cap arrives in six pieces from one `send`, and a chunked body
whose chunk boundaries straddle TCP segments decodes to the same bytes.

## 6. The consumer interface: a service, because Blood has no trait objects

```text
pub service BodySink default BodySink.Absent {
    fn begin(framing: str, expected: Option<u64>)
    fn chunk(bytes: [u8], received: u64)
    fn end(total: u64)
}
```

Three operations, in that order, once each. `begin` carries the metadata the head decided — the framing
name and the promised length when there is one — `chunk` carries a **view** of the window (no copy is
made to hand bytes over; the window is reused on the next call), and `end` carries the final total.
`received` on every piece is the cumulative count *after* that piece, so a progress bar is arithmetic
rather than bookkeeping.

`drive(stream, head, cap)` is the reference driver: it owns the stream, calls `next` until `End` or
`Failed`, offers each piece to the sink in order, closes the stream on both paths, and answers
`Streamed.Complete { total, chunks }` or `Streamed.Failed { error }`.

`BodySink.Absent` is the service default, so a build with no consumer still compiles and still drains
the body (a body that is not read is a connection that cannot be reused, and a peer left waiting). The
reference layer `BodySink.Collect` keeps the pieces in arrival order and reports them back through a
sealed `BodySinkControl` service (`chunks`, `total`, `expected`, `framing`, `body`, `ended`), the same
shape `StorageSink.Memory` uses: the port under test, plus a separate service that answers what it
holds. It is scoped to a `provide` block, so each test starts empty.

This layer holds bytes in memory **because it is a test consumer**. No phase writes a file: the sink is
a port, and a later phase's writer implements it without this layer learning what a file is.

## 7. Errors: fourteen refusals, each with the values that made it one

| Category | Variant carries | Phase | When |
| --- | --- | --- | --- |
| `malformed` | `detail` | on the enum | a line, field, value or terminator the grammar forbids |
| `unsupported_version` | `version` | — | a version token that is not 1.0 or 1.1 |
| `unsupported_transfer_encoding` | `value` | — | a transfer coding other than exactly `chunked` |
| `conflicting_framing` | `detail` | — | `chunked` + `Content-Length`, or two disagreeing lengths |
| `invalid_content_length` | `value` | — | a length that is not a plain decimal `u64` |
| `invalid_chunk_size` | `line` | — | a chunk-size line that is not hexadecimal |
| `head_too_large` | `limit`, `seen` | — | more than `max_head_bytes` before the terminator |
| `too_many_headers` | `limit`, `seen` | — | more field lines than `max_headers` |
| `body_too_large` | `limit`, `received` | — | the stream crossed `max_body_bytes` |
| `truncated_head` | `received` | — | the peer closed before the head's blank line |
| `truncated_body` | `expected`, `received` | — | the peer closed short of the promised length |
| `closed` | — | `.ChunkData` etc. | the peer closed where a byte, size or CRLF was required |
| `read_failed` | `detail` | — | a read failure that is not a close |
| `invalid_limits` | `detail` | — | a bound of zero where zero is not "unbounded" |

Every variant answers three things: `WireError.category()` (the stable snake_case family a log or a
metric uses), `WireError.phase()` (the part of the response to point a diagnostic at) and
`WireError.text()` (the sentence a human reads). A refusal therefore says *what* was wrong, *where*,
and *with what numbers*: `truncated_body: body — expected 10 / received 4`.

The distinction that matters most: **`end` versus `failed` is explicit and never inferred**. A body
that ends because the framing said so is `End`; a body that stops because the peer closed early is
`Failed` with `truncated_body` or `closed`. A consumer never has to ask "did I get it all?" — the
stream answers it, and for a known length the answer is checked, not assumed.

## 8. Tests: 39 in `bloodflow.wire`, none of them a mock

23 head-parser tests (`head_tests.blood`) feed byte strings to `parse_head` and assert the framing name,
the header lookups, the preserved repeats, and the exact error category and text for every refusal
listed in §7: bad status line, bad version, non-numeric and overflowing lengths, folding, control bytes,
non-UTF-8, missing terminator, duplicate lengths, `chunked` + length, `gzip` coding, zero and negative
limits, `1xx`/`204`/`304` bodies, `Connection: close`.

16 streaming tests (`stream_tests.blood`) use **a real listening socket on `127.0.0.1` at an ephemeral
port** — `std.sys.Net.listen` → `connect` → `accept` — and a real `bloodflow.net.Connection` under a real
`ResponseStream`. The peer writes response bytes the way a server writes them; nothing resolves a name
off the machine and nothing is stubbed. Fragmentation is *forced*, not hoped for: a head larger than
one 8 KiB read window cannot arrive in one read, and a body read with a small cap cannot arrive in one
piece.

| Test | What it proves |
| --- | --- |
| a Content-Length body streams in order and ends with the promised total | ordering, totals, `End`, the promised length reported at open |
| a head larger than one read window is assembled from several reads | the head reader loops; 261 field lines survive intact |
| bytes that arrive after the head are the body's first bytes, not lost | the leftover path — no byte between head and body is dropped |
| a chunked body decodes across pieces, with extensions and trailers | chunk sizes, `;`-extensions ignored, trailer validated and discarded, `0` ends |
| a chunk size that is not hexadecimal is refused | `invalid_chunk_size`, no repair |
| a chunk that is not followed by CRLF is refused | `malformed` in `.ChunkData`, with the CRLF named |
| an empty body ends immediately | `204` → `Empty`, `End` at zero, no read of the socket |
| a close-delimited body ends when the peer closes, not before | `HTTP/1.0` with no framing; `End` only on the clean close |
| a body that stops early is truncated, with both numbers | `truncated_body`, `expected 10 / received 4`, the bytes that did arrive kept |
| a peer that closes before the head is a truncated head | `truncated_head` from `open`, not a hang |
| a head over its limit is refused before the blank line arrives | `head_too_large` while reading, bounded memory |
| a body limit stops the stream that crosses it | `body_too_large`, refused rather than truncated silently |
| a zero-byte cap is refused rather than reported as an empty piece | `malformed`, so a caller's zero cannot become a busy loop |
| a large body streams in bounded pieces, complete and in order | 64 KiB through a 4 KiB cap, interleaved with the peer's writes, byte-exact |
| the consumer interface receives the head, the pieces in order and the end | `BodySink` metadata, ordering, totals, `end` once |
| a failed drive reports the failure and still gives the consumer what arrived | `Streamed.Failed`, partial bytes delivered, sink not told `end` |

The 23 tests from `bloodflow.net` and the other 592 from phases 2.1–2.33 are unchanged and still pass:
654 executed, 654 passed, 0 refused, on Linux, Windows and macOS.

## 9. What the CI said

One workflow, `.github/workflows/blood-ci.yml`, untouched in shape: `load` → `check` → `lint` → `test`
→ two byte-identical `run`s → `diff` → `build`, one job per runner, failing closed. The green run for
this phase is **`53097860631`** — `ubuntu-latest` `#164423821388`, `windows-latest` `#164423821580`,
`macos-latest` `#164423821131` — each reporting `picked=654 executed=654 passed=654 failed=0 skipped=0
refused=0`, with `load`, `check`, `lint`, both `run`s, the byte-identity `diff` and `build` green. What each step proves for this phase:

- `load` — `bloodflow.wire` is a member of `workspace.blood` (13 members: core, engine, http, transport,
  storage, pipeline, runtime, session, app, conformance, audit, net, wire) with caps `[.Net]` and one
  dependency, `bloodflow.net`.
- `check` — types, ownership and linearity: every `ResponseStream` is consumed exactly once on every
  path, in the library *and* in the tests.
- `lint` — no warnings; the four the first runs found (`clone_in_loop`, `needless_clone`,
  `silent_catch`) were fixed in the source rather than silenced.
- `test` — 654 tests, including the 16 socket tests, on all three operating systems, which is the only
  claim this phase makes about Windows and macOS TCP behaviour.
- `run`/`diff`/`build` — unchanged, and green: the two program roots still print the same bytes twice
  and the app still builds.

Eight runs were needed, and the first seven are worth recording because each one is a real finding
rather than an incident. Run 1 (`53095163411`, head parser only) failed at `check`: `.len` is never a
field for a collection, only the method `x.len()`, and a borrowed `Option<str>` view cannot escape its
match arm (`view_escapes`). Run 2 (`53095659633`) failed at `load` on a duplicate `U64_MAX` across two
files. Run 3 (`53096041118`) refused 39 definitions: `str` has no `to_owned` method, `read_head` called
`fill` without holding `std.sys.Net`, a fallible call inside a struct literal was unhandled, and two
test helpers leaked a `linear` descriptor on the `?` path — all now handled by giving each helper a
`try`/`catch` that closes and re-fails. Run 4 (`53096513310`) found two `line_end` calls missing their
`?` and two read parameters moved into error payloads (`phase`, `token`) that needed `.clone()`. Run 5
(`53096740585`) found `Limits` moved into a `linear struct` and read again: it became `Copy`. Run 6
(`53097095843`) reached `test` — 654 executed, 649 passed — and found five assertion mistakes in the new
tests, not in the code: a 17-byte body declared as 16, an error's text compared against a body, and a
header budget smaller than the test's own padded head. Run 7 (`53097470179`) passed all 654 tests and
was red only on four lint warnings (`clone_in_loop`, `needless_clone`), which were fixed in the source.
Run 8 is the green one.

## 10. What this is not — the unsupported list, stated rather than implied

This is **not a full HTTP/1.1 implementation**, and it is not an HTTP client. It parses and streams
*responses*; it sends nothing, and it has no opinion about what a request was. Concretely, unsupported:

- **TLS / HTTPS.** No `bloodflow.tls`, no `https://`, no certificate anything. 2.33's blocker stands; this
  layer is plaintext-only and says so. It also does not weaken the 2.33 conclusion: the TLS findings
  are untouched.
- **HTTP/2 and HTTP/3.** Refused, because their version tokens are not `HTTP/1.x`. No ALPN, no
  multiplexing, no frames.
- **HTTP/0.9.** A bare body with no status line is not a version of this layer; it parses as a
  malformed status line, not as a body.
- **The request side.** No request line, no request headers, no `Host`, no methods, no bodies sent.
  `bloodflow.http` and `bloodflow.transport` still hold the request contract; this layer sits under them.
- **Content codings.** `Content-Encoding: gzip` and friends are *not* decoded and not refused — the
  body is delivered exactly as the peer framed it, and decompression is a later layer's business.
  Transfer codings other than `chunked` *are* refused, because they change how bytes are framed.
- **Trailer semantics.** Trailer fields are validated as field lines and discarded. They are not
  exposed to the consumer, and they cannot change the framing.
- **Chunk extensions.** Parsed to the `;` and ignored; no extension is interpreted or exposed.
- **Connection reuse and pipelining.** One response per connection. The stream reads one body and then
  the caller closes the connection; there is no keep-alive pool, no `Connection: keep-alive` handling
  beyond "the framing does not depend on it", and no pipelining. `Connection: close` is honoured in the
  only sense that matters here: no framing means close-delimited.
- **`100 Continue` and other interim responses.** A `1xx` is reported as `Empty` and ends the stream;
  this layer does not skip interim responses and keep reading for the final one. That is a deliberate
  limit: skipping them correctly needs the request side to know whether *it* sent `Expect`.
- **Redirects, cookies, caching, authentication, proxies, `CONNECT`.** None of it. It is a parser.
- **Files, resume, ranges, torrents, UI.** Nothing is written anywhere: no `StorageSink` is
  implemented, no file is opened, and no download is executed. A `Range` response is just a body with a
  `206` status, and the layer neither asks for nor special-cases one.
- **Deadlines inside a stream.** `open` and `next` block. 2.32's `open_with_timeout` bounds the connect,
  and nothing bounds a stalled body: no per-read deadline is implemented here, and claiming one would
  be a lie. A caller that needs one will need a timer phase.
- **Unbounded buffering is not a feature.** With `max_body_bytes: 0` the *stream* is unbounded in
  length but never in memory: it hands pieces to the consumer as they arrive and keeps at most one read
  window of its own. A consumer that keeps everything (like `BodySink.Collect`, a test double) is the
  consumer's choice, not the layer's behaviour.

## 11. What changed in the workspace

- **New member** `bloodflow/wire` (listed in `workspace.blood`, 13 members now):
  - `package.blood` — the §-by-§ scope, the non-goals, `caps: [.Net]`, `test_caps: [.Net]`, dep
    `bloodflow.net`.
  - `src/error.blood` — `WirePhase` (7 phases), `WireError` (14 variants), `category`/`phase`/`detail`/
    `text`.
  - `src/head.blood` — `Version`, `Status`, `Header`, `Headers`, `Framing`, `Head`, `Limits`,
    `parse_head`, and the accessors the consumer uses; the framing table of §3 lives here.
  - `src/stream.blood` — `Pull`, `Opened`, `BodyPhase`, `linear struct ResponseStream` (`open`, `next`,
    `close`, `received`, `expected`, `framing`) and the nine-phase body machine.
  - `src/sink.blood` — `BodySink` (+ `Absent`), `drive`, `Streamed`, `BodySinkControl` (+ `Collect`).
  - `src/head_tests.blood`, `src/stream_tests.blood` — the 39 tests of §8.
- **Unchanged:** `bloodflow.net` (not one byte), every earlier member, the workflow, the toolchain pin, and
  the Rust provider — this phase adds no Rust dependency and changes no product behaviour.
- **Docs:** this file, and one line in [`README.md`](README.md).

## 12. Reproducing the verdict

```sh
cd blood
blood load .    # 13 members load; bloodflow.wire among them
blood check     # types, ownership, linearity
blood lint      # no warnings
blood test      # 654 executed, 654 passed, 0 refused
blood run -- bin/… ; blood run -- bin/… ; diff   # the two byte-identical runs, as CI does
blood build
```

On a GitHub runner the same commands are what `.github/workflows/blood-ci.yml` runs, on
`ubuntu-latest`, `windows-latest` and `macos-latest`; the green run is `53097860631` (see §9). The new
tests open sockets on `127.0.0.1` only, so they need no network access, no fixture server and no
credentials.

## 13. The next step this phase makes possible

The pipeline above this layer already has the contract it needs: `bloodflow.transport.BodyStream` /
`BodyChunk` / `ChunkResult` describe a chunk sequence, and `bloodflow.storage.StorageSink` describes a file
writer's lifecycle. `BodySink` is deliberately the same shape, so the next phase can implement it over
`StorageSink` and turn a streamed body into a file — with resume, ranges and pause built on top, all of
which need something this phase does not have: a per-read deadline and a TLS channel. Both are named,
neither is pretended.
