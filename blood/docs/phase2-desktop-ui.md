# Phase 2.41 — the desktop UI foundation, and the window that is not there

**Ask:** a premium, native desktop interface for NEXUS — sidebar, toolbar, download list, six views,
a design system, responsive behaviour, tests, three platforms.

**Delivered:** the design system and the interface's state model, implemented and tested in Blood
0.0.30 on Linux, Windows and macOS.

**Not delivered: a window.** This toolchain can draw one — the language ships `ui`, a native
GPU-rendered toolkit — but this workspace cannot adopt it without a dependency, FFI and renderer
decision that has not been made, and a window cannot be opened on a hosted runner at all. Phase 2.41
builds everything a window is made of *except* the window, states exactly what is missing, and refuses
to fake the rest. **There are no screenshots in this document, because there is no running
application to photograph.**

## 1. Capability verification

Method: the 0.0.30 archive cannot be downloaded into this environment (every attempt ends in a TLS
`EOF` from `release-assets.githubusercontent.com`), so the questions were asked of the pinned
toolchain *inside CI*, where it is installed and verified, and the answers were read back from check-run
annotations. Nothing below is assumed from a document.

| Question | Answer | Evidence |
| --- | --- | --- |
| Compiler and runtime version | `0.0.30`, pinned in `workspace.blood`, installed from the release archive and checked before any step | `blood --version` in CI; `workspace.blood` |
| Is a window a compiler verb? | **No.** `blood --help-all` lists `new`, `check`, `test`, `build`, `run`, `lint`, `map`, `show`, `profile`, `bench`, `pkg`, `toolchain`, `guide`. Nothing in the CLI mentions a window, a GPU, a renderer or a display; `grep -i 'window\|gui\|render'` over the verb list returns nothing | probe annotation `probe verbs` |
| Is there a native UI package? | **Yes.** `blood pkg search ui` (offline first-party catalog) reports `ui  [ffi]  native windows on macOS, Linux and Windows, plus iOS, Android and the web`, category *Interfaces*, keywords *desktop, gui, widget, window* | probe annotation `probe pkg search ui` |
| What comes with it? | `ui.app` (`[ffi (via dep)]` — runs a `ui` app), `ui.desktop` (`[ffi]` — file dialogs, links, dock badges, notifications), `ui.terminal` (`[Clock, Fs, Net, Process, Random, Scheduler, ffi]`), `ui.android`, and five pure parts: `ui.authority`, `ui.doc`, `ui.handoff`, `ui.render_plan`, `ui.tokens` | same |
| Can this workspace add it? | **No.** `blood pkg add` must run inside a workspace member and an external dependency must be locked: the compiler refuses one that is not, with `external dependency '<name>' … needs blood pkg lock` (measured in Phase 2.33). This workspace has no `package.lock`, no fetch step in CI, and passed the `pkg add` probe only a usage error because the package manager needs a locked workspace | probe annotations `probe add dry`, `probe lock file`; `phase2-tls-foundation.md` §"the refusal the compiler gave" |
| Does `ui` need FFI? | **Yes** — `[ffi]` in the catalog, and `pkg add` has a `--allow-ffi` flag and an `--allow-callback` flag that `ui` is documented (Phase 1, read from the 0.0.30 tree) to need for live relayout | `probe pkg help`; `phase1-desktop-ui-feasibility.md` §2 |
| Keyboard, pointer, accessibility, animation? | Present **in the package**: `v.on_key`, `v.on_input`, focus order, `ui/a11y.blood` with its own tests, animation timings; and a headless, deterministic test model (`ui.Scene`, `FakeShell`, `ui.lint_layout`). None of it is reachable without the dependency | `phase1-desktop-ui-feasibility.md` §1, read from the same tagged source |
| Three operating systems? | The package claims macOS, Linux and Windows; the project's own README calls Windows **experimental** and publishes no Intel macOS build. The renderer is Metal on macOS, wgpu-native + Vulkan on Linux, Direct3D 12 on Windows | `phase1-desktop-ui-feasibility.md` §2 |
| Can CI open a window? | **No.** Hosted runners have no display server and no GPU; `ui.run` returns `2` without a renderer. A UI that only runs where a person is sitting cannot be the only evidence a release has | `phase1-desktop-ui-feasibility.md` §2 |

**Conclusion.** A native window is *possible* on this toolchain and *not available to this workspace
under this phase's rules*: it is a fetched FFI dependency, the workspace has none and its CI fetches
nothing, the renderer needs a GPU and a display no runner has, and the platform the product needs most
(Windows) is the one the package labels experimental.

## 2. Options considered

