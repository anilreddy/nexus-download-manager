# Phase 2.42 — the application without the window

**Ask:** connect the desktop UI to the real download engine, with animations, menus, notifications,
settings and a running application on three platforms, plus screenshots.

**Status: not achievable as stated, for the reason Phase 2.41 established and verified.** Blood 0.0.30
has no window in this workspace: the native toolkit (`ui`) is a fetched `[ffi]` package that this
workspace cannot adopt, the hosted runners have neither a GPU nor a display, and no renderer exists to
animate, notify, or be photographed. Nothing in this phase is a screenshot, because no application was
launched.

What is delivered is the application layer that a window would drive, over the real engine:

| File | What it does |
| --- | --- |
| `controller.blood` | the queue: `add` (validated by `bloodflow.download.Target.parse`), `start` (`bloodflow.download.begin`), `complete` (`bloodflow.download.finish`), pause, resume, remove, clear completed, counts, queue position, and an explicit `shutdown` policy |
| `settings.blood` | seven settings, validated with per-key sentences, rendered as `key=value`, persisted through `bloodflow.disk` (staging + flush + publish-by-rename) and read back through the same primitives |
| `shortcut.blood` | one command vocabulary, a binding per platform, the platform's reserved combinations, and a `collisions` check a test runs on all three |
| `interaction.blood` | hover/press/focus/disabled/loading as a state machine over the Phase 2.41 motion tokens, reduced motion collapsing every transition to zero, and a progress bar that settles towards its measurement without overshooting |
| `notice.blood` | which engine outcome becomes which notification, and the coalescing rule |

## What is real, and what is not

**Real:** the settings file is written and read on the disk, in a test, on all three platforms; the
queue's validation is the engine's own parser; the operations are the operations a window would call.

**Not real, and not claimed:** no pixels, no animation playback, no native notification delivery, no
menu bar, no focus management, no responsive rendering, no screenshots, and no measurement of UI
responsiveness (there is no UI thread to be responsive).

**Exercised end to end through the controller since this report was first written:** seven loopback
tests in `loopback_tests.blood` drive a real socket and a real file through `Controller.add`, `start`
and `complete`, and one of them found a defect this document had missed — `start` did not consult the
concurrency setting. They are described, with what each one proves and what none of them can prove, in
[`phase2-loopback-verification.md`](phase2-loopback-verification.md). What remains untested is anything
that needs a second thread: a transfer cancelled while its body is on the wire, and progress reported
before the transfer ends.

## Evidence from the run

- `blood test`: `listed=0 picked=869 executed=869 passed=869 failed=0 skipped=0 refused=0` — the 27
  tests of this member among them, on ubuntu-latest, windows-latest and macos-latest.
- `blood check`, `blood lint`, `blood load`, `build` and both conformance runs: green; no lint finding
  above `advice` anywhere in the workspace; `.github/workflows/blood-ci.yml` byte-identical to the
  branch base.

**One real defect was found by the tests, not by review.** `bloodflow.download.Target.parse` accepts an
`https` URL — it records `secure: true` and refuses at dial time, which is correct for an engine that
must report *where* it stopped. A queue built on that acceptance would show a row that is "queued",
then fail it a moment later with a network error. The queue now refuses at the door with
`This build has no TLS, so https links cannot be downloaded yet.` — the difference between a row that
lies for a second and a row that tells the truth immediately.

The compiler and lint also refused several things worth recording, because each is a rule this
codebase now relies on: a `Vec`'s length is `x.len()`, not a field; `Vec.push` takes its element by
move; a type holding text cannot derive `Copy`; a copy written *inside* a loop is one allocation per
row (`clone_in_loop`), so the copies live in helpers; and a struct holding text cannot be moved out of
a read parameter, which is why every queue operation clones the settings it carries forward.

## Decision

The desktop application cannot be completed until the dependency and renderer questions in
`phase2-desktop-ui.md` §9 are answered. Until then, this member is the honest maximum: every behaviour
that does not need a screen, implemented and tested; nothing that needs one, faked.
