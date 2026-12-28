//! Writes a new, playable MP4 from a recording that lost its index. The recording itself is only read.

mod mp4;
mod order;
mod source;

use source::Source;
use std::fs::{self, File};
use std::io::{BufWriter, Seek, SeekFrom, Write};

const USAGE: &str = "usage: mp4-rescue BROKEN.mp4 --reference HEALTHY.mp4 --output RESCUED.mp4

BROKEN     the recording that does not open. It is only read, never changed.
HEALTHY    a video that opens, from the same device or program with the same settings.
RESCUED    the new file. It must not exist yet.";

/// The size of the pictures and how they are turned come from the healthy video. The program cannot tell when they are wrong.
const ADVICE: &str = "If the pictures look garbled or lie on their side, try another healthy video: one with the same picture size,
recorded with the device held the same way, upright or sideways.";

struct Request {
    broken: String,
    reference: String,
    output: String,
}

fn request() -> Result<Request, String> {
    let (mut broken, mut reference, mut output) = (None, None, None);
    let mut words = std::env::args().skip(1);
    while let Some(word) = words.next() {
        let place = match word.as_str() {
            "--reference" | "-r" => &mut reference,
            "--output" | "-o" => &mut output,
            other => {
                if other.starts_with('-') || broken.is_some() {
                    return Err(USAGE.to_string());
                }
                broken = Some(word);
                continue;
            }
        };
        if place.is_some() {
            return Err(USAGE.to_string());
        }
        *place = words.next();
    }
    match (broken, reference, output) {
        (Some(broken), Some(reference), Some(output)) => Ok(Request { broken, reference, output }),
        _ => Err(USAGE.to_string()),
    }
}

/// What was found in the recording. The pieces themselves are already in the new file.
#[derive(Default)]
struct Rescued {
    sizes: Vec<usize>,
    keys: Vec<bool>,
    places: Vec<Option<h265::Place>>,
    sounds: Vec<usize>,
    /// Of each piece, in the order in which they were recorded, whether it is sound.
    order: Vec<bool>,
    /// How many bytes they have together.
    bytes: u64,
    /// How many pictures come before the first key picture. Nothing there can be decoded.
    skipped: usize,
}

/// How much of the recording is held in memory, unless its pictures are very large.
const WINDOW: usize = 64 << 20;

/// Searches the recording from `start` on, piece by piece, and copies everything it finds to `out`.
fn copy(broken: &mut Source, start: u64, camera: &scan::Camera, reader: Option<&order::Reader>, out: &mut impl Write) -> Result<Rescued, Trouble> {
    let mut rescued = Rescued::default();
    // The scanner leaves the last four of the largest pictures to the next search.
    let mut window = WINDOW.max(camera.largest.saturating_mul(8));
    // The bytes of the recording from `at` on.
    let mut data = Vec::new();
    let (mut at, mut known) = (start, true);
    loop {
        let more = window.saturating_sub(data.len());
        broken.append(at + data.len() as u64, more, &mut data).map_err(Trouble::Broken)?;
        let last = data.len() < window;
        let found = scan::scan(&data, 0, known, last, camera);
        let mut put = |piece: scan::Frame| -> Result<&[u8], Trouble> {
            let bytes = scan::bytes(&data, piece).ok_or_else(|| Trouble::Broken("a piece lies outside".to_string()))?;
            out.write_all(bytes).map_err(Trouble::Output)?;
            rescued.bytes += bytes.len() as u64;
            Ok(bytes)
        };
        let mut sounds = found.sounds.iter().peekable();
        for picture in &found.pictures {
            while let Some(sound) = sounds.next_if(|sound| sound.start < picture.start) {
                put(*sound)?;
                rescued.sounds.push(sound.size);
                rescued.order.push(true);
            }
            if rescued.sizes.is_empty() && !picture.key {
                rescued.skipped += 1;
                continue;
            }
            let bytes = put(*picture)?;
            rescued.places.push(reader.and_then(|reader| order::place(bytes, reader)));
            rescued.sizes.push(picture.size);
            rescued.keys.push(picture.key);
            rescued.order.push(false);
        }
        for sound in sounds {
            put(*sound)?;
            rescued.sounds.push(sound.size);
            rescued.order.push(true);
        }
        if last {
            return Ok(rescued);
        }
        if found.end == 0 {
            // One picture fills all of it.
            window = window.saturating_mul(2);
        }
        at += found.end as u64;
        known = found.known;
        data.drain(..found.end);
    }
}