| Option | What it costs | What it buys | Verdict |
| --- | --- | --- | --- |
| **A. Adopt `ui` now** | A first fetched dependency, `package.lock`, a network fetch in CI, `allow_ffi`, clang 19 + wgpu-native + Vulkan/Wayland dev packages on Linux, an experimental Windows backend, and a renderer no CI runner has | A real window, native rendering, a11y, a headless scene model | **Rejected for this phase.** It changes CI's inputs and the workspace's dependency posture, and none of it could be validated here — the phase forbids weakening CI to make a result look green |
| **B. Speak to the Rust GPUI app over IPC** | Keeps a Rust UI in the product permanently | A window today | **Rejected as a target.** That is the migration's transitional state, not its destination; documenting it as the answer to "build the UI in Blood" would be a category error |
| **C. Embed a web view through FFI** | FFI this workspace does not have, plus a browser engine per platform | HTML/CSS drawing | **Rejected.** It is precisely the fake native interface the phase forbids, and it would add a renderer this repository cannot audit |
| **D. Build the interface's design system and state model in pure Blood, and define the renderer seam** | No pixels yet | Every decision a renderer needs, made once, in a form that compiles and is tested on all three platforms; a dependency decision deferred to a phase that is allowed to make it | **Chosen** |

Option D is not a compromise about *quality*; it is a decision about *evidence*. Everything in
`bloodflow.ui` is asserted by tests that fail loudly if the design drifts, and none of it has to be thrown
away when a renderer arrives: the renderer reads these values instead of re-deciding them.

## 3. What was built

`bloodflow/ui` — a sixteenth workspace member, `caps: []`, no dependencies, no FFI, no capability of any
kind. Eight source files, six test files.

| File | What it holds |
| --- | --- |
| `token.blood` | `Color` (8-bit RGB), Rec. 601 luma in thousandths with integer arithmetic, separation, `#RRGGBB` text |
| `theme.blood` | `Appearance` (light, dark), `Preference` (+ `System` resolving against the desktop), `Role` (14 roles), `Theme` in two palettes, the separation floors, `Theme.resolve` |
| `metric.blood` | spacing, radii, hairlines, focus ring, icon sizes, the type scale with line heights and weights, elevation with blur/offset/alpha, motion with durations and curves, `Motion.scaled` for reduced motion, and the window minimum |
| `navigation.blood` | the seven sections, labels, keys, icons, counts, the badge rule (hidden at zero, `999+` above), keyboard order with wrapping, the contextual title and summary line |
| `row.blood` | `Status`, the five states and what each permits, the `Row` view model, progress in thousandths, size/speed/ETA as `Option`, byte and duration formatting, the action list per state |
| `query.blood` | search (case-insensitive, ASCII), the section filter, four sorts with their own directions, a stable insertion sort over *positions*, and the rule that keeps "empty" and "no results" apart |
| `layout.blood` | three window classes, the resolved geometry of a window (sidebar width, labels, row height, what is hidden), the minimum size, capacity in rows, and the region list the shell draws |
| `state.blood` | `Screen` (settings, loading, empty, no results, error, content), the precedence that decides it, and the copy each placeholder shows |

## 4. The design system, concretely

- **Colour.** Fourteen roles, two palettes, one accessor. A component asks for `TextSecondary`; it
  cannot ask for `#57534E`. Light: warm white canvas `#F8F8FA`, white panels, the Blood red
  `#D92D3E` as the one accent, deep green success, amber warning, a crimson dark enough to be text.
  Dark: `#101014` canvas, charcoal panels, the **same** red, warm-white text. Phase 2.43 replaced the
  original blue pairing with the Blood palette; [`phase2-theme-blood-palette.md`](phase2-theme-blood-palette.md)
  is now the authority for every value.
- **Legibility is checked, not asserted.** Every text role keeps a stated separation from the surface
  it sits on (floor 120/1000), every border keeps 25/1000, and accent text keeps 120/1000 against the
  accent, in both appearances — all of it asserted by tests. The metric is Rec. 601 luma, deliberately
  **not** a WCAG contrast ratio: that needs the sRGB transfer function raised to 2.4 and this
  workspace has no floating point, so claiming AA would be a claim no test in this repository makes.
- **Type.** Five steps (28/20/14/13/11) with line heights held between 1.2 and 1.5 of their size and
  weights from 400 to 650 — a test walks the whole scale and fails if a step drifts.
- **Spacing and shape.** A 4/8/12/16/24/32/48 scale, radii 6/10/14/pill, one hairline, a two-unit
  focus ring. Elevation is three levels with blur, offset and alpha, and even a dialog's shadow is
  under a fifth of full black.
- **Motion.** 120/180/240 ms with named curves, and `Motion.scaled(m, reduced)` returning **zero**:
  reduced motion removes the movement rather than shortening it.
