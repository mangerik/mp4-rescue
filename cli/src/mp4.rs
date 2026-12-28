//! The few boxes of an MP4 file that a rescue needs. See ISO/IEC 14496-12.

use crate::source::Source;
use scan::{Camera, Codec};

/// The parameter sets that say how the pictures are counted.
pub enum Sets {
    H264 { sequence: Vec<u8> },
    H265 { sequence: Vec<u8>, picture: Vec<u8> },
}

/// What the rescued file takes from the healthy one.
pub struct Model {
    /// The whole box `stsd`, which says how to decode.
    pub description: Vec<u8>,
    /// The size of the picture and how it is turned: 36 bytes of matrix, then width and height.
    pub shape: Vec<u8>,
    /// Ticks in a second.
    pub scale: u32,
    /// Ticks from one picture to the next, on average.
    pub step: u32,
    /// That time is not always the same, so the average of another recording may differ.
    pub uneven: bool,
    pub camera: Camera,
    pub sets: Sets,
    /// Its pictures are not stored in the order in which they are shown.
    pub reordered: bool,
    /// None if there is no sound, or none that can be rescued.
    pub speech: Option<Speech>,
    /// There is sound, whether or not it can be rescued.
    pub sounds: bool,
}

struct Part<'a> {
    name: [u8; 4],
    whole: &'a [u8],
    inside: &'a [u8],
    /// Where `inside` begins in the data that was searched.
    start: usize,
}

fn number(data: &[u8], at: usize) -> Option<u32> {
    let end = at.checked_add(4)?;
    let b = data.get(at..end)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// The box at `at`. If it says that it goes on after the end, it ends there.
fn part(data: &[u8], at: usize) -> Option<Part<'_>> {
    let rest = data.get(at..)?;
    let short = number(rest, 0)? as usize;
    let n = rest.get(4..8)?;
    let name = [n[0], n[1], n[2], n[3]];
    let (size, head) = match short {
        0 => (rest.len(), 8),
        1 => ((number(rest, 8)? as usize) << 32 | number(rest, 12)? as usize, 16),
        _ => (short, 8),
    };
    if size < head {
        return None;
    }
    let whole = &rest[..size.min(rest.len())];
    Some(Part { name, whole, inside: whole.get(head..)?, start: at + head })
}

fn parts(data: &[u8]) -> Vec<Part<'_>> {
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(p) = part(data, at) {
        at = p.start + p.inside.len();
        found.push(p);
    }
    found
}

fn find<'a>(data: &'a [u8], name: &[u8; 4]) -> Option<Part<'a>> {
    parts(data).into_iter().find(|p| p.name == *name)
}

/// Where a box of the whole file lies, without its head.
struct Outer {
    name: [u8; 4],
    start: u64,
    size: u64,
}

/// The boxes that the whole file is made of. In a damaged file they may be anything, so there is a limit.
fn outer(source: &mut Source) -> Vec<Outer> {
    let mut found = Vec::new();
    let mut at = 0u64;
    while found.len() < 10_000 {
        let left = source.size - at;
        let Some(head) = source.bytes(at, left.min(16) as usize) else { break };
        let (Some(short), Some(n)) = (number(head, 0), head.get(4..8)) else { break };
        let name = [n[0], n[1], n[2], n[3]];
        let (whole, skip) = match short {
            0 => (left, 8),
            1 => match (number(head, 8), number(head, 12)) {
                (Some(high), Some(low)) => (u64::from(high) << 32 | u64::from(low), 16),
                _ => break,
            },
            _ => (u64::from(short), 8),
        };
        if whole < skip || left < skip {
            break;
        }
        // If it says that it goes on after the end, it ends there.
        let whole = whole.min(left);
        found.push(Outer { name, start: at + skip, size: whole - skip });
        at += whole;
    }
    found
}

/// Where the pictures and the sound of a recording begin. Without the box `mdat` the whole file is searched.
/// None if the recording still has its index.
pub fn media_start(source: &mut Source) -> Option<u64> {
    let boxes = outer(source);
    if boxes.iter().any(|b| b.name == *b"moov") {
        return None;
    }
    Some(boxes.iter().find(|b| b.name == *b"mdat").map_or(0, |b| b.start))
}