/// What can go wrong once the new file has been begun, and which file it is about.
enum Trouble {
    Broken(String),
    Output(std::io::Error),
    Other(String),
}

/// Writes the whole new file. Returns what is to be told about it.
fn fill(file: &File, model: &mp4::Model, broken: &mut Source, start: u64, output: &str) -> Result<String, Trouble> {
    let mut out = BufWriter::with_capacity(1 << 20, file);
    let head = mp4::head(model, 0).map_err(Trouble::Other)?;
    out.write_all(&head).map_err(Trouble::Output)?;
    let reader = order::reader(&model.sets);
    let rescued = copy(broken, start, &model.camera, reader.as_ref().ok(), &mut out)?;
    let (pictures, sounds) = (rescued.sizes.len(), rescued.sounds.len());
    if pictures == 0 {
        return Err(Trouble::Broken("no pictures were found that look like those of the healthy video".to_string()));
    }
    let shown = match reader.and_then(|reader| order::shown(&reader, &rescued.places)) {
        Ok(shown) => shown,
        // Without B-frames in the healthy video, it is likely that there are none here either.
        Err(_) if !model.reordered => None,
        Err(e) => return Err(Trouble::Broken(e)),
    };
    let mut step = model.step;
    if let (true, Some(speech)) = (model.uneven, &model.speech) {
        // The sound always runs at the same speed, so it tells how long the pictures took. A short one is too rough.
        let ticks = sounds as u128 * u128::from(speech.step);
        if ticks >= u128::from(speech.scale) * 10 {
            let all = ticks * u128::from(model.scale) / u128::from(speech.scale);
            step = u32::try_from(all / (pictures + rescued.skipped) as u128).ok().filter(|s| *s > 0).unwrap_or(step);
        }
    }
    let film = mp4::Film { sizes: &rescued.sizes, keys: &rescued.keys, shown: shown.as_deref(), step, left_out: rescued.skipped };
    let index = mp4::index(model, &film, &rescued.sounds, &rescued.order, head.len() as u64).map_err(Trouble::Other)?;
    out.write_all(&index).map_err(Trouble::Output)?;
    // Only now is it known how much lies between the two.
    out.seek(SeekFrom::Start(0)).map_err(Trouble::Output)?;
    out.write_all(&mp4::head(model, rescued.bytes).map_err(Trouble::Other)?).map_err(Trouble::Output)?;
    out.flush().map_err(Trouble::Output)?;

    let seconds = |count: usize, step: u32, scale: u32| {
        let tenths = count as u64 * u64::from(step) * 10 / u64::from(scale);
        format!("{}.{} seconds", tenths / 10, tenths % 10)
    };
    let mut report = format!("rescued {pictures} pictures, about {}, into {output}", seconds(pictures, step, model.scale));
    if rescued.skipped > 0 {
        report.push_str(&format!("\nleft out {} pictures before the first key picture", rescued.skipped));
    }
    match &model.speech {
        Some(speech) if sounds > 0 => {
            report.push_str(&format!("\nrescued about {} of sound", seconds(sounds, speech.step, speech.scale)));
        }
        Some(_) => report.push_str("\nno sound was found"),
        None if model.sounds => report.push_str("\nthe sound is in a format that is not supported yet, so it is left out"),
        None => {}
    }
    report.push_str("\n\n");
    report.push_str(ADVICE);
    Ok(report)
}

fn rescue(request: &Request) -> Result<String, String> {
    let mut reference = Source::open(&request.reference)?;
    let model = mp4::model(&mut reference).map_err(|e| format!("{}: {e}", request.reference))?;
    let mut broken = Source::open(&request.broken)?;
    let Some(start) = mp4::media_start(&mut broken) else {
        return Err(format!("{}: still has its index (moov), so this program cannot help", request.broken));
    };
    let lost = |e: std::io::Error| format!("{}: cannot be written: {e}", request.output);
    // Fails if the file exists, so nothing is ever overwritten.
    let file = File::create_new(&request.output).map_err(lost)?;
    fill(&file, &model, &mut broken, start, &request.output).map_err(|trouble| {
        // This run made the file, and half of it is of no use.
        let _ = fs::remove_file(&request.output);
        match trouble {
            Trouble::Broken(e) => format!("{}: {e}", request.broken),
            Trouble::Output(e) => lost(e),
            Trouble::Other(e) => e,
        }
    })
}

fn main() {
    let result = request().and_then(|r| rescue(&r));
    match result {
        Ok(report) => println!("{report}"),
        Err(problem) => {
            eprintln!("{problem}");
            std::process::exit(1);
        }
    }
}
