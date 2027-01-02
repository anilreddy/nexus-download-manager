# Phase 2.42b — the queue proven end to end, and the audit that came first

Question this phase answers: **does the application layer that Phase 2.42 built actually download
something, or does it only agree with the engine's type signatures?** The answer is now measured, not
argued: seven tests in `nexus/desktop/src/loopback_tests.blood` drive a real socket and a real file
through `Controller.add`, `Controller.start` and `Controller.complete`, on Ubuntu, Windows and macOS.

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

1. `package.blood` claimed the queue "calls `nexus.download.begin` / `finish` **and `begin_resume` /
   `finish_resume`**". The queue calls only the first pair. The resumable pair (Phase 2.38) is not
   wired in: a failed row re-queues and asks for the whole file again. The package documentation now
   says that, in those words.
2. `phase2-desktop-integration.md` said the controller seam was "not exercised end to end". True when
   written, false once §3 existed; it now points here.

## 2. Why the test looks the way it does

`nexus.download` splits an exchange into `begin` (validate, dial, write the request) and `finish` (read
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
`nexus.storage`'s filesystem sink into the host's own temp directory, and the assertions are made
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

Overall: `blood test` reports `listed=0 picked=869 executed=869 passed=869 failed=0 skipped=0
refused=0` on `ubuntu-latest`, `windows-latest` and `macos-latest`; `check`, `lint`, `load`, `build`,
the bootstrap run and both conformance runs are green.

## 4. What the tests found

**A defect: the concurrency setting was advisory.** `Controller.start` checked that a row was queued
and then dialled. Only `next_ready` consulted `max_concurrent`, so any caller that picked a row itself
ran one transfer per row regardless of the setting a person chose. The sixth test found it the honest
way — it asked to start a second row with the single slot in use, the queue dialled, and nothing was
ever going to answer that socket. `start` now refuses at capacity, before opening anything, and the
rule is stated in its documentation.

That is the second defect of this kind in the member. The first, in Phase 2.42, was `https`: the engine
accepts the URL and refuses at dial time, so a naive queue would show a row as queued and fail it a
second later. Both were found by an assertion about behaviour, not by reading the code.

## 5. What these tests cannot prove — stated, not implied

| Not proven | Why | What would be needed |
| --- | --- | --- |
| cancelling a transfer **while its body is on the wire** | `finish` is one blocking call; the engine's body loop has no cancel hook, and there is no second thread in these tests | a cancel token threaded through `nexus.download`'s body loop, and a worker thread to use it |
| progress **during** a transfer | same seam: no callback, so the only intermediate accounting reachable from outside is what a *failed* transfer carries out (`§3`, third row) | a progress sink on `finish`, or a worker thread that polls |
| two transfers running at the same instant | the tests are sequential by construction (one thread plays server too); `max_concurrent` is verified as a *decision*, not as two sockets open together | threads, or a server that can outlive one exchange |
| `https` | unchanged Phase 2.33/2.42 position: no audited TLS at 0.0.30 | a TLS stack that can be integrated and tested |
| resuming a failed row from its partial file | `begin_resume`/`finish_resume` exist and are tested in `nexus.download` (Phase 2.38), but the queue does not call them yet | wiring the queue to the resumable pair, and a test that fails a body mid-way and resumes it |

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
blood test 'nexus.desktop.'
```

The tests bind `127.0.0.1` on an ephemeral port and use the host's temp directory, so they need no
network, no fixture and no privileges. They take the whole workspace's `blood test` time and add
nothing measurable to it.
