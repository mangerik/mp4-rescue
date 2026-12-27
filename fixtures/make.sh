#!/usr/bin/env bash
# Makes small videos and breaks them on purpose. Everything is generated, so no real footage is needed.
# Usage: fixtures/make.sh [OUT_DIR]   (default: fixtures/out)
set -euo pipefail
out=${1:-"$(dirname "$0")/out"}
mkdir -p "$out"

# encode NAME SECONDS PATTERN BFRAMES [audio|noise|""] [FFMPEG OPTION...]
encode() {
  local audio=() map=() pattern="$3=size=640x360:rate=30"
  # This one has no end of its own.
  if [ "$3" = mandelbrot ]; then pattern="$pattern,trim=duration=$2"; else pattern="$pattern:duration=$2"; fi
  if [ "${5:-}" = audio ]; then
    audio=(-f lavfi -i "sine=frequency=440:sample_rate=48000:duration=$2")
    map=(-c:a aac -b:a 128k)
  elif [ "${5:-}" = noise ]; then
    # Bytes of loud noise often look like the beginning of a picture.
    audio=(-f lavfi -i "anoisesrc=sample_rate=48000:seed=7:duration=$2")
    map=(-c:a aac -b:a 320k -ac 2)
  fi
  ffmpeg -nostdin -v error -y -f lavfi -i "$pattern" "${audio[@]}" \
    -c:v libx264 -preset veryfast -threads 2 -pix_fmt yuv420p -g 30 -bf "$4" "${map[@]}" "${@:6}" -shortest "$out/$1.mp4"
}

# The index (moov) comes last, so cutting the end off loses it, as when a phone dies while it records.
cut_at() { # SOURCE TARGET PERCENT
  local size; size=$(stat -c %s "$out/$1.mp4")
  head -c $((size * $3 / 100)) "$out/$1.mp4" > "$out/$2.mp4"
}

encode reference 2 testsrc2 0 &
encode healthy 6 testsrc2 0 &
encode reference-audio 2 testsrc2 0 audio &
encode healthy-audio 6 testsrc2 0 audio &
encode reference-noise 3 testsrc2 0 noise &
encode healthy-noise 180 testsrc2 0 noise &
encode reference-bframes 2 testsrc2 2 &
encode healthy-bframes 6 testsrc2 2 &
# As editing programs export: many B-frames that build on each other, few key pictures, and sound.
encode reference-export 3 mandelbrot 3 noise &
encode healthy-export 60 mandelbrot 3 noise &
# In interlaced files, more stands before the number that gives the order.
encode reference-interlaced 2 testsrc2 2 "" -flags +ildct+ilme &
encode healthy-interlaced 6 testsrc2 2 "" -flags +ildct+ilme &
wait
for kind in "" -audio -noise -bframes -export -interlaced; do cut_at "healthy$kind" "broken$kind" 70; done
