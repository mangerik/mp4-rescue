# mp4-rescue

[![check](https://github.com/mangerik/mp4-rescue/actions/workflows/check.yml/badge.svg)](https://github.com/mangerik/mp4-rescue/actions/workflows/check.yml)
[![licence](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue)](#licence)
![status](https://img.shields.io/badge/status-experimental-orange)

**Recover the video from MP4 recordings that no longer open.**

When a phone dies, a camera loses power or a program crashes while it records, the MP4 file is left without its index. The pictures and the sound are still in the file, but players refuse it and FFmpeg reports `moov atom not found`. mp4-rescue finds them and writes them into a new, playable file.

It is written in [Rattle](https://github.com/anthropics/rattle), a Rust-like language that checks proofs about the code.

> [!WARNING]
> This is experimental software, and Rattle itself is a research preview that has not been audited. Always keep your original recording.

![Before: FFmpeg cannot open broken.mp4 and reports that the moov atom was not found. After: the pictures and the sound of rescued.mp4, and a map of where they lay in the broken file.](docs/before-after.png)

<sub>From a real run on a generated video, drawn by [`docs/make-visual.py`](docs/make-visual.py).</sub>

## Contents

- [Usage](#usage)
- [Supported recordings](#supported-recordings)
- [How it works](#how-it-works)
- [What is proved](#what-is-proved)
- [Building](#building)
- [Testing](#testing)
- [Roadmap](#roadmap)
- [Licence](#licence)

## Usage

```sh
mp4-rescue broken.mp4 --reference healthy.mp4 --output rescued.mp4
```

| Argument | Meaning |
|---|---|
| `broken.mp4` | The recording that does not open |
| `-r`, `--reference` | A video that opens, from the **same device or program with the same settings** |
| `-o`, `--output` | The file to create. It must not exist yet |

The reference is needed because the lost index also held the settings for decoding. If you have no such video, record a few seconds with the same device.

**If the rescued pictures look garbled or lie on their side**, try another reference before you give up. Hold the device the same way as in the lost recording, upright or sideways. Some apps swap width and height when the device is turned, and phones often store a note to turn the pictures instead. The program takes both from the reference and cannot tell when they are wrong.

The original recording is only read, and existing files are never overwritten.

## Supported recordings

| Feature | Status |
|---|---|
| H.264 / AVC video | Supported |
| AAC sound, mono to surround | Supported, also with the extensions of HE-AAC, which are not tested yet |
| Other sound, such as PCM, or more than one sound track | Left out with a message. The pictures are still rescued |
| Rotated phone videos | Supported. The rotation is taken from the reference, so the device must have been held the same way |
| Variable frame rate, common on phones | The average rate is taken from the length of the sound, so pictures and sound stay together overall but may be briefly apart. Without sound, the average of the reference is used |
| H.265 / HEVC video, common on recent phones | Supported, with 8 or 10 bits |
| B-frames, common in videos from editing programs | Supported, for H.264 also in interlaced videos |
| Other video, such as AV1 or ProRes | Refused with a message |
| Recordings larger than the memory | Supported. About 100 MB of memory are enough for most, more if single pictures are very large |
| Very high bit rates, with pictures of hundreds of kilobytes | Supported with AAC sound. With other sound, pictures may be lost or false ones added |

Data that never reached the storage cannot be recovered by any program.

## How it works

1. **Learn from the reference.** Read the decoder settings, the frame rate and what the pictures and the sound of this encoder look like.
2. **Scan the recording.** Pictures say how long they are. Frames of AAC sound do not, so each is read bit by bit to its end. Where the data is damaged, the scanner searches for the next piece that fits. Sound can resemble a picture by chance, so candidates that hide others are rejected.
3. **Restore the order.** Read from each picture when it is shown. With B-frames, that is not the order in which they are stored.
4. **Write a new file.** This happens during the scan, which goes through the recording piece by piece. Copy the pictures and the sound unchanged, from the first picture where decoding can begin, and add a new index. Nothing is encoded again, so no quality is lost.

## What is proved

The scanner has contracts, in [`scan/src/lib.rt`](scan/src/lib.rt), that hold for **any** input, however damaged. A long recording is scanned one piece after the other, and they hold for each:

- Every picture and every frame of sound that it reports lies inside the piece, before the place where the next scan goes on. None is empty, no two pictures overlap, and no two frames of sound do.
- The function that reads out a piece returns exactly the bytes that were recorded there.
- The scanner always finishes, and never panics.

The readers of the picture headers, in [`h264/src/lib.rt`](h264/src/lib.rt) and [`h265/src/lib.rt`](h265/src/lib.rt), and of AAC sound, in [`aac/src/lib.rt`](aac/src/lib.rt), are proved to finish and never to panic, for any bytes. That the order and the lengths they give are right is only tested.

The contracts do **not** promise that every picture is found, or that everything found is a picture. The [tests](#testing) cover that. The command-line program in [`cli/`](cli/src) joins the pieces and has no contracts about its results; Rattle checks only that it is safe.

The `proofs` job of the [workflow](https://github.com/mangerik/mp4-rescue/actions/workflows/check.yml) checks everything, including the standard library. See its latest run for the current verdict.

## Building

You need Linux on x86-64 with AVX2, GCC, [Bazel](https://bazel.build) 9.3.1 and a Rattle toolchain. The steps below use the unofficial [rattle-toolchain](https://github.com/rattle-tools/rattle-toolchain) 0.2.0.

**1. Install the toolchain**

```sh
export RATTLE_HOME="$HOME/.local/share/rattle/0.2.0"
curl -fLO https://github.com/rattle-tools/rattle-toolchain/releases/download/v0.2.0/rattle-0.2.0-linux-x86_64.tar.gz
echo "a6bd5c569f2d0d807fcdf1638fa00a08abf07a3fa051013fc587f759c2a55da7  rattle-0.2.0-linux-x86_64.tar.gz" | sha256sum -c
mkdir -p "$RATTLE_HOME"
tar -xzf rattle-0.2.0-linux-x86_64.tar.gz -C "$RATTLE_HOME" --strip-components=1
```

**2. Get the source**

```sh
git clone https://github.com/mangerik/mp4-rescue.git
cd mp4-rescue
echo "common --override_module=rattle=$RATTLE_HOME/rattle" > .bazelrc.user
```

**3. Build**

```sh
bazel build //cli:mp4_rescue
```

The program is then `bazel-bin/cli/mp4_rescue`. This build checks every proof. Proving the standard library takes about 17 GB of memory the first time.

While you work on the code, this rechecks the proofs of the project alone, without a final verdict:

```sh
bazel run //aac:aac.dev
bazel run //scan:scan.dev
bazel run //bits:bits.dev
bazel run //h264:h264.dev
bazel run //h265:h265.dev
bazel run //cli:mp4_rescue.dev
```

<details>
<summary>Quick build without proofs</summary>

Build the code of the standard library once:

```sh
(
  cd "$RATTLE_HOME/rattle"
  crates="core os access heap global alloc std"
  bazel --nohome_rc build --output_groups=code $(printf '//library/%s ' $crates)
  bin=$(bazel --nohome_rc info bazel-bin)
  for c in $crates; do
    mkdir -p "../lib/std/$c"
    cp -L "$bin/library/$c/$c".rt* "../lib/std/$c/"
  done
)
```

Then `./build-unproved.sh` writes `build/mp4-rescue` in about a second.

</details>

## Testing

The tests need FFmpeg and Python 3, and the quick build above.

```sh
fixtures/make.sh
tests/rescue.py build/mp4-rescue
```

They generate videos, cut them off so that they lose their index, and compare every rescued picture and frame of sound with the original, both the bytes and what they decode to. Some of the sound is changed to resemble pictures. They also run the program on 400 randomly damaged files, none of which may crash it.

### Real videos

Version 0.5.0 was also tried on 152 private videos, most of them from editing programs and online services. Three are in H.265, the others in H.264. Each was cut off at 80% and lost its index.

| Reference | Videos | Every whole picture and frame of sound back |
|---|---|---|
| Another video with the same settings | 92 | 92 |
| The video itself, which is easier | 152 | 152 |

A generated recording of 6 GB came back completely as well. The program held 68 MB of memory for it.

Two original recordings from the camera of an iPhone, one held sideways and one upright, came back completely too, each with itself and with the other as the reference. They are in H.265, 4K at 60 pictures a second, and about five seconds long. The extra data that the iPhone stores beside the pictures and the sound is left out. Other phones, HDR and a varying frame rate straight from a camera have not been tried yet.

The rules were adjusted while testing on the 152 videos, so expect somewhat worse results on others. All of these recordings were cut off cleanly. Where the storage itself was damaged, sound may be lost in the middle, and what follows then plays slightly early.

## Roadmap

- [x] B-frames
- [x] AAC sound
- [x] H.265 / HEVC
- [x] Recordings larger than the memory
- [ ] Very high bit rates with sound other than AAC

Bug reports are welcome in the [issues](https://github.com/mangerik/mp4-rescue/issues). Please name the device or program that made the recording, and do not attach private videos.

## Licence

Licensed under either of

- the Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)), or
- the MIT licence ([LICENSE-MIT](LICENSE-MIT)),

at your option.

The tables in [`aac/src/tables.rt`](aac/src/tables.rt) are made from those of [aac-decoder](https://github.com/StayBlue/aac-decoder), Copyright (c) 2026 StayBlue, under the MIT licence in [`aac/LICENSE-aac-decoder`](aac/LICENSE-aac-decoder).
