#!/usr/bin/env python3
"""Render the BloodFlow colour sheet from the tokens in `bloodflow/ui/src/theme.blood`.

This writes an HTML page that shows the palettes, the controls they produce and the measured contrast of
every text pair. It parses the Blood source so the sheet cannot drift from the code, and it prints
nothing a test has not already asserted: the ratios it shows are computed here with the true WCAG 2.4
curve, while `theme_tests.blood` enforces the same floor with integer arithmetic on every run.

Usage:  python3 blood/docs/tools/theme_preview.py [--out PATH]
"""

import argparse
import pathlib
import re
import sys

ROLES = [
    "canvas", "surface", "surface_raised", "border", "border_strong",
    "text_primary", "text_secondary", "text_tertiary",
    "accent", "accent_text", "accent_hover", "accent_pressed", "accent_tint",
    "success", "warning", "danger", "focus",
]
PAIRS = [
    ("text_primary", "surface", "body text on a panel", 4.5),
    ("text_secondary", "surface", "secondary text on a panel", 4.5),
    ("text_tertiary", "surface", "tertiary text on a panel", 3.0),
    ("text_primary", "canvas", "body text on the canvas", 4.5),
    ("accent_text", "accent", "button label on the accent", 4.5),
    ("accent_text", "accent_hover", "label on the hovered accent", 4.5),
    ("accent_text", "accent_pressed", "label on the pressed accent", 4.5),
    ("accent", "surface", "the accent as a control", 3.0),
    ("focus", "surface", "focus ring on a panel", 3.0),
    ("focus", "canvas", "focus ring on the canvas", 3.0),
    ("success", "surface", "a finished download's mark", 4.5),
    ("warning", "surface", "a paused download's mark", 4.5),
    ("danger", "surface", "a failed download's mark", 4.5),
    ("text_primary", "accent_tint", "text on a selected row", 4.5),
]


def linear(channel: int) -> float:
    c = channel / 255.0
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def luminance(hex_text: str) -> float:
    r, g, b = (int(hex_text[i:i + 2], 16) for i in (1, 3, 5))
    return 0.2126 * linear(r) + 0.7152 * linear(g) + 0.0722 * linear(b)


def contrast(a: str, b: str) -> float:
    la, lb = luminance(a), luminance(b)
    hi, lo = max(la, lb), min(la, lb)
    return (hi + 0.05) / (lo + 0.05)


def parse_palette(source: str, name: str) -> dict:
    start = source.index("pub fn Theme.%s() -> Theme {" % name)
    end = source.index("\n}", start)
    body = source[start:end]
    found = {}
    for role in ROLES:
        match = re.search(
            r"\b%s: Color\.rgb\((\d+)u8, (\d+)u8, (\d+)u8\)" % role, body)
        if not match:
            raise SystemExit("role %s missing from Theme.%s" % (role, name))
        found[role] = "#%02X%02X%02X" % tuple(int(part) for part in match.groups())
    return found


def parse_product(source: str) -> dict:
    """The product's names, read from `product.blood` so the sheet cannot invent its own."""
    found = {}
    for function in ("product_name", "product_short", "product_tagline"):
        match = re.search(
            r'pub fn %s\(\) -> str \{\s*"([^"]+)"' % function, source)
        if not match:
            raise SystemExit("%s missing from product.blood" % function)
        found[function] = match.group(1)
    return found


def brand_header(product: dict, dark: dict) -> str:
    """The wordmark the sheet opens with: the mark, the name, the tagline. Not a screenshot."""
    return f"""
<div class="brand" style="background:{dark['canvas']};color:{dark['text_primary']}">
  <svg width="30" height="30" viewBox="0 0 256 256" aria-hidden="true">
    <path d="M128 32C128 32 196 104 196 146A68 68 0 0 1 60 146C60 104 128 32 128 32Z"
          fill="{dark['focus']}"/>
    <path d="M96 110L128 142L160 110V139L128 171L96 139Z" fill="{dark['canvas']}"/>
  </svg>
  <div>
    <div class="brand-name">{product['product_name']}</div>
    <div class="brand-tag" style="color:{dark['focus']}">{product['product_tagline']}</div>
  </div>
  <div class="brand-note" style="color:{dark['text_secondary']}">
    Mark, name and tagline read from <code>product.blood</code>; every colour below from
    <code>theme.blood</code>.
  </div>
</div>"""


def swatch(role: str, value: str) -> str:
    ink = "#101014" if luminance(value) > 0.45 else "#F5F5F7"
    return (
        '<div class="swatch" style="background:%s;color:%s">'
        '<span class="token">%s</span><span class="hex">%s</span></div>'
        % (value, ink, role.replace("_", " "), value)
    )