pub fn model(source: &mut Source) -> Result<Model, String> {
    const ODD: &str = "is not a healthy MP4 video";
    let place = outer(source).into_iter().find(|b| b.name == *b"moov").ok_or(ODD)?;
    // Even for a day of video, the index is much smaller.
    let size = usize::try_from(place.size).ok().filter(|size| *size <= 1 << 30).ok_or(ODD)?;
    let mut moov = Vec::with_capacity(size);
    source.append(place.start, size, &mut moov)?;
    let (mut speech, mut heard, mut sounds) = (None, None, 0);
    for track in parts(&moov).into_iter().filter(|p| p.name == *b"trak") {
        let Some(mdia) = find(track.inside, b"mdia") else { continue };
        if find(mdia.inside, b"hdlr").and_then(|h| h.inside.get(8..12)) == Some(b"soun".as_slice()) {
            sounds += 1;
            (speech, heard) = sound(source, mdia.inside, track.inside).unzip();
        }
    }
    // The frames of two tracks can't be told apart.
    if sounds > 1 {
        (speech, heard) = (None, None);
    }
    for track in parts(&moov).into_iter().filter(|p| p.name == *b"trak") {
        let Some(mdia) = find(track.inside, b"mdia") else { continue };
        let Some(hdlr) = find(mdia.inside, b"hdlr") else { continue };
        if hdlr.inside.get(8..12) != Some(b"vide".as_slice()) {
            continue;
        }
        let table = find(mdia.inside, b"minf").and_then(|m| find(m.inside, b"stbl")).ok_or(ODD)?.inside;
        let reordered = find(table, b"ctts").is_some();
        let stsd = find(table, b"stsd").ok_or(ODD)?;
        let entry = stsd.inside.get(8..).and_then(|d| part(d, 0)).ok_or(ODD)?;
        let boxes = entry.inside.get(78..).ok_or(ODD)?;
        let (codec, sets) = match &entry.name {
            b"avc1" => (Codec::H264, h264_sets(find(boxes, b"avcC").ok_or(ODD)?.inside, reordered)?),
            b"hvc1" | b"hev1" => (Codec::H265, h265_sets(find(boxes, b"hvcC").ok_or(ODD)?.inside, source, table)?),
            _ => return Err("is not in H.264 or H.265, the only kinds that are supported yet".to_string()),
        };
        let tkhd = find(track.inside, b"tkhd").ok_or(ODD)?.inside;
        let at = if tkhd.first() == Some(&1) { 52 } else { 40 };
        let shape = tkhd.get(at..at + 44).ok_or(ODD)?.to_vec();
        let mdhd = find(mdia.inside, b"mdhd").ok_or(ODD)?.inside;
        let at = if mdhd.first() == Some(&1) { 20 } else { 12 };
        let scale = number(mdhd, at).filter(|n| *n > 0).ok_or(ODD)?;
        let steps = find(table, b"stts").ok_or(ODD)?.inside;
        let step = usual_step(steps).ok_or(ODD)?;
        let mut camera = camera(codec, source, table).ok_or(ODD)?;
        camera.sound = heard;
        // Some programs also write the parameter sets before key pictures, even if this video has them only here.
        match &sets {
            Sets::H264 { sequence } => {
                camera.heads[sequence.first().map_or(0, |head| usize::from(*head))] = true;
                if let Some(head) = find(boxes, b"avcC").and_then(|b| b.inside.get(8 + sequence.len() + 3)) {
                    camera.heads[usize::from(*head)] = true;
                }
            }
            Sets::H265 { .. } => {
                // The last is a note, in which an encoder often tells its settings.
                for kind in [32, 33, 34, 39] {
                    camera.heads[kind * 2] = true;
                }
                camera.largest_other = camera.largest_other.max(4096);
            }
        }
        return Ok(Model {
            description: stsd.whole.to_vec(),
            shape,
            scale,
            step,
            uneven: uneven(steps, step),
            camera,
            sets,
            reordered,
            speech,
            sounds: sounds > 0,
        });
    }
    Err("has no video track".to_string())
}

const LENGTHS: &str = "stores the lengths of its units in an unusual way, which is not supported yet";

fn h264_sets(avcc: &[u8], reordered: bool) -> Result<Sets, String> {
    const ODD: &str = "is not a healthy MP4 video";
    if avcc.get(4).map(|b| b & 3) != Some(3) {
        return Err(LENGTHS.to_string());
    }
    if reordered && avcc.get(5).map(|b| b & 31) != Some(1) {
        return Err("has several parameter sets for B-frames, which is not supported yet".to_string());
    }
    let length = usize::from(*avcc.get(6).ok_or(ODD)?) * 256 + usize::from(*avcc.get(7).ok_or(ODD)?);
    Ok(Sets::H264 { sequence: avcc.get(8..8 + length).ok_or(ODD)?.to_vec() })
}

