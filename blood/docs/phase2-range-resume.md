# Phase 2.38 — ranges and recovery: a download that can be continued

Phase 2.36 finished the chain: a URL and a destination in, a validated and published file out. It left
one honest hole, stated in its own report: **an interrupted download is a lost download.** A network
drop, a server that closes mid-body, a machine that restarts — each of them left a partial file that the
next attempt refused to look at, and a full download from byte zero.

This phase closes that hole with the mechanism HTTP already defines for it, and with nothing invented on
top: a `Range` request for the bytes that are missing, a `Content-Range` response validated against the
offset that was asked for, an `If-Range` guard that makes the server itself refuse to splice two versions
of a resource, and a small text record beside the partial file that says which resource those bytes came
from. Three files are added to `bloodflow.download` — `range.blood`, `recovery.blood` and `resume.blood` —
and three test files, for 33 tests of which 7 interrupt a real loopback download and continue it.

## 1. What was already there, and what it could not do

Checked before a line was written, against the merged workspace and the pinned toolchain (Blood 0.0.30):

- `bloodflow.net.Connection`, `bloodflow.net.Endpoint` — a real TCP connection, dialled by host and port;
- `bloodflow.wire.ResponseStream` — the response head plus the body in bounded pieces, content-length,
  chunked and close-delimited framing, `WireError` with its own categories;
- `bloodflow.wire.Head.get` — header lookup that is case-insensitive, which is what `Content-Range`,
  `Accept-Ranges`, `ETag` and `Last-Modified` need;
