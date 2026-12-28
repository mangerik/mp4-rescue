#!/usr/bin/env python3
"""Rescues the broken fixtures and compares each picture with the healthy video.

Usage: tests/rescue.py PROGRAM [FIXTURES]    (first run fixtures/make.sh)
"""
import hashlib, json, os, random, struct, subprocess, sys, tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

program = os.path.abspath(sys.argv[1])
fixtures = Path(sys.argv[2] if len(sys.argv) > 2 else Path(__file__).parent.parent / "fixtures/out")
folder = tempfile.TemporaryDirectory(prefix="mp4-rescue-")  # removed at the end
work = Path(folder.name)


def run(broken, reference, output):
    return subprocess.run([program, broken, "--reference", reference, "--output", output], capture_output=True, text=True, timeout=30)


def most_memory(broken, reference, output):
    """The most memory that the program holds at any time, in bytes. A small program in between starts it, because Linux
    counts what the starting program holds too."""
    code = "import resource, subprocess, sys; subprocess.run(sys.argv[1:], check=True, stdout=2); print(resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss)"
    words = [sys.executable, "-c", code, program, broken, "--reference", reference, "--output", output]
    return int(subprocess.run(words, capture_output=True, text=True, check=True, timeout=60).stdout) * 1024


def packets(path, kind="v"):
    """The bytes of each picture or frame of sound, where ffprobe says that they lie."""
    out = subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", kind, "-show_packets", "-of", "json", path])
    data = Path(path).read_bytes()
    return [data[int(p["pos"]) : int(p["pos"]) + int(p["size"])] for p in json.loads(out)["packets"]], [int(p["pos"]) + int(p["size"]) for p in json.loads(out)["packets"]]


def pictures(path):
    """A hash of each decoded picture. Any complaint of the decoder is an error."""
    done = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-threads", "1", "-i", path, "-map", "0:v", "-f", "framemd5", "-"], capture_output=True, text=True)
    assert done.returncode == 0 and not done.stderr, done.stderr
    return [line.split(",")[-1].strip() for line in done.stdout.splitlines() if not line.startswith("#")]


def samples(path, seconds):
    """The decoded sound of the first seconds."""
    done = subprocess.run(["ffmpeg", "-nostdin", "-v", "error", "-xerror", "-i", path, "-map", "0:a", "-t", str(seconds), "-f", "s16le", "-"], capture_output=True)
    assert done.returncode == 0 and not done.stderr, done.stderr
    return done.stdout


def times(path, kind="v"):
    """When each picture is shown, in the order in which they are stored."""
    out = subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", kind, "-show_entries", "packet=pts_time", "-of", "csv=p=0", path], text=True)
    return [float(line.strip(",")) for line in out.split()]


