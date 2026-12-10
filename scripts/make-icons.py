import math
import struct
import zlib


def rounded_rect(x, y, radius=0.22, margin=0.04):
    left, top = margin, margin
    right, bottom = 1 - margin, 1 - margin
    cx = min(max(x, left + radius), right - radius)
    cy = min(max(y, top + radius), bottom - radius)
    if left <= x <= right and top <= y <= bottom:
        return (x - cx) ** 2 + (y - cy) ** 2 <= radius ** 2
    return False


def bridge_pixel(x, y):
    """Return (r, g, b, a) for one point of the icon, or None for background."""
    accent = (34, 211, 238)
    light = (125, 232, 245)
    deep = (14, 116, 144)

    # deck
    if 0.16 <= x <= 0.84 and 0.615 <= y <= 0.685:
        return (*accent, 255)

    # towers
    for tower_x in (0.295, 0.705):
        if abs(x - tower_x) <= 0.030 and 0.30 <= y <= 0.615:
            return (*light, 255)
        if abs(x - tower_x) <= 0.042 and 0.27 <= y <= 0.315:
            return (*accent, 255)

    # suspension arc (ellipse, upper half)
    ex, ey = (x - 0.5) / 0.30, (y - 0.615) / 0.30
    ring = math.hypot(ex, ey)
    if y <= 0.615 and abs(ring - 1.0) <= 0.075:
        return (*accent, 255)

    # hangers
    for hanger_x in (0.385, 0.615):
        if abs(x - hanger_x) <= 0.012 and 0.40 <= y <= 0.615:
            return (*deep, 255)

    return None


def render(size, ss=4):
    rows = []
    for py in range(size):
        row = bytearray()
        for px in range(size):
            r = g = b = a = 0
            for sy in range(ss):
                for sx in range(ss):
                    x = (px + (sx + 0.5) / ss) / size
                    y = (py + (sy + 0.5) / ss) / size
                    if not rounded_rect(x, y):
                        continue
                    color = bridge_pixel(x, y)
                    if color is None:
                        shade = 0.10 + 0.10 * (1 - y)
                        color = (int(16 * shade / 0.20), int(24 * shade / 0.20), int(38 * shade / 0.20), 255)
                    r += color[0]
                    g += color[1]
                    b += color[2]
                    a += 255
            samples = ss * ss
            if a == 0:
                row += b"\x00\x00\x00\x00"
            else:
                covered = a // 255
                row += bytes((r // covered, g // covered, b // covered, a // samples))
        rows.append(bytes(row))
    return rows


def write_png(path, size, rows):
    raw = b"".join(b"\x00" + row for row in rows)

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body) & 0xFFFFFFFF)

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
