# Phase 2.46 — the rendering foundation: a paint list, a CPU reference backend, and plates

Phase 2.45 built a window that cannot be opened. It has a lifecycle, a frame pump, a focus gate, display
scaling and a draw list — and no runner in this repository can put a pixel on a screen, because the only
first-party UI path in the pinned toolchain is a fetched `[ffi]` package (`ui`, Metal/D3D12/wgpu) that
this workspace may not adopt.

That leaves a question this phase exists to answer: **can the design be demonstrated without a window?**

The answer is yes, in exactly one sense, and this phase is careful about which: the design's *screens* can
be rendered — by the real code, from the real models, through the real palette — into files a person can
open. That is not a screenshot, not a window, and not a GPU. It is the design system executed.

## 1. What the toolchain does and does not provide

The question was asked of the compiler in CI, not of a blog post:

| Question | Answer |
| --- | --- |
| Does `std` ship a drawing surface, canvas, or rasterizer? | **No.** |
| An image or PNG codec? | **No.** |
| A font, glyph or text shaping API? | **No.** |
| Any blend, composite or colour-class symbol? | Only `std.sys.ColorMode`, which is a terminal setting. |
| Then what is `std.draw`? | A namespace of **eleven definitions** for printing values; `blood show std.draw` answers "`std.draw` is a namespace (11 definitions)" and offers no canvas. |

So the renderer is not something to be discovered in the standard library. It had to be built, and the
only question left was how much of it could be honestly claimed. The answer is in §6.

## 2. Three packages, each with one job

The rendering layer sits **above** `bloodflow.window`, not inside it. `bloodflow.window`'s `Scene` is a *layout
and draw list* — fifty-odd rectangles and text runs for one window at one size — and it stays that: its
counts and its tests are unchanged by this phase. What a screen needs in addition to a draw list is a
vocabulary of paint, and that is a different responsibility with a different dependency (`bloodflow.ui`'s
colour roles and type scale).

| Package | Capabilities | Responsibility |
| --- | --- | --- |
| `bloodflow.render` | none | The paint list (`Area`, `Paint`, `Tally`, `coverage`), the four glass layers, the effect levels and their fallback order, damage tracking, and the eleven components the window is assembled from. Pure geometry: no clock, no file, no window. |
| `bloodflow.raster` | none | The CPU reference backend: a paint list evaluated into an RGB image, plus a PNG encoder written against `std.bytes`. Pure functions, no capability, no temporary directory. |
| `bloodflow.plates` | `.Fs`, `.Stdio` | The program root. It builds the design's models, renders seven frames through the two packages above, and writes them into `dist/plates/`. A program, because writing files needs a capability and the renderer must not. |

The split matters: it is what lets `bloodflow.raster` be tested without touching a filesystem, and what keeps
the *pixel* claims in one package and the *geometry* claims in another.

## 3. The paint list

A frame is a `Vec<Paint>`, built in draw order, holding five kinds of command:

| Command | Meaning |
| --- | --- |
| `Fill { area, radius, role, alpha }` | A rounded rectangle in a palette role, opaque or washed. |
| `Text { area, style, role, alpha }` | A run of text laid out in a box, in a type style and a role. |
| `Clip { area }` | Every command after this one is cut to `area`. A clip of the whole window restores. |
| `Shadow { area, radius, elevation }` | Depth, expressed as one of the three elevations. |
| `Blur { area, radius }` | A backdrop blur behind a translucent surface. |

Three properties are deliberate:

1. **A command names a role, never a colour.** `Fill` carries a `bloodflow.ui.Role`; the theme answers the
   hex. That is why the same paint list produces the light frame and the dark one with no branch in any
   component.
2. **The list is countable.** `Tally.of(paints)` reports how many of each kind a frame holds, and the
   tests assert those counts. A draw budget is therefore checkable without rendering anything.
3. **Clipping is a command, not a stack.** There is no `pop`. A frame that pushes a clip ends by pushing
   the window's own rectangle. It is one rule to remember and one rule to test, and both are in the suite.

`Area` is the geometry: `of`, `right`, `bottom`, `area`, `is_empty`, `contains`, `intersect`, `union`,
`inset`, and `coverage` — the antialiasing contract, four subsamples per axis, in thousandths.

## 4. Glass

Every surface in the interface is one of four layers, and the layer decides four things at once:

| Layer | Role | Face alpha (full effects) | Radius | Elevation | Backdrop |
| --- | --- | --- | --- | --- | --- |
| `Canvas` | canvas | 1000 | 0 | flat | 0 |
| `Surface` | surface | 960 | `RADIUS_MD` | flat | small |
| `Raised` | surface, raised | 900 | `RADIUS_MD` | raised | medium |
| `Overlay` | surface, raised | 840 | `RADIUS_LG` | overlay | large |

A layer emits, in order: a blur (if the level allows), a shadow (if the level allows), a fill in the
border colour, and then the face inset by one hairline at the layer's alpha. That is why a panel has an
edge even with every effect switched off.

