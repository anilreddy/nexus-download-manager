# Phase 2.35 — real files on disk: streamed chunks, a staging file and one rename

Phase 2.32 opened a socket. Phase 2.33 measured TLS and shipped none. Phase 2.34 read a real HTTP/1.1
response in bounded pieces through a `BodySink` service. This phase answers the question that service
left open: **what does a sink do when the bytes have to land on a filesystem** — on Linux, Windows and
macOS — without weakening the storage contract it implements?

The answer is a fourteenth workspace member, `bloodflow.disk`: 8 files, 2280 lines, 52 tests, no mock file
operations anywhere in it. Every byte written by a test went through a real descriptor to a real file in
a real temporary directory, and every byte read back came off the disk.

## 1. Prerequisites, checked before any code

Verified against the pinned compiler (Blood 0.0.30, `#b47e811c`, store vintage `#0a10e4f8`) and the
standard library the release ships, not against memory:

- `std.sys.Fs` — a shareable service with `open`, `write_all`, `read`, `read_text`, `sync`, `size`,
  `stat`, `exists`, `list`, `rename`, `remove`, `remove_tree`, `make_dir_all`, `create_dir`,
  `close(move)`, `write_atomic`;
- `std.sys.OpenHow`, `std.sys.IoKind` (12 variants plus `Message`), `std.sys.IoError { kind, path }`,
  `std.sys.io`/`io_of` — the failure vocabulary the mapping in §6 consumes;
- `std.os.SyncMode { Ordered, Stable }` and `std.os.Fd` (linear);
- `std.path` — `host_flavor`, `join_in`, `is_under_in`, `normalize_in`, `parent_in`, `file_name_in`;
- the merged storage contract in `bloodflow.storage`: `StorageSink` with exactly `open`, `write`,
  `finalize`, `abort`, the six lifecycle states and `StorageResult`/`StorageOutcome`.

The capability audit's blocker **B7** was "`Fs.sync` with an explicit `SyncMode` is not demonstrated at
0.0.30". It is demonstrated here: `flush_file` calls `std.sys.Fs.sync(fd, .Stable)` and the call
returns the post-flush size, which every finalizing test on all three runners compares against the
bytes it wrote. B7 is closed by use, not by reading a signature.

The in-memory backend (`StorageSink.Memory`, its 30-odd tests) is untouched. The contract gained no
variant, no parameter and no outcome; `bloodflow.disk` is the second implementation of the port, and the
same caller code works against both.

## 2. The port, unchanged: four operations

`StorageSink.File` answers the four operations the contract already defines:

| operation | what this backend does |
| --- | --- |
| `open` | validates the destination, refuses an escaping name, refuses a second writer, honours the overwrite policy, creates the staging file, records the download |
| `write` | appends one chunk, then proves the file grew by exactly that many bytes |
| `finalize` | checks the promised length, flushes, re-checks the size, renames the staging file onto the destination, retires the record |
| `abort` | removes the staging file, retires the record, leaves any published file alone |

Each one first calls the contract's own guard (`StorageSession.open`, `.write`, `.finalize`, `.abort`),
so a session in the wrong state is answered by the contract, not by this package. Nothing downstream
has to ask two implementations two questions.

## 3. The path rule: a name only ever becomes a leaf

`DiskPath` is the whole of where bytes may go: the directory as normalised, the final path, the staging
path beside it, and whether the directory is absolute. `resolve` builds it, and refuses rather than
repairs:

