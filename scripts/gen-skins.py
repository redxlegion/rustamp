#!/usr/bin/env python3
"""Generate the built-in default Winamp skin (`fixtures/skins/default.wsz`).

Deterministic, stdlib-only. Every BMP is 24-bit, bottom-up, with 4-byte row
padding. The skin is original generated art: panel gradients, simple button
shapes, and hash-derived glyph patterns for the text/numbers sprite fonts.

Run from the repository root:

    python3 scripts/gen-skins.py
"""

import struct
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
OUTPUT = ROOT / "fixtures" / "skins" / "default.wsz"


def bmp24(width: int, height: int, pixel) -> bytes:
    """Encode a 24-bit bottom-up BMP; `pixel(x, y)` returns (r, g, b) top-down."""
    row_bytes = width * 3
    padding = (4 - row_bytes % 4) % 4
    image_size = (row_bytes + padding) * height
    out = bytearray()
    out += b"BM"
    out += struct.pack("<I", 54 + image_size)
    out += b"\x00\x00\x00\x00"
    out += struct.pack("<I", 54)
    out += struct.pack("<I", 40)
    out += struct.pack("<i", width)
    out += struct.pack("<i", height)
    out += struct.pack("<H", 1)
    out += struct.pack("<H", 24)
    out += struct.pack("<I", 0)
    out += struct.pack("<I", image_size)
    out += struct.pack("<i", 2835)
    out += struct.pack("<i", 2835)
    out += struct.pack("<I", 0)
    out += struct.pack("<I", 0)
    for y in range(height - 1, -1, -1):
        for x in range(width):
            r, g, b = pixel(x, y)
            out += bytes((b, g, r))
        out += b"\x00" * padding
    return bytes(out)


def gradient(x, y, w, h, top, bottom):
    """Vertical gradient between two (r, g, b) colours."""
    t = y / max(1, h - 1)
    return tuple(int(a + (b - a) * t) for a, b in zip(top, bottom))


def panel(x, y, w, h):
    """Dark panel with a subtle top highlight."""
    if y < 2:
        return (60, 60, 70)
    return gradient(x, y, w, h, (40, 40, 50), (18, 18, 24))


def button(x, y, w, h, label_index):
    """A raised button with a simple glyph bar."""
    if y == 0 or x == 0:
        return (120, 120, 130)
    if y == h - 1 or x == w - 1:
        return (30, 30, 36)
    if y == h // 2 and x % 3 == label_index % 3:
        return (200, 200, 210)
    return gradient(x, y, w, h, (52, 52, 62), (34, 34, 42))


def hash_pattern(char: int):
    """Deterministic 5x6 (or 9x13) glyph bitmap from a hash of the char."""
    h = (char * 2654435761) & 0xFFFFFFFF
    return h


def glyph_pixel(seed: int, px: int, py: int, gw: int, gh: int) -> bool:
    """One pixel of a hash-derived glyph."""
    value = (seed ^ (px * 0x9E3779B1) ^ (py * 0x85EBCA6B) ^ (gw * 31) ^ (gh * 17)) & 0xFFFFFFFF
    value ^= value >> 13
    value = (value * 0x5BD1E995) & 0xFFFFFFFF
    value ^= value >> 15
    return (value & 1) == 1


