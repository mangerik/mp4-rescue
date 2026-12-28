#!/usr/bin/env python3
"""Draws docs/before-after.png from a real run of the program on a generated video.

Usage: docs/make-visual.py PROGRAM    (needs FFmpeg, Pillow and the DejaVu fonts)
"""
import json, os, subprocess, sys, tempfile
from io import BytesIO
from pathlib import Path
from PIL import Image, ImageDraw, ImageFont

program = os.path.abspath(sys.argv[1])
FONTS = "/usr/share/fonts/truetype/dejavu/DejaVuSans"
INK, SOFT, LINE = "#f2efe8", "#a9a79f", "#3a3d42"
PAPER, WELL = "#17191d", "#0c0d10"
PICTURE, SOUND, LOST = "#f0a63c", "#4fb3a5", "#e2604f"


def font(size, kind=""):
    return ImageFont.truetype(f"{FONTS}{kind}.ttf", size)


def run(*words):
    return subprocess.run([str(w) for w in words], capture_output=True, check=True).stdout


def make(path, seconds, start):
    """A flight into the Mandelbrot set with a melody, so that no real footage is needed."""
    tune = "0.5*sin(2*PI*t*220*pow(2\\,floor(mod(t*4\\,8))/6))*exp(-5*mod(t*4\\,1))*(0.5+0.5*mod(floor(t*2)\\,2))"
    run("ffmpeg", "-nostdin", "-v", "error", "-y",
        "-f", "lavfi", "-i", f"mandelbrot=size=1280x720:rate=30:start_scale={start}:end_scale=0.002:end_pts=400:inner=black,trim=duration={seconds},format=gray,format=yuv444p,pseudocolor=preset=inferno",
        "-f", "lavfi", "-i", f"aevalsrc={tune}:s=48000:d={seconds}",
        "-c:v", "libx264", "-pix_fmt", "yuv420p", "-g", "60", "-crf", "33", "-c:a", "aac", "-b:a", "256k", "-shortest", path)


def packets(path, kind):
    out = run("ffprobe", "-v", "error", "-select_streams", kind, "-show_entries", "packet=pos,size", "-of", "json", path)
    return [(int(p["pos"]), int(p["size"])) for p in json.loads(out)["packets"]]


def still(path, second):
    return Image.open(BytesIO(run("ffmpeg", "-nostdin", "-v", "error", "-ss", second, "-i", path, "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"))).convert("RGB")