fn h265_sets(hvcc: &[u8], source: &mut Source, table: &[u8]) -> Result<Sets, String> {
    if hvcc.get(21).map(|b| b & 3) != Some(3) {
        return Err(LENGTHS.to_string());
    }
    let listed = |kind| listed_set(hvcc, kind);
    let (sequence, picture) = (listed(33), listed(34));
    if let (Some(sequence), Some(picture)) = (sequence, picture) {
        return Ok(Sets::H265 { sequence: sequence.to_vec(), picture: picture.to_vec() });
    }
    // In the variant `hev1` they may only stand before the pictures.
    let first = pieces(source.size, table).and_then(|p| p.first().copied());
    let first = first.and_then(|(at, size)| source.bytes(at, size)).unwrap_or(&[]);
    let inside = |kind| units(first).find(|u| u.first().is_some_and(|head| head >> 1 == kind));
    match (inside(33), inside(34)) {
        (Some(sequence), Some(picture)) => Ok(Sets::H265 { sequence: sequence.to_vec(), picture: picture.to_vec() }),
        _ => Err("has no parameter sets".to_string()),
    }
}

/// The first parameter set of this kind in the box `hvcC`.
fn listed_set(hvcc: &[u8], kind: u8) -> Option<&[u8]> {
    let two = |at: usize| Some(usize::from(*hvcc.get(at)?) << 8 | usize::from(*hvcc.get(at + 1)?));
    let mut at = 23;
    for _ in 0..*hvcc.get(22)? {
        let found = hvcc.get(at)? & 63;
        let count = two(at + 1)?;
        at += 3;
        for _ in 0..count {
            let size = two(at)?;
            let set = hvcc.get(at + 2..at + 2 + size)?;
            if found == kind {
                return Some(set);
            }
            at += 2 + size;
        }
    }
    None
}

/// The units of a picture without their lengths, as far as they are whole.
fn units(picture: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = picture;
    std::iter::from_fn(move || {
        let size = number(rest, 0)? as usize;
        let unit = rest.get(4..)?.get(..size)?;
        rest = &rest[4 + size..];
        Some(unit)
    })
}

/// Where each picture or each frame of sound of one track lies, and its size. None if its tables do not fit together
/// or to a file of this size.
fn pieces(file: u64, table: &[u8]) -> Option<Vec<(u64, usize)>> {
    let sizes = find(table, b"stsz")?.inside;
    let runs = find(table, b"stsc")?.inside;
    let (chunks, wide) = match find(table, b"stco") {
        Some(t) => (t.inside, false),
        None => (find(table, b"co64")?.inside, true),
    };
    let count = number(sizes, 8)?;
    let mut found = Vec::new();
    // `run` is the line of `stsc` that says how many pieces lie in the chunk.
    let (mut piece, mut chunk, mut run) = (0u32, 0u32, 0usize);
    while piece < count {
        while number(runs, 8 + (run + 1) * 12).is_some_and(|first| first <= chunk + 1) {
            run += 1;
        }
        let mut at = if wide {
            let line = 8 + chunk as usize * 8;
            u64::from(number(chunks, line)?) << 32 | u64::from(number(chunks, line + 4)?)
        } else {
            u64::from(number(chunks, 8 + chunk as usize * 4)?)
        };
        for _ in 0..number(runs, 8 + run * 12 + 4)? {
            if piece == count {
                break;
            }
            let size = match number(sizes, 4)? {
                0 => number(sizes, 12 + piece as usize * 4)?,
                same => same,
            } as usize;
            let end = at.checked_add(size as u64).filter(|end| *end <= file)?;
            found.push((at, size));
            at = end;
            piece += 1;
        }
        chunk += 1;
    }
    Some(found)
}

