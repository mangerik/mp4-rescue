//! The few boxes of an MP4 file that a rescue needs. See ISO/IEC 14496-12.

use scan::Camera;

/// What the rescued file takes from the healthy one.
pub struct Model {
    /// The whole box `stsd`, which says how to decode.
    pub description: Vec<u8>,
    /// The size of the picture and how it is turned: 36 bytes of matrix, then width and height.
    pub shape: Vec<u8>,
    /// Ticks in a second.
    pub scale: u32,
    /// Ticks from one picture to the next.
    pub step: u32,
    pub camera: Camera,
    /// The first sequence parameter set, which says how the pictures are counted.
    pub parameters: Vec<u8>,
    /// Its pictures are not stored in the order in which they are shown.
    pub reordered: bool,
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

pub fn has_index(data: &[u8]) -> bool {
    find(data, b"moov").is_some()
}

/// Where the pictures and the sound begin. Without the box `mdat` the whole file is searched.
pub fn media_start(data: &[u8]) -> usize {
    find(data, b"mdat").map_or(0, |p| p.start)
}

pub fn model(data: &[u8]) -> Result<Model, String> {
    const ODD: &str = "is not a healthy MP4 video";
    let moov = find(data, b"moov").ok_or(ODD)?;
    for track in parts(moov.inside).into_iter().filter(|p| p.name == *b"trak") {
        let Some(mdia) = find(track.inside, b"mdia") else { continue };
        let Some(hdlr) = find(mdia.inside, b"hdlr") else { continue };
        if hdlr.inside.get(8..12) != Some(b"vide".as_slice()) {
            continue;
        }
        let table = find(mdia.inside, b"minf").and_then(|m| find(m.inside, b"stbl")).ok_or(ODD)?.inside;
        let reordered = find(table, b"ctts").is_some();
        let stsd = find(table, b"stsd").ok_or(ODD)?;
        let entry = stsd.inside.get(8..).and_then(|d| part(d, 0)).ok_or(ODD)?;
        if entry.name != *b"avc1" {
            return Err("is not in H.264 (avc1), the only kind that is supported yet".to_string());
        }
        let avcc = entry.inside.get(78..).and_then(|d| find(d, b"avcC")).ok_or(ODD)?;
        if avcc.inside.get(4).map(|b| b & 3) != Some(3) {
            return Err("stores the lengths of its units in an unusual way, which is not supported yet".to_string());
        }
        let sets = avcc.inside;
        if reordered && sets.get(5).map(|b| b & 31) != Some(1) {
            return Err("has several parameter sets for B-frames, which is not supported yet".to_string());
        }
        let length = usize::from(*sets.get(6).ok_or(ODD)?) * 256 + usize::from(*sets.get(7).ok_or(ODD)?);
        let parameters = sets.get(8..8 + length).ok_or(ODD)?.to_vec();
        let tkhd = find(track.inside, b"tkhd").ok_or(ODD)?.inside;
        let at = if tkhd.first() == Some(&1) { 52 } else { 40 };
        let shape = tkhd.get(at..at + 44).ok_or(ODD)?.to_vec();
        let mdhd = find(mdia.inside, b"mdhd").ok_or(ODD)?.inside;
        let at = if mdhd.first() == Some(&1) { 20 } else { 12 };
        let scale = number(mdhd, at).filter(|n| *n > 0).ok_or(ODD)?;
        let step = usual_step(find(table, b"stts").ok_or(ODD)?.inside).ok_or(ODD)?;
        return Ok(Model { description: stsd.whole.to_vec(), shape, scale, step, camera: camera(data, table).ok_or(ODD)?, parameters, reordered });
    }
    Err("has no video track".to_string())
}

/// Looks at every unit of the healthy video. None if its tables do not fit together.
fn camera(data: &[u8], table: &[u8]) -> Option<Camera> {
    let sizes = find(table, b"stsz")?.inside;
    let runs = find(table, b"stsc")?.inside;
    let (chunks, wide) = match find(table, b"stco") {
        Some(t) => (t.inside, false),
        None => (find(table, b"co64")?.inside, true),
    };
    let count = number(sizes, 8)?;
    let mut camera = Camera { largest: 0, largest_other: 0, heads: [false; 256], openings: [0; 256], parts: false };
    // `run` is the line of `stsc` that says how many pictures lie in the chunk.
    let (mut picture, mut chunk, mut run) = (0u32, 0u32, 0usize);
    while picture < count {
        while number(runs, 8 + (run + 1) * 12).is_some_and(|first| first <= chunk + 1) {
            run += 1;
        }
        let mut at = if wide {
            let line = 8 + chunk as usize * 8;
            (number(chunks, line)? as usize) << 32 | number(chunks, line + 4)? as usize
        } else {
            number(chunks, 8 + chunk as usize * 4)? as usize
        };
        for _ in 0..number(runs, 8 + run * 12 + 4)? {
            if picture == count {
                break;
            }
            let size = match number(sizes, 4)? {
                0 => number(sizes, 12 + picture as usize * 4)?,
                same => same,
            } as usize;
            let whole = data.get(at..at.checked_add(size)?)?;
            let mut inside = 0;
            while let Some(length) = number(whole, inside) {
                let head = *whole.get(inside + 4)?;
                camera.heads[head as usize] = true;
                if matches!(head & 31, 1 | 5) {
                    camera.largest = camera.largest.max(length as usize);
                    let second = *whole.get(inside + 5)?;
                    if second >= 128 {
                        camera.openings[scan::opening(second) as usize] |= scan::group(head);
                    } else {
                        camera.parts = true;
                    }
                } else {
                    camera.largest_other = camera.largest_other.max(length as usize);
                }
                inside += 4 + length as usize;
            }
            at += size;
            picture += 1;
        }
        chunk += 1;
    }
    // The healthy video may show something plain, whose pictures are small.
    camera.largest = camera.largest.saturating_mul(16).max(1 << 20);
    camera.largest_other = camera.largest_other.saturating_mul(4).max(1024);
    Some(camera)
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

/// What stands before and after the pictures in the new file. They lie between the two without a gap.
/// `shown` is the place of each picture when they are shown, if that is not the order in which they are stored.
pub fn wrap(model: &Model, sizes: &[usize], keys: &[bool], shown: Option<&[usize]>) -> Result<(Vec<u8>, Vec<u8>), String> {
    let mut head = boxed(b"ftyp", &[b"isom", &words(&[0x200]), b"isomiso2avc1mp41"])?;
    let media = sizes.iter().fold(0usize, |n, s| n + s);
    head.extend_from_slice(&words(&[1]));
    head.extend_from_slice(b"mdat");
    head.extend_from_slice(&(media as u64 + 16).to_be_bytes());

    let count = small(sizes.len())?;
    let ticks = u64::from(count) * u64::from(model.step);
    let long = || "the recording is too long".to_string();
    let duration = u32::try_from(ticks).map_err(|_| long())?;
    let thousandths = u32::try_from(ticks * 1000 / u64::from(model.scale)).map_err(|_| long())?;
    let unity = words(&[0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x40000000]);

    let mut table = Vec::with_capacity(sizes.len());
    for size in sizes {
        table.push(small(*size)?);
    }
    let mut marks = Vec::new();
    for (i, key) in keys.iter().enumerate() {
        if *key {
            marks.push(small(i + 1)?);
        }
    }
    let start = head.len() as u64;
    let (late, ctts) = match shown {
        Some(shown) => delays(shown, model.step)?,
        None => (0, Vec::new()),
    };
    // Starts the film with its first picture, and not with the wait before it.
    let edits = if late > 0 {
        let from = late.checked_mul(model.step).ok_or_else(long)?;
        boxed(b"edts", &[&boxed(b"elst", &[&words(&[0, 1, thousandths, from, 0x10000])])?])?
    } else {
        Vec::new()
    };
    let stbl = boxed(
        b"stbl",
        &[
            &model.description,
            &boxed(b"stts", &[&words(&[0, 1, count, model.step])])?,
            &ctts,
            &boxed(b"stss", &[&words(&[0, small(marks.len())?]), &words(&marks)])?,
            &boxed(b"stsc", &[&words(&[0, 1, 1, count, 1])])?,
            &boxed(b"stsz", &[&words(&[0, 0, count]), &words(&table)])?,
            &boxed(b"co64", &[&words(&[0, 1]), &start.to_be_bytes()])?,
        ],
    )?;
    let dref = boxed(b"dref", &[&words(&[0, 1]), &boxed(b"url ", &[&words(&[1])])?])?;
    let minf = boxed(
        b"minf",
        &[&boxed(b"vmhd", &[&words(&[1, 0, 0])])?, &boxed(b"dinf", &[&dref])?, &stbl],
    )?;
    let mdia = boxed(
        b"mdia",
        &[
            // 0x55c4 is "und", an unknown language.
            &boxed(b"mdhd", &[&words(&[0, 0, 0, model.scale, duration, 0x55c40000])])?,
            &boxed(b"hdlr", &[&words(&[0, 0]), b"vide", &words(&[0, 0, 0]), b"VideoHandler\0"])?,
            &minf,
        ],
    )?;
    let tkhd = boxed(b"tkhd", &[&words(&[3, 0, 0, 1, 0, thousandths, 0, 0, 0, 0]), &model.shape])?;
    let trak = boxed(b"trak", &[&tkhd, &edits, &mdia])?;
    let mvhd = boxed(
        b"mvhd",
        &[
            &words(&[0, 0, 0, 1000, thousandths, 0x10000, 0x01000000, 0, 0]),
            &unity,
            &words(&[0, 0, 0, 0, 0, 0, 2]),
        ],
    )?;
    Ok((head, boxed(b"moov", &[&mvhd, &trak])?))
}
