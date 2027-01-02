# Phase 2.43 — the Blood palette

Question this phase answers: **can the interface wear the language's own colour without losing the
interface?** The layout, the state model, the motion scale and the engine are untouched. What changed is
the value behind each colour *role* — the thirteenth member of the design system, not a redesign of it.

Nothing in this phase draws a pixel. There is still no window in this build (Phase 2.41 established
why), so what is delivered is: tokens, the rules that use them, the tests that refuse a bad palette, and
a colour sheet rendered from the tokens by a browser — **not a screenshot**, and labelled as such in the
file itself.

## 1. What changed

| Area | Before | After |
| --- | --- | --- |
| accent | blue `#2563EB` (light), `#60A5FA` (dark) | **Blood red `#D92D3E` in both appearances** |
| accent steps | one value | three, named: rest, hover, pressed, plus a selection wash |
| text | warm greys | cool neutral greys on a warm-white / near-black pair |
| semantic marks | blue-adjacent red/green/amber | a deeper crimson for failure, deep green for success, amber kept |
| contrast | separation floors (Rec. 601 luma) | separation floors **and** contrast floors (4.5:1 text, 3:1 marks) |
| motion | fast / base / slow | those three plus `Completion` and `Theme` |
| role count | 14 | 17 |

The layout, the sections, the row model, the honesty rules about unmeasured numbers, and the engine are
unchanged. `git diff --stat` for this phase touches `theme.blood`, `token.blood`, `row.blood`,
`metric.blood`, their tests, and one function in `bloodflow.desktop`.

## 2. The palette

Every value lives in `bloodflow/ui/src/theme.blood`. A component asks for a **role**, never a hex value, so
these are the only 34 colours in the application.

| Role | Light | Dark | Job |
| --- | --- | --- | --- |
| `canvas` | `#F8F8FA` | `#101014` | the window behind everything |
| `surface` | `#FFFFFF` | `#19191F` | a panel: the sidebar, the list |
| `surface_raised` | `#F4F4F8` | `#222229` | a lifted surface: hovered row, menu, dialog |
| `border` | `#E6E6EE` | `#2C2C35` | the hairline between regions |
| `border_strong` | `#D3D3DE` | `#3E3E4A` | the edge that must be seen |
| `text_primary` | `#19191F` | `#F5F5F7` | file names, section titles |
| `text_secondary` | `#5C5C68` | `#A3A3B0` | hosts, sizes, counts |
| `text_tertiary` | `#85858F` | `#85858F` | captions, disabled labels |
| `accent` | `#D92D3E` | `#D92D3E` | the primary action, the selected section, a live progress bar |
| `accent_text` | `#FFFFFF` | `#FFFFFF` | a label on the accent |
| `accent_hover` | `#C1202F` | `#C1202F` | one step deeper: a pointer resting on a control |
| `accent_pressed` | `#A91F35` | `#A91F35` | two steps deeper: deep crimson |
| `accent_tint` | `#FCEBED` | `#2A1A1E` | the wash behind a selected navigation row |
| `success` | `#28B77A` | `#28B77A` | a finished download, as a mark — a dot, a fill — never as text on light |
| `warning` | `#E9A23B` | `#E9A23B` | a paused download, as a mark, never as text on light |
| `danger` | `#F04452` | `#F04452` | a failed download, as a mark; the same value as `bright_red` |
| `focus` | `#D92D3E` | `#F04452` | the ring around whatever holds the keyboard |

The accent is **the same value in both appearances** on purpose: a brand red that changes with the
appearance is two brands. What changes is everything around it.

## 3. What was refined from the brief, and why

The brief's tokens were treated as a starting point, as instructed. Four of them were changed, each
because a number said so — all measured on white (`#FFFFFF`), which is the worst case for a light theme:

| Brief token | Value | Measured on white | Shipped as | Why |
| --- | --- | --- | --- | --- |
| Secondary Text | `#85858F` | **3.65:1** — below 4.5 | `#5C5C68` (6.59:1) | every host, size and count is drawn with it; 3.65 is not body text |
| Success | `#28B77A` | **2.29:1** | `#137448` (5.80:1) | a completed row's label is text, not a fill |
| Warning | `#E9A23B` | **1.98:1** | `#9C5C13` (5.31:1) | same: paused is a word before it is a colour |
| Error | `#F04452` | **3.71:1** | `#A80E28` (7.61:1) | failure must read as text, and must not look like a pressable red |

`#85858F` is **kept** — as `text_tertiary`, where 3.65:1 is above the 3:1 floor for large or secondary
marks and the design's own separation floor, and where the copy is a caption rather than information.

The dark theme keeps the brief's shapes: `#101014` canvas, `#19191F` surface, `#222229` elevated. Its
semantic marks are lighter than the light theme's on purpose — a deep green on `#19191F` is unreadable,
a light one is not.

## 4. Contrast, measured

Floors: **4.5:1** for text, **3:1** for a mark or a control. Computed with the WCAG 2.4 transfer
function; both appearances.

| Pair | Light | Dark |
| --- | --- | --- |
| body text on a panel | 17.50:1 | 16.07:1 |
| secondary text on a panel | 6.59:1 | 7.02:1 |
| tertiary text on a panel | 3.65:1 | 4.79:1 |
| body text on the canvas | 16.50:1 | 17.43:1 |
| button label on the accent | 4.78:1 | 4.78:1 |
| label on the hovered accent | 5.97:1 | 5.97:1 |
| label on the pressed accent | 7.16:1 | 7.16:1 |
| the accent as a control | 4.78:1 | 3.66:1 |
| focus ring on a panel | 4.78:1 | 4.71:1 |
| focus ring on the canvas | 4.50:1 | 5.11:1 |
| a finished download's mark | 5.80:1 | 9.40:1 |
| a paused download's mark | 5.31:1 | 9.59:1 |
| a failed download's mark | 7.61:1 | 7.80:1 |
| text on a selected row | 15.20:1 | 15.25:1 |

