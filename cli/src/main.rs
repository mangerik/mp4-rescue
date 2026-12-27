//! Writes a new, playable MP4 from a recording that lost its index. The recording itself is only read.

mod mp4;
mod order;

use std::fs::{self, File};
use std::io::Write;

const USAGE: &str = "usage: mp4-rescue BROKEN.mp4 --reference HEALTHY.mp4 --output RESCUED.mp4

BROKEN     the recording that does not open. It is only read, never changed.
HEALTHY    a video that opens, from the same device or program with the same settings.
RESCUED    the new file. It must not exist yet.";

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

fn read(path: &str) -> Result<Vec<u8>, String> {
    fs::read(path).map_err(|e| format!("{path}: cannot be read: {e}"))
}

fn write(path: &str, pieces: &[&[u8]]) -> Result<(), String> {
    let lost = |e: std::io::Error| format!("{path}: cannot be written: {e}");
    // Fails if the file exists, so nothing is ever overwritten.
    let mut file = File::create_new(path).map_err(lost)?;
    for piece in pieces {
        if let Err(e) = file.write_all(piece) {
            // This run made the file, and half of it is of no use.
            let _ = fs::remove_file(path);
            return Err(lost(e));
        }
    }
    Ok(())
}

fn rescue(request: &Request) -> Result<String, String> {
    let reference = read(&request.reference)?;
    let model = mp4::model(&reference).map_err(|e| format!("{}: {e}", request.reference))?;
    let broken = read(&request.broken)?;
    let about_broken = |e: &str| format!("{}: {e}", request.broken);
    if mp4::has_index(&broken) {
        return Err(about_broken("still has its index (moov), so this program cannot help"));
    }
    let scan::Found { pictures: found, sounds } = scan::scan(&broken, mp4::media_start(&broken), &model.camera);
    // Nothing before the first key picture can be decoded.
    let skipped = found.iter().take_while(|f| !f.key).count();
    let frames = &found[skipped..];
    if frames.is_empty() {
        return Err(about_broken("no pictures were found that look like those of the healthy video"));
    }
    let sizes: Vec<usize> = frames.iter().map(|f| f.size).collect();
    let keys: Vec<bool> = frames.iter().map(|f| f.key).collect();
    let mut pictures: Vec<&[u8]> = Vec::with_capacity(frames.len());
    for frame in frames {
        pictures.push(scan::bytes(&broken, *frame).ok_or("a picture lies outside the recording")?);
    }
    let shown = match order::shown(&model.sets, &pictures) {
        Ok(shown) => shown,
        // Without B-frames in the healthy video, it is likely that there are none here either.
        Err(_) if !model.reordered => None,
        Err(e) => return Err(about_broken(&e)),
    };
    let mut step = model.step;
    if let (true, Some(speech)) = (model.uneven, &model.speech) {
        // The sound always runs at the same speed, so it tells how long the pictures took. A short one is too rough.
        let ticks = sounds.len() as u128 * u128::from(speech.step);
        if ticks >= u128::from(speech.scale) * 10 {
            let all = ticks * u128::from(model.scale) / u128::from(speech.scale);
            step = u32::try_from(all / found.len() as u128).ok().filter(|s| *s > 0).unwrap_or(step);
        }
    }
    let film = mp4::Film { sizes: &sizes, keys: &keys, shown: shown.as_deref(), step, left_out: skipped };
    // Pictures and sound stay in the order in which they were recorded.
    let mut media: Vec<&[u8]> = Vec::with_capacity(frames.len() + sounds.len());
    let mut kinds = Vec::with_capacity(frames.len() + sounds.len());
    let mut waiting = frames.iter().zip(&pictures).peekable();
    for sound in &sounds {
        while let Some((_, picture)) = waiting.next_if(|(frame, _)| frame.start < sound.start) {
            media.push(*picture);
            kinds.push(false);
        }
        media.push(scan::bytes(&broken, *sound).ok_or("a sound lies outside the recording")?);
        kinds.push(true);
    }
    for (_, picture) in waiting {
        media.push(*picture);
        kinds.push(false);
    }
    let lengths: Vec<usize> = sounds.iter().map(|s| s.size).collect();
    let (head, index) = mp4::wrap(&model, &film, &lengths, &kinds)?;
    let mut pieces: Vec<&[u8]> = Vec::with_capacity(media.len() + 2);
    pieces.push(&head);
    pieces.extend_from_slice(&media);
    pieces.push(&index);
    write(&request.output, &pieces)?;

    let tenths = frames.len() as u64 * u64::from(step) * 10 / u64::from(model.scale);
    let mut report = format!(
        "rescued {} pictures, about {}.{} seconds, into {}",
        frames.len(),
        tenths / 10,
        tenths % 10,
        request.output
    );
    if skipped > 0 {
        report.push_str(&format!("\nleft out {skipped} pictures before the first key picture"));
    }
    match &model.speech {
        Some(speech) if !sounds.is_empty() => {
            let tenths = sounds.len() as u64 * u64::from(speech.step) * 10 / u64::from(speech.scale);
            report.push_str(&format!("\nrescued about {}.{} seconds of sound", tenths / 10, tenths % 10));
        }
        Some(_) => report.push_str("\nno sound was found"),
        None if model.sounds => report.push_str("\nthe sound is in a format that is not supported yet, so it is left out"),
        None => {}
    }
    Ok(report)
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