The effect levels give up depth in a stated order, worst case last:

| Level | Blur | Translucency | Shadows |
| --- | --- | --- | --- |
| `full` | yes | yes | yes |
| `reduced` | no | yes | no |
| `flat` | no | **no** | no |

`Effects.covers(a, b)` answers whether `a` permits everything `b` asks for, which is how a backend
advertises what it can draw. `reduced` is the level a renderer that cannot blur — and therefore cannot
shadow either, because a shadow is a soft edge and a hard one is a stain — must report, and it is exactly
the level §6's backend implements. `flat` is one step further: no translucency and no rounded corners, for
a host with no compositing at all.

## 5. The eleven components

The window is assembled from a closed set, each one a function from a model to a paint list:

1. **Window shell** — canvas, title bar, sidebar, content pane, details panel, then whatever is in front.
2. **Title bar** — the brand mark and the product name, with the hairline under it. The window's own
   controls belong to the platform, so none are drawn.
3. **Sidebar** — the labelled panel or the icon rail, seven items, the badge pill per section, and the
   rule above Settings.
4. **Navigation item** — accent wash and a two-unit rail when selected, surface when hovered, icon square,
   optional label, optional count.
5. **Toolbar** — the section title, the search field and the primary action. Both right-hand controls are
   *dropped* rather than crushed when the window is too narrow, the same rule the layout already applies.
6. **Download row** — name, source line, progress track, status dot and label, hairline underneath. A row
   of unknown size draws the track and **no fill**: a percentage invented for a response that never stated
   its length is the fabrication `bloodflow.ui.Row` exists to prevent.
7. **Progress indicator** — the track, and a fill in the status's own colour and never past 1000‰.
8. **Status indicator** — a dot in the status colour and a caption beside it.
9. **Button** — accent fill, or a raised surface with an edge; hovered, pressed, focused (a ring outside the
   face, not a moved button) and disabled (the face at 380/1000 — dimmed, not hidden).
10. **Details panel** — the selected download's frame: title, source, four label/value rows, a progress
    track, and the two actions. With nothing selected it draws its frame and fabricates no row.
11. **Dialog** and **menu** — a scrim at 620/1000 of the canvas role (a dialog dims the window it belongs
    to rather than greying it out), a glass card, and the controls that decide it.

Each is tested for the thing it is easy to get wrong: that a zero-sized area emits nothing at all, that a
row draws fewer commands for an unknown size than for a known one, that a focused button grows a ring
rather than moving, that every command stays inside the window.

## 6. The reference backend, and exactly what it cannot do

`bloodflow.raster` evaluates a paint list **as a pure function**: for each pixel, start at the theme's canvas
and composite every command that covers it, in order. There is no framebuffer, so there is nothing to
corrupt and nothing to stale; the same list produces the same bytes on Linux, Windows and macOS.

The compositing is integer source-over: `(over × α + base × (1000 − α) + 500) / 1000`, once per channel,
rounded once. Integer maths is not an approximation here — it is the specification, because floating point
is the one thing that cannot promise the same bytes on three hosts.

Three things it deliberately does **not** do, stated in the package documentation and printed by the
program every time it runs:

| Limit | Why | What is drawn instead |
| --- | --- | --- |
| **No backdrop blur** | There is no blur without a GPU or a convolution the frame budget does not allow. | The surface's own alpha and its border — the design's stated fallback. |
| **No shadows** | A flat black rectangle under a panel is not a shadow, it is a stain, and an approximation would be a picture claiming a depth the backend never computes. | The border the layer already draws — the depth of `Effects.reduced()`, which is what the backend reports. |
| **No glyphs** | This workspace has no font, and `std` has no text API. | **Greeked text**: a solid bar the width of the run, at the x-height band of its type style, in the role's colour. Layout, hierarchy and colour are visible; the words are not, and no image pretends to show type. |

The consequence is honest and worth stating plainly: a plate shows a real interface *skeleton* — real
geometry, real palette, real component composition — with stand-in bars where the words will be. It is
evidence about layout and colour, and evidence about nothing else.

## 7. A PNG encoder written here

`std` ships no image format, so `bloodflow/raster/src/png.blood` writes one: the eight-byte signature, `IHDR`,
one `IDAT`, `IEND`, and the two checksums the format requires — CRC-32 over each chunk's type and data,
Adler-32 over the uncompressed stream.

Compression is **stored deflate**: a valid zlib stream in which the bytes follow verbatim behind their
length and its one's complement. Every PNG reader accepts it, the encoder needs no Huffman table and no
match finder, and the file is about four megabytes per plate on a build machine. A real compressor is a
later phase's problem and not a correctness risk this one has to take.

The tests do not trust the file name: they read the encoder's own bytes — signature, `IHDR` length, width
and height, bit depth, colour type, the last twelve bytes as `IEND` — and they check the known CRC of
`IEND` (`0xAE426082`) against the implementation.

## 8. The plates, and why they are deterministic

`bloodflow.plates` renders seven frames from `bloodflow.ui`'s own models over **synthetic sample rows**:

