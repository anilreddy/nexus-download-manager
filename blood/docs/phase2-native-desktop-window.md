# Phase 2.47 — a window, from the operating system

This phase takes BloodFlow from "a desktop application that exists as a package" to "a program that
opens a real window on a real X server, keeps it on screen with an event loop that blocks, and releases
it". It is careful about the line between what ran and what compiled, because that line is the whole
point of the phase: a window is either on screen or it is not.

## What was built

Three packages, one of them new to this phase:

| package | rank | what it is |
| --- | --- | --- |
| `bloodflow.platform` | 0 | the window interface, and the adapters that talk to the operating system |
| `bloodflow.shell` | 5 | the program root: arguments, window, loop, exit code |
| `bloodflow.window`, `bloodflow.render`, `bloodflow.raster` | — | unchanged; the lifecycle, the paint list and the CPU backend this phase reuses |

No lifecycle and no event model was written twice. `bloodflow.platform` knows only what a window is
asked for and what it reports; `bloodflow.window` still owns the state machine, `bloodflow.render` still
owns the paint list, and `bloodflow.raster` still owns pixels.

## The decision that made it possible without Rust and without fetched packages

The obvious route — `pkg/ui`'s `ui.WindowHost` — is a fetched `[ffi]` package: it needs a
`package.lock`, a `Grant`, a prebuilt `wgpu-native` artifact, a GPU and a display. That is four
dependencies too many for a phase whose constraint is "no Rust as an active dependency, no lock file,
no registry".

Blood 0.0.30 documents a C ABI, so the window is the operating system's own API: `libX11` on Linux,
`user32`/`gdi32` on Windows, Cocoa on macOS. The manifest says which symbols and which library:

```blood
ffi: .Some {
    value: Ffi {
        symbols: ["XOpenDisplay", ..., "XCloseDisplay"]
        linux: Link { libs: ["X11"] }
    }
}
```

Two details cost most of the compiler rounds and are worth writing down:

- the `ffi` field is an **Option** (`.Some { value: Ffi { .. } }`), and the capability a C call needs is
  granted **per symbol**: a glob such as `"X*"` parses and grants nothing;
- `provide` belongs at the **program root**. Everywhere else a definition states its need —
  `needs { bloodflow.platform.Xlib }` — and the need travels up the call tree until `main` provides it.
  `Xlib` is therefore `pub` and `bloodflow.shell`'s `Dep` of `bloodflow.platform` carries
  `allow_ffi: true`.

## The window (Linux, X11)

`bloodflow/platform/src/x11.blood` is the adapter, and it is the only file in the workspace that names
a C symbol. `XEvent` is `[u64; 24]` — 192 bytes, `sizeof(XEvent)` on every LP64 host — and every field
is read at its `X.h` offset rather than modelled as a union of thirty event types to use five of them.
Handles are `@repr(transparent)` wrappers, so a `Display *` Xlib returned is the only kind the package
can hold.

What the adapter does, in order:

1. `XOpenDisplay(NULL)` — Xlib's own "use `$DISPLAY`", which is what `xvfb-run` sets;
2. `XDefaultRootWindow` for the parent, `XCreateSimpleWindow` at the spec's size with the palette's
   canvas as border *and* background, so a resize exposes the theme rather than the server's grey;
3. `XStoreName` with the product title, `XInternAtom("WM_DELETE_WINDOW")` + `XSetWMProtocols` so the
   window manager's close button is a request this program hears;
4. `XSelectInput` for exactly seven masks — key, button, motion, expose, structure, focus — so the
   queue cannot hold anything the loop would have to ignore;
5. `XCreateGC`, `XMapWindow`, `XSync` — the window is on screen when `open` returns.

Teardown is the reverse order and is asserted, not assumed: `XDestroyWindow` → `XFreeGC` → `XSync` →
`XCloseDisplay`, and the trace reports `closed released=yes open=no`.

Minimum size and title come from the spec (`720x480`, `BloodFlow`); a resize below the floor is not
refused by a bare X11 server — there is no window manager under Xvfb to ask — so the floor is enforced
at the interface, where a host that *can* refuse it will.

## The event loop

`Window.next(w)` blocks inside `XNextEvent`. There is no sleep, no polling and no timer: a window with
nothing to say costs nothing, and the process is asleep in the kernel. `serve`'s budget ends the loop on
a *deferred* close so that the loop is left by the same path a window manager's close request uses.

The idle evidence is a measurement rather than a claim: CI holds a served window for five seconds with
`/usr/bin/time` around it and asserts `cpu_user < 1.0`. A spinning loop would spend five.

