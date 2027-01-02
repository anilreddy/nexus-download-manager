# Phase 2.45 — the native desktop foundation

**The verdict first.** The desktop foundation exists as Blood code that compiles, is tested on Linux,
Windows and macOS, and is *executed as a program* on all three runners. **No window was opened, and
none can be opened in this workspace.** The toolkit that opens one is a fetched `[ffi]` package the
workspace cannot adopt, and a hosted runner has neither a GPU nor a display. Everything this phase
claims, it claims about the layer *above* the toolkit — the part that decides what a window is doing,
what the host must draw, what a key means, and what a close must release — and that layer is real,
compiled and run.

The two sentences this phase may not write, and does not: *a native window was created*, and *the
interface was rendered*.

## 1. What was asked, and what is true

| Asked for | Status | Evidence |
| --- | --- | --- |
| Window lifecycle | **Implemented and tested** — seven stages, eight signals, refusals with reasons | `bloodflow/window/src/lifecycle.blood`, 21 tests |
| Event loop | **Implemented as a pump** — bounded drain, two budgets, deferred signals | `frame.blood`, 10 tests, and the executed trace in §7 |
| Input handling | **Implemented as intents** — pointer, wheel, focus traversal, the focus gate | `input.blood`, 8 tests |
| Rendering abstraction | **Implemented as a draw list** — no renderer consumes it yet | `scene.blood`, 8 tests |
| GPU resource lifecycle | **Modelled, not owned** — frames in flight, release on close, nothing allocated | `frame.blood`, `lifecycle.blood` |
| Display scaling and resizing | **Implemented** — logical to physical pixels, clamp, layout invariance | `display.blood`, tests in `lifecycle_tests.blood` |
| Application shutdown | **Implemented** — close, release once, destroy, refuse afterwards | `lifecycle.blood`, `frame_tests.blood` |
| Cross-platform adapters | **Specified, not implemented** — §5 | none; no adapter exists |
| A window on screen | **Not done** — no display, no adopted toolkit | §2 |
| UI foundation | **Unchanged from 2.41/2.42** — design system, layout, rows, states | `bloodflow/ui`, `bloodflow/desktop` |
| Animation playback | **Not implemented and not claimed** — architecture only, §6 | none |

## 2. Audit: what this toolchain actually offers

The audit of Phases 2.41–2.44 is not repeated here; it is the input. It is summarised because the
boundary it draws is the shape of this phase.

- **There is no window verb.** `blood` compiles, loads, checks, lints, tests, runs and builds. It does
  not open a window; a window is a library concern (`docs/phase2-desktop-window-architecture.md` §1).
- **The only verified path to a native window is the first-party `ui` package** — Metal on macOS,
  Direct3D 12 on Windows, wgpu-native on Vulkan for Linux — including `ui.run`, keyboard and pointer
  callbacks, focus order and a headless `ui.Scene` for tests.
- **`ui` is `[ffi]` and fetched.** Adopting it needs `pkg add --allow-ffi` and a `package.lock`. This
  workspace declares **no fetched packages**, has no lock file, and its CI has no fetch step, so it
  cannot be adopted without changing the dependency model the whole workspace is written around.
- **The runners have no GPU and no display.** The 2.41 probe recorded `ui.run` returning `2` on the
  hosted runners. A window opened there would be a claim about a machine that has no screen.
- **Absent from the public `ui` surface** even if it were adopted: a tray icon with live progress, and
  drag-and-drop. `ui.desktop` notifications are unsupported on Linux and experimental on Windows.
- **No verified thread or channel primitive at 0.0.30.** The runtime knows threads — `--tsan` exists —
  but no thread or channel API was found. That is why this phase's pump is a *pump*: a caller drives
  it, and a later worker would drive it from wherever it can be driven, without this layer assuming a
  concurrency model the toolchain has not documented.
