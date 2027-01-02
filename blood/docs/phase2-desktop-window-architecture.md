# Phase 2.42c — the minimum architecture for a real window, and why none of it runs yet

Question this phase answers: **what is the smallest honest architecture that puts the Phase 2.41
interface and the Phase 2.42 application layer into a native window on Windows, macOS and Linux — and
which of its parts exist today?**

Short answer: the application layer exists and is tested; the window, the event loop and the renderer
do not exist in this workspace and are not faked here. The catalogue facts below were asked of the pinned
compiler inside CI (`blood pkg search`, `blood --help-all`, and the standard-library index), not read
from a design document. What follows is the architecture those three
need, written against what Blood `0.0.30` was *verified* to offer, with each part labelled
**available**, **adoptable with work**, or **absent**.

## 1. What the pinned toolchain offers — verified, not assumed

Facts below come from probes run inside CI against Blood `0.0.30` and are recorded with their evidence
in [`phase2-desktop-ui.md`](phase2-desktop-ui.md) §1 and
[`phase1-desktop-ui-feasibility.md`](phase1-desktop-ui-feasibility.md) §1–2. Nothing here is inferred
from a roadmap.

| Capability | State at 0.0.30 | Consequence |
| --- | --- | --- |
| Window creation | **not a compiler verb** — `blood --help-all` has no window, GPU or display verb | a window is a *library* concern (`ui`), not a runtime one |
| Native window + GPU renderer | **exists** as the first-party `ui` package: Metal on macOS, Direct3D 12 on Windows, wgpu-native + Vulkan on Linux | the renderer does not have to be written — it has to be adopted |
| Event loop | **inside `ui`**: `ui.run(title, w, h, state, draw, on)` with an immediate-mode `draw` and a message handler | the loop is not written by us either, if `ui` is adopted |
| Input, focus, a11y | inside `ui`: `v.on_key`, `v.on_input`, focus order, `ui/a11y.blood` with its own tests | the input layer comes with the toolkit |
| Headless UI testing | inside `ui`: `ui.Scene.open`, `FakeShell`, `step_with`, `input_with`, `ui.lint_layout` | a UI can be tested without a display, which is the only way CI can test one |
| File dialogs, notifications, clipboard, dock badge, reveal, open-URL | `ui.desktop` — with **notifications unsupported on Linux** and **Windows labelled experimental** | platform gaps are real and must be listed per host |
| Tray icon with live progress | **absent** from the public `ui` surface | a download manager cannot ship without it; this is platform work |
| Drag-and-drop onto the window | **absent** from the public surface | a primary NEXUS interaction; platform work |
| Adopting `ui` from this workspace | **blocked today**: it is `[ffi]`, needs `pkg add --allow-ffi` inside a locked workspace, and this workspace has no `package.lock` and fetches nothing in CI | the adoption is a decision with a build-system cost, not a one-line dependency |
| A GPU and a display in CI | **absent** — hosted runners have neither; `ui.run` returns `2` without a renderer | CI cannot open a window; it can only run the headless scene tests |
| Threads or async for the transfer loop | **not verified at the Blood level.** `blood pkg search thread` and `… sync` return *no first-party packages*; the compiler itself offers `--tsan` (ThreadSanitizer) on `test` and `build` and `profile --threads LIST`, so the runtime and the tooling know what a thread is, but the language-level API to start one was not found | see §3.4 — the one open question that gates the design |
| A first-party GPU package | **yes, and it is `[pure]`**: `gpu — building blocks for GPU hosts, with a simulator for tests` | a renderer's *testable* half can be written in Blood without FFI; only the surface needs a host |
| A first-party ABI/header generator | **yes, `[pure]`**: `abi — C, Metal, WGSL and HLSL headers from Blood structs` | the FFI boundary to a native surface can be generated from Blood types instead of hand-written |
| A terminal renderer without a window | **yes, `[pure]`**: `vt` | proves the same shape (`render_plan` → device) is a shipped pattern in this ecosystem |
| Everything else that touches a host | `ui`, `ui.desktop` (`[ffi]`), `watch`, `walk` (`ffi`), `jni`/`objc` (workspace-only, `[ffi]`) | every native surface in this ecosystem is FFI: there is no pure path to a window |

