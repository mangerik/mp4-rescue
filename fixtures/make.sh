#!/usr/bin/env bash
# Makes small videos and breaks them on purpose. Everything is generated, so no real footage is needed.
# Usage: fixtures/make.sh [OUT_DIR]   (default: fixtures/out)
set -euo pipefail
out=${1:-"$(dirname "$0")/out"}
mkdir -p "$out"

# encode NAME SECONDS PATTERN BFRAMES [audio]
encode() {
  local audio=() map=()
  if [ "${5:-}" = audio ]; then
    audio=(-f lavfi -i "sine=frequency=440:sample_rate=48000:duration=$2")
    map=(-c:a aac -b:a 128k)
  elif [ "${5:-}" = noise ]; then
    # Bytes of loud noise often look like the beginning of a picture.
    audio=(-f lavfi -i "anoisesrc=sample_rate=48000:seed=7:duration=$2")
    map=(-c:a aac -b:a 320k -ac 2)
  fi
  ffmpeg -nostdin -v error -y -f lavfi -i "$3=size=640x360:rate=30:duration=$2" "${audio[@]}" \
    -c:v libx264 -preset veryfast -threads 2 -pix_fmt yuv420p -g 30 -bf "$4" "${map[@]}" -shortest "$out/$1.mp4"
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
wait
for kind in "" -audio -noise -bframes; do cut_at "healthy$kind" "broken$kind" 70; done