def make_text_bmp():
    """155x18: 5x6 glyphs, 31 cells per row, 3 rows (ASCII 32-126)."""
    def pixel(x, y):
        cell = x // 5
        row = y // 6
        px, py = x % 5, y % 6
        # Map cells to characters the way upstream getXYfromChar does:
        # row 0: letters, row 1: digits and symbols, row 2: accented/?/*.
        chars = []
        chars += [chr(c) for c in range(ord("A"), ord("Z") + 1)]
        chars += [chr(c) for c in range(ord("a"), ord("z") + 1)]
        chars += list("0123456789")
        chars += list("!@#$%^&*()_+=-`~[]{}\\|;:'\",.<>/? ")
        # Row 2 (cells 0-4) uses the remaining symbols.
        grid = {}
        for idx, ch in enumerate(chars):
            grid[(idx % 31, idx // 31)] = ch
        ch = grid.get((cell, row))
        if ch is None:
            return (0, 0, 0)
        on = glyph_pixel(hash_pattern(ord(ch)), px, py, 5, 6)
        return (255, 255, 255) if on else (0, 0, 0)
    return bmp24(155, 18, pixel)


def make_numbers_bmp(ex: bool):
    """108x13: 9x13 glyphs, 12 cells in one row."""
    def pixel(x, y):
        cell = x // 9
        px, py = x % 9, y
        if cell < 10:
            ch = chr(ord("0") + cell)
        elif cell == 10:
            ch = "-"
        else:
            ch = "X" if ex else "."
        on = glyph_pixel(hash_pattern(ord(ch)), px, py, 9, 13)
        return (255, 255, 255) if on else (0, 0, 0)
    return bmp24(108, 13, pixel)


def make_gen_bmp():
    """96x16: decorative gen sheet (not extracted as a sprite font)."""
    return bmp24(96, 16, lambda x, y: panel(x, y, 96, 16))


def main():
    entries = {}

    entries["main.bmp"] = bmp24(275, 116, lambda x, y: panel(x, y, 275, 116))
    entries["titlebar.bmp"] = bmp24(
        275, 14, lambda x, y: gradient(x, y, 275, 14, (80, 80, 96), (30, 30, 40))
    )
    # Six 26x16 buttons in one strip.
    entries["cbuttons.bmp"] = bmp24(
        156, 16, lambda x, y: button(x % 26, y, 26, 16, x // 26)
    )
    entries["playpaus.bmp"] = bmp24(
        126, 16, lambda x, y: button(x % 21, y, 21, 16, x // 21)
    )
    entries["posbar.bmp"] = bmp24(
        176, 8, lambda x, y: gradient(x, y, 176, 8, (90, 90, 100), (20, 20, 26))
    )
    entries["volume.bmp"] = bmp24(
        77, 12, lambda x, y: gradient(x, y, 77, 12, (110, 110, 120), (24, 24, 30))
    )
    entries["balance.bmp"] = bmp24(
        77, 12, lambda x, y: gradient(x, y, 77, 12, (110, 110, 120), (24, 24, 30))
    )
    entries["monoster.bmp"] = bmp24(
        37, 14, lambda x, y: button(x, y, 37, 14, 0)
    )
    entries["shufrep.bmp"] = bmp24(
        37, 14, lambda x, y: button(x, y, 37, 14, 1)
    )
    entries["text.bmp"] = make_text_bmp()
    entries["numbers.bmp"] = make_numbers_bmp(ex=False)
    entries["nums_ex.bmp"] = make_numbers_bmp(ex=True)
    entries["gen.bmp"] = make_gen_bmp()
    entries["genex.bmp"] = make_gen_bmp()
    entries["eqmain.bmp"] = bmp24(275, 116, lambda x, y: panel(x, y, 275, 116))
    entries["plext.bmp"] = bmp24(275, 232, lambda x, y: panel(x, y, 275, 232))
    entries["eq_ex.bmp"] = bmp24(288, 18, lambda x, y: panel(x, y, 288, 18))

    entries["pledit.txt"] = (
        "text0 = Winamp\n"
        "text0font = 0\n"
        "text1 = Playlist\n"
        "text1font = 0\n"
        "text2 = Equalizer\n"
        "text2font = 0\n"
        "window = 1\n"
    ).encode()

    colours = [
        (255, 0, 0), (255, 64, 0), (255, 128, 0), (255, 192, 0),
        (255, 255, 0), (128, 255, 0), (0, 255, 0), (0, 255, 128),
        (0, 255, 255), (0, 128, 255), (0, 0, 255), (64, 0, 255),
        (128, 0, 255), (192, 0, 255), (255, 0, 255), (255, 0, 128),
    ]
    viscolor = "".join(
        f"viscolor{i} = {r},{g},{b}\n" for i, (r, g, b) in enumerate(colours)
    )
    entries["viscolor.txt"] = viscolor.encode()

    OUTPUT.parent.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(OUTPUT, "w", zipfile.ZIP_STORED) as archive:
        for name in sorted(entries):
            info = zipfile.ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            info.compress_type = zipfile.ZIP_STORED
            archive.writestr(info, entries[name])
    print(f"wrote {OUTPUT}")


if __name__ == "__main__":
    main()