- **This container has no compiler at all.** `blood` is not installed here and cannot be fetched: the
  sandbox reaches `github.com` for the repository and nothing of the toolchain store. Every
  compilation claim in this document is therefore a claim about **CI on the pinned toolchain**, which
  is where the checks ran, and the run is cited in §7.

## 3. The layer model

The architecture is five layers, and the phase builds L2 and L3.

```
L4  application          bloodflow.desktop (queue, settings, shortcuts, notices) · bloodflow.ui (design system)
                          │   intents, draw roles, state
L3  desktop foundation   bloodflow.window  ← THIS PHASE
                          │   lifecycle · frame pump · input intents · display · draw list
L2  platform adapter      one per host: Windows (Win32) · macOS (AppKit/Metal) · Linux (X11/Wayland)
                          │   signals, input events, surface handles        ← NOT IMPLEMENTED
L1  toolkit              Blood `ui` package: window, event loop, device, swap chain
                          │   fetched, `[ffi]`, not adopted                 ← NOT IMPLEMENTED
L0  operating system      window manager, compositor, GPU driver
```

The point of putting the foundation at L3 is that it is the **highest layer that needs no display**. It
can be written, compiled, tested and executed on a runner with no GPU, and it survives the toolkit
decision: whether L1 becomes `ui` or a hand-written adapter, L3's contract does not change.

### 3.1 Window lifecycle (`lifecycle.blood`)

Seven stages — `Absent`, `Created`, `Shown`, `Focused`, `Inactive`, `Closing`, `Closed` — and eight
signals: `Create`, `Show`, `Resize`, `Scale`, `FocusGained`, `FocusLost`, `CloseRequested`,
`Destroyed`. `apply(state, signal)` returns the next state and one action: `Idle`, `Redraw`, `Release`
or `Refused { reason }`.

Two rules carry the design:

1. **Only a visible window may be drawn.** `Created` is allocated and not shown; `Closing` is being
   released. Both answer `can_draw = false`, and neither is an error.
2. **A closed window is not reopened.** Reopening is a new `State`, so a stale handle cannot draw into
   a surface the device has released.

Every illegal move is *refused with its reason*, and the reason is a string a test asserts, because a
platform adapter's bugs arrive as events in the wrong order and a silence would hide them:

```
refused: a window cannot be created from shown
refused: a window with no area cannot be drawn
refused: a window larger than 16384 px is not a display size
refused: a display scale of 4001 per mille is outside 0.5x to 4x
refused: focus cannot be taken from created
refused: the window is already closing
refused: there is no closing window to destroy
refused: a window cannot be resized from closed
```

### 3.2 The frame pump (`frame.blood`)

A native event loop is two loops that must not fight: the platform delivers events as fast as the user
produces them, and the GPU retires a frame some time after it was handed over. Drawing on every event
gives the device more frames than it can retire; ignoring the second loop rewrites a frame the device
is still reading.

The pump therefore has two budgets:

| Budget | Default | What it prevents |
| --- | --- | --- |
| `max_events` | 64 | a flood of input starving the paint |
| `max_in_flight` | 2 | more frames outstanding than the device can retire |

A redraw request that arrives while the budget is full is **coalesced** — counted, not queued —
because a second draw of the same state produces the same pixels. `present(pump)` retires exactly one
frame and never goes below zero. A release resets frames in flight to zero, because the surface they
drew into is gone.

**Closing stops the drain.** Once a close is accepted, the rest of the batch is *deferred*, not
applied and not dropped, and the next call receives it — which is how `Destroyed` reaches a window
that has already started closing.

### 3.3 Input intents (`input.blood`)

Three destinations, kept apart on purpose:

- a **lifecycle signal** (resize, lost focus) → `Event.signal(e)`, handed to `apply`;
- an **intent** → hover, press, release, pointer exit, scroll, focus next, focus back;
- a **key** → handed up untouched, because `bloodflow.desktop.shortcut` already owns the key map and a
  second table here would be a second place to be wrong.