/// Looks at every unit of the healthy video. None if its tables do not fit together.
fn camera(codec: Codec, source: &mut Source, table: &[u8]) -> Option<Camera> {
    let mut camera = Camera { codec, largest: 0, largest_other: 0, heads: [false; 256], openings: [0; 256], parts: false, sound: None };
    for (at, size) in pieces(source.size, table)? {
        let whole = source.bytes(at, size)?;
        for unit in units(whole) {
            let head = *unit.first()?;
            camera.heads[usize::from(head)] = true;
            if scan::holds_picture(codec, head) {
                camera.largest = camera.largest.max(unit.len());
                let second = *unit.get(if codec == Codec::H264 { 1 } else { 2 })?;
                if second >= 128 {
                    camera.openings[usize::from(scan::opening(codec, head, second))] |= scan::group(codec, head);
                } else {
                    camera.parts = true;
                }
            } else {
                camera.largest_other = camera.largest_other.max(unit.len());
            }
        }
    }
    // Where the scene changes, a picture may be stored like a key picture without being one. A short video has none.
    match codec {
        Codec::H264 => {
            for groups in &mut camera.openings {
                if *groups & 1 != 0 {
                    *groups |= 2;
                }
            }
        }
        // Key pictures begin differently here, so this allows each type of picture with the first parameter set.
        Codec::H265 => {
            for opening in [0xd0, 0xd8, 0xe0] {
                camera.openings[opening] |= 6;
            }
        }
    }
    // The healthy video may show something plain, whose pictures are small.
    camera.largest = camera.largest.saturating_mul(16).max(1 << 20);
    camera.largest_other = camera.largest_other.saturating_mul(4).max(1024);
    // The scanner looks ahead by the larger one.
    camera.largest = camera.largest.max(camera.largest_other);
    Some(camera)
}

/// Goes into a descriptor of the box `esds`: its kind and what it holds.
fn descriptor(data: &[u8]) -> Option<(u8, &[u8])> {
    let kind = *data.first()?;
    let (mut size, mut at) = (0usize, 1);
    loop {
        let byte = *data.get(at)?;
        size = size << 7 | usize::from(byte & 127);
        at += 1;
        if byte < 128 {
            break;
        }
        if at > 4 {
            return None;
        }
    }
    let rest = data.get(at..)?;
    Some((kind, &rest[..size.min(rest.len())]))
}

/// The settings of the AAC decoder, if this is AAC of the common profile, also below the extensions of HE-AAC.
fn format(entry: &Part<'_>) -> Option<aac::Format> {
    if entry.name != *b"mp4a" {
        return None;
    }
    // The later versions of QuickTime's box have more numbers before the boxes in it.
    let boxes = match entry.inside.get(8..10)? {
        [0, 0] => 28,
        [0, 1] => 44,
        _ => return None,
    };
    let boxes = entry.inside.get(boxes..)?;
    let esds = match find(boxes, b"esds") {
        Some(esds) => esds.inside,
        None => find(find(boxes, b"wave")?.inside, b"esds")?.inside,
    };
    let (3, stream) = descriptor(esds.get(4..)?)? else { return None };
    // Only the plain form, without any of the optional numbers.
    if *stream.get(2)? & 0xe0 != 0 {
        return None;
    }
    let (4, decoder) = descriptor(stream.get(3..)?)? else { return None };
    if *decoder.first()? != 0x40 {
        return None;
    }
    let (5, settings) = descriptor(decoder.get(13..)?)? else { return None };
    let (first, second) = (*settings.first()?, *settings.get(1)?);
    let rate = (first & 7) << 1 | second >> 7;
    let channels = u32::from(second >> 3 & 15);
    if !matches!(first >> 3, 2 | 5 | 29) || rate > 11 || !(1..=7).contains(&channels) {
        return None;
    }
    // Frames of 960 instead of 1024 samples are only used in broadcasting.
    if first >> 3 == 2 && second & 4 != 0 {
        return None;
    }
    Some(aac::Format { rate, channels: if channels == 7 { 8 } else { channels } })
}

/// How the sound of the rescued file is stored.
pub struct Speech {
    pub description: Vec<u8>,
    pub scale: u32,
    pub step: u32,
    /// How many ticks at the start are not played, because the encoder only warmed up.
    pub skip: u64,
}