## 2. The four layers, and which of them exist

```text
  ┌──────────────────────────────────────────────────────────────┐
  │ L4  bloodflow.desktop  — queue, settings, shortcuts, notices     │  EXISTS (2.42, 27 tests)
  ├──────────────────────────────────────────────────────────────┤
  │ L3  bloodflow.ui       — roles, tokens, layout, rows, screens    │  EXISTS (2.41, 79 tests)
  ├──────────────────────────────────────────────────────────────┤
  │ L2  renderer       — draw L3 into a surface                  │  ABSENT here; `ui` provides one
  ├──────────────────────────────────────────────────────────────┤
  │ L1  platform       — window, event loop, input, DPI, tray,   │  ABSENT here; `ui` is the only
  │                      drop, dialogs, notifications            │  verified path, and it is partial
  └──────────────────────────────────────────────────────────────┘
```

The important structural point: **L3 and L4 are already written and already tested, and neither of them
knows what a pixel is.** `bloodflow.ui` produces a description of a screen — roles, sections, rows, counts,
badges, measured text runs and the order a keyboard walks them. `bloodflow.desktop` produces the state that
description is made from. That is why the window can be added later without touching either of them,
and why no part of this repository has to be rewritten to put one on screen.

What is *not* written is exactly the two layers that need a host: something that owns an OS window and
an event loop, and something that rasterises the description into it.

## 3. Minimum architecture, by layer

### 3.1 L1 — platform: one interface, three backends

The minimum is a single seam with three implementations and no platform `if` in the application code.
The shape the application needs is small:

| Operation | Windows | macOS | Linux |
| --- | --- | --- | --- |
| create/destroy a top-level window, set title and min size | `CreateWindowExW`, `WM_*` | `NSWindow`, `NSApplication` | XDG shell surface (Wayland) or `XCB` |
| run the event loop, dispatch to the app on the UI thread | message pump (`GetMessage`) | `NSApplication.run` + delegate | `wl_display_dispatch` / `xcb_wait_for_event` |
| keyboard, pointer, wheel, focus | `WM_KEYDOWN`, `WM_MOUSEMOVE`, … | `NSEvent` | `wl_keyboard`/`wl_pointer`, XCB events |
| DPI / scale factor | `GetDpiForWindow` | `backingScaleFactor` | `wl_output` scale, XCB DPI |
| tray icon with a live tooltip and a context menu | `Shell_NotifyIcon` + `WM_COMMAND` | `NSStatusItem` | StatusNotifierItem over DBus |
| drag-and-drop of URLs/files | `WM_DROPFILES` / `IDropTarget` | `NSDraggingDestination` | `wl_data_device` / XDND |
| native notifications | WinRT toast | `UNUserNotificationCenter` | portal `org.freedesktop.Notifications` |
| clipboard (text, file URLs) | `OleSetClipboard` | `NSPasteboard` | `wl_data_device` / X selection |

**Blood `0.0.30` offers this only inside `ui`** (for the first five rows, and incompletely for the
last three). There is no `std.sys` window or tray module. So L1 has exactly two honest options:

- **Adopt `ui`** — it already owns a window, an event loop and a renderer on all three hosts; the tray
  and drop gaps must then be closed inside `ui` (or by FFI of our own next to it);
- **Write L1 ourselves over FFI** — three native backends plus a renderer; that is a multi-phase
  project, not a phase.

Either way the *interface* above is the deliverable to design first, because the application layer must
not learn a platform name.

### 3.2 L2 — renderer

The renderer's whole job is to take what `bloodflow.ui` already produces and put it on a surface. Two
minimums, in order of honesty:

1. **GPU**: `ui`'s existing renderer (Metal / D3D12 / Vulkan through wgpu-native). This is the only one
   that can run at 60 Hz on the row list a download manager needs.
2. **Software fallback**: a CPU rasteriser over the same description, correct but slow, useful for tests
   and for hosts without a GPU. Worth designing the seam for; not worth building before the GPU path
   exists.

**No renderer exists in this workspace and none is claimed.** `bloodflow.ui` deliberately produces
*measurements and structure*, not pixels, so a renderer is the missing consumer, not a missing model.