Events are decoded from the raw words and mapped onto a deliberately small vocabulary — shown, resized,
focused, unfocused, exposed, clicked, typed, close requested, destroyed — anything else is
`NativeEvent.None`, which says "the host did something this layer does not model" rather than guessing a
meaning that would differ per platform.

## Cross-process proof

The interesting half of the CI window test uses **two processes**. The first opens the window and waits.
The second opens the same display and asks the X server to resize it, focus it and close it
(`XSendEvent` with a `ClientMessage`). Everything the first process reports then arrived as a real event
over the real protocol, from a process that never touched its memory:

```
shell: event=resized
shell: resized width=1024 height=720
shell: event=focus_gained
shell: event=close_requested
shell: closed released=yes open=no
shell: status=ok
drive: window=<id> resized=yes focused=yes closed=yes
```

The screenshot is taken by the X server itself (`xwd`), not by the application drawing a picture of
itself, and CI checks both its PNG signature and that its header says `1180x760`.

## Renderer seam — status, honestly

The window is a **surface**, and what it currently receives is a fill with the palette's canvas colour
(`XSetForeground` + `XFillRectangle` + `XFlush`). The trace says `painted=yes color=<0xRRGGBB>`, which is
a statement about a real fill on a real drawable — not about a rendered interface.

The composition pipeline exists and is exercised, separately: `bloodflow.render` turns a
`bloodflow.ui.View` into a paint list, `bloodflow.raster` turns that into pixels and a PNG, and CI renders
and diffs seven deterministic frames. What does not exist yet is the **blit**: the path that carries
those pixels into the window. On X11 that is `XCreateImage` + `XPutImage` over the same ABI — one more
symbol pair, no new dependency, no Rust — and it is the next increment, not a redesign.

So: no fake renderer, and no claim that the UI is on screen. The window is real; the pixels in it are
the theme's canvas.

## Platform status

| | Windows | macOS | Linux |
| --- | --- | --- | --- |
| Workspace loads, checks, lints, tests (993) | **Tested** | **Tested** | **Tested** |
| Builds the program root | **Tested** | **Tested** | **Tested** |
| Adapter implemented | **No** — blocked, see below | **No** — blocked, see below | **Yes**, X11 |
| Window opened, resized, focused, closed | **Not run** | **Not run** | **Tested**, Xvfb + two processes |
| Window screenshot | — | — | **Tested**, PNG 1180x760 from `xwd` |
| Idle CPU | — | — | **Tested**, `cpu_user < 1.0` over a 5 s hold |

`bloodflow.shell` exits `3` with `display=unavailable` when there is no display, which is why the
Windows and macOS jobs stay green: they build the program and run everything else, and the window host
is skipped where there is no host to run it on.

**Blockers, stated rather than papered over:**

- **Windows and macOS adapters are not written.** `user32`/`gdi32` needs a `WNDCLASSW` with a
  `@c_fn` window procedure and the `GetMessageW` loop; Cocoa needs `objc_msgSend` casts and an
  `NSApplication` run loop. Both are C-ABI work of the same shape as the X11 adapter, and neither can be
  verified from this machine: there is no Windows or macOS host here, and GitHub's Windows runners have
  no interactive desktop. Writing them and then claiming they work would be exactly the fabrication this
  phase forbids, so they are documented as missing until there is a host to prove them on.
- **No blit path**, as above.
- **No window manager** under Xvfb, so maximise/minimise, decorations and the close *button* are the
  server's business and not observed; what is observed is the `WM_DELETE_WINDOW` protocol message, which
  is the same thing the button sends.
- **High-DPI scaling** is a window-manager and toolkit concern (`_NET_WM_*`, `WM_DPICHANGED`,
  `backingScaleFactor`); with no window manager and no adapter for the other two platforms, nothing in
  this phase reads a scale factor. The window is created at logical pixels and scales nothing.

## Validation

`ubuntu-latest` ran the whole thing; `windows-latest` and `macos-latest` ran everything but the window,
and are green. The evidence is the run itself:

- load, check, lint, 993/993 tests, deterministic conformance, build — all pass, `blood 0.0.30`;
- the smoke mode prints the window id, `size=1180x760 min=720x480 title=BloodFlow`, `adapter=x11`,
  `painted=yes`, `closed released=yes open=no`, `status=ok`;
- the two-process mode resizes to `1024x720`, gains focus, is asked to close, and exits clean;
- `dist/shell/window.png` is a PNG, `1180x760`, published as an artifact;
- idle CPU over the five-second hold is under one second.

Nothing in this document was measured anywhere else. Where the answer is "not on this host", it says so.