def set_traps(kind):
    """Writes bytes into the sound that look like a unit right before a picture. In real sound they come up by chance."""
    data = bytearray((fixtures / f"broken{kind}.mp4").read_bytes())
    _, ends = packets(fixtures / f"healthy{kind}.mp4")
    stored, _ = packets(fixtures / f"healthy{kind}.mp4")
    begins = [end - len(p) for p, end in zip(stored, ends)]
    # A note that hides the start of the picture, and a part of a picture that hides many.
    second = next(p for p in stored if p[4] & 31 == 1)[4:6]
    traps = [struct.pack(">I", 300) + b"\x06\x05", struct.pack(">I", 300_000) + second]
    count = 0
    for before, begin in zip(ends, begins[1:]):
        if begin - before > 100 and begin < len(data):
            count += 1
            if count % 5 == 0:
                trap = traps[count // 5 % 2]
                data[begin - 20 : begin - 20 + len(trap)] = trap
    assert count > 50
    path = work / f"trapped{kind}.mp4"
    path.write_bytes(data)
    return path, count // 5


def rescues(kind, trapped=False):
    broken, traps = set_traps(kind) if trapped else (fixtures / f"broken{kind}.mp4", 0)
    healthy, output = fixtures / f"healthy{kind}.mp4", work / f"rescued{kind}-{trapped}.mp4"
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
    # The healthy video shows some pictures between these that were cut off, so they are left out here.
    due = times(healthy)
    kept = set(sorted(due).index(t) for t in due[: len(whole)])
    assert shown == [p for i, p in enumerate(pictures(healthy)) if i in kept], "it shows other pictures, or in another order"
    # At the end, where pictures are missing, those behind them move up.
    # Where the time between pictures varies, only the average is known.
    late = [abs(a - b) for a, b in zip(times(output), due)][:-8]
    assert max(late) < (0.5 if kind == "-uneven" else 0.002), f"a picture is shown {max(late)} seconds off"
    again = run(broken, fixtures / f"reference{kind}.mp4", output)
    assert again.returncode == 1 and "cannot be written" in again.stderr, "it wrote over a file"
    heard, ends = packets(healthy, "a")
    if not heard:
        return f"{len(got)} of {len(whole)} whole pictures, the same bytes and the same images"
    sound, _ = packets(output, "a")
    if kind == "-other":
        assert not sound and "not supported yet" in done.stdout, done.stdout
        return f"{len(got)} of {len(whole)} whole pictures, and it says that the sound is left out"
    whole_sound = [p for p, end in zip(heard, ends) if end <= size]
    if trapped:
        # The traps are written over some of the sound, so that part can't come back.
        missing = len(whole_sound) - len(set(whole_sound) & set(sound))
        assert missing <= traps, f"{missing} frames of sound are missing, but only {traps} were damaged"
        return f"{len(got)} of {len(whole)} whole pictures, and {len(whole_sound) - missing} of {len(whole_sound) - traps} undamaged frames of sound"
    assert sound == whole_sound, f"{len(sound)} frames of sound instead of {len(whole_sound)}, or other bytes"
    seconds = times(output, "a")[-1] - 0.1
    assert samples(output, seconds) == samples(healthy, seconds), "it sounds different, or not at the same time"
    return f"{len(got)} of {len(whole)} whole pictures and {len(sound)} of {len(whole_sound)} frames of sound, the same when decoded"


def advises():
    """With a reference of another picture size everything is found, but it does not decode. So the program must say what to try."""
    broken, output = fixtures / "broken-audio.mp4", work / "upright.mp4"
    done = run(broken, fixtures / "reference-upright.mp4", output)
    assert done.returncode == 0 and "look garbled or lie on their side" in done.stdout and "same picture size" in done.stdout, (done.stdout, done.stderr)
    healthy, ends = packets(fixtures / "healthy-audio.mp4")
    whole = [p for p, end in zip(healthy, ends) if end <= broken.stat().st_size]
    got, _ = packets(output)
    assert got == whole, f"{len(got)} pictures instead of {len(whole)}, or other bytes"
    try:
        pictures(output)
    except AssertionError:
        return "it says what to try"
    raise AssertionError("the pictures decode, so this shows nothing")


def rotation(path):
    out = subprocess.check_output(["ffprobe", "-v", "error", "-select_streams", "v", "-show_entries", "stream_side_data=rotation", "-of", "json", path])
    return [int(s["rotation"]) for s in json.loads(out)["streams"][0].get("side_data_list", []) if "rotation" in s]


def turns():
    """The note that turns the pictures comes from the reference."""
    output, reference = work / "turned.mp4", fixtures / "reference-turned.mp4"
    done = run(fixtures / "broken-audio.mp4", reference, output)
    assert done.returncode == 0, done.stderr
    assert rotation(reference) in ([90], [-90]) and not rotation(fixtures / "healthy-audio.mp4"), "the fixtures are not as expected"
    assert rotation(output) == rotation(reference), f"{rotation(output)} instead of {rotation(reference)}"
    return "turned as the reference is"


def stays_small():
    broken = fixtures / "broken-large.mp4"
    held, size = most_memory(broken, fixtures / "reference-large.mp4", work / "small.mp4") >> 20, broken.stat().st_size >> 20
    assert held < size * 2 // 3, f"{held} MB of memory for a recording of {size} MB"
    return f"{held} MB of memory for a recording of {size} MB"


def refuses(broken, reference, words):
    output = work / f"refused-{hashlib.md5(words.encode()).hexdigest()}.mp4"
    done = run(broken, reference, output)
    assert done.returncode == 1 and words in done.stderr, (done.returncode, done.stderr)
    assert not output.exists()
    return words


def survives_damage(seed):
    """Random damage may cost pictures, but the program must end by itself: with 0 or 1, never by a signal."""
    r = random.Random(seed)
    source, healthy = [("broken-audio", "reference-audio"), ("broken-export", "reference-export"), ("broken-hevc10", "reference-hevc10")][seed // 2 % 3]
    data = bytearray((fixtures / f"{source}.mp4").read_bytes()[: r.randrange(1, 200_000)])
    reference = bytearray((fixtures / f"{healthy}.mp4").read_bytes())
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
    "B-frames": lambda: rescues("-bframes"),
    "B-frames as from an editing program": lambda: rescues("-export"),
    "sound that looks like pictures": lambda: rescues("-export", trapped=True),
    "B-frames in an interlaced video": lambda: rescues("-interlaced"),
    "a varying frame rate, as on phones": lambda: rescues("-uneven"),
    "a reference that shows little": lambda: rescues("-poor"),
    "sound in mono": lambda: rescues("-mono"),
    "surround sound and pictures in parts": lambda: rescues("-surround"),
    "sound in another format": lambda: rescues("-other"),
    "H.265": lambda: rescues("-hevc"),
    "H.265 with 10 bits and pictures in parts": lambda: rescues("-hevc10"),
    "H.265 and a reference that shows little": lambda: rescues("-hevc-poor"),
    "a very high bit rate": lambda: rescues("-large"),
    "a reference of another picture size": advises,
    "a reference that is turned": turns,
    "a recording larger than what it holds in memory": stays_small,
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