The window keeps exactly one key for itself — `Tab`, and `Shift+Tab` with it — because focus order is
the window's own responsibility. And the **focus gate** is the rule worth testing: a key that arrives
while the window does not hold the focus is `Dropped` with a reason, because several platforms deliver
keys to a visible background window, and a shell that acted on them would start a download while the
user typed into another application.

### 3.4 Display scaling (`display.blood`)

`Display { size, scale }`: logical pixels and a scale in **thousandths**, because an integer ratio is
exact, comparable and printable. `physical_px(px, permille)` rounds half a pixel up — the rule that
keeps a one-pixel hairline one pixel wide at 1.5x instead of erasing it. `Display.layout` delegates to
`bloodflow.ui.Layout.of`, so there is one geometry in this workspace and not two, and the minimum-window
clamp stays where it already was. Layout is a function of the logical size only: the same window at 1x
and at 2x has the same layout and twice the pixels, and a test asserts exactly that.

### 3.5 The draw list (`scene.blood`)

`Draw` is `Fill`, `Text` or `Clip` — a rectangle plus a `bloodflow.ui.Role`, no colour, no glyph, no time.
A screen with no list — loading, empty, no results, error, settings — is a single surface block;
the settings form itself is renderer work and is not claimed here. A scene is a list because a list
can be counted; a frame cannot. The claim this phase can make about
rendering is therefore a claim about counts: **the draw list is bounded by the window, not by the
work.** A hundred thousand queued downloads produce the same 31 commands as ten, because the list is
clipped and only its visible rows are drawn, and `scene_tests.blood` asserts that equality rather than
this paragraph.

## 4. What is in the workspace now

Two new members, `bloodflow.window` (four modules, 47 tests, **no capabilities, one dependency**) and
`bloodflow.windowhost` (a program root, `.Stdio` only).

| File | What it holds |
| --- | --- |
| `bloodflow/window/src/lifecycle.blood` | `Stage`, `Signal`, `Action`, `State`, `Step`, `apply`, the refusal table |
| `bloodflow/window/src/frame.blood` | `Budget`, `Pump`, `Frame`, `pump`, `present` |
| `bloodflow/window/src/input.blood` | `Pointer`, `Event`, `Intent`, `interpret`, `Event.signal`, the focus gate |
| `bloodflow/window/src/display.blood` | `Size`, `Display`, `physical_px`, `physical`, `layout`, `same`, `is_clamped` |
| `bloodflow/window/src/*_tests.blood` | 47 tests: 21 lifecycle and display, 10 pump, 8 input, 8 scene |
| `bloodflow/windowhost/src/main.blood` | the scripted host feed, executed on every runner (§7) |

`bloodflow.window` declares `caps: []`. It cannot open a window, read a file, open a socket or read the
clock, which is what makes it testable on a runner with no display and reusable under whichever
toolkit is chosen later.

## 5. The platform adapters: specified, not written

No adapter exists. This is the contract each one must satisfy, so that the work is a translation and
not a redesign.

| Host | Adapter | Reports as | Still needed |
| --- | --- | --- | --- |
| Windows | Win32 `CreateWindowEx`, `WM_*`, DXGI/D3D12 | `WM_CREATE` → `Create`; `WM_SHOWWINDOW` → `Show`; `WM_SIZE` → `Resize`; `WM_DPICHANGED` → `Scale`; `WM_SETFOCUS`/`WM_KILLFOCUS` → focus; `WM_CLOSE` → `CloseRequested`; `WM_DESTROY` → `Destroyed` | a window class, a message pump, a swap chain, and the `[ffi]` declarations to call any of it |
| macOS | AppKit `NSWindow` + `CAMetalLayer` | `windowDidLoad` → `Create`; `orderFront` → `Show`; `windowDidResize` → `Resize`; `windowDidChangeBackingProperties` → `Scale`; `windowDidBecomeKey`/`ResignKey` → focus; `windowShouldClose` → `CloseRequested`; `windowWillClose` → `Destroyed` | an `NSApplication` delegate run loop, a Metal device and layer, and the same `[ffi]` declarations |
| Linux | X11 or Wayland + Vulkan | `MapNotify`/`wl_surface.enter` → `Show`; `ConfigureNotify` → `Resize`; `wl_surface.enter` on another output → `Scale`; `FocusIn`/`FocusOut` → focus; `WM_DELETE_WINDOW`/`xdg_toplevel.close` → `CloseRequested`; `DestroyNotify` → `Destroyed` | a connection, an event queue, a surface and a swap chain — two protocols, only one of which can be tested per session |

