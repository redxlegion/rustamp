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


def pressed(x, y, w, h, label_index):
    """The same button, pressed: the classic's pressed buttons are darker."""
    r, g, b = button(x, y, w, h, label_index)
    return (r // 2, g // 2, b // 2)


def transport_button(x, y):
    """The classic's six transport buttons, in two rows.

    The first five buttons are 23 pixels wide, the eject button is 22, and
    the pressed row is under the normal one.
    """
    if x < 114:
        index = x // 23
        local_x = x % 23
        width = 23
    else:
        index = 5
        local_x = x - 114
        width = 22
    if y < 18:
        return button(local_x, y, width, 18, index)
    return pressed(local_x, y - 18, width, 18, index)


def position_bar(x, y):
    """The position bar: the bar itself, the thumb and the pressed thumb."""
    if x >= 248:
        local_x = x - 248
        if local_x >= 29:
            return pressed(local_x - 29, y, 29, 10, 0)
        return button(local_x, y, 29, 10, 0)
    return gradient(x, y, 248, 10, (90, 90, 100), (20, 20, 26))


def level_colour(frame):
    """The colour of a slider background: green at the top, red at the bottom."""
    t = min(1.0, max(0.0, frame / 27.0))
    if t < 0.5:
        return (int(60 + 195 * (t * 2.0)), 255, 0)
    return (255, int(255 - 255 * ((t - 0.5) * 2.0)), 0)


def slider_sprite(x, y, width, bar_x):
    """A slider: 28 backgrounds of the bar, and the knob at the bottom."""
    if y >= 420:
        index = 0 if x < 15 else 1
        return button(x % 15, y - 420, 14, 11, index)
    colour = level_colour(y // 15)
    dark = tuple(max(0, c - 40) for c in colour)
    return gradient(x - bar_x, y % 15, width, 15, colour, dark)


def volume_sprite(x, y):
    """The volume slider's sprite."""
    return slider_sprite(x, y, 68, 0)


def balance_sprite(x, y):
    """The balance slider's sprite: its bar starts 9 pixels in."""
    return slider_sprite(x, y, 38, 9)


def shuffle_repeat(x, y):
    """The shuffle, repeat, equalizer and playlist buttons.

    The shuffle and repeat buttons keep their four states in the first 60
    rows, and the equalizer and playlist buttons the lower ones.
    """
    if y >= 61:
        lit = y >= 73
        if x >= 46:
            index = (x - 46) // 23
            local_x = (x - 46) % 23
            is_pressed = True
        else:
            index = x // 23
            local_x = x % 23
            is_pressed = False
        if local_x >= 23 or index > 1:
            return (0, 0, 0)
        colour = (60, 190, 90) if lit else (52, 52, 62)
        if is_pressed:
            colour = tuple(c // 2 for c in colour)
        return gradient(local_x, y - (73 if lit else 61), 23, 12, colour, (24, 24, 30))
    if x < 28:
        local_x, width, index = x, 28, 0
    elif x < 75:
        local_x, width, index = x - 28, 47, 1
    else:
        return (0, 0, 0)
    row = y // 15
    lit = row >= 2
    is_pressed = row % 2 == 1
    colour = (60, 190, 90) if lit else (52, 52, 62)
    if is_pressed:
        colour = tuple(c // 2 for c in colour)
    return gradient(local_x, y % 15, width, 15, colour, (24, 24, 30))


def playlist_title(x, y, active):
    """The playlist window's title bar: a cap, a strip and a cap."""
    if x < 25:
        return button(x, y, 25, 20, 0)
    if 127 <= x < 152:
        return button(x - 127, y, 25, 20, 1)
    if 26 <= x < 126:
        return button(x - 26, y, 100, 20, 2)
    return (0, 0, 0)


def playlist_button(x, y, is_pressed):
    """One of the five buttons at the foot of the playlist window."""
    for column, index in ((0, 0), (54, 1), (104, 2), (154, 3), (204, 4)):
        start = column + 23 if is_pressed else column
        if start <= x < start + 22:
            if is_pressed:
                return pressed(x - start, y, 22, 18, index)
            return button(x - start, y, 22, 18, index)
    return (0, 0, 0)


def playlist_skin(x, y):
    """The classic's playlist window art.

    The title bar is in the first two rows, the borders and the scrollbar
    in the third, the bottom strip in the fourth and the buttons at the
    foot.
    """
    if y < 20:
        return playlist_title(x, y, True)
    if 21 <= y < 41:
        return playlist_title(x, y - 21, False)
    if 42 <= y < 71:
        if x < 12:
            return gradient(x, y - 42, 12, 29, (60, 60, 70), (24, 24, 30))
        if 31 <= x < 36:
            return gradient(x - 31, y - 42, 5, 29, (60, 60, 70), (24, 24, 30))
        if 36 <= x < 44:
            return gradient(x - 36, y - 42, 8, 29, (40, 40, 50), (20, 20, 26))
        if 44 <= x < 51:
            return gradient(x - 44, y - 42, 7, 29, (60, 60, 70), (24, 24, 30))
        if 52 <= x < 60:
            return button(x - 52, y - 53, 8, 29, 0)
        if 61 <= x < 69:
            return pressed(x - 61, y - 53, 8, 29, 0)
        return (0, 0, 0)
    if 72 <= y < 110:
        if x < 125:
            return gradient(x, y - 72, 125, 38, (60, 60, 70), (24, 24, 30))
        return gradient(x - 126, y - 72, 150, 38, (60, 60, 70), (24, 24, 30))
    if 111 <= y < 129:
        return playlist_button(x, y - 111, True)
    if 130 <= y < 148:
        return playlist_button(x, y - 130, False)
    if 149 <= y < 167:
        return playlist_button(x, y - 149, False)
    return (0, 0, 0)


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
    # The classic's control buttons: six buttons of 23 pixels, the eject
    # button 22, in two rows — the normal one and the pressed one.
    entries["cbuttons.bmp"] = bmp24(136, 36, transport_button)
    entries["playpaus.bmp"] = bmp24(
        126, 16, lambda x, y: button(x % 21, y, 21, 16, x // 21)
    )
    # The position bar: the bar itself, the thumb, and the pressed thumb.
    entries["posbar.bmp"] = bmp24(307, 10, position_bar)
    # The volume slider: 28 backgrounds, one for each step, and the knob.
    entries["volume.bmp"] = bmp24(68, 433, volume_sprite)
    # The balance slider: the same, with the bar 38 pixels wide.
    entries["balance.bmp"] = bmp24(47, 433, balance_sprite)
    entries["monoster.bmp"] = bmp24(
        37, 14, lambda x, y: button(x, y, 37, 14, 0)
    )
    # The shuffle, repeat, equalizer and playlist buttons.
    entries["shufrep.bmp"] = bmp24(92, 85, shuffle_repeat)
    entries["text.bmp"] = make_text_bmp()
    entries["numbers.bmp"] = make_numbers_bmp(ex=False)
    entries["nums_ex.bmp"] = make_numbers_bmp(ex=True)
    entries["gen.bmp"] = make_gen_bmp()
    entries["genex.bmp"] = make_gen_bmp()
    entries["eqmain.bmp"] = bmp24(275, 116, lambda x, y: panel(x, y, 275, 116))
    entries["plext.bmp"] = bmp24(275, 232, lambda x, y: panel(x, y, 275, 232))
    # The playlist window's frame, in the classic's own places.
    entries["pledit.bmp"] = bmp24(280, 186, playlist_skin)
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