- **Icons.** Three sizes and a name per section, so the artwork stays the renderer's problem while the
  design system keeps the vocabulary.

## 5. The views

Six download views and a settings pane are one `Section` enum and one `Query`. The views are not six
layouts: `Section` decides the filter, `Query` decides the order and the search, and `Screen` decides
whether the pane draws a list, a placeholder or the settings page. Adding an eighth view means adding
an enum case, a label and a count — not a screen.

The row is one reusable model: file name, source, size, progress, status, speed and ETA, each of them
optional exactly where the data is. `Row.speed_text` returns `None` when nothing was measured and also
when the measurement is zero; `Row.eta_text` returns `None` unless the size and the rate are both
known; a download of unknown length has no progress bar because there is nothing to draw one against.
**No statistic in this phase is fabricated, and the tests are written to catch it if one ever is.**

## 6. Responsive behaviour

| Window width | Class | Sidebar | Row | Source line | Size column |
| --- | --- | --- | --- | --- | --- |
| 760–899 | compact | icons only, 64 | 56 | hidden | hidden |
| 900–1179 | regular | labels, 232 | 64 | shown | shown |
| 1180+ | wide | labels, 232 | 64 | shown | shown, with 32-unit content margins |

The minimum window is 760×520: title bar, toolbar, header and **at least six rows**, which a test
asserts at that exact size. A window smaller than the minimum is clamped in the layout value rather
than drawn wrong, so a test can ask for 10×10 and get the smallest usable arrangement. What is given
up when the window narrows is fixed and stated: the source line first, then the size column, then the
sidebar's labels — never the file name and never the progress.

## 7. Testing

Seventy-nine tests in the member — 844 in the workspace — run by the same `blood test` as everything else on
ubuntu-latest, windows-latest and macos-latest:

| Area | What the tests assert |
| --- | --- |
| colour and luma | weights, the black/white ends, the hex notation, separation as a magnitude |
| themes | every role resolves in both palettes, the two palettes differ, dark is dark, text/surface/border/accent separation floors, `System` preference resolution |
| metrics | every scale is monotone, line-height ratios stay in range, reduced motion is zero |
| navigation | sidebar order, unique keys, counts add up, badges hidden at zero and capped at `999+`, wrapping in both directions, the summary sentences |
| rows | progress capped and absent when unknown, formatting of sizes/rates/durations, ETA rounded up, speed absent when unmeasured, actions per state |
| query | case-insensitive search, section filter, four sort orders with stability, positions rather than copies, empty vs no-results |
| layout | the three classes, the clamp, capacity at the minimum, regions for content/placeholder/settings |
| screens | failure over loading over empty, no-results distinct from empty, settings its own screen, every placeholder has copy |

**What the tests cannot see:** a pixel. They assert the model a renderer consumes, not what it draws.
That distinction is the whole reason this phase is called a foundation.

## 8. Screenshots

**None.** The completion criteria ask for screenshots "of the actual running application where
available". No application was launched in this phase, because no window can be created on this
toolchain in this environment, so there is nothing to photograph. Producing an image and calling it a
screenshot would be the exact failure mode this project has refused since Phase 1: a claim of
capability that was never executed. When a renderer arrives, the screenshots go here, taken from a
window that a person opened.

## 9. What must be true before the window exists

1. **A dependency decision.** `ui` is a fetched first-party package: adopting it means a
   `package.lock`, `blood pkg lock` in the build, and a network fetch in CI — a deliberate change to a
   repository that has shipped 24 phases with no fetched dependency. It needs an explicit decision,
   not a quiet `pkg add`.
2. **FFI.** `ui` needs `allow_ffi` and, for live relayout, a named callback in the dependency
   declaration. Capability declarations in this workspace are audited (`bloodflow.audit`, and
   `blood-capability-audit.md`); an FFI grant would be the first.
3. **A renderer on the runner.** Either a CI host with a GPU and a virtual display for the headless
   scene tests that need one, or a split where `ui.Scene` runs without a renderer and only the shell
   is host-specific — that split has to be measured, not assumed.
4. **The Windows question.** The project labels its Windows backend experimental. A download manager
   for Windows cannot ship an experimental window without saying so in the release notes.
5. **The gaps Phase 1 already found**, which no phase has closed: no tray, no cross-platform file
   drop, no Linux notifications. A download manager without a tray is a beta decision, not a detail.

Until all five are settled, `bloodflow.ui` is what "the desktop UI" honestly means on Blood 0.0.30 today:
the design system, the navigation, the row, the queries, the geometry and the empty states — decided,
compiled, and checked on three operating systems, waiting for something to draw them.
