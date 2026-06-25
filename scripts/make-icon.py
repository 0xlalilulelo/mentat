#!/usr/bin/env python3
"""Generate a 1024x1024 source PNG for `tauri icon`.

A calm indigo field with a lighter offset square — a neutral placeholder mark
for Mentat. Pure stdlib (zlib + struct), so it runs anywhere Python does.
"""
import struct
import zlib
from pathlib import Path

SIZE = 1024
BG = (0x1E, 0x1B, 0x4B)   # deep indigo
FG = (0x81, 0x8C, 0xF5)   # soft periwinkle


def in_mark(x: int, y: int) -> bool:
    # A rounded-ish square block, centered, ~46% of the canvas.
    lo, hi = int(SIZE * 0.27), int(SIZE * 0.73)
    if not (lo <= x <= hi and lo <= y <= hi):
        return False
    # knock the corners off for a softer mark
    r = int(SIZE * 0.10)
    for cx, cy in ((lo, lo), (lo, hi), (hi, lo), (hi, hi)):
        if (x - cx) ** 2 + (y - cy) ** 2 > r * r and (
            (x < lo + r or x > hi - r) and (y < lo + r or y > hi - r)
        ):
            # only trim within the corner quadrants
            if abs(x - cx) < r and abs(y - cy) < r:
                return False
    return True


def build_png(path: Path) -> None:
    raw = bytearray()
    for y in range(SIZE):
        raw.append(0)  # filter type 0 (None)
        for x in range(SIZE):
            r, g, b = FG if in_mark(x, y) else BG
            raw += bytes((r, g, b, 255))

    def chunk(tag: bytes, data: bytes) -> bytes:
        return (
            struct.pack(">I", len(data))
            + tag
            + data
            + struct.pack(">I", zlib.crc32(tag + data) & 0xFFFFFFFF)
        )

    ihdr = struct.pack(">IIBBBBB", SIZE, SIZE, 8, 6, 0, 0, 0)
    png = (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", ihdr)
        + chunk(b"IDAT", zlib.compress(bytes(raw), 9))
        + chunk(b"IEND", b"")
    )
    path.write_bytes(png)


if __name__ == "__main__":
    out = Path(__file__).resolve().parent.parent / "src-tauri" / "icons" / "source.png"
    out.parent.mkdir(parents=True, exist_ok=True)
    build_png(out)
    print(f"wrote {out} ({out.stat().st_size} bytes)")