Every one of those rows needs an FFI surface Blood 0.0.30 exposes only through a fetched `[ffi]`
package. **That is the blocker, restated precisely: the missing piece is not design, it is the
dependency model.**

## 6. Animation: prepared, not playing

The motion vocabulary already exists and is unchanged: `bloodflow.ui.Motion` (the two named motions and
their scalings), `bloodflow.desktop.interaction` (hover, press, focus, disabled, loading as a state
machine, with reduced motion collapsing every transition to zero), and `bloodflow.ui.Motion.scaled`.

What playback needs, and none of it exists yet:

1. **A frame clock.** The pump has no notion of time on purpose: a `millis` value in this layer would
   be a clock the tests cannot pin. The adapter supplies the delta.
2. **A spring solver.** `interaction.blood` states durations and easings; a spring needs a position and
   a velocity per property, integrated per frame, and that belongs beside the renderer, not in a
   state machine.
3. **Progress interpolation.** A transfer's progress is a real measurement from the engine, not a
   value to be smoothed. When a worker exists to deliver it, the interpolation rule goes here — with
   the explicit rule that a stalled transfer must visibly stall rather than creep.

Nothing above is implemented, and no animation code was written this phase. Writing it now would be
animation of a frame that is never drawn.

## 7. What was executed

`bloodflow.windowhost` is a program root, so the layer is not only asserted but run. It drives the scripted
feed below on **ubuntu-latest, windows-latest and macos-latest**, prints to standard error like every
other diagnostic in this workspace, and the workflow runs it **twice and diffs the runs**, then asserts
seven lines:

```sh
blood_step windowhost_1 run bloodflow.windowhost.main
blood_step windowhost_2 run bloodflow.windowhost.main
```

The trace it prints, in order:

```
window: host=none windows_open=0 toolkit=unavailable
window: script steps=6 final_stage=inactive refusals=0
window: focus_gate=dropped reason=the window does not hold the focus
window: pump handled=2 drew=yes in_flight=1 deferred=0
window: pump_again drew=no coalesced=1 in_flight=1
window: scene draws=31 fills=12 texts=18 clips=1 visible_rows=9
window: display logical=1100x700 scale=1500 physical=1650x1050
window: closed stage=closed windows_open=0
window: status=ok
```

Read what that is, and what it is not. It is a window's whole documented life — created, shown,
resized, focused, rescaled, unfocused — then a key arriving on an unfocused window and being dropped,
then a frame drawn and a second one coalesced while the budget was full, then the draw list for a
hundred thousand rows counted at 31 commands, then a close, a release and destruction. It is **not** a
window: `host=none`, `windows_open=0`, and no pixel anywhere.

The program exits non-zero if the layer behaves differently — a refusal in the script, a draw that
should have been coalesced, or a window that did not finish closing — so the job is red for a
regression, not merely for a compile error.

