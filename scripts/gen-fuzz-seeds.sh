#!/bin/sh
# Generates the seed corpora the fuzz targets start from.
#
# The seeds are checked in: the CI fuzz job runs the targets over them, so
# they are inputs to the build, not build output. The fuzzer's own new inputs
# land in the same directories and are ignored by git.
#
# Run from the repository root:
#
#     sh scripts/gen-fuzz-seeds.sh
#
set -eu

root=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
fixtures="$root/fixtures"
corpus="$root/fuzz/corpus"

targets="skin_archive skin_sprites skin_modern metadata playlist media_decode"

# Every target gets the malformed audio inputs: they are the inputs that are
# most likely to break a parser.
for target in $targets; do
    mkdir -p "$corpus/$target"
    rm -f "$corpus/$target"/seed_*
    for input in "$fixtures"/audio/malformed/*; do
        [ -f "$input" ] || continue
        cp "$input" "$corpus/$target/seed_malformed_$(basename "$input")"
    done
done

# The metadata target reads tags, so the tagged fixtures are its interesting
# inputs.
for fixture in "$fixtures"/audio/tagged_*; do
    [ -f "$fixture" ] || continue
    cp "$fixture" "$corpus/metadata/seed_tagged_$(basename "$fixture")"
done

# The decoder target decodes audio, so the encoded fixtures are its inputs.
for fixture in "$fixtures"/audio/chirp_* "$fixtures"/audio/tone_*; do
    [ -f "$fixture" ] || continue
    cp "$fixture" "$corpus/media_decode/seed_audio_$(basename "$fixture")"
done

# The skin targets read skin archives.
for target in skin_archive skin_sprites skin_modern; do
    for fixture in "$fixtures"/skins/*; do
        [ -f "$fixture" ] || continue
        cp "$fixture" "$corpus/$target/seed_skin_$(basename "$fixture")"
    done
done

# The committed skin is a classic one, which the modern assembler rejects at
# the first step, so a minimal modern skin is generated here: it gives
# `assemble_modern` a starting point that reaches the XML and image readers.
python3 - "$corpus/skin_modern/seed_skin_modern.wsz" "$corpus/skin_archive/seed_skin_modern.wsz" "$corpus/skin_sprites/seed_skin_modern.wsz" <<'PYTHON'
import struct
import sys
import zipfile

# A fixed timestamp keeps the generated archive byte-for-byte reproducible.
TIMESTAMP = (1980, 1, 1, 0, 0, 0)


def bmp24(width: int, height: int, colour: tuple[int, int, int]) -> bytes:
    """Encode a 24-bit bottom-up BMP of one colour."""
    row_bytes = width * 3
    padding = (4 - row_bytes % 4) % 4
    pixels = b"".join(
        bytes((colour[2], colour[1], colour[0])) + b"\x00" * padding for _ in range(height)
    )
    header = struct.pack(
        "<2sIHHI",
        b"BM",
        54 + len(pixels),
        0,
        0,
        54,
    ) + struct.pack("<IiiHHIIiiII", 40, width, height, 1, 24, 0, len(pixels), 2835, 2835, 0, 0)
    return header + pixels


def write_archive(path: str) -> None:
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as archive:
        for name, data in (
            ("skin.xml", '<Skin><Windows><Window file="main.xml"/></Windows></Skin>'),
            ("main.xml", '<Window><Background image="background.bmp"/></Window>'),
            ("background.bmp", bmp24(4, 2, (200, 30, 30))),
        ):
            info = zipfile.ZipInfo(name, date_time=TIMESTAMP)
            info.compress_type = zipfile.ZIP_DEFLATED
            archive.writestr(info, data)


for path in sys.argv[1:]:
    write_archive(path)
PYTHON

# The playlist target picks its format from the first byte, so every seed
# starts with the byte that selects the format it holds. The selector is
# written as a literal octal escape in a literal format string: a variable in
# the format position would let a stray `%` in it be read as a directive
# (shellcheck SC2059), and `printf '%b'` is not an alternative because dash
# does not expand the escapes in its argument the way it does in a format
# string.
playlist_seed() {
    name=$1
    shift
    case $name in
        m3u) printf '\000' > "$corpus/playlist/seed_playlist_$name" ;;
        pls) printf '\001' > "$corpus/playlist/seed_playlist_$name" ;;
        xspf) printf '\002' > "$corpus/playlist/seed_playlist_$name" ;;
        b4s) printf '\003' > "$corpus/playlist/seed_playlist_$name" ;;
        wpl) printf '\004' > "$corpus/playlist/seed_playlist_$name" ;;
        asx) printf '\005' > "$corpus/playlist/seed_playlist_$name" ;;
        *)
            echo "unknown playlist format: $name" >&2
            exit 1
            ;;
    esac
    cat >> "$corpus/playlist/seed_playlist_$name"
}

playlist_seed m3u <<'EOF'
#EXTM3U
#EXTINF:123,Title
../outside/track.mp3
EOF

playlist_seed pls <<'EOF'
[playlist]
File1=../outside/track.mp3
Title1=Title
Length1=123
NumberOfEntries=1
Version=2
EOF

playlist_seed xspf <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<playlist version="1" xmlns="http://xspf.org/ns/0/">
  <trackList>
    <track>
      <location>../outside/track.mp3</location>
      <title>Title</title>
      <duration>123000</duration>
    </track>
  </trackList>
</playlist>
EOF

playlist_seed b4s <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<WinampXML>
  <playlist num_entries="1" label="Playlist">
    <entry Playstring="file:../outside/track.mp3" Title="Title" Length="123" />
  </playlist>
</WinampXML>
EOF

playlist_seed wpl <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<smil>
  <body>
    <seq>
      <media src="../outside/track.mp3" />
    </seq>
  </body>
</smil>
EOF

playlist_seed asx <<'EOF'
<asx version="3.0">
  <entry>
    <ref href="../outside/track.mp3" />
    <title>Title</title>
  </entry>
</asx>
EOF

echo "Seeds written to $corpus."