### 3.3 The seam between L1/L2 and L4

One thread owns the application state; the platform loop calls it and it returns a description:

```text
loop step:
  (a) drain platform events          -> bloodflow.desktop.Event        (2.42: interaction.blood)
  (b) map keystrokes to commands     -> bloodflow.desktop.Command      (2.42: shortcut.blood)
  (c) apply commands to the queue    -> new Controller             (2.42: controller.blood)
  (d) turn engine answers into notices-> bloodflow.desktop.Notice      (2.42: notice.blood)
  (e) build the screen description   -> bloodflow.ui.Screen            (2.41: state.blood)
  (f) hand it to the renderer        -> (does not exist)
```

Steps (a)–(e) exist as functions today and are tested without a window. Step (f) is the only one a
renderer would add, and it takes a value that already exists.

### 3.3a GPU resource management — the minimum, stated

A renderer that runs for months needs four explicit lifetimes, and none of them is optional in a
download manager that a person leaves open:

| Resource | Lifetime | What must be true |
| --- | --- | --- |
| device, swapchain, pipelines | one per window; recreated when the surface changes | released in the reverse order they were created, on the same thread that owns the loop |
| frame resources (command buffers, staging buffers) | 2–3 in flight, reused | a frame may not be rewritten while the GPU is still reading it: a fence or a frame index, not a sleep |
| textures and glyph atlases | cached by key, evicted under a budget | one atlas per scale factor, or text blurs at the wrong DPI |
| buffers holding row data | rebuilt per frame, bounded | a 10 000-row list must not reallocate per frame; the plan `bloodflow.ui` produces is already bounded by the visible window |

`ui` answers all four internally, and the first-party `gpu` package documents the same shapes with a
simulator. **Writing a renderer without one of those two is not a minimum; it is a research project.**
GPU resources are also the reason the FFI grant is not a formality: a wrong release order is a crash a
test cannot catch, and a leak is invisible until the driver kills the process.

### 3.3b Resizing and responsiveness — what the seam must guarantee

| Requirement | Consequence for the architecture |
| --- | --- |
| the window resizes without the UI thread doing work proportional to the list | the row model is a **view over the queue**, sliced to the visible window by `bloodflow.ui`'s layout, not a copy per resize |
| a resize never blocks on the network | transfers live on the worker (§3.4); the frame thread never calls `begin`/`finish` |
| the layout reflows at three window classes (Phase 2.41: 1 100 / 940 / 760 px) | already implemented and unit-tested in `bloodflow.ui`, with measured text runs rather than guesses |
| a slow frame does not lose input | events are queued by the platform loop and drained per frame; the seam must never drop a keystroke because a frame overran |
| reduced motion is honoured | already implemented: `bloodflow.ui`'s motion tokens collapse to zero, and `bloodflow.desktop.interaction` reports the collapsed duration |

**Nothing above is measured today**, because there is no frame loop to measure. When one exists, the
acceptance criterion is a recorded run: 1 000 rows, resized continuously for ten seconds, no frame over
16 ms on the reference machine, and no allocation per frame in the row path.

### 3.4 The one open question that gates everything: where a transfer runs

`bloodflow.download.begin`/`finish` are **blocking**. A frame loop cannot call `finish` directly: the window
would freeze for the length of the download, which is precisely the "no UI blocking on network" rule
this project set for itself.

So the minimum architecture has a **transfer thread** — one worker that owns the queue's in-flight
exchanges and posts results back to the UI thread:

```text
UI thread   : (a)…(f) above, plus "start" and "cancel" requests posted to the worker
worker thread: begin(id) -> finish(id) -> post Finished(id, DownloadResult)
```

This requires two primitives that this workspace has **not verified** at 0.0.30:

1. a way to run a second thread (a `std.sys` thread or an async runtime that can be awaited);
2. a hand-off queue between threads with no data race (an `std.sync` channel or a mutex-guarded deque).

Until both exist and are measured, the correct design is *not* to invent them: it is to state that the
UI must never call `finish` on the frame thread, and that the cancellation and live-progress features
`bloodflow.desktop` models (pause, resume, stop-all, `Entry.written`) become real on the frame at the moment
the worker exists — and not before. Phase 2.42b's report lists the same two gaps from the test side
(§5): no mid-transfer cancel, no progress during a transfer. They are the same missing primitive.