/// Reads all the sound of the healthy video, to be sure that its frames can be told apart.
fn sound(source: &mut Source, mdia: &[u8], track: &[u8]) -> Option<(Speech, scan::Sound)> {
    let table = find(find(mdia, b"minf")?.inside, b"stbl")?.inside;
    let stsd = find(table, b"stsd")?;
    let format = format(&part(stsd.inside.get(8..)?, 0)?)?;
    let mut sound = scan::Sound { format, largest: 0, heads: [false; 128] };
    let frames = pieces(source.size, table)?;
    for (at, size) in &frames {
        let frame = source.bytes(*at, *size)?;
        if aac::size(frame, format) != Some(frame.len()) {
            return None;
        }
        sound.heads[usize::from(*frame.first()? >> 1)] = true;
        sound.largest = sound.largest.max(frame.len());
    }
    if frames.is_empty() {
        return None;
    }
    // Any frame may begin with filling. FFmpeg writes some once in a while.
    sound.heads[96..112].fill(true);
    // The healthy video may be quieter. The standard allows 768 bytes for a channel, but some frames are a bit larger.
    sound.largest = sound.largest.max(format.channels as usize * 1024);
    let mdhd = find(mdia, b"mdhd")?.inside;
    let scale = number(mdhd, if mdhd.first() == Some(&1) { 20 } else { 12 }).filter(|n| *n > 0)?;
    let stts = find(table, b"stts")?.inside;
    // The last frame may be shorter, so the step that comes most often counts.
    let (mut step, mut often, mut at) = (0, 0, 8);
    while let (Some(count), Some(ticks)) = (number(stts, at), number(stts, at + 4)) {
        if count > often {
            (step, often) = (ticks, count);
        }
        at += 8;
    }
    if step == 0 {
        return None;
    }
    let skip = skipped(track).unwrap_or(0);
    Some((Speech { description: stsd.whole.to_vec(), scale, step, skip }, sound))
}

/// Where the first edit of a track that shows something begins, in ticks of the track.
fn skipped(track: &[u8]) -> Option<u64> {
    let elst = find(find(track, b"edts")?.inside, b"elst")?.inside;
    let wide = elst.first() == Some(&1);
    let line = if wide { 20 } else { 12 };
    for i in 0..number(elst, 4)? as usize {
        let at = 8 + i.checked_mul(line)?;
        let from = if wide {
            u64::from(number(elst, at + 8)?) << 32 | u64::from(number(elst, at + 12)?)
        } else {
            match number(elst, at + 4)? {
                u32::MAX => u64::MAX,
                from => u64::from(from),
            }
        };
        // The highest number marks a pause.
        if from != u64::MAX {
            return Some(from);
        }
    }
    None
}

/// The time between two pictures, on average. Phones vary it a little.
fn usual_step(stts: &[u8]) -> Option<u32> {
    let (mut pictures, mut ticks) = (0u64, 0u64);
    let mut at = 8;
    while let (Some(count), Some(step)) = (number(stts, at), number(stts, at + 4)) {
        pictures = pictures.checked_add(u64::from(count))?;
        ticks = ticks.checked_add(u64::from(count) * u64::from(step))?;
        at += 8;
    }
    let step = ticks.checked_add(pictures / 2)?.checked_div(pictures)?;
    u32::try_from(step).ok().filter(|n| *n > 0)
}

/// Whether more than one in a hundred steps differs from the average by more than a tenth.
fn uneven(stts: &[u8], step: u32) -> bool {
    let (mut all, mut other) = (0u64, 0u64);
    let mut at = 8;
    while let (Some(count), Some(ticks)) = (number(stts, at), number(stts, at + 4)) {
        all += u64::from(count);
        if ticks.abs_diff(step) > step / 10 {
            other += u64::from(count);
        }
        at += 8;
    }
    other > all / 100
}

fn boxed(name: &[u8; 4], pieces: &[&[u8]]) -> Result<Vec<u8>, String> {
    let size = pieces.iter().fold(8, |n, p| n + p.len());
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(&small(size)?.to_be_bytes());
    out.extend_from_slice(name);
    for piece in pieces {
        out.extend_from_slice(piece);
    }
    Ok(out)
}