| Plate | Size | Shows |
| --- | --- | --- |
| `01-library-light` | 1180×760 | the full window: labelled sidebar with badges, toolbar, nine rows, one selected |
| `02-library-dark` | 1180×760 | the same model in the dark appearance |
| `03-details-light` | 1180×760 | the details panel open on the selected row |
| `04-compact-rail` | 800×560 | the compact window: icon rail, no search field, shorter rows |
| `05-dialog-light` | 1180×760 | a dialog and its scrim in front of the list |
| `06-menu-dark` | 1180×760 | a menu in front of the list, dark appearance |
| `07-empty-light` | 1180×760 | the placeholder card in place of the list |

The program prints its own caption before it writes anything —
`plates: engine=cpu-reference effects=reduced blur=none shadow=none text=greeked rows=synthetic` — so a
frame cannot travel without its limits attached.

Because every frame is a pure function of a model, two runs produce identical bytes. CI checks that
literally: it renders seven frames, moves them aside, renders again, and compares the files with `cmp`.
The frames from the second run are published as the `bloodflow-plates` artifact.

## 9. What was verified, and what is still only planned

The run that verified this code is `53264708544` on `8aaa7fd`, all three runners; `53263797832` on
`94803a3` was green before the two extra frame checks of §8 were added:

| Runner | Verdict |
| --- | --- |
| `ubuntu-latest` | pass |
| `windows-latest` | pass |
| `macos-latest` | pass |

`blood check --all-errors`, `lint`, `test` (`listed=0 picked=982 executed=982 passed=982 failed=0
skipped=0 refused=0` across the whole workspace; the phase adds 38 assertions in two suites — 24 in
`bloodflow.render`, 14 in `bloodflow.raster` — plus 6 in `bloodflow.ui` for the brand tokens), the two existing
programs run twice byte-identically, `build`, and the new plate step.

| Claim | State |
| --- | --- |
| The paint list, glass layers, damage tracking and components type-check and pass their tests on all three runners | **Verified** — 24 tests. |
| Seven frames render, are PNGs, and reproduce byte for byte on two runs on each host | **Verified in CI**: seven files per host, each with the PNG signature `89 50 4E 47 0D 0A 1A 0A`, byte-identical between the two runs, and published as the `bloodflow-plates` artifact. |
| The frames differ when the model differs, and carry the geometry they were asked for | **Verified in CI**: the dark frame is not byte-identical to the light one, and the `IHDR` header of a 1180×760 plate and of the 800×560 one is read back out of the file and compared. This check is what caught macOS's `od` wrapping its output: the assertion failed there, the bytes are now squeezed into one record, and the same three hosts agree. |
| The reference backend's pixel arithmetic, including corner coverage and clipping | **Verified** — 14 tests. |
| A GPU backend exists | **No.** Nothing here calls `ui`, wgpu, Metal or D3D12, and no runner has a GPU. |
| A window opens, or a frame is presented to a screen | **No.** Phase 2.45's finding stands unchanged. |
| Text is rendered as glyphs | **No.** Greeked bars. |
| Motion is played | **No.** The motion tokens are durations a future backend would use; nothing animates. |
| Damage regions are *applied* | **No.** Damage between two frames is computed and tested; the reference backend redraws whole frames. Partial repaint is a backend capability that has no backend yet. |
| HiDPI output | **Partly.** Geometry is logical; a plate is rendered at 1×. Phase 2.45's scaling model is what a real backend would apply. |

## 10. Reproducing it

```sh
cd blood
mkdir -p dist/plates
blood check                       # the geometry, the backend, the encoder and the components
blood test                        # the render, raster and plate test suites
blood run bloodflow.plates.main       # seven frames into dist/plates/
blood run bloodflow.plates.main       # again: compare the two runs with cmp
```

The workflow does exactly that on Linux, Windows and macOS, and publishes the frames. The numbers this
document quotes about tests come from that run's own log, and the frames it describes are the ones that
run uploaded: about 2.6 MB each for the six full-size plates and 1.3 MB for the compact one, because a
stored-deflate stream costs exactly the pixels it carries.

## 11. Defects this phase found in its own first draft

Recorded because a phase that only reports what worked is not a report:

- **A namespace collision.** `at` existed twice in `bloodflow.raster` — the pixel reader and a test helper —
  and Blood has no overloading, so the loader refused the whole member.
- **A method on a type that did not exist.** `Glass.surface` hung off a `Glass` type that was never
  declared; it is a free function now.
- **Two moves out of a borrowed list.** The details panel built an owned `Option<Row>` from a borrowed
  list, and a program propagated a file error past the `try` that meant to catch it. Both were refused
  by the access checker, and both are fixed by borrowing and by `?`.
- **Three tests that asserted the wrong design.** A `Surface` layer has no corner radius; a border
  sample taken at the middle of a small card with a large radius lands outside the rounded corner; a
  window holding only a canvas and a surface casts no shadow. The code was right and the expectations
  were wrong, which is the useful direction for that mistake to run.
