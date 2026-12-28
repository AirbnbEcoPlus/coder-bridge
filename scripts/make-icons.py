"""Generate the Coder Bridge app icons in the Material 3 tonal palette.

Pure Python (struct + zlib only): no Pillow or other dependency.
"""

import math
import struct
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ICONS_DIR = ROOT / "src-tauri" / "icons"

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


def png_bytes(size, rows):
    raw = b"".join(b"\x00" + row for row in rows)

    def chunk(kind, data):
        body = kind + data
        return (
            struct.pack(">I", len(data))
            + body
            + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)
        )

    header = struct.pack(">IIBBBBB", size, size, 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw, 9))
        + chunk(b"IEND", b"")
    )


def write_png(path, size, rows):
    with open(path, "wb") as handle:
        handle.write(png_bytes(size, rows))


def bmp_icon_bytes(size, rows):
    """32-bit BGRA DIB (bottom-up) + 1-bit AND mask, as stored in .ico."""
    pixels = bytearray()
    mask = bytearray()
    mask_stride = ((size + 31) // 32) * 4
    for row in reversed(rows):
        for x in range(size):
            r, g, b, a = row[x * 4 : x * 4 + 4]
            pixels += bytes((b, g, r, a))
        bits = bytearray(mask_stride)
        for x in range(size):
            if row[x * 4 + 3] < 128:
                bits[x // 8] |= 0x80 >> (x % 8)
        mask += bits
    header = struct.pack(
        "<IiiHHIIiiII",
        40,
        size,
        size * 2,
        1,
        32,
        0,
        len(pixels) + len(mask),
        0,
        0,
        0,
        0,
    )
    return header + bytes(pixels) + bytes(mask)


def write_ico(path, images):
    """images: list of (size, encoded image bytes), sorted by size."""
    header = struct.pack("<HHH", 0, 1, len(images))
    entries = bytearray()
    payload = bytearray()
    offset = 6 + 16 * len(images)
    for size, data in images:
        width = 0 if size >= 256 else size
        entries += struct.pack(
            "<BBBBHHII", width, width, 0, 0, 1, 32, len(data), offset
        )
        payload += data
        offset += len(data)
    with open(path, "wb") as handle:
        handle.write(header + entries + payload)


ICONS = {
    "32x32.png": 32,
    "128x128.png": 128,
    "128x128@2x.png": 256,
    "icon.png": 512,
}

ICO_SIZES = (16, 32, 48, 256)

if __name__ == "__main__":
    rendered = {}
    for name, size in ICONS.items():
        rows = render(size)
        rendered[size] = rows
        write_png(ICONS_DIR / name, size, rows)
        print("wrote", name, size)

    ico_images = []
    for size in ICO_SIZES:
        rows = rendered.get(size) or render(size)
        if size >= 256:
            data = png_bytes(size, rows)
        else:
            data = bmp_icon_bytes(size, rows)
        ico_images.append((size, data))
    write_ico(ICONS_DIR / "icon.ico", ico_images)
    print("wrote", "icon.ico", ",".join(str(size) for size in ICO_SIZES))
