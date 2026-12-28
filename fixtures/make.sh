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
  if [ "${5:-}" = silence ]; then
    audio=(-f lavfi -i "anullsrc=sample_rate=48000:duration=$2")
    map=(-c:a aac -b:a 128k -ac 2)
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
# As when the device was held the other way: the same settings, but width and height are swapped.
encode reference-upright 2 testsrc2 0 audio -vf scale=360:640 &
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
# As phones do in poor light: the time between two pictures varies, and on average it differs from the reference.
encode reference-uneven 6 testsrc2 0 audio -vf "select='gt(mod(n,9),1)'" -fps_mode vfr &
encode healthy-uneven 40 testsrc2 0 audio -vf "select='gt(mod(n,5),1)'" -fps_mode vfr &
# The healthy video shows much less than the other: no change of the scene, no parameter sets in between, and silence.
encode reference-poor 1 color 2 silence -x264-params "keyint=100:min-keyint=99:scenecut=100" &
encode healthy-poor 30 testsrc2 2 noise -vf "hue=b=-10:enable='lt(mod(t,6),3)'" -x264-params "keyint=100:min-keyint=99:scenecut=100" \
  -force_key_frames 5,17 -bsf:v dump_extra=freq=keyframe &
# In mono, sound begins with other bytes.
encode reference-mono 2 testsrc2 0 noise -ac 1 -ar 44100 -b:a 96k &
encode healthy-mono 20 testsrc2 0 noise -ac 1 -ar 44100 -b:a 96k &
# Sound in many channels, and pictures in several parts.
encode reference-surround 2 testsrc2 0 noise -ac 6 -x264-params slices=4 &
encode healthy-surround 12 testsrc2 0 noise -ac 6 -x264-params slices=4 &
# Sound that this program does not know.
encode reference-other 2 testsrc2 0 audio -c:a mp3 &
encode healthy-other 6 testsrc2 0 audio -c:a mp3 &
# H.265, as new phones record. Some of its key pictures come after pictures that are shown before them.
hevc=(-c:v libx265 -tag:v hvc1)
encode reference-hevc 2 testsrc2 3 noise "${hevc[@]}" -x265-params log-level=error &
encode healthy-hevc 20 testsrc2 3 noise "${hevc[@]}" -x265-params log-level=error &
# The other variant, with 10 bits, pictures in parts, parameter sets in between, and notes behind each picture.
hevc=(-c:v libx265 -tag:v hev1 -pix_fmt yuv420p10le)
encode reference-hevc10 2 testsrc2 3 audio "${hevc[@]}" -x265-params log-level=error:slices=3:repeat-headers=1:hash=1 &
encode healthy-hevc10 10 testsrc2 3 audio "${hevc[@]}" -x265-params log-level=error:slices=3:repeat-headers=1:hash=1 &
hevc=(-c:v libx265 -tag:v hvc1 -x265-params log-level=error:keyint=100:min-keyint=99:scenecut=100:open-gop=0)
encode reference-hevc-poor 1 color 3 silence "${hevc[@]}" &
encode healthy-hevc-poor 20 testsrc2 3 noise "${hevc[@]}" -vf "hue=b=-10:enable='lt(mod(t,6),3)'" -bsf:v dump_extra=freq=keyframe &
# Larger than what is held in memory at once.
encode reference-large 1 testsrc2 2 noise -vf noise=alls=40:allf=t -preset ultrafast -qp 6 &
encode healthy-large 20 testsrc2 2 noise -vf noise=alls=40:allf=t -preset ultrafast -qp 6 &
wait
# As phones mark a video when they are held upright: the pictures are stored as before, with a note to turn them.
ffmpeg -nostdin -v error -y -display_rotation 90 -i "$out/reference-audio.mp4" -c copy "$out/reference-turned.mp4"
for kind in "" -audio -noise -bframes -export -interlaced -uneven -poor -mono -surround -other -hevc -hevc10 -hevc-poor -large; do cut_at "healthy$kind" "broken$kind" 70; done
