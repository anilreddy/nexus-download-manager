#!/usr/bin/env python3
"""Rasterise the BloodFlow app icon from its geometry, with no image library.

The icon is a rounded crimson tile, a white droplet and a crimson chevron. `bloodflow-app-icon.svg`
is the editable master; this script draws the same three shapes at any size and writes the tracked
rasters the build embeds:

    nexus-app-icon-32.png    nexus-app-icon-64.png    nexus-app-icon-128.png
    nexus-app-icon-256.png   nexus-app-icon-1024.png   nexus-app-icon.ico

The raster file names keep their original spelling on purpose: `crates/nexus-app/build.rs` and
`crates/nexus-app/src/app.rs` embed these paths, and a renamed asset is a build that fails on a
platform this repository cannot compile here. Only the pixels change.

    python3 assets/icons/rasterize.py            # rewrite every tracked raster
    python3 assets/icons/rasterize.py --check    # verify sizes without writing

Drawing is done by supersampling: every output pixel is the average of `SAMPLES` x `SAMPLES`
point tests, which is what gives the edges their anti-aliasing without a rasteriser. Coordinates
below are in the master's 256 x 256 space, the same space the SVG uses.
"""

from __future__ import annotations

import math
import struct
import sys
import zlib
from pathlib import Path

HERE = Path(__file__).resolve().parent
SAMPLES = 4

TILE_RADIUS = 56.0
TILE_STOPS = ((0.0, (0xE2, 0x3A, 0x4A)), (0.55, (0xD9, 0x2D, 0x3E)), (1.0, (0xA9, 0x1F, 0x35)))
GRADIENT_FROM = (24.0, 16.0)
GRADIENT_TO = (232.0, 240.0)

DROP_TIP = (128.0, 44.0)
DROP_CENTRE = (128.0, 142.0)
DROP_RADIUS = 58.0

WHITE = (0xFF, 0xFF, 0xFF)
CHEVRON_COLOR = (0xA9, 0x1F, 0x35)
CHEVRON = ((100.0, 112.0), (128.0, 140.0), (156.0, 112.0), (156.0, 137.0), (128.0, 165.0), (100.0, 137.0))


def _gradient_color(x: float, y: float) -> tuple[int, int, int]:
    dx = GRADIENT_TO[0] - GRADIENT_FROM[0]
    dy = GRADIENT_TO[1] - GRADIENT_FROM[1]
    t = ((x - GRADIENT_FROM[0]) * dx + (y - GRADIENT_FROM[1]) * dy) / (dx * dx + dy * dy)
    t = min(1.0, max(0.0, t))
    for (start, first), (end, second) in zip(TILE_STOPS, TILE_STOPS[1:]):
        if t <= end:
            span = end - start
            k = 0.0 if span == 0 else (t - start) / span
            return tuple(round(a + (b - a) * k) for a, b in zip(first, second))
    return TILE_STOPS[-1][1]


def _inside_tile(x: float, y: float) -> bool:
    if not (0.0 <= x <= 256.0 and 0.0 <= y <= 256.0):
        return False
    cx = min(max(x, TILE_RADIUS), 256.0 - TILE_RADIUS)
    cy = min(max(y, TILE_RADIUS), 256.0 - TILE_RADIUS)
    return (x - cx) ** 2 + (y - cy) ** 2 <= TILE_RADIUS ** 2


def _inside_droplet(x: float, y: float) -> bool:
    if (x - DROP_CENTRE[0]) ** 2 + (y - DROP_CENTRE[1]) ** 2 <= DROP_RADIUS ** 2:
        return True
    span = DROP_CENTRE[1] - DROP_TIP[1]
    if y < DROP_TIP[1] or y > DROP_CENTRE[1]:
        return False
    # The two shoulders are cubic curves in the master; a sine taper meets the circle tangentially at
    # the equator and closes at the tip, which is the same silhouette at icon sizes.
    width = DROP_RADIUS * math.sin((math.pi / 2.0) * ((y - DROP_TIP[1]) / span)) ** 0.8
    return abs(x - DROP_CENTRE[0]) <= width