## 4. Per-host minimum, in one table

| | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Window + loop | Win32 message pump | `NSApplication` on the main thread, `NSWindow` | Wayland preferred, XCB fallback |
| Renderer | Direct3D 12 | Metal | Vulkan (wgpu-native v29) |
| Toolchain needed | MSVC + Windows SDK | Xcode CLT 16.3+, **Apple Silicon only** at 0.0.30 | Clang 19+, Vulkan driver, Wayland/XCB/xkbcommon/FreeType/HarfBuzz/Fontconfig dev packages |
| Notifications | toast (works) | `UNUserNotificationCenter` (works) | portal — **not supported by `ui` today** |
| Tray | required for a download manager | required | required (`StatusNotifierItem`) |
| Drop | required | required | required |
| `ui`'s own label | **experimental** | supported | supported |
| Can CI prove it? | no GPU/display — headless scene tests only | same | same |

Two consequences worth stating plainly: **the product's most important host is the one the toolkit calls
experimental**, and **no hosted runner can show that a window opens**. Any future claim that the window
works must therefore come from a recorded run on a real machine of each family, not from a green CI.

## 5. The decisions that must be taken before any of this is built

1. **Adopt `ui`, or write L1.** Adopting means adding `package.lock`, a fetch step and `--allow-ffi` to a
   workflow whose current promise is that it fetches nothing. Writing L1 means three native backends and
   a renderer — a large, separate programme.
2. **Verify the threading primitive** (§3.4) before designing the worker, because every live-progress
   and cancel feature depends on it. The catalogue says there is no first-party thread or channel
   package; the compiler's own `--tsan` and `profile --threads` say the runtime has threads. What is
   missing is the Blood-level API this workspace may call, and one probe answers it: write the smallest
   program that spawns a thread and passes a value back, and see what the compiler says.
3. **Close the tray and drop gaps** — either upstream in `ui`, or by a narrow FFI of our own beside it.
   Without a tray, a download manager is not shippable on Windows or Linux.
4. **Decide what CI is allowed to claim.** Headless scene tests can prove layout, keyboard order and
   state transitions; they cannot prove a window appeared. The release gate needs a manual, recorded run
   per host.
5. **Intel macOS** is unsupported by the toolchain at 0.0.30 (no published Intel build). Either that is
   accepted as a product decision, or it waits on the toolchain.

## 6. Sequence, with exit criteria — no dates, no promises

| Step | Deliverable | Exit criterion |
| --- | --- | --- |
| 1 | `bloodflow.platform` **interface** only (no implementation): window, loop, input, scale, tray, drop, notification | the interface compiles and `bloodflow.desktop` can be written against it with no platform name in the code |
| 2 | A headless scene test that renders a real `bloodflow.ui.Screen` through the interface's fake shell | layout, focus order and row counts asserted without a display |
| 3 | One real backend — the host a maintainer actually sits at | a window opens, a row's progress moves, a tray tooltip updates; recorded |
| 4 | Renderer behind the same seam | 60 Hz row list with 1 000 rows, measured, not estimated |
| 5 | Worker thread + live cancel/progress | a transfer cancelled mid-body leaves a resumable partial and the UI never blocks |
| 6 | The other two backends, then the release gate | each host recorded, with tray, drop and notification behaviour stated |

**Nothing in this document is implemented.** No window is created, no event loop runs, no pixel is
drawn and no animation plays in this repository today; §2's bottom two layers are absent, and every
sentence above that describes them is about work that remains.

## 7. What is deliberately not proposed

- **No second download engine**, and no transfer logic in the platform layer: L1 and L2 move bytes to
  the screen, never from the network.
- **No FFI in this phase.** The `caps` and `needs` model is the reason the engine's behaviour can be
  tested at all; adding an unaudited C surface to reach a window would trade that away for a screenshot.
- **No fake window, no mock renderer, no fabricated frame times.** A screenshot of a window that does
  not exist is a lie with a file name.
- **No claim that the application is "almost done"**: the queue is done and tested, the interface model
  is done and tested, and the half that touches the operating system has not been started.