with tempfile.TemporaryDirectory() as folder:
    folder = Path(folder)
    healthy, reference, broken, rescued = (folder / f"{n}.mp4" for n in ("whole", "healthy", "broken", "rescued"))
    make(healthy, 10, 3)
    make(reference, 2, 1)
    data = healthy.read_bytes()
    broken.write_bytes(data[: len(data) * 7 // 10])
    told = subprocess.run(["ffmpeg", "-hide_banner", "-nostdin", "-i", "broken.mp4"], cwd=folder, capture_output=True, text=True).stderr
    error = [line.split("] ")[-1] for line in told.splitlines() if "moov" in line or "Invalid data" in line][:2]
    report = run(program, broken, "--reference", reference, "--output", rescued).decode().replace(str(rescued), "rescued.mp4").split("\n\n")[0].splitlines()  # without the advice below it

    # Where the rescued pieces lie in the broken file.
    lost, saved = broken.read_bytes(), rescued.read_bytes()
    pieces = sorted([(at, size, PICTURE) for at, size in packets(rescued, "v")] + [(at, size, SOUND) for at, size in packets(rescued, "a")])
    found, place = [], 0
    for at, size, colour in pieces:
        place = lost.index(saved[at : at + size], place)
        found.append((place, size, colour))
        place += size
    length = float(run("ffprobe", "-v", "error", "-show_entries", "format=duration", "-of", "csv=p=0", rescued))
    strip = [(s, still(rescued, s)) for s in [round(length * i / 6, 1) for i in range(6)]]
    big = still(rescued, 1.6)
    wave = Image.open(BytesIO(run("ffmpeg", "-nostdin", "-v", "error", "-i", rescued, "-filter_complex",
        "[0:a]aformat=channel_layouts=mono,showwavespic=s=780x96:colors=white:scale=sqrt", "-frames:v", "1", "-f", "image2pipe", "-c:v", "png", "-"))).convert("RGBA")

W, M, G = 1760, 60, 40
half = (W - 2 * M - G) // 2
high = half * 9 // 16
sheet = Image.new("RGB", (W, 1240), PAPER)
draw = ImageDraw.Draw(sheet)


def text(x, y, words, size=26, colour=INK, kind="", anchor="ls"):
    draw.text((x, y), words, font=font(size, kind), fill=colour, anchor=anchor)


# Before and after.
y = 118
right = M + half + G
text(M, y - 24, "Before", 34, INK, "-Bold")
text(M + half, y - 24, "broken.mp4", 24, SOFT, "Mono", "rs")
text(right, y - 24, "After", 34, INK, "-Bold")
text(right + half, y - 24, "rescued.mp4", 24, SOFT, "Mono", "rs")
draw.rectangle([M, y, M + half, y + high], fill=WELL)
text(M + 36, y + 70, "$ ffmpeg -i broken.mp4", 24, SOFT, "Mono")
for i, line in enumerate(error):
    text(M + 36, y + 122 + i * 40, line.replace("Error opening input: ", ""), 24, LOST, "Mono")
text(M + 36, y + 242, "$ mp4-rescue broken.mp4 \\", 24, SOFT, "Mono")
text(M + 36, y + 278, "    --reference healthy.mp4 \\", 24, SOFT, "Mono")
text(M + 36, y + 314, "    --output rescued.mp4", 24, SOFT, "Mono")
for i, line in enumerate(report):
    text(M + 36, y + 366 + i * 38, line.replace(", into rescued.mp4", ""), 24, INK, "Mono")
sheet.paste(big.resize((half, high), Image.LANCZOS), (right, y))

# Pictures and sound of the new file.
y += high + 74
text(M, y, "Pictures and sound of the rescued file", 28, INK, "-Bold")
y += 24
wide = (W - 2 * M - 5 * 10) // 6
for i, (second, image) in enumerate(strip):
    x = M + i * (wide + 10)
    sheet.paste(image.resize((wide, wide * 9 // 16), Image.LANCZOS), (x, y))
    text(x, y + wide * 9 // 16 + 28, f"{second:.1f} s", 20, SOFT, "Mono")
y += wide * 9 // 16 + 46
band = wave.resize((W - 2 * M, 80))
sheet.paste(Image.new("RGB", band.size, SOUND), (M, y), band.getchannel("A"))

# The end of the broken file, byte by byte.
y += 80 + 66
text(M, y, "The last part of the broken file", 28, INK, "-Bold")
y += 24
last = found[-30:]
begin = last[0][0]
cut = W - M - 330
scale = (cut - M) / (len(lost) - begin)
draw.rectangle([M, y, cut, y + 84], fill="#4a4d53")
for at, size, colour in last:
    a, b = M + (at - begin) * scale, M + (at + size - begin) * scale
    draw.rectangle([a, y, max(a + 1, b - 2), y + 84], fill=colour)
for x in range(cut + 8, W - M, 18):
    draw.line([x, y, min(x + 9, W - M), y], fill=LOST, width=3)
    draw.line([x, y + 84, min(x + 9, W - M), y + 84], fill=LOST, width=3)
for z in range(y, y + 84, 18):
    draw.line([W - M, z, W - M, z + 9], fill=LOST, width=3)
text((cut + W - M) // 2, y + 52, "index: never written", 24, LOST, "", "ms")
y += 84 + 44
x = M
for colour, words in [(PICTURE, "pictures"), (SOUND, "sound"), ("#4a4d53", "a picture that was cut off")]:
    draw.rectangle([x, y - 20, x + 22, y + 2], fill=colour)
    text(x + 34, y, words, 24, SOFT)
    x += 34 + int(draw.textlength(words, font(24))) + 44
sheet = sheet.crop((0, 0, W, y + 40))
sheet.quantize(256, dither=Image.Dither.FLOYDSTEINBERG).save(Path(__file__).parent / "before-after.png", optimize=True)
print(error, report, sheet.size, len(found))