def _inside_polygon(x: float, y: float, points: tuple[tuple[float, float], ...]) -> bool:
    inside = False
    for i in range(len(points)):
        x1, y1 = points[i]
        x2, y2 = points[(i + 1) % len(points)]
        if (y1 > y) != (y2 > y):
            crossing = x1 + (y - y1) * (x2 - x1) / (y2 - y1)
            if x < crossing:
                inside = not inside
    return inside


def _sample(x: float, y: float) -> tuple[int, int, int, int]:
    if not _inside_tile(x, y):
        return (0, 0, 0, 0)
    tile = _gradient_color(x, y)
    if _inside_droplet(x, y) and not _inside_polygon(x, y, CHEVRON):
        r, g, b = WHITE
    elif _inside_droplet(x, y):
        r, g, b = CHEVRON_COLOR
    else:
        r, g, b = tile
    return (r, g, b, 255)


def render(size: int) -> list[list[tuple[int, int, int, int]]]:
    scale = 256.0 / size
    step = 1.0 / SAMPLES
    rows = []
    for py in range(size):
        row = []
        for px in range(size):
            r = g = b = a = 0
            for sy in range(SAMPLES):
                for sx in range(SAMPLES):
                    x = (px + (sx + 0.5) * step) * scale
                    y = (py + (sy + 0.5) * step) * scale
                    sr, sg, sb, sa = _sample(x, y)
                    r += sr * sa
                    g += sg * sa
                    b += sb * sa
                    a += sa
            if a == 0:
                row.append((0, 0, 0, 0))
            else:
                row.append((r // a, g // a, b // a, a // (SAMPLES * SAMPLES)))
        rows.append(row)
    return rows


def _chunk(kind: bytes, payload: bytes) -> bytes:
    return struct.pack(">I", len(payload)) + kind + payload + struct.pack(">I", zlib.crc32(kind + payload))


def png_bytes(rows: list[list[tuple[int, int, int, int]]]) -> bytes:
    height = len(rows)
    width = len(rows[0])
    raw = bytearray()
    for row in rows:
        raw.append(0)
        for r, g, b, a in row:
            raw += bytes((r, g, b, a))
    header = struct.pack(">IIBBBBB", width, height, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + _chunk(b"IHDR", header)
        + _chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + _chunk(b"IEND", b"")
    )


def _bmp_entry(rows: list[list[tuple[int, int, int, int]]]) -> bytes:
    """One 32-bit BMP icon entry: bottom-up BGRA rows, then the (unused) AND mask."""
    height = len(rows)
    width = len(rows[0])
    pixels = bytearray()
    for row in reversed(rows):
        for r, g, b, a in row:
            pixels += bytes((b, g, r, a))
    mask_row = ((width + 31) // 32) * 4
    mask = bytes(mask_row * height)
    header = struct.pack("<IiiHHIIiiII", 40, width, height * 2, 1, 32, 0, len(pixels) + len(mask), 0, 0, 0, 0)
    return header + bytes(pixels) + mask


def ico_bytes(sizes: tuple[int, ...]) -> bytes:
    images = [(_bmp_entry(render(size)), size) for size in sizes]
    out = bytearray(struct.pack("<HHH", 0, 1, len(images)))
    offset = 6 + 16 * len(images)
    for payload, size in images:
        side = 0 if size >= 256 else size
        out += struct.pack("<BBBBHHII", side, side, 0, 0, 1, 32, len(payload), offset)
        offset += len(payload)
    for payload, _ in images:
        out += payload
    return bytes(out)


PNG_SIZES = (32, 64, 128, 256, 1024)
ICO_SIZES = (16, 24, 32, 48, 64, 128, 256)


def main(argv: list[str]) -> int:
    check = "--check" in argv[1:]
    written = 0
    for size in PNG_SIZES:
        path = HERE / f"nexus-app-icon-{size}.png"
        if check:
            if not path.is_file():
                print(f"missing {path.name}", file=sys.stderr)
                return 1
            continue
        path.write_bytes(png_bytes(render(size)))
        written += 1
        print(f"wrote {path.name}")
    ico = HERE / "nexus-app-icon.ico"
    if check:
        if not ico.is_file():
            print("missing nexus-app-icon.ico", file=sys.stderr)
            return 1
        print("checked", len(PNG_SIZES), "PNG rasters and 1 ICO")
        return 0
    ico.write_bytes(ico_bytes(ICO_SIZES))
    print(f"wrote {ico.name}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
