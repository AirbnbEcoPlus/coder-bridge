"""Generate the Coder Bridge app icons in the Material 3 tonal palette.

Pure Python (struct + zlib only): no Pillow or other dependency.
"""

import math
import struct
import zlib

# Material 3 light scheme tokens (seed #4C662B, TonalSpot).
PRIMARY = (76, 102, 43)            # #4c662b
PRIMARY_CONTAINER = (205, 237, 163)  # #cdeda3
ON_PRIMARY = (255, 255, 255)       # #ffffff
ON_PRIMARY_CONTAINER = (53, 78, 21)  # #354e15


def inside_rounded_rect(x, y, margin, radius):
    if not (margin <= x <= 1 - margin and margin <= y <= 1 - margin):
        return False
    left, top, right, bottom = margin, margin, 1 - margin, 1 - margin
    cx = min(max(x, left + radius), right - radius)
    cy = min(max(y, top + radius), bottom - radius)
    return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2


def icon_pixel(x, y):
    """Return (r, g, b, a) for one point, or None when outside the icon."""
    outer_margin = 0.02
    outer_radius = 0.30
    if not inside_rounded_rect(x, y, outer_margin, outer_radius):
        return None

    # Inner tonal layer in primary-container (Material You squircle depth).
    if inside_rounded_rect(x, y, 0.08, 0.24):
        background = PRIMARY_CONTAINER
        foreground = ON_PRIMARY_CONTAINER
    else:
        background = PRIMARY
        foreground = ON_PRIMARY

    # Bridge / tunnel arch (upper half ring).
    cx, cy = 0.5, 0.66
    r = math.hypot(x - cx, y - cy)
    if y <= cy and 0.20 <= r <= 0.29:
        return (*foreground, 255)

    # Bridge piers.
    if 0.36 <= y <= 0.64 and (abs(x - 0.24) <= 0.032 or abs(x - 0.76) <= 0.032):
        return (*foreground, 255)

    # Deck.
    if 0.16 <= x <= 0.84 and 0.63 <= y <= 0.69:
        return (*foreground, 255)

    # Signal dot under the deck.
    lamp = math.hypot(x - 0.5, y - 0.795)
    if lamp <= 0.06:
        if lamp <= 0.04:
            return (*PRIMARY, 255)
        return (*ON_PRIMARY, 255)

    return (*background, 255)


def render(size, ss=4):
    rows = []
    samples = ss * ss
    for py in range(size):
        row = bytearray()
        for px in range(size):
            r = g = b = a = 0
            for sy in range(ss):
                for sx in range(ss):
                    x = (px + (sx + 0.5) / ss) / size
                    y = (py + (sy + 0.5) / ss) / size
                    color = icon_pixel(x, y)
                    if color is None:
                        continue
                    r += color[0]
                    g += color[1]
                    b += color[2]
                    a += color[3]
            if a == 0:
                row += b"\x00\x00\x00\x00"
            else:
                covered = a // 255
                row += bytes(
                    (r // covered, g // covered, b // covered, a // samples)
                )
        rows.append(bytes(row))
    return rows


def write_png(path, size, rows):
    raw = b"".join(b"\x00" + row for row in rows)

    def chunk(kind, data):
        body = kind + data
        return (
            struct.pack(">I", len(data))
            + body
            + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    with open(path, "wb") as handle:
        handle.write(b"\x89PNG\r\n\x1a\n")
        handle.write(chunk(b"IHDR", header))
        handle.write(chunk(b"IDAT", zlib.compress(raw, 9)))
        handle.write(chunk(b"IEND", b""))


ICONS = {
    "32x32.png": 32,
    "128x128.png": 128,
    "128x128@2x.png": 256,
    "icon.png": 512,
}

for name, size in ICONS.items():
    write_png(f"src-tauri/icons/{name}", size, render(size))
    print("wrote", name, size)
