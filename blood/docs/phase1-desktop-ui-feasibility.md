# Desktop UI feasibility

Question: **can the NEXUS window eventually be Blood, or does GPUI have to stay?** GPUI is a Rust
UI toolkit, so keeping it is a permanent Rust dependency in the product — exactly the hybrid the
migration is meant to end. This report records what Blood offers today, what NEXUS needs, and what
therefore has to be true before the UI can move.

No Blood window was built or opened in this phase; the compiler was unavailable
(`phase1-validation.md`). Everything below is read from the v0.0.28 source tree, and each claim
names the file it comes from.

## 1. What Blood ships for a desktop window

| Area | Available in v0.0.28 | Evidence |
| --- | --- | --- |
| Window + GPU rendering | `ui.run(title, w, h, state, draw, on)`; immediate-mode `draw`, message-handling `on` | `pkg/ui/README.md` |
| Layout, text, controls, animation | `v.col`/`v.row`, `ui.Box`, text, buttons, fields, lists, canvas | `pkg/ui/README.md`, `pkg/ui/canvas.blood` |
| Keyboard and pointer input | `v.on_key`, `v.on_input`, `v.on_right_click`, focus order and text-field key handling | `pkg/ui/README.md` (Limits) |
| Accessibility | screen-reader support and a11y tests | `pkg/ui/a11y.blood`, `pkg/ui/a11y_tests.blood` |
| Several windows, panels, overlays | `ui.app.Runner` | `pkg/ui/app/` |
| File dialogs, notifications, clipboard (files and PNG), stored credentials, dock badge, reveal, open-URL | `ui.desktop`: `open_files`, `save_file`, `notify`, `poll_notification_click`, `clipboard_read_files`, `reveal_file`, `open_url`, `set_dock_badge` | `pkg/ui/desktop/desktop.blood` |
| Native macOS menu bar | macOS shell | `pkg/ui/mac/shell_mac.m` |
| DPI scaling | X11 and desktop shells | `pkg/ui/linux/x11_linux.c`, `pkg/ui/desktop/` |
| Headless, deterministic UI tests | `ui.Scene.open`, `FakeShell`, `step_with`, `input_with`, `ui.lint_layout` | `pkg/ui/README.md` |
| Terminal pane, browser, Android, iOS | `ui.terminal`, `ui.web`, `ui.android`, `ui.ios.Surface` | `pkg/ui/README.md` |

That is a real native toolkit, not a prototype: it renders through the GPU (wgpu-native on Linux,
Metal on macOS, Direct3D 12 on Windows) and it has an a11y layer and a testable scene model.

## 2. Build requirements, per host

| Host | Requirement | Consequence for NEXUS |
| --- | --- | --- |
| macOS | Xcode Command Line Tools 16.3 or newer; Apple Silicon (Blood publishes no Intel macOS build) | the product would drop Intel Macs until Blood supports them |
| Linux | Clang **19** or newer (the compiler itself needs 16), a Vulkan driver, `wgpu-native` v29, and Wayland/XCB/xkbcommon/FreeType/HarfBuzz/Fontconfig dev packages | packaging must ship or depend on wgpu-native; headless builds still work, but a window needs the renderer (`ui.run` returns `2` without it) |
| Windows | Experimental: Win32 + Direct3D 12 + DirectWrite; no notifications, no stored credentials | cannot be the only UI path for a Windows beta |
| Browser/mobile | `ui.web`, `ui.android`, `ui.ios` exist but are out of scope here | — |

`ui` also requires `allow_ffi: true` and, for live edge-drag relayout, a named callback
(`blood_ui_live_relayout_cb`) in the dependency declaration.

## 3. What NEXUS needs that is missing or unproven

| NEXUS requirement | Status in v0.0.28 | Risk |
| --- | --- | --- |
| Tray icon with live progress and a context menu | **no tray API found** in `pkg/ui` or `pkg/ui/desktop` (a `tray` symbol appears only inside native test scaffolding) | a tray is a hard requirement for a download manager on Windows and Linux |
| Drag-and-drop of URLs/files onto the window | **no public cross-platform drop API found** (`on_drop`/`drop_files` appear only inside `pkg/ui/mac/metal_mac.m`) | browser-to-app drop is a primary NEXUS interaction |
| Notifications on Linux | `ui.desktop.notify` returns `Unsupported` on Linux | Linux notifications need a portal/DBus path Blood does not have yet |
| Single-instance activation, autostart, protocol handler registration | not part of `ui`; would be `bloodflow.platform` work on `std.sys.Process`/FFI | must be built and validated per host |
| Large virtualised task list with per-row progress | `v.list`/`ui.VList` exist; the README warns that reading `v.width()`/`v.height()` or using `v.list` rebuilds the frame on every resize | measurable, but needs a real 10k-row benchmark |
| Window-state persistence, multi-monitor placement | not in the `ui` surface; the built-in `ui.desktop`/`std.sys` path would need FFI | platform work |
| Crash reporting, updater UI | not UI-specific, but depends on `bloodflow.platform`/`bloodflow.integration` | sequencing |

## 4. Verdict

**GPUI cannot remain permanently, but it cannot be replaced in Phase 1 either.**

- `pkg/ui` is credible enough that a Blood window is the right long-term answer: native rendering,
  a11y, file dialogs, notifications (except Linux), and a deterministic test model that GPUI does
  not offer.
- It is not sufficient today for a shipping product: no tray, no drop, no Linux notifications, no
  Intel macOS, and Windows is labelled experimental by the project itself.
- Keeping GPUI is therefore a **transitional** decision with a named retirement condition, not an
  accepted permanent hybrid.

## 5. Recommended sequence

1. **Phase 1 (this phase):** no UI work, no UI dependency. The GPUI application is unchanged.
2. **Phase 3:** a Blood UI spike — one real screen (task list + a progress row) over the Blood
   session, run headlessly in CI (`ui.Scene` + `FakeShell`) and manually on macOS and Linux. Record
   the truth about tray/drop/Linux notifications after trying them.
3. **Phase 4:** close the gaps as `bloodflow.platform` work (tray, drop, single instance, autostart,
   Linux portal notifications), then move the window screen by screen behind a flag.
4. **Retirement condition for GPUI:** the Blood window passes the input, a11y, tray, drop and
   notification acceptance cases on Windows, macOS and Linux, with recorded runs, and a full release
   ships with the flag on.

If step 2 or 3 fails on a host, the honest fallback is a **temporary** architecture where the Blood
core speaks to a Rust UI over a local, authenticated IPC channel. That is a migration stage with a
retirement condition — never the target architecture, because it keeps GPUI — and it must be
recorded as debt in the register the day it is introduced.