- an empty directory is `directory_empty`; an empty name is `name_empty`;
- a name is refused unless it is one plain leaf: no separator (`/` or `\`, on every platform), not `.`
  or `..`, no drive-colon, no trailing dot or space, no leading space, no control character or tab,
  not a Windows device name (`CON`, `NUL`, `COM1`… with or without an extension, in any case);
- the joined path is then normalised *in the host's own flavour* and must still sit under the base
  directory — a second, independent check on the same question, so a future edit to the lexical rules
  cannot silently open a hole;
- the staging path is `<leaf>.bloodflow-part`, always a sibling of the destination: a rename between two
  entries of one directory can never cross a filesystem, so publishing cannot degrade into a copy.

A remote file name therefore cannot escape the download directory, and the tests assert that with five
unsafe names against a real directory (nothing created, nothing recorded) as well as with thirteen
refused names and six accepted ones as pure text.

The directory itself is never created: a destination under a missing parent is refused with
`parent_missing` and the parent stays missing, which the tests check on disk.

## 4. The staging file, and the publish that is one rename

A download never writes to its published name. It writes to `<leaf>.bloodflow-part` and is renamed onto the
destination as the very last step — POSIX `renameat`, Windows `MoveFileExW` with
`MOVEFILE_REPLACE_EXISTING`. Consequences, all of them tested:

- a destination that exists is either refused (`.Refuse`) or replaced in one step (`.Replace`), and a
  replacing publish leaves the new body, not the old one;
- an abandoned download leaves no file, no staging file and no record;
- a download that fails to finalize never marks itself completed and never publishes: the staging file
  is removed, the session is `.Failed`, and the destination name is untouched;
- a finalized file is the only thing that ever appears under the destination's name.

## 5. Lifecycle: six states, and the sealed session

`NotOpened → Opened → Writing → Finalized`, with `Aborted` and `Failed` as the exits. The states are
the contract's; this package only decides *when* they are reached:

- `open` on an already-staged destination is `Refused`/`already_open` — one writer per file;
- `write` after `finalize` is refused by the contract and the published file keeps its bytes;
- `finalize` on a session that is already `Finalized` answers `Succeeded` with "already published"
  and does nothing: it stages nothing, publishes nothing, and the file stays (the state is read
  *before* the call, because the contract advances it itself — a bug that made a first finalize look
  like a second one, found by the tests that count open records);
- `finalize` after `abort` is refused; the staging file is already gone;
- `abort` is idempotent: it retires the record, removes the staging file if it still exists, and
  leaves a published file alone.

## 6. The failure vocabulary: twenty variants, one mapping

`DiskError` is twenty variants (empty directory, empty name, name not plain, name escapes, already
exists, already open, not a file, parent missing, denied, no space, create failed, missing, write
failed, flush failed, publish failed, partial write, length mismatch, handle gone, not published, read
failed). Each answers:

- a stable snake_case `category` for logs and metrics;
- the `DiskPhase` it was found in (`Directory`, `Name`, `Create`, `Write`, `Flush`, `Publish`,
  `Verify`, `Lifecycle`) — the step a diagnostic should point at;
- a `StorageOutcome` in the contract's own vocabulary: a denial is `permission_denied` whether it was
  found while creating or appending, a full disk is `insufficient_space`, an unusable destination is
  `invalid_destination`, and everything after the last chunk is `finalize_failed`; nothing is ever
  `succeeded`;
- an `ErrorCode` (`ErrorCode.Filesystem`, `.NotFound`, `.Conflict`, `.InvalidState`, `.InvalidArgument`,
  `.IntegrityMismatch`), so the retry policy is decided by the library, not by a string;
- one sentence, and the path when the variant carries one.

`from_io` maps the operating system's own kinds onto that vocabulary: `Denied`/`NotPermitted` →
`denied`, `ENOSPC` → `no_space`, `Exists` → `already_exists`, `IsDir` → `not_a_file`,
`NotDir` → `parent_missing`, and `NotFound` resolved by phase — missing at create is a missing parent,
missing during a write is a staging file that is gone. Every other kind keeps its OS text in the
phase's own family, so an unseen failure is still diagnosable. Twenty tests pin one row of that table
each, so a later edit cannot quietly re-categorise a denial as a write failure.

## 7. The file is the counter of record

Nothing in this package trusts a buffered number. Each `write`:

1. reads the staging file's size and requires it to equal the bytes accounted for so far — this is what
   catches a staging file removed behind the backend's back (a `missing` failure with code `NotFound`,
   not a silent re-create);
2. appends the chunk;
3. reads the size again and requires the growth to be exactly the chunk's length, or fails `partial_write`.

`finalize` then checks the promised length when the caller declared one (`length_mismatch`), flushes
with `SyncMode.Stable` (a flush that cannot be done is `flush_failed`), re-checks the size after the
flush, and only then renames. A download is never marked completed when finalization fails.

## 8. Handles

The layer keeps **no** descriptor between operations: each file operation opens what it needs, closes it
on every path (including failure) and returns a value. The `*_raw` helpers hold the linear `Fd` for
exactly their own body, because Blood forbids returning one (`linear_not_consumed`); the public
functions wrap them. A test that runs fifty open/write/abort cycles and then lists the directory proves
that this leaves no file, no staging file and no open record behind.

## 9. Tests: 52 in `bloodflow.disk`, none of them a mock

- `path_tests.blood` (12) — the path rule as pure text: the resolved shape including the staging
  sibling, thirteen refused names, six accepted ones, `stays_inside` including `..` and self, staging
  leaf-ness, key distinctness, the `IoError`→category table for denial, `ENOSPC`, missing-at-create,
  missing-at-write, exists and `IsDir`, and the sentence a length mismatch and an escape render.
- `error_tests.blood` (20) — one variant per test: category, phase, outcome, code and the sentence,
  plus "names a path exactly when it has one".
- `disk_tests.blood` (20) — the real filesystem, each test in its own scratch directory under the host
  temporary directory with `defer` cleanup: publish round-trip and byte-exact read-back, 256 bytes of
  binary identity including `0x00` and `0xFF`, four sequential chunks in order, an 8192 × 64 streamed
  file (524288 bytes) read back and `stat`ed, abort leaving nothing, the two overwrite policies,
  a missing parent that is never created, five unsafe names, a promised length that arrives and one
  that does not, a double open, a staging file deleted behind the backend's back, a sealed session, an
  aborted session that cannot finalize, a read that was never published, fifty cycles, the file layer's
  own empty/flush/publish path, the contract refusing to finalize an empty body, and a permission
  denial (skipped on Windows, tolerated on a root runner).

Where a behaviour cannot be reproduced on a hosted runner — a full disk, a genuinely short write, `EACCES`
on Windows — the mapping is tested as a function (§6) rather than faked as a file operation.

## 10. What the CI said

Run `53107578608` on `.github/workflows/blood-ci.yml`, pinned to Blood 0.0.30: **706 tests picked, 706
executed, 706 passed, 0 failed, 0 refused on ubuntu-latest, windows-latest and macos-latest**, with
`load`, `check`, `lint`, `test`, the bootstrap run, deterministic conformance and the release build all
green on all three. 654 tests came from the merged tree; 52 are this phase's.

## 11. What this is not, and what is not proven

Stated rather than implied:

- **No HTTP orchestration.** Nothing here decides *what* to download, retries, redirects or resumes; it
  stores chunks a caller already has.
- **No pause, resume or range requests.** There is no partial-file resume format; an interrupted
  download's staging file is discarded, not continued.
- **No torrent storage, no scheduling, no UI change, no database.**
- **No free-space precheck.** `ENOSPC` is reported when it happens, not predicted: `statvfs`/
  `GetDiskFreeSpaceEx` is not used.
- **The parent directory is not synced.** The data is flushed and the rename is atomic with respect to
  the file, but a power loss immediately after the rename may lose the directory entry on POSIX. A
  durable publish needs a directory `fsync`, which `std.sys.Fs` does not expose at 0.0.30.
- **The rename must stay on one filesystem.** That is why the staging file is a sibling; a caller that
  wants to stage elsewhere loses the atomic guarantee.
- **One writer per destination, in this process.** The record table is in-process; a second process is
  not excluded by a lock file.
- **An empty body cannot be finalized through the contract** (`finalize` requires `Writing`), so the
  empty-file path is covered at the file layer (`create_empty`/`flush_file`/`publish`) and the contract's
  refusal is asserted as written.
- **Windows shares matter.** `MoveFileEx` fails if a reader holds the destination open without delete
  sharing; this backend reports that as `publish_failed` rather than retrying.
- **No claim of production readiness.** What is proven is what the three runners did: real files, real
  bytes, real renames, real flush failures when the platform refuses one. What is not proven is listed
  above.

## 12. What changed in the workspace

`blood/workspace.blood` lists a fourteenth member, `bloodflow/disk`, with `caps: [.Fs]`,
`test_caps: [.Env, .Fs]` and dependencies `bloodflow.core`, `bloodflow.http`, `bloodflow.storage`,
`bloodflow.transport` — no `bloodflow.net` and no `std.os.Libc`, so the package cannot reach a socket or a raw
syscall, and the dependency direction is unchanged: storage knows nothing about disk, disk knows the
contract.

## 13. Reproducing the verdict

```
cd blood
blood load . && blood check && blood lint && blood test
```

Each test creates `<host temp>/<its own name>`, runs against `std.sys.SystemFs`, and removes the
directory in a `defer`, so a rerun replaces its own leftovers and no test touches a path it did not
create.

## 14. The next step this phase makes possible

The pipeline can now be given a sink that writes to the disk of the machine it runs on, which is what
Phase 2.36's end-to-end download needs: the 2.34 body machine feeding this backend through the 2.31
storage contract, with the checksum verified before the rename. Everything in this document that is
still unsupported — resume, ranges, a durable directory entry, a cross-process writer lock — stays on
the list until a phase measures it rather than assumes it.
