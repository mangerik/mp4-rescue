//! Works out in which order the pictures are shown. With B-frames, that is not the order in which they are stored.

use crate::mp4::Sets;
use h264::Counting;

/// How to read the place of a picture.
enum Reader {
    H264(h264::Sequence),
    H265(h265::Sequence),
}

/// The place of each picture among all of them, when they are shown. `None` if they are shown as they are stored.
///
/// Fails if a picture does not say its place.
pub fn shown(sets: &Sets, frames: &[&[u8]]) -> Result<Option<Vec<usize>>, String> {
    let odd = || "the order of its pictures cannot be read".to_string();
    let (reader, bits) = match sets {
        Sets::H264 { sequence } => {
            let sequence = h264::sequence(sequence).ok_or_else(odd)?;
            match sequence.counting {
                Counting::Stored => return Ok(None),
                Counting::Places(bits) => (Reader::H264(sequence), bits),
                Counting::Other => return Err("the order of its pictures is stored in an unusual way".to_string()),
            }
        }
        Sets::H265 { sequence, picture } => {
            let sequence = h265::sequence(sequence, picture).ok_or_else(odd)?;
            (Reader::H265(sequence), sequence.place_bits)
        }
    };
    // Most key pictures start a new count, so the number of the count comes before the place in it.
    let mut places = Vec::with_capacity(frames.len());
    let (mut count, mut previous) = (0usize, 0i64);
    for (i, frame) in frames.iter().enumerate() {
        let found = place(frame, &reader).ok_or_else(odd)?;
        let low = i64::from(found.low);
        let place = if found.restarts {
            count += 1;
            low
        } else {
            nearest(previous, low, 1i64 << bits)
        };
        // Only pictures that others need take part in the count.
        if found.counts {
            previous = place;
        }
        places.push((count, place, i));
    }
    places.sort();
    if places.iter().enumerate().all(|(at, p)| at == p.2) {
        return Ok(None);
    }
    let mut shown = vec![0; frames.len()];
    for (at, p) in places.iter().enumerate() {
        shown[p.2] = at;
    }
    Ok(Some(shown))
}

fn place(frame: &[u8], reader: &Reader) -> Option<h265::Place> {
    match reader {
        Reader::H264(sequence) => {
            let part = h264::first_part(frame)?;
            let low = h264::place(part, sequence)?;
            let head = *part.first()?;
            Some(h265::Place { low, restarts: head & 31 == 5, counts: head & 0x60 != 0 })
        }
        Reader::H265(sequence) => h265::place(h265::first_part(frame)?, sequence),
    }
}

/// The number with these low bits that is nearest to the previous one. The low bits start again after `round`.
fn nearest(previous: i64, low: i64, round: i64) -> i64 {
    let before = previous.rem_euclid(round);
    let base = previous - before;
    if low < before && before - low >= round / 2 {
        base + round + low
    } else if low > before && low - before > round / 2 {
        base - round + low
    } else {
        base + low
    }
}
