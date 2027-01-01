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
| `controller.blood` | the queue: `add` (validated by `nexus.download.Target.parse`), `start` (`nexus.download.begin`), `complete` (`nexus.download.finish`), pause, resume, remove, clear completed, counts, queue position, and an explicit `shutdown` policy |
| `settings.blood` | seven settings, validated with per-key sentences, rendered as `key=value`, persisted through `nexus.disk` (staging + flush + publish-by-rename) and read back through the same primitives |
| `shortcut.blood` | one command vocabulary, a binding per platform, the platform's reserved combinations, and a `collisions` check a test runs on all three |
| `interaction.blood` | hover/press/focus/disabled/loading as a state machine over the Phase 2.41 motion tokens, reduced motion collapsing every transition to zero, and a progress bar that settles towards its measurement without overshooting |
| `notice.blood` | which engine outcome becomes which notification, and the coalescing rule |

## What is real, and what is not

**Real:** the settings file is written and read on the disk, in a test, on all three platforms; the
queue's validation is the engine's own parser; the operations are the operations a window would call.

**Not real, and not claimed:** no pixels, no animation playback, no native notification delivery, no
menu bar, no focus management, no responsive rendering, no screenshots, and no measurement of UI
responsiveness (there is no UI thread to be responsive).

**Not exercised end to end through the controller:** the engine seam (`start`/`complete`) compiles
against `nexus.download`'s published API but no loopback transfer was driven through it in this phase.
The engine's own loopback tests (Phases 2.36 and 2.38, 14 and 7 of them) remain the real evidence that
transfers work; what is untested is the wiring between the queue and them, and that is stated here
rather than implied by a green tick.

## Decision

The desktop application cannot be completed until the dependency and renderer questions in
`phase2-desktop-ui.md` §9 are answered. Until then, this member is the honest maximum: every behaviour
that does not need a screen, implemented and tested; nothing that needs one, faked.