**How CI checks this without floating point.** `Color.contrast_permille` computes the same ratio with a
gamma-2 approximation in integers, and `theme_tests.blood` holds every text role above
`TEXT_CONTRAST_FLOOR` (4500) and every mark above `MARK_CONTRAST_FLOOR` (3000) against every surface it
can be drawn on. The table above uses the exact 2.4 curve, so the approximation is never the thing the
claim rests on — it is the thing that keeps the claim checkable on three operating systems with no
floating point anywhere in the colour code.

## 5. Motion

| Motion | Duration | Curve | Reduced motion |
| --- | --- | --- | --- |
| `Fast` (hover, press, focus) | 120 ms | ease-out | **0 ms** |
| `Base` (release, state change) | 180 ms | standard | **0 ms** |
| `Slow` (a view change read as one) | 240 ms | decelerate | **0 ms** |
| `Completion` (a download settling green) | 220 ms | settle | **0 ms** |
| `Theme` (every surface and text colour together) | 200 ms | smooth | **0 ms** |

Reduced motion is not a shorter animation: `Motion.scaled` returns `0`, which a renderer reads as
"change the state, do not travel to it". A press compresses to 0.98 of its size and the release takes the
`Base` token; focus is a 2 px ring in `Role.Focus` and does not repaint the control; a progress bar is
damped towards its measurement by `interaction.settle`, so it never jumps and never overshoots.

## 6. Where the red is allowed, and where it is not

The brief's rule 9 — *do not make everything red* — is a rule the tokens enforce rather than a habit:

- **Red**: the primary action, the selected navigation row (as a wash plus a 3 px bar), the live
  progress bar, the focus ring, the brand mark.
- **Not red**: every border, every icon, every heading, the canvas, the panels, the table rows. The
  neutral column of the table above is deliberately larger than the accent column.
- **Semantically distinct**: a failed download is `#A80E28` in light — 7.6:1, and 139/1000 darker than
  the accent by Rec. 601 luma — and `#FF8B93` in the dark theme, a salmon, so "failed" can never be
  mistaken for "pressable". Green is green in the channels, not only in the name: the tests assert
  `success.g > success.r` and `accent.r > accent.g`.
- A download in flight is the one place the red is allowed to be loud, because a progress bar is
  information rather than decoration.

## 7. The colour sheet

[`bloodflow-theme-preview.html`](bloodflow-theme-preview.html) shows both appearances: the tokens, a sidebar with
a selected row, the three accent steps, a focused button, a row with a red progress bar, the four status
badges and the measured contrast table. It is generated from the source by
`blood/docs/tools/theme_preview.py`, which parses `theme.blood` and recomputes every ratio, so the sheet
cannot drift from the tokens:

```sh
python3 blood/docs/tools/theme_preview.py
```

It is **a colour sheet, not a screenshot**, and its first line says so. No application was running when
it was written, because no application can run here.

## 8. What is not claimed

| Not claimed | Why |
| --- | --- |
| any pixel rendered by the interface | no window, no renderer, no GPU (Phase 2.41) |
| an animation was played or seen | the tokens are values; nothing consumes them yet |
| a red glow was drawn | `accent_hover` is the fill; the glow around it is the renderer's job and there is no renderer |
| translucency / glass surfaces | `Color` is opaque by design (Phase 2.41); blur and layering are renderer decisions, and none is made here |
| per-platform differences | there are none to claim: the palette is a value, so all three operating systems get the same colours by construction |
| a WCAG certification | the floors are enforced and the ratios are measured; the phrase "certified accessible" is not used anywhere |

## 9. Verification

- `blood test`: every theme, row and motion test green on ubuntu-latest, windows-latest, macos-latest —
  including the new contrast, accent-step, tint, status-role and motion assertions.
- `blood lint`, `blood check`, `blood load`, `blood build`: green; the workflow is byte-identical to the
  branch base.
- The colour sheet regenerates byte-for-byte from the committed tokens.

## 10. Phase 2.48 — the status roles return to the brief's values

Section 3 above records what Phase 2.43 decided: the brief's Success, Warning and Danger were
changed because they measure below 4.5:1 as text on white. Phase 2.48 reverses that decision, for
the rendering phase's brief, which fixes the three values exactly — and changes what they are
allowed to be used for, instead of changing the values.

Success `#28B77A`, Warning `#E9A23B` and Danger `#F04452` are now the same in both appearances: a
status colour that changes with the appearance is two statuses. On light surfaces none of the
three clears the 4.5:1 text floor (measured with the palette's own curve: Success 2.39:1, Warning
2.05:1, Danger 3.57:1 on the light surface), so they are **mark roles** — status dots and
progress fills, never text — and text on a status fill is dark ink, which clears the floor on
every fill. On dark surfaces all three clear 4.5:1 on surface and canvas (Danger on the dark
raised surface is the one exception at 4.41:1). The ratios are recorded at the role definitions in
`theme.blood` and asserted in `theme_tests.blood`; the table in §3 is the history of the decision,
not the current values.

The secondary-text refinement in §3 stands unchanged: `#85858F` is still `text_tertiary`, and
`text_secondary` is still `#5C5C68` in light.