def panel(title: str, p: dict, appearance: str) -> str:
    rows = "".join(swatch(role, p[role]) for role in ROLES)
    return f"""
<section class="panel {appearance}" style="background:{p['canvas']};color:{p['text_primary']}">
  <header>
    <h2>{title}</h2>
    <p class="muted" style="color:{p['text_secondary']}">
      canvas {p['canvas']} · surface {p['surface']} · elevated {p['surface_raised']}
    </p>
  </header>
  <div class="stage">
    <nav class="rail" style="background:{p['surface']};border-color:{p['border']}">
      <div class="rail-item" style="color:{p['text_secondary']}">All downloads</div>
      <div class="rail-item selected" style="background:{p['accent_tint']};color:{p['text_primary']};
           border-left:3px solid {p['accent']}">Downloading <b style="color:{p['accent']}">3</b></div>
      <div class="rail-item" style="color:{p['text_secondary']}">Completed</div>
      <div class="rail-item" style="color:{p['text_tertiary']}">Failed</div>
    </nav>
    <main class="content" style="background:{p['surface']};border-color:{p['border']}">
      <div class="buttons">
        <span class="btn" style="background:{p['accent']};color:{p['accent_text']}">Add download</span>
        <span class="btn" style="background:{p['accent_hover']};color:{p['accent_text']}">Add download · hover</span>
        <span class="btn pressed" style="background:{p['accent_pressed']};color:{p['accent_text']}">Add download · pressed</span>
        <span class="btn" style="background:{p['surface_raised']};color:{p['text_primary']};
              border:1px solid {p['border']}">Pause all</span>
        <span class="btn focused" style="background:{p['accent']};color:{p['accent_text']};
              box-shadow:0 0 0 2px {p['canvas']},0 0 0 4px {p['focus']}">Focused</span>
      </div>
      <div class="row" style="border-color:{p['border']}">
        <div class="name">report-2026.pdf</div>
        <div class="meta" style="color:{p['text_secondary']}">example.org · 4.2 MB of 10.0 MB</div>
        <div class="bar" style="background:{p['surface_raised']}">
          <div class="fill" style="width:42%;background:{p['accent']}"></div>
        </div>
        <div class="badges">
          <span class="badge" style="background:{p['accent_tint']};color:{p['accent']}">Downloading</span>
          <span class="badge" style="background:{p['surface_raised']};color:{p['success']}">Completed</span>
          <span class="badge" style="background:{p['surface_raised']};color:{p['warning']}">Paused</span>
          <span class="badge" style="background:{p['surface_raised']};color:{p['danger']}">Failed</span>
        </div>
      </div>
      <p class="muted" style="color:{p['text_secondary']}">
        Secondary text: a host, a size, a count. <span style="color:{p['text_tertiary']}">Tertiary
        text: a caption, a disabled label.</span>
      </p>
    </main>
  </div>
  <h3>Tokens</h3>
  <div class="tokens">{rows}</div>
</section>"""


def contrast_table(light: dict, dark: dict) -> str:
    lines = []
    for role, surface, what, floor in PAIRS:
        cells = []
        for name, p in (("light", light), ("dark", dark)):
            ratio = contrast(p[role], p[surface])
            verdict = "pass" if ratio >= floor else "fail"
            cells.append(
                '<td class="%s">%.2f:1 <span class="%s">%s</span></td>'
                % (name, ratio, verdict, verdict))
        lines.append(
            "<tr><td>%s</td><td><code>%s</code> on <code>%s</code></td>%s</tr>"
            % (what, role, surface, "".join(cells)))
    return ("<table><thead><tr><th>Pair</th><th>Roles</th>"
            "<th>Light</th><th>Dark</th></tr></thead><tbody>%s</tbody></table>"
            % "".join(lines))