fn words(numbers: &[u32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(numbers.len() * 4);
    for n in numbers {
        out.extend_from_slice(&n.to_be_bytes());
    }
    out
}

fn small(n: usize) -> Result<u32, String> {
    u32::try_from(n).map_err(|_| "the recording is too long".to_string())
}

/// By how many pictures the film is late, so that no picture is shown before it is decoded, and the box `ctts`.
fn delays(shown: &[usize], step: u32) -> Result<(u32, Vec<u8>), String> {
    let late = shown.iter().enumerate().map(|(i, at)| i.saturating_sub(*at)).max().unwrap_or(0);
    let mut lines = vec![0, small(shown.len())?];
    for (i, at) in shown.iter().enumerate() {
        let ticks = small(at + late - i)?.checked_mul(step).ok_or("the recording is too long")?;
        lines.extend_from_slice(&[1, ticks]);
    }
    Ok((small(late)?, boxed(b"ctts", &[&words(&lines)])?))
}

/// Pieces of one track that lie in the new file without a gap.
struct Chunk {
    start: u64,
    count: u32,
}

/// The boxes `stsz`, `stsc` and `co64`, which say where each piece of a track lies.
fn places(sizes: &[usize], chunks: &[Chunk]) -> Result<Vec<u8>, String> {
    let mut table = Vec::with_capacity(sizes.len());
    for size in sizes {
        table.push(small(*size)?);
    }
    let (mut runs, mut starts, mut lines, mut last) = (Vec::new(), Vec::new(), 0, 0);
    for (i, chunk) in chunks.iter().enumerate() {
        if chunk.count != last {
            runs.extend_from_slice(&[small(i + 1)?, chunk.count, 1]);
            lines += 1;
            last = chunk.count;
        }
        starts.extend_from_slice(&chunk.start.to_be_bytes());
    }
    let mut out = boxed(b"stsc", &[&words(&[0, lines]), &words(&runs)])?;
    out.extend_from_slice(&boxed(b"stsz", &[&words(&[0, 0, small(sizes.len())?]), &words(&table)])?);
    out.extend_from_slice(&boxed(b"co64", &[&words(&[0, small(chunks.len())?]), &starts])?);
    Ok(out)
}

/// What sets the two tracks apart.
struct Track<'a> {
    id: u32,
    kind: &'a [u8; 4],
    name: &'a [u8],
    media_head: Vec<u8>,
    /// Loudness, then the matrix and the size.
    shape: Vec<u8>,
    scale: u32,
    /// In ticks, and in thousandths of a second.
    duration: u32,
    thousandths: u32,
    /// How many ticks at the start are not shown.
    skip: u32,
    table: Vec<u8>,
}

fn trak(track: &Track<'_>) -> Result<Vec<u8>, String> {
    let edits = if track.skip > 0 {
        boxed(b"edts", &[&boxed(b"elst", &[&words(&[0, 1, track.thousandths, track.skip, 0x10000])])?])?
    } else {
        Vec::new()
    };
    let dref = boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])?])?;
    let minf = boxed(b"minf", &[&track.media_head, &boxed(b"dinf", &[&dref])?, &boxed(b"stbl", &[&track.table])?])?;
    let mdia = boxed(
        b"mdia",
        &[
            // 0x55c4 is "und", an unknown language.
            &boxed(b"mdhd", &[&words(&[0, 0, 0, track.scale, track.duration, 0x55c40000])])?,
            &boxed(b"hdlr", &[&words(&[0, 0]), track.kind, &words(&[0, 0, 0]), track.name])?,
            &minf,
        ],
    )?;
    let tkhd = boxed(b"tkhd", &[&words(&[3, 0, 0, track.id, 0, track.thousandths, 0, 0, 0]), &track.shape])?;
    boxed(b"trak", &[&tkhd, &edits, &mdia])
}

/// The pictures of the new file.
pub struct Film<'a> {
    pub sizes: &'a [usize],
    pub keys: &'a [bool],
    /// The place of each picture when they are shown, if that is not the order in which they are stored.
    pub shown: Option<&'a [usize]>,
    /// Ticks from one picture to the next.
    pub step: u32,
    /// How many pictures at the start were left out, although their sound was not.
    pub left_out: usize,
}

/// What stands before the pictures and the sound in the new file. It has the same length for any size of those.
pub fn head(model: &Model, media: u64) -> Result<Vec<u8>, String> {
    let mut head = boxed(b"ftyp", &[b"isom", &words(&[0x200]), if model.camera.codec == Codec::H264 { b"isomiso2avc1mp41" } else { b"isomiso2iso6mp41" }])?;
    head.extend_from_slice(&words(&[1]));
    head.extend_from_slice(b"mdat");
    head.extend_from_slice(&(media + 16).to_be_bytes());
    Ok(head)
}

