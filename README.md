# mp4-rescue

Gets the pictures back from an MP4 recording that does not open because its index is missing: the phone died, the camera lost power, or the program crashed while it recorded. Players and FFmpeg then say `moov atom not found`.

Written in [Rattle](https://github.com/anthropics/rattle), a Rust-like language whose compiler checks proofs about the code.

> **Experimental.** Rattle is a research preview that has not been audited. Keep your broken recording, and work on a copy if it is the only one.

## Use

```sh
mp4-rescue broken.mp4 --reference healthy.mp4 --output rescued.mp4
```

`healthy.mp4` is any video that opens, from the **same device or program with the same settings**. If you have none, record a few seconds now. It is needed because the lost index also held the settings of the decoder.

The broken recording is only opened for reading, and an existing file is never overwritten.

## What works

| | |
|---|---|
| H.264 video, also with sound in between | Yes |
| Rotated phone videos | The rotation is taken from the healthy video. Not tested yet |
| Sound | Not yet: the new file is silent |
| B-frames, which most videos exported by editing programs use | Not yet: refused with a message |
| H.265 / HEVC, which many phones use by default | Not yet: refused with a message |
| Uneven frame rates | The average of the healthy video is used, so the speed may be slightly off |
| Files larger than the free memory | Not yet: the whole recording is read into memory |

Data that never reached the storage cannot be brought back by any program.

## What the contracts say

They are in [`scan/src/lib.rt`](scan/src/lib.rt), and the terms they use in [`scan/specs/Lib.antt`](scan/specs/Lib.antt). For **any** input, however damaged:

- every picture that `scan` reports lies inside the recording, none is empty, and no two overlap;
- `bytes` gives exactly the recorded bytes of a picture;
- both always end, and never panic or read outside the recording.

**Status:** the scanner's proofs pass the quick check (`scan.dev`). The full build, which also proves the standard library and gives the final verdict, has not been run yet.

They do **not** say that every picture is found, or that what is found is a picture. Tests cover that. The rest of the program (`cli/`, which reads and writes the boxes of the file) is in Rattle's Rust dialect and has no contracts.

## Build

Linux on x86-64 with AVX2. Install a Rattle toolchain, for example the unofficial [rattle-toolchain](https://github.com/rattle-tools/rattle-toolchain) 0.2.0, and name its folder in `.bazelrc.user`:

```
common --override_module=rattle=/path/to/rattle-0.2.0/rattle
```

```sh
bazel run //scan:scan.dev         # recheck the scanner's proofs while editing; gives no verdict
bazel build //cli:mp4_rescue      # the program with all proofs; the standard library's need about 17 GB of memory
./build-unproved.sh               # the program in seconds, with no proof checked, as build/mp4-rescue
```

## Test

Needs FFmpeg and Python 3. The videos are generated, then cut off to lose their index.

```sh
fixtures/make.sh
tests/rescue.py build/mp4-rescue
```

The test compares every rescued picture with the healthy original, byte for byte and as decoded images, and runs the program on 400 randomly damaged files.
