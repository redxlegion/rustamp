#!/usr/bin/env bash
# Regenerates the committed audio fixtures.
#
# Fixtures are synthesised with ffmpeg (never taken from the original Winamp project) and
# are small enough to commit. Requires ffmpeg with libmp3lame and the native AAC encoder;
# Ogg Vorbis uses libvorbis when available and ffmpeg's native Vorbis encoder otherwise.
#
# Usage: scripts/gen-fixtures.sh [output-dir]
set -euo pipefail

root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
out="${1:-$root/fixtures/audio}"
malformed="$out/malformed"

mkdir -p "$malformed"

ff() {
    ffmpeg -hide_banner -loglevel error -y "$@"
}

# ffmpeg builds differ: prefer libvorbis, fall back to the native (experimental) encoder.
encode_ogg() {
    if ffmpeg -hide_banner -encoders 2>/dev/null | grep -q ' libvorbis '; then
        ff -i "$1" -c:a libvorbis -q:a 5 "$2"
    else
        ff -i "$1" -c:a vorbis -strict experimental -b:a 128k "$2"
    fi
}

# 1 s, 44.1 kHz, stereo. Each channel carries a different rising chirp: unlike a pure
# tone, a chirp has no period, so a seek that lands on the wrong frame cannot be mistaken
# for a correct one by the tests.
ff -f lavfi -i "aevalsrc='0.5*sin(2*PI*(440*t+400*t*t))':s=44100:d=1" \
   -f lavfi -i "aevalsrc='0.5*sin(2*PI*(880*t+300*t*t))':s=44100:d=1" \
   -filter_complex "[0:a][1:a]amerge=inputs=2[a]" -map "[a]" \
   -c:a pcm_s16le "$out/chirp_44100_stereo.wav"

# 1 s, 48 kHz, mono: a steady 1000 Hz tone.
ff -f lavfi -i "aevalsrc='0.5*sin(2*PI*1000*t)':s=48000:d=1" \
   -c:a pcm_s16le "$out/tone_48000_mono.wav"

# The same stereo chirp in every other supported container/codec.
ff -i "$out/chirp_44100_stereo.wav" -c:a flac "$out/chirp_44100_stereo.flac"
encode_ogg "$out/chirp_44100_stereo.wav" "$out/chirp_44100_stereo.ogg"
ff -i "$out/chirp_44100_stereo.wav" -c:a libmp3lame -b:a 128k "$out/chirp_44100_stereo.mp3"
ff -i "$out/chirp_44100_stereo.wav" -c:a aac -b:a 128k "$out/chirp_44100_stereo.m4a"

# Malformed inputs: every decoder must fail cleanly on these.
head -c 1000 "$out/chirp_44100_stereo.wav" > "$malformed/truncated.wav"
head -c 44 "$out/chirp_44100_stereo.wav" > "$malformed/header_only.wav"
: > "$malformed/empty.wav"
awk 'BEGIN { for (i = 0; i < 4096; i++) printf "%c", (i * 7 + 13) % 256 }' > "$malformed/garbage.bin"
printf 'this is not audio\n' > "$malformed/not_audio.txt"

printf 'fixtures written to %s\n' "$out"
find "$out" -type f -exec ls -l {} + | awk '{ printf "%8d  %s\n", $5, $9 }'