The run these lines were asserted in:
[`53260591502`](https://github.com/anilreddy/BloodFlow/actions/runs/53260591502), on commit `1a6059c` —
`ok listed=0 picked=938 executed=938 passed=938 failed=0 skipped=0 refused=0`, with the window host
step green on `ubuntu-latest`, `windows-latest` and `macos-latest`.

**What the first run of the new step caught.** The suite was green except for one assertion of this
phase's own: the scene test that walks the draw list inside its clip multiplied the row count by three,
counting the row's hairline as a text run. It failed at `18 != 27`. The draw list was right and the
expectation was wrong — the compact-window test already asserted the same shape with one text run per
row — and it was fixed in `1a6059c`. That is the failure worth having: it cost one run and left a test
that counts what a renderer will actually receive.

## 8. Platform status

| Host | Compiles and tests | Executes the host feed | Opens a window | Can it, today? |
| --- | --- | --- | --- | --- |
| Linux (`ubuntu-latest`) | Yes (CI) | Yes (CI) | **No** | Only through `ui`, which is `[ffi]`, fetched, and unadopted; the runner has no display |
| Windows (`windows-latest`) | Yes (CI) | Yes (CI) | **No** | Same blocker; `ui.desktop` notifications are additionally experimental there |
| macOS (`macos-latest`) | Yes (CI) | Yes (CI) | **No** | Same blocker; Metal is the only renderer that would need no extra driver |

The evidence for each "yes" is the workflow run cited in the pull request that introduced this phase;
the evidence for each "no" is §2. **No screenshot of an application exists in this phase, because no
application ran.**

## 9. Deliberate non-goals

- No FFI, no fetched package, no `package.lock`, no change to the dependency model.
- No second download engine and no download control added: the queue is `bloodflow.desktop`'s.
- No placeholder screen presented as working, and no screenshot.
- No animation playback, no fabricated frame rate, no invented benchmark.
- No claim that rendering, animation or native functionality works. The foundation's tests are not
  evidence that a window opened; they are evidence that the layer a window will drive is correct.

## 10. Language notes, read from the workspace's own source

Recorded because they cost time and because they are facts about the pinned toolchain, not opinions:

- **There is no `let mut`.** Bindings are reassigned directly (`let total: u64 = 0u64` … `total = total + n`).
  `mut` appears only as a marker where a *parameter* is mutated (`mut src: IdSource`) and at call sites
  (`push_bytes(mut piece, …)`).
- **A parameter is borrowed unless the call marks it `move`.** `bloodflow.wire.Head.status_code(head)` leaves
  `head` usable afterwards; `respond(move connection, plan)` consumes it. This is what lets a `Scene`
  be counted three times in one test without copying its `Vec`.
- **`..` in a pattern discards the rest of a struct variant** (`.Queued { .. } => …`), and a match arm
  that does work is a block (`.Chunk { stream: next, length } => { … }`).
- **`Option` and struct variants are constructed with the leading dot** (`return .Some(1_000u64)`,
  `.Some(Signal.Resize { width, height })`), and diagnostics go to `std.sys.Stdio.eprintln`.

## 11. The next milestone, and why it is that one

**Phase 2.46 — one window, on one host, with a human in front of it.**

The foundation is only worth anything if a window eventually drives it, and the gate is a single
sentence: *a window opens, draws the shell, resizes, and closes, on one named host, verified by a
person looking at it.* Three things must be decided to get there, in this order:

1. **The dependency model.** Either `ui` is adopted (`pkg add --allow-ffi ui`, a committed
   `package.lock`, and a fetch step in CI for the three runners), or a first-party adapter is written
   against FFI the toolchain exposes. This is a repository policy decision, not an engineering one,
   and it should be taken by the maintainer rather than assumed by a phase.
2. **A machine with a display.** Not a hosted runner. The `ui.run` probe already returns `2` there,
   and a window claimed on a runner with no screen is exactly the kind of claim this project refuses.
3. **Then the renderer.** `scene.blood`'s draw list is the interface it will consume: `ui.Scene` for
   the headless tests, and the real device for the frame the person sees.

Until then, the honest status of the native desktop is this: **the foundation is built, compiled,
tested and executed; the window is not, and the reason is the toolchain and the environment, not the
design.**
