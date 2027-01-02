# Phase 2.42b — the queue proven end to end, and the audit that came first

Question this phase answers: **does the application layer that Phase 2.42 built actually download
something, or does it only agree with the engine's type signatures?** The answer is measured, not
argued: thirteen tests in `bloodflow/desktop/src/loopback_tests.blood` drive a real socket and a real file
through the queue, on Ubuntu, Windows and macOS — seven for the basic paths and six for the ones that
had to be wired before they could be tested: resume, cancellation, a server error and a server that
answers nothing at all.

Nothing here is a new feature. No engine file was rewritten, no second engine exists, and the
`https` refusal is untouched and still tested.

## 1. The audit, before the tests

| Checked | Result |
| --- | --- |
| Does the member compile and pass? | yes — 862 tests before this phase, 0 refused, three hosts |
| Is the CI workflow the branch's own? | yes — `.github/workflows/blood-ci.yml` byte-identical to the base, six check runs |
| Do the docs claim anything the code does not do? | **two claims were wrong**, both fixed below |
| Is `https` still refused, and in the right place? | yes — refused at `add` (Phase 2.42b's predecessor) and again by `begin`'s `TlsUnavailable`; both tested |
| Is the concurrency setting enforced? | **no** — see §4 |
| Are the engine's own loopback tests still the transfer evidence? | they were; now the queue has its own |

Two documentation defects, found by reading rather than by a test:

1. `package.blood` claimed the queue "calls `bloodflow.download.begin` / `finish` **and `begin_resume` /
   `finish_resume`**". The queue calls only the first pair. The resumable pair (Phase 2.38) is not
   wired in: a failed row re-queues and asks for the whole file again. The package documentation now
   says that, in those words.
2. `phase2-desktop-integration.md` said the controller seam was "not exercised end to end". True when
   written, false once §3 existed; it now points here.

## 2. Why the test looks the way it does

`bloodflow.download` splits an exchange into `begin` (validate, dial, write the request) and `finish` (read
the response, stream the body, publish the file). That split exists because **one blocking thread
cannot be both the client and the server**: if the test called a single `download(url)` it would block
inside the dial-and-read and never answer. So every test plays the two parts in the only order that
terminates:

```text
listen(127.0.0.1:0) -> Controller.start(id)   # dials, writes the request, returns a Begun
                    -> accept + drain + write the response
                    -> Controller.complete(id, begun)   # reads, stores, publishes
```

Nothing is mocked. The socket is a real TCP socket on the loopback interface, the file is written by
`bloodflow.storage`'s filesystem sink into the host's own temp directory, and the assertions are made
against bytes read back from the disk afterwards.

## 3. What the seven tests prove

| Test | Proves |
| --- | --- |
| a queued download is started, answered and completed as a real file | the whole path: `add` queues with the engine's own parsed file name, `start` dials and marks the row running, the server answers 896 bytes, `complete` records `completed`, the published file equals the payload **byte for byte**, the `.part` staging file is gone, and the counts move queued → downloading → completed |
| a response that states no length completes with no percentage to show | a close-delimited body completes, and `expected == .None` means the row has **no** percentage, no `is_stored_completely`, no `can_report_progress` — the honest "unknown", not an invented 100 % |
| a body that stops short fails the row, keeps its count and publishes nothing | the response promises 3584 bytes and delivers 896: the row fails, `written == 896` and `expected == .Some(3584)` are **real mid-transfer accounting** carried out of the failure, permille is 250, no file is published and no `.part` survives |
| a 404 is recorded in the engine's own words and leaves the disk untouched | `outcome is .StatusRejected`, `code == "status_rejected"`, the row carries a non-empty reason and 0 bytes written, and `resume` returns it to the queue with its error cleared |
| the queue refuses to start a paused download and starts it again after resume | a paused row is unstartable, holds no queue position, still leaves capacity, and is startable again after `resume`; an unknown id is refused the same way |
| one slot runs one transfer, and the slot is taken from the entries themselves | with `max_concurrent = 1`, the second row is not startable **and does not dial**, queue positions are 1 and 2, and the slot frees when the first transfer completes |
| stopping a running transfer is the queue's intent; the engine's answer still lands | `stop_all` marks the running row paused and counts it, and the engine's real answer still arrives at `complete` — the limitation is stated, not hidden |
| a dropped transfer keeps its staging file and resumes at the byte it stopped at | two real exchanges on one listener: the first promises 896 bytes and delivers 89, the row records `written == 89`, and a staging file of **exactly 89 bytes** and its recovery record are on disk; `resume` re-queues it, the second leg asks for `89..`, gets a `206`, and the published file equals the payload byte for byte, with `resumed_from == 89` |
| a server error fails the row, and the next attempt finishes it | a `500` is `.StatusRejected` with a non-empty reason and nothing on disk; `resume` re-queues it and a second exchange on the same port completes with the correct bytes |
| a server that answers nothing fails the row and leaves the disk clean | accepted, drained, closed with no bytes: the row fails with 0 written, no file, no staging file, `failed == 1`, `running == 0`, and `remove` leaves an empty queue |
| cancelling keeps the staged bytes when the policy keeps them | after a dropped leg, `cancel(id, KeepPartials)` empties the queue, reports `discarded == false`, and leaves both the staging file and the recovery record on disk |
| cancelling discards the staged bytes and the record when the policy says so | the same setup with `DiscardPartials`: `discarded == true`, and neither the staging file nor the record survives |
| a cancelled row is not brought back by the answer that arrives afterwards | cancelling while the answer is already on the wire drops the row; the exchange is still closed through `complete`, and its result is recorded nowhere — counts stay at zero |

Overall: `blood test` reports `listed=0 picked=876 executed=876 passed=876 failed=0 skipped=0
refused=0` on `ubuntu-latest`, `windows-latest` and `macos-latest`; `check`, `lint`, `load`, `build`,
the bootstrap run and both conformance runs are green, and `.github/workflows/blood-ci.yml` is
byte-identical to the branch base.

## 4. What the tests found

**A defect: the concurrency setting was advisory.** `Controller.start` checked that a row was queued
and then dialled. Only `next_ready` consulted `max_concurrent`, so any caller that picked a row itself
ran one transfer per row regardless of the setting a person chose. The sixth test found it the honest
way — it asked to start a second row with the single slot in use, the queue dialled, and nothing was
ever going to answer that socket. `start` now refuses at capacity, before opening anything, and the
rule is stated in its documentation.

**A second defect: the queue deleted a file that was never written.** `partial_path` built the staging
name as `name + ".part"`, while `bloodflow.disk` — the layer that actually writes it — uses `staging_name`,
which is `name + ".bloodflow-part"`. `shutdown(DiscardPartials)` and `cancel` therefore removed a path that
did not exist, and reported success while doing it. The helper now asks `bloodflow.disk.staging_name` for
the leaf, and a unit test pins the name so the two cannot drift apart again.

**A third: the resumable engine was unreachable from the application.** Phase 2.38 built
`begin_resume` / `finish_resume` — 33 tests, a recovery record, `206` validation — and Phase 2.42's
queue never called them. `start_resumed` and `complete_resumed` now carry the pair to the queue, and the
resume test above is the first time a *queue* row has continued from a byte it stopped at. Recording is one function
(`record`) for both exchange shapes, so a resumed download and a fresh one
cannot disagree about what "completed" writes into the queue.

That is the third defect of this kind in the member. The first, in Phase 2.42, was `https`: the engine
accepts the URL and refuses at dial time, so a naive queue would show a row as queued and fail it a
second later. Both were found by an assertion about behaviour, not by reading the code.

## 5. What these tests cannot prove — stated, not implied

| Not proven | Why | What would be needed |
| --- | --- | --- |
| cancelling a transfer **while its body is on the wire** | `finish` is one blocking call; the engine's body loop has no cancel hook, and there is no second thread in these tests | a cancel token threaded through `bloodflow.download`'s body loop, and a worker thread to use it |
| progress **during** a transfer | same seam: no callback, so the only intermediate accounting reachable from outside is what a *failed* transfer carries out (`§3`, third row) | a progress sink on `finish`, or a worker thread that polls |
| two transfers running at the same instant | the tests are sequential by construction (one thread plays server too); `max_concurrent` is verified as a *decision*, not as two sockets open together | threads, or a server that can outlive one exchange |
| `https` | unchanged Phase 2.33/2.42 position: no audited TLS at 0.0.30 | a TLS stack that can be integrated and tested |
| a resumed row **interrupted twice** | the queue path is tested for one interruption and one continuation; the engine's own 2.38 tests cover two in a row | a third leg at the controller level |

An untested seam is not a working feature, so none of the five is claimed anywhere else in the docs.

## 6. The rules the compiler enforced, recorded for the next member

Each of these cost a CI cycle, and each is now a rule this codebase follows:

- **`Started` is linear.** It carries the engine's live connection. `let .Some(s) = started else {
  assert false }` does not consume it on the path the compiler cannot prove dead, so the tests match
  through helpers (`lb_start`, `lb_refuses`) that consume every arm.
- **A value bound by a match arm is consumed whole or not at all**; a value bound by `let` may be moved
  field by field. The refusal helper rebinds before taking the exchange apart.
- **A `?` after a descriptor is bound is a leak** on the error path. The test that checks the disk is
  empty before starting now does so *before* the listener is bound.
- **A copy inside a loop is a copy per row** (`clone_in_loop`), and a `str` argument is a read borrow,
  so a payload line is pushed by reference.
- **A function that reads a file can fail two ways** (`IoError`, `Malformed`); both are in its `fails`
  clause rather than swallowed.

## 7. Re-running it

```sh
blood test 'bloodflow.desktop.'
```

The tests bind `127.0.0.1` on an ephemeral port and use the host's temp directory, so they need no
network, no fixture and no privileges. They take the whole workspace's `blood test` time and add
nothing measurable to it.

## 8. The toolchain questions this phase asked, and the answers

Phase 2.41 established that `ui` is a first-party `[ffi]` package this workspace cannot adopt. This
phase asked the pinned compiler three more questions, from a temporary CI step that was reverted in the
same phase; the workflow is byte-identical to the branch base.

| Question | Answer | Evidence |
| --- | --- | --- |
| Is there a first-party thread or channel package? | **no** — `blood pkg search thread` and `… sync` both report *no first-party packages match* | probe annotations |
| Does the runtime know what a thread is? | **yes** — the compiler offers `--tsan` on `test`/`build` and `profile --threads LIST` | `blood --help-all` |
| Is there a GPU package? | **yes, `[pure]`**: `gpu — building blocks for GPU hosts, with a simulator for tests`; and `abi [pure] — C, Metal, WGSL and HLSL headers from Blood structs` | `blood pkg search gpu`, `… sys` |
| Is there a native window anywhere in the catalogue? | **only through FFI**: `ui [ffi]`, `ui.desktop [ffi]`, and `vt [pure]` as a windowless renderer | `blood pkg search window` |
| Can the standard library be listed? | **not as text**: the store is a packed binary (`std.pack`, `std.names`, `std.catalog.index`); module paths such as `std/sys/process.blood`, `std/os/fd/cpath.blood`, `std/draw.blood` appear inside it, and a thread or channel module could not be confirmed by name | probe annotations |

The last row is the honest limit of this audit: it says what could **not** be established, which is the
reason the worker thread stays out of scope rather than being designed around an assumption.
