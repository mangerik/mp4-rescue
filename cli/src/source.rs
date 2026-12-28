//! Reads a file piece by piece, so that it may be larger than the memory.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};

/// How much is read at once.
const PIECE: usize = 1 << 20;

pub struct Source {
    file: File,
    pub size: u64,
    /// Bytes of the file from `start` on.
    held: Vec<u8>,
    start: u64,
}

impl Source {
    pub fn open(path: &str) -> Result<Source, String> {
        let lost = |e: std::io::Error| format!("{path}: cannot be read: {e}");
        let mut file = File::open(path).map_err(lost)?;
        let size = file.seek(SeekFrom::End(0)).map_err(lost)?;
        Ok(Source { file, size, held: Vec::new(), start: 0 })
    }

    /// Adds up to `count` bytes from `at` on to `to`. Fewer only at the end of the file.
    pub fn append(&mut self, at: u64, count: usize, to: &mut Vec<u8>) -> Result<(), String> {
        let lost = |e: std::io::Error| format!("cannot be read: {e}");
        // With some room to spare, or the vector would double when it looks for the end of the file.
        let room = (self.size.saturating_sub(at)).min(count as u64) as usize + 4096;
        to.reserve_exact(room);
        self.file.seek(SeekFrom::Start(at)).map_err(lost)?;
        (&mut self.file).take(count as u64).read_to_end(to).map_err(lost)?;
        Ok(())
    }

    /// These bytes of the file. None if they are not all there.
    pub fn bytes(&mut self, at: u64, count: usize) -> Option<&[u8]> {
        let end = at.checked_add(count as u64).filter(|end| *end <= self.size)?;
        if at < self.start || end > self.start + self.held.len() as u64 {
            let mut held = std::mem::take(&mut self.held);
            held.clear();
            self.append(at, count.max(PIECE), &mut held).ok()?;
            self.held = held;
            self.start = at;
        }
        let from = (at - self.start) as usize;
        self.held.get(from..from + count)
    }
}
