//! Works out in which order the pictures are shown. With B-frames, that is not the order in which they are stored.

use h264::{Counting, Sequence};

/// The place of each picture among all of them, when they are shown. `None` if they are shown as they are stored.
///
/// Fails if a picture does not say its place.
pub fn shown(parameters: &[u8], frames: &[&[u8]], keys: &[bool]) -> Result<Option<Vec<usize>>, String> {
    let odd = || "the order of its pictures cannot be read".to_string();
    let sequence = h264::sequence(parameters).ok_or_else(odd)?;
    let bits = match sequence.counting {
        Counting::Stored => return Ok(None),
        Counting::Places(bits) => bits,
        Counting::Other => return Err("the order of its pictures is stored in an unusual way".to_string()),
    };
    // A key picture starts a new count, so the number of the count comes before the place in it.
    let mut places = Vec::with_capacity(frames.len());
    let (mut count, mut previous) = (0usize, 0i64);
    for (i, (frame, key)) in frames.iter().zip(keys).enumerate() {
        let (low, needed) = place(frame, &sequence).ok_or_else(odd)?;
        let place = if *key {
            count += 1;
            i64::from(low)
        } else {
            nearest(previous, i64::from(low), 1i64 << bits)
        };
        // Only pictures that others need take part in the count.
        if needed {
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

fn place(frame: &[u8], sequence: &Sequence) -> Option<(u32, bool)> {
    let part = h264::first_part(frame)?;
    let low = h264::place(part, sequence)?;
    Some((low, part.first()? & 0x60 != 0))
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