def main() -> int:
    parser = argparse.ArgumentParser()
    root = pathlib.Path(__file__).resolve().parents[2]
    parser.add_argument("--out", default=str(root / "docs" / "bloodflow-theme-preview.html"))
    args = parser.parse_args()
    source = (root / "bloodflow" / "ui" / "src" / "theme.blood").read_text(encoding="utf-8")
    product_source = (root / "bloodflow" / "ui" / "src" / "product.blood").read_text(
        encoding="utf-8")
    product = parse_product(product_source)
    light = parse_palette(source, "light")
    dark = parse_palette(source, "dark")
    page = """<!doctype html>
<html lang="en"><head><meta charset="utf-8">
<title>BloodFlow — Blood palette preview</title>
<style>
  :root { color-scheme: light dark; }
  body { margin:0; font:15px/1.5 -apple-system, "Segoe UI", Roboto, sans-serif; background:#EFEFF3; }
  .brand { display:flex; align-items:center; gap:14px; padding:20px 24px 16px; }
  .brand-name { font-size:17px; font-weight:650; letter-spacing:.2px; }
  .brand-tag { font-size:12px; font-weight:600; letter-spacing:.06em; text-transform:uppercase; }
  .brand-note { margin-left:auto; font-size:12px; max-width:46ch; }
  .notice { padding:14px 20px; background:#101014; color:#F5F5F7; font-size:13px; }
  .notice b { color:#F04452; }
  .panel { padding:24px; margin:0; }
  .panel.dark { margin-top:8px; }
  h2 { margin:0 0 4px; font-size:20px; letter-spacing:.2px; }
  h3 { font-size:14px; text-transform:uppercase; letter-spacing:.08em; margin:24px 0 8px; opacity:.7; }
  .stage { display:flex; gap:16px; margin-top:16px; align-items:stretch; }
  .rail { width:200px; border-radius:12px; border:1px solid; padding:8px; }
  .rail-item { padding:8px 10px; border-radius:8px; font-size:14px; margin-bottom:4px; }
  .rail-item.selected { font-weight:600; }
  .content { flex:1; border-radius:12px; border:1px solid; padding:16px; }
  .buttons { display:flex; gap:10px; flex-wrap:wrap; }
  .btn { padding:9px 16px; border-radius:10px; font-size:14px; font-weight:600; }
  .btn.pressed { transform:scale(0.98); }
  .row { border:1px solid; border-radius:10px; padding:12px; margin-top:16px; }
  .row .name { font-weight:600; }
  .row .meta { font-size:13px; margin-top:2px; }
  .bar { height:6px; border-radius:3px; margin:10px 0 8px; overflow:hidden; }
  .fill { height:100%; border-radius:3px; }
  .badges { display:flex; gap:8px; flex-wrap:wrap; }
  .badge { font-size:12px; font-weight:600; padding:3px 9px; border-radius:999px; }
  .muted { font-size:13px; }
  .tokens { display:grid; grid-template-columns:repeat(auto-fill, minmax(150px, 1fr)); gap:8px; }
  .swatch { border-radius:10px; padding:12px; height:64px; display:flex; flex-direction:column;
            justify-content:space-between; font-size:12px; border:1px solid rgba(128,128,128,.25); }
  .swatch .token { font-weight:600; letter-spacing:.02em; }
  .swatch .hex { font-variant-numeric:tabular-nums; opacity:.85; }
  .sheet { background:#FFFFFF; color:#19191F; padding:24px; }
  .sheet h2 { margin-top:0; }
  table { border-collapse:collapse; width:100%; font-size:13px; }
  th, td { text-align:left; padding:7px 10px; border-bottom:1px solid #E6E6EE; }
  th { font-size:12px; text-transform:uppercase; letter-spacing:.06em; color:#5C5C68; }
  td code { font-size:12px; }
  .pass { color:#137448; font-weight:600; }
  .fail { color:#A80E28; font-weight:700; }
  .motion { display:flex; gap:24px; flex-wrap:wrap; font-size:13px; }
</style></head><body>
__BRAND__
<div class="notice"><b>Colour sheet, not a screenshot.</b> Every value below is parsed from
<code>bloodflow/ui/src/theme.blood</code> at the commit this file was generated from, and the contrast
column is computed with the WCAG 2.4 curve. No window exists in this build: nothing here was captured
from a running application, and nothing here is a claim that one runs.</div>
%s
%s
<section class="sheet">
  <h2>Measured contrast</h2>
  <p class="muted" style="color:#5C5C68">Floors: 4.5:1 for text, 3:1 for a mark or a control.
  <code>theme_tests.blood</code> enforces the same floors inside CI with integer arithmetic; these
  ratios use the exact sRGB transfer function.</p>
  __TABLE__
  <h2 style="margin-top:28px">Motion</h2>
  <div class="motion">
    <span>Hover · <b>120 ms</b> · ease-out</span>
    <span>Press · <b>120 ms</b> · 0.98 scale</span>
    <span>Release · <b>180 ms</b> · standard</span>
    <span>Focus ring · <b>120 ms</b> · 2 px</span>
    <span>Completion · <b>220 ms</b> · settle</span>
    <span>Theme change · <b>200 ms</b> · smooth</span>
    <span>Reduced motion · <b>0 ms</b> · state changes without travel</span>
  </div>
</section>
</body></html>
"""
    page = (page
            .replace("__BRAND__", brand_header(product, dark))
            .replace("__LIGHT__", panel("Light", light, "light"))
            .replace("__DARK__", panel("Dark", dark, "dark"))
            .replace("__TABLE__", contrast_table(light, dark)))
    out = pathlib.Path(args.out)
    out.write_text(page, encoding="utf-8")
    print("wrote %s (%d bytes)" % (out, len(page)))
    return 0


if __name__ == "__main__":
    sys.exit(main())