- `bloodflow.disk` — `create_empty`, `append_bytes` (answering the file's size after the write),
  `flush_file` (`fsync`/`F_FULLFSYNC`/`FlushFileBuffers`), `publish` (one rename), `size_of`,
  `remove_quiet`, and `resolve`, which computes the final and staging paths without touching the disk;
- `bloodflow.storage.StorageSink.File` — the staging-then-publish sink of Phase 2.35, whose `abort`
  **deletes** the staging file.

That last fact decided the shape of this phase. A resumable download cannot use a sink whose failure path
erases the bytes it is trying to keep, and changing `bloodflow.storage`'s contract to add a "keep" verb would
be replacing working code to serve a new caller. So `resume.blood` writes through `bloodflow.disk`'s own file
primitives directly, and the two paths stay separated and honest about it: `begin`/`finish` remain the
2.36 exchange with its staging sink, and `begin_resume`/`finish_resume` are the resumable one, which
appends to the partial file and publishes only when it is whole. Both write the same bytes to the same
directory by the same rename; the difference is what happens when the answer stops arriving.

## 2. The range arithmetic, isolated

`range.blood` holds every decision that is arithmetic or text, so it is testable without a socket and
identical on the three platforms:

| value | what it is |
| --- | --- |
| `RangeRequest { from, to }` | `bytes=<from>-` or `bytes=<from>-<to>`; `header_value` renders it, `length` and `is_possible` answer what it spans |
| `ContentRange { from, to, total }` | what a `206` says it carried; `parse` refuses a unit that is not `bytes`, a missing separator, a field that is not digits, a span that ends before it starts, a last byte past the total, a first byte after it |
| `ContentRange.answers(asked, known)` | the rule that matters: the response must start at the offset that was asked for, must not run past a last byte that was asked for, and must agree with a total already known |
| `RangeSupport` | `Accept-Ranges: bytes` / `none` / nothing usable — advertised, refused, unknown |
| `Validators { etag, last_modified }` | what the server says proves identity, with `is_strong_etag` refusing `W/` |
| `Validators.compare(stored, remote)` | `Proven`, `Changed`, or `Unprovable` — and never "probably the same" |

`Unprovable` is a first-class answer on purpose. Two servers can both omit validators, and the honest
response to that is not "assume it is unchanged" but "the bytes cannot be proved to be the same ones",
which is what the record and the report say.

## 3. The record beside the partial file

A partial file knows how long it is; it does not know what it is. `recovery.blood` writes the rest beside
it — `<filename>.bloodflow-resume` in the same directory, with the same leaf rule applied to the name:

```
bloodflow.download.resume v1
url http://127.0.0.1:8080/files/payload.bin
dir /tmp/nexus-downloads
file payload.bin
total 1000
stored 100
etag "v1"
modified Mon, 01 Jan 2024 00:00:00 GMT
```

The format is versioned by its banner, line oriented, and read strictly: an unknown line, a missing
required field, a wrong banner, a `stored` count that is not decimal digits — each is `Corrupt` with the
reason, never a half-trusted record. `none` states an absent validator and `unknown` an unstated total, so
absence is written down rather than implied. The write goes through `std.sys.Fs` and `bloodflow.disk`, and
the flush is the disk layer's own `fsync`, so what a later process reads is what reached the medium.

## 4. The decision, before a socket is opened

`begin_resume` inspects the pair before it dials anything, because the alternative is appending a second
resource's bytes to the first one's:

1. resolve the destination the 2.36 rules resolve, and enforce `OverwritePolicy.Refuse` here — the
   publish step is a rename, and a rename over a file the caller refused to replace would replace it
   silently;
2. read the partial file's size from the filesystem (`.None` when there is none);
3. read the record, if there is one, strictly;
4. refuse when the record belongs to a different URL, or names a different file;
5. refuse when the record's `stored` is not the file's size — `LengthDisagrees`, both numbers stated;
6. a record with no partial: discard the record and start from zero, marked `restart`;
7. a partial with no record: nothing proves where those bytes came from, so the partial is abandoned and
   the body is written from zero, marked `restart`;
8. otherwise continue: `stored` is the file's size, `asked` is `bytes=<stored>-`, and `If-Range` carries
   the recorded strong entity tag, or the recorded modification date when there is no strong tag.

## 5. The answer, validated against the question

`finish_resume` reads the response and takes one of five roads:

- **`206`** — the `Content-Range` must exist, must parse, and must answer the request that was sent
  (`answers`); the response's validators are then compared with the recorded ones and a `Changed`
  verdict refuses the continuation. Only then does the body get appended, one window at a time, through
  `bloodflow.disk.append_bytes`, with the file's size after every append checked against the bytes accounted
  for. A short write, a size that disagrees, a body that ends at the wrong length: each stops the
  exchange with the partial kept and the record rewritten to the bytes that are really there.
- **`200`** — the server ignored the range, or refused the `If-Range` guard and sent the whole resource.
  Either way the partial is not part of this answer: the file is cleared and the body is written from
  byte zero, and the result says `restarted`.
- **`416`** — the offset asked for is past what the resource holds now. The partial is **kept** rather
  than destroyed, and the failure is `RangeNotSatisfiable` with the offset and the expected total in it.
- **another non-2xx** — the 2.36 status rules, unchanged: `404` is `NotFound`, a redirect is a stated
  refusal to follow it, and everything else is `StatusRejected` with the code and reason.
- **a wire failure mid-body** — the exchange stops with the partial intact and the record written, which
  is exactly the state the next `begin_resume` continues from.

Publishing happens in one place: after the body ends, the length received and the length stored are both
checked against the length the server promised, the file is flushed, its size is re-read, and only then is
it renamed into place and the record discarded. A file that is published is a file that is whole.

## 6. What was measured

The interruption tests are the phase's claim, and they are loopback tests that really interrupt:

| test | what it does |
| --- | --- |
| a download interrupted mid-body is continued at the byte it stopped at | the server promises 1000 bytes, delivers 100 and closes; the next exchange asks from 100, the server answers `206 bytes 100-999/1000`, and the published file is read back and compared with the 1000 bytes it should be |
| a partial response that names another offset is refused and the partial is kept | a `206 bytes 50-999/1000` for a request that asked from 100: `range_mismatch`, 100 bytes still on disk, record still there |
| a server that ignores the range restarts the body from zero | a `200` where a `206` was asked for: `restarted`, 600 bytes written from zero, the file compared byte for byte |
| a 416 keeps the partial and reports the range as unsatisfiable | `range_not_satisfiable`, partial untouched |
| a record whose stored count disagrees with the partial is refused before any dial | no socket is opened at all; the outcome is `recovery_refused`, not a connect failure |
| two interruptions in a row still land the bytes at their own offsets | 100 bytes, then 200 of a 300-byte range, then the last 700: the finished file is compared with the whole payload |
| a download with nothing to recover from is a plain download | a fresh `begin_resume` completes and leaves no record behind |

The record and range layers have their own pure tests, including every refusal `ContentRange.parse` and
`RecoveryRecord.decode` can answer, and the identity rules of `Validators.compare` — including the case
where a weak tag makes the verdict `Unprovable` rather than `Proven`.

## 7. What this phase does not prove

- **no concurrent or segmented download** — one connection, one range, appended in order; a second
  request for the same destination is not coordinated with the first, and there is no lock;
- **no checksum** — identity is the server's validators and completeness is the stated length; no hash is
  computed and none is claimed, so a server that lies about its length and its validators cannot be
  caught by this layer;
- **no retry** — a failed exchange returns a failure and a record; when to try again is the caller's
  decision, not a policy this phase invents;
- **no TLS** — an `https` URL is still parsed and refused (`tls_unavailable`), so every resume test above
  runs over plain `http://` on the loopback interface;
- **no remote host measured** — the interruption is a real socket close from a real server, but that
  server is this process; what a CDN does with a half-open connection was not observed here;
- **no directory sync** — the rename is durable in the 2.35 sense and no further.