/// The index, which stands behind the pictures and the sound. They lie from `start` on without a gap.
/// `order` says of each piece whether it is sound.
pub fn index(model: &Model, film: &Film<'_>, sounds: &[usize], order: &[bool], start: u64) -> Result<Vec<u8>, String> {
    // Pieces of the same kind in a row make a chunk.
    let mut chunks: [Vec<Chunk>; 2] = [Vec::new(), Vec::new()];
    let mut sizes = [film.sizes.iter(), sounds.iter()];
    let mut at = start;
    let mut before = None;
    for sound in order {
        let kind = usize::from(*sound);
        if before != Some(kind) {
            chunks[kind].push(Chunk { start: at, count: 0 });
            before = Some(kind);
        }
        if let (Some(chunk), Some(size)) = (chunks[kind].last_mut(), sizes[kind].next()) {
            chunk.count += 1;
            at += *size as u64;
        }
    }

    let long = || "the recording is too long".to_string();
    let length = |count: usize, step: u32, scale: u32| -> Result<(u32, u32), String> {
        let ticks = u64::from(small(count)?) * u64::from(step);
        let thousandths = u64::try_from(u128::from(ticks) * 1000 / u128::from(scale)).map_err(|_| long())?;
        Ok((u32::try_from(ticks).map_err(|_| long())?, u32::try_from(thousandths).map_err(|_| long())?))
    };
    let unity = words(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000]);

    let count = small(film.sizes.len())?;
    let (duration, thousandths) = length(film.sizes.len(), film.step, model.scale)?;
    let mut marks = Vec::new();
    for (i, key) in film.keys.iter().enumerate() {
        if *key {
            marks.push(small(i + 1)?);
        }
    }
    let (late, ctts) = match film.shown {
        Some(shown) => delays(shown, film.step)?,
        None => (0, Vec::new()),
    };
    let mut table = model.description.clone();
    table.extend_from_slice(&boxed(b"stts", &[&words(&[0, 1, count, film.step])])?);
    table.extend_from_slice(&ctts);
    table.extend_from_slice(&boxed(b"stss", &[&words(&[0, small(marks.len())?]), &words(&marks)])?);
    table.extend_from_slice(&places(film.sizes, &chunks[0])?);
    let mut shape = words(&[0]);
    shape.extend_from_slice(&model.shape);
    let mut tracks = trak(&Track {
        id: 1,
        kind: b"vide",
        name: b"VideoHandler\0",
        media_head: boxed(b"vmhd", &[&words(&[1, 0, 0])])?,
        shape,
        scale: model.scale,
        duration,
        thousandths,
        // Starts the film with its first picture, and not with the wait before it.
        skip: late.checked_mul(film.step).ok_or_else(long)?,
        table,
    })?;

    let mut longest = thousandths;
    if let (Some(speech), false) = (&model.speech, sounds.is_empty()) {
        let (duration, thousandths) = length(sounds.len(), speech.step, speech.scale)?;
        // The sound of the pictures that were left out is not played.
        let without = film.left_out as u128 * u128::from(film.step) * u128::from(speech.scale) / u128::from(model.scale);
        let skip = u32::try_from(without + u128::from(speech.skip)).map_err(|_| long())?;
        let played = thousandths.saturating_sub(length(1, skip, speech.scale)?.1);
        if skip < duration && played > 0 {
            longest = longest.max(played);
            let mut table = speech.description.clone();
            table.extend_from_slice(&boxed(b"stts", &[&words(&[0, 1, small(sounds.len())?, speech.step])])?);
            table.extend_from_slice(&places(sounds, &chunks[1])?);
            // The first number is full loudness.
            let mut shape = words(&[0x01000000]);
            shape.extend_from_slice(&unity);
            shape.extend_from_slice(&words(&[0, 0]));
            tracks.extend_from_slice(&trak(&Track {
                id: 2,
                kind: b"soun",
                name: b"SoundHandler\0",
                media_head: boxed(b"smhd", &[&words(&[0, 0])])?,
                shape,
                scale: speech.scale,
                duration,
                thousandths: played,
                skip,
                table,
            })?);
        }
    }
    let mvhd = boxed(
        b"mvhd",
        &[
            &words(&[0, 0, 0, 1000, longest, 0x10000, 0x01000000, 0, 0]),
            &unity,
            &words(&[0, 0, 0, 0, 0, 0, 3]),
        ],
    )?;
    boxed(b"moov", &[&mvhd, &tracks])
}
