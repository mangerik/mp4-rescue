#!/usr/bin/env bash
# A quick build for trying things out: seconds instead of minutes, but it checks NO proof.
# `bazel build //cli:mp4_rescue` is the real one.
set -euo pipefail
cd "$(dirname "$0")"
home=${RATTLE_HOME:-$HOME/.local/share/rattle/0.2.0}
library=(core os access heap global alloc std)
crates=()
for c in "${library[@]}"; do crates+=("$c=$home/lib/std/$c/$c.rti"); done
mkdir -p build
"$home/bin/rattle" build --unproved -O3 --crate-name mp4_rescue --output build/mp4-rescue \
  --library-crates "$(IFS=,; echo "${library[*]}")" "${crates[@]}" \
  aac=aac/src/lib.rt,core,std bits=bits/src/lib.rt,core,std \
  h264=h264/src/lib.rt,bits,core,std h265=h265/src/lib.rt,bits,core,std scan=scan/src/lib.rt,aac,core,std \
  mp4_rescue=cli/src/main.rs,aac,h264,h265,scan,core,std
