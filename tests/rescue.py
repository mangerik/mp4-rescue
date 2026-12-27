#!/usr/bin/env python3
"""Rescues the broken fixtures and compares each picture with the healthy video.

Usage: tests/rescue.py PROGRAM [FIXTURES]    (first run fixtures/make.sh)
"""
import hashlib, json, os, random, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

program = os.path.abspath(sys.argv[1])
fixtures = Path(sys.argv[2] if len(sys.argv) > 2 else Path(__file__).parent.parent / "fixtures/out")
work = Path(tempfile.mkdtemp(prefix="mp4-rescue-"))


def run(broken, reference, output):
    return subprocess.run([program, broken, "--reference", reference, "--output", output], capture_output=True, text=True, timeout=30)


def packets(path):
    """The bytes of each picture, where ffprobe says that they lie."""
    out = subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v", "-show_packets", "-of", "json", path])
    data = Path(path).read_bytes()
    return [data[int(p["pos"]) : int(p["pos"]) + int(p["size"])] for p in json.loads(out)["packets"]], [int(p["pos"]) + int(p["size"]) for p in json.loads(out)["packets"]]


def pictures(path):
    """A hash of each decoded picture. Any complaint of the decoder is an error."""
    done = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i", path, "-map", "0:v", "-f", "framemd5", "-"], capture_output=True, text=True)
    assert done.returncode == 0 and not done.stderr, done.stderr
    return [line.split(",")[-1].strip() for line in done.stdout.splitlines() if not line.startswith("#")]


def rescues(kind):
    broken, healthy, output = fixtures / f"broken{kind}.mp4", fixtures / f"healthy{kind}.mp4", work / f"rescued{kind}.mp4"
    before = hashlib.sha256(broken.read_bytes()).digest()
    done = run(broken, fixtures / f"reference{kind}.mp4", output)
    assert done.returncode == 0, done.stderr
    assert hashlib.sha256(broken.read_bytes()).digest() == before, "the recording was changed"
    size = broken.stat().st_size
    healthy_packets, ends = packets(healthy)
    whole = [p for p, end in zip(healthy_packets, ends) if end <= size]
    got, _ = packets(output)
    assert got == whole, f"{len(got)} pictures instead of {len(whole)}, or other bytes"
    shown = pictures(output)
    assert shown == pictures(healthy)[: len(whole)], "it shows other pictures"
    again = run(broken, fixtures / f"reference{kind}.mp4", output)
    assert again.returncode == 1 and "cannot be written" in again.stderr, "it wrote over a file"
    return f"{len(got)} of {len(whole)} whole pictures, the same bytes and the same images"


def refuses(broken, reference, words):
    output = work / f"refused-{hashlib.md5(words.encode()).hexdigest()}.mp4"
    done = run(broken, reference, output)
    assert done.returncode == 1 and words in done.stderr, (done.returncode, done.stderr)
    assert not output.exists()
    return words


def survives_damage(seed):
    """Random damage may cost pictures, but the program must end by itself: with 0 or 1, never by a signal."""
    r = random.Random(seed)
    data = bytearray((fixtures / "broken-audio.mp4").read_bytes()[: r.randrange(1, 200_000)])
    reference = bytearray((fixtures / "reference.mp4").read_bytes())
    for _ in range(r.randrange(1, 200)):
        data[r.randrange(len(data))] = r.randrange(256)
    if seed % 2:
        for _ in range(r.randrange(1, 12)):
            reference[-r.randrange(1, 900)] = r.choice([0, 1, 127, 255, r.randrange(256)])
    a, b, c = (work / f"{seed}-{n}.mp4" for n in "abc")
    a.write_bytes(data), b.write_bytes(reference)
    done = run(a, b, c)
    assert done.returncode in (0, 1), f"seed {seed}: ended with {done.returncode}: {done.stderr}"
    for f in (a, b, c):
        f.unlink(missing_ok=True)
    return done.returncode


jobs = {
    "video only": lambda: rescues(""),
    "with sound in between": lambda: rescues("-audio"),
    "with three minutes of noise": lambda: rescues("-noise"),
    "B-frames are refused": lambda: refuses(fixtures / "broken-bframes.mp4", fixtures / "reference-bframes.mp4", "B-frames"),
    "a healthy file is refused": lambda: refuses(fixtures / "healthy.mp4", fixtures / "reference.mp4", "still has its index"),
    "a broken reference is refused": lambda: refuses(fixtures / "broken.mp4", fixtures / "broken.mp4", "not a healthy MP4"),
}
failed = False
with ThreadPoolExecutor(4) as pool:
    for name, job in [(n, pool.submit(j)) for n, j in jobs.items()]:
        try:
            print(f"ok    {name}: {job.result()}")
        except Exception as e:
            failed = True
            print(f"FAIL  {name}: {type(e).__name__}: {e}")
    try:
        ends = list(pool.map(survives_damage, range(400)))
        print(f"ok    400 damaged files: {ends.count(0)} rescued in part, {ends.count(1)} refused, no crash")
    except Exception as e:
        failed = True
        print(f"FAIL  damaged files: {e}")
sys.exit(failed)
