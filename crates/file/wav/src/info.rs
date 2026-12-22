//! What a WAV is, from its header alone: its rate and length, and the loops a sampler plays.

use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

use crate::{Layout, failing};

/// The most loops read: a file has one, or a few.
const LOOPS: usize = 1000;

/// A WAV by its header, without its samples.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub rate: u32,
    pub channels: u16,
    pub bits: u16,
    /// Frames (samples a channel). A file cut short has as many as are there.
    pub frames: u64,
    /// Those in its `smpl` chunk, in order. A sampler plays the first.
    pub loops: Vec<Loop>,
}

/// A loop in a `smpl` chunk, in frames from 0. As the file has it: it may lie past the samples.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Loop {
    pub start: u32,
    /// The last frame played, not the one after it.
    pub end: u32,
}

/// Reads only the header of the WAV at `path`: any number of channels, and PCM or float of any whole
/// number of bytes, 8-bit too, which [`crate::Reader`] doesn't read. The error names the file.
pub fn info(path: impl AsRef<Path>) -> io::Result<Info> {
    let path = path.as_ref();
    let fail = failing(path);
    let f = File::open(path)?;
    let Layout { format, channels, rate, bits, data: (_, len), others } = Layout::read(&f, &fail)?;
    if !matches!(format, 1 | 3) || bits == 0 || bits % 8 != 0 || channels == 0 {
        return Err(fail(format!("unsupported sample format ({format}, {bits} bits)")));
    }
    let frames = len / (u64::from(bits) / 8 * u64::from(channels));
    let loops = match others.iter().find(|(id, ..)| id == b"smpl") {
        Some(&(_, at, len)) => {
            let mut body = vec![0; len.min(36 + 24 * LOOPS as u64) as usize];
            f.read_exact_at(&mut body, at)?;
            loops(&body)
        }
        None => Vec::new(),
    };
    Ok(Info { rate, channels, bits, frames, loops })
}

/// The loops in a `smpl` chunk's body: nine words, the eighth how many there are, then six words each,
/// the third and fourth its ends. One that says it has more than it does has what's there.
fn loops(body: &[u8]) -> Vec<Loop> {
    let word = |b: &[u8], i: usize| u32::from_le_bytes(b[4 * i..4 * i + 4].try_into().unwrap());
    let Some((head, rest)) = body.split_at_checked(36) else { return Vec::new() };
    let said = word(head, 7) as usize;
    rest.as_chunks::<24>().0.iter().take(said).map(|l| Loop { start: word(l, 2), end: word(l, 3) }).collect()
}
