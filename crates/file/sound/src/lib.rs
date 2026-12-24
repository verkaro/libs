//! A sound file, for a tool that makes one from another (Tape's render, futz's stages): WAV or
//! FLAC opened in one call, its samples read as `f64` a block at a time, with what's to be kept of
//! it; and a WAV written back a block at a time, `bext` first. From Tape's `tape-stem`, 2026-12-24
//! (the family's `SURVEY-effects-2026-12-17.md`, step 2), where it was written 2026-11-01.
//!
//! What's kept is the policy here: a `bext` is read apart, to be tagged and written back, every
//! other chunk is kept as it was and in its order, and those that describe the samples, or are
//! padding, are let go ([`DROPPED`]). `file-wav` and `file-flac` do the reading and writing.
//!
//! Which rates a tool takes is its own to say, and so is its name, for the words of a refusal:
//!
//! ```no_run
//! let tape = file_sound::Reads { who: "Tape", rates: &[44_100, 48_000] };
//! let (head, mut sound) = tape.open("dx_take3.wav")?;
//! let mut block = vec![vec![]; head.channels];
//! while sound.read(file_sound::BLOCK, &mut block)? > 0 {
//!     // …
//!     block.iter_mut().for_each(Vec::clear);
//! }
//! # Ok::<(), std::io::Error>(())
//! ```
//!
//! Every error names the file.

use file_wav::{Bext, Chunk, Format, Writer};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};

#[cfg(test)]
mod tests;

/// Chunks not carried over: they describe the samples as they were, or are padding.
pub const DROPPED: [&[u8; 4]; 5] = [b"PEAK", b"levl", b"JUNK", b"junk", b"PAD "];

/// Frames a block, for reading and writing a sound a block at a time.
pub const BLOCK: usize = 1 << 16;

/// What a sound is, from its header: everything but its samples.
#[derive(Clone, Debug)]
pub struct Head {
    pub path: PathBuf,
    pub rate: u32,
    pub channels: usize,
    /// Its `bext`, or an empty one if it had none.
    pub bext: Bext,
    /// Whether it came with a `bext`.
    pub had_bext: bool,
    /// Every other chunk worth keeping, in its order.
    pub chunks: Vec<Chunk>,
    /// What it was: "WAV 24-bit", "FLAC 16-bit", "WAV 32-bit float".
    pub what: String,
}

/// A sound's samples, read a block at a time, as `f64` exactly as stored: a long one needs no
/// more memory than a block.
pub struct Source {
    inner: Inner,
    path: PathBuf,
    at: u64,
}

enum Inner {
    Wav(file_wav::Reader),
    Flac(file_flac::Frames),
}

/// Where a FLAC's frames start, for reading it again from part way ([`Reads::open_at`]).
pub type Mark = file_flac::Mark;

/// What a tool reads: the rates it takes, any at all if none is listed, and its name, for the
/// words of a refusal ("22050 Hz, which Tape doesn't read").
#[derive(Clone, Copy, Debug)]
pub struct Reads<'a> {
    pub who: &'a str,
    pub rates: &'a [u32],
}

impl Reads<'_> {
    /// Opens a sound: its header read and checked, its samples ready to be read from the start.
    pub fn open(&self, path: impl AsRef<Path>) -> io::Result<(Head, Source)> {
        let path = path.as_ref();
        let name = path.display();
        let named = |e: io::Error| io::Error::new(e.kind(), format!("{name}: {e}"));
        let refused = |why: String| io::Error::new(io::ErrorKind::Unsupported, format!("{name}: {why}"));
        let (inner, rate, channels, bext, chunks, what) = if file_flac::is_flac(path).map_err(named)? {
            let info = file_flac::info(path).map_err(|e| not_flac(path, e))?;
            if info.bits > 24 {
                let (bits, who) = (info.bits, self.who);
                return Err(refused(format!("{bits}-bit FLAC, which {who} can't read (24 bits at most)")));
            }
            let f = file_flac::Frames::open(path).map_err(|e| not_flac(path, e))?;
            (
                Inner::Flac(f),
                info.rate,
                info.channels as usize,
                None,
                vec![],
                format!("FLAC {}-bit", info.bits),
            )
        } else {
            let r = file_wav::Reader::open_any(path)?;
            let what = format!("WAV {}-bit{}", r.bits(), if r.is_float() { " float" } else { "" });
            let mut bext = None;
            let mut kept = vec![];
            for c in r.chunks().map_err(named)? {
                if &c.id == b"bext" {
                    bext = Some(Bext::parse(&c.body));
                } else if !DROPPED.contains(&&c.id) {
                    kept.push(c);
                }
            }
            let (rate, channels) = (r.rate(), r.channels() as usize);
            (Inner::Wav(r), rate, channels, bext, kept, what)
        };
        if !self.rates.is_empty() && !self.rates.contains(&rate) {
            let (who, takes) = (self.who, khz(self.rates));
            return Err(refused(format!("{rate} Hz, which {who} doesn't read ({takes})")));
        }
        if channels == 0 {
            return Err(refused("no channels".into()));
        }
        let head = Head {
            path: path.to_path_buf(),
            rate,
            channels,
            had_bext: bext.is_some(),
            bext: bext.unwrap_or_default(),
            chunks,
            what,
        };
        Ok((head, Source { inner, path: path.to_path_buf(), at: 0 }))
    }

    /// The same sound opened again at `frame`: a WAV read from there; a FLAC from the last of
    /// `marks` at or before it (from an earlier reading), decoded on to it. Past the end, there's
    /// nothing more to read.
    pub fn open_at(&self, head: &Head, frame: u64, marks: &[Mark]) -> io::Result<Source> {
        let mut s = self.open(&head.path)?.1;
        let Inner::Flac(f) = &mut s.inner else {
            s.at = frame;
            return Ok(s);
        };
        if let Some(m) = marks.iter().rev().find(|m| m.frame <= frame) {
            *f = file_flac::Frames::open_at(&head.path, *m).map_err(|e| not_flac(&head.path, e))?;
        }
        s.at = f.at();
        // On to `frame`, read and let go a block at a time.
        let mut skip = vec![vec![]; head.channels];
        while s.at < frame {
            skip.iter_mut().for_each(Vec::clear);
            if s.read(((frame - s.at) as usize).min(BLOCK), &mut skip)? == 0 {
                break;
            }
        }
        Ok(s)
    }
}

impl Source {
    /// Up to `n` frames, appended to `outs` (one a channel). Returns how many: fewer than `n`
    /// only at the end.
    pub fn read(&mut self, n: usize, outs: &mut [Vec<f64>]) -> io::Result<usize> {
        let path = &self.path;
        let got = match &mut self.inner {
            Inner::Wav(r) => r
                .read_f64_at(self.at, n, outs)
                .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?,
            Inner::Flac(f) => f.read(n, outs).map_err(|e| not_flac(path, e))?,
        };
        self.at += got as u64;
        Ok(got)
    }

    /// The next frame [`Source::read`] reads.
    pub fn at(&self) -> u64 {
        self.at
    }

    /// Where each FLAC frame read so far starts (none for a WAV, which reads from anywhere).
    pub fn marks(&self) -> &[Mark] {
        match &self.inner {
            Inner::Wav(_) => &[],
            Inner::Flac(f) => f.marks(),
        }
    }
}

/// `claxon`'s error as the system's, the file named.
fn not_flac(path: &Path, e: claxon::Error) -> io::Error {
    let kind = match &e {
        claxon::Error::IoError(e) => e.kind(),
        _ => io::ErrorKind::InvalidData,
    };
    io::Error::new(kind, format!("{}: not read as FLAC ({e})", path.display()))
}

/// Rates as they're said: `44.1, 48 or 96 kHz`.
fn khz(rates: &[u32]) -> String {
    let said: Vec<String> = rates.iter().map(|&r| (r as f64 / 1000.0).to_string()).collect();
    match said.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} or {last} kHz", rest.join(", ")),
        _ => format!("{} kHz", said.concat()),
    }
}

/// A WAV being written a block at a time: `bext` first and then the other chunks, then the
/// samples, interleaved from a slice a channel.
pub struct Out {
    w: Writer,
    buf: Vec<f64>,
}

impl Out {
    /// Into `file` (new and empty, at `path`: `core-keep`'s `Part` gives both), `channels`
    /// channels in `format`.
    pub fn new(
        file: File,
        path: PathBuf,
        rate: u32,
        format: Format,
        channels: usize,
        bext: &Bext,
        chunks: &[Chunk],
    ) -> io::Result<Out> {
        let mut all = vec![Chunk { id: *b"bext", body: bext.to_bytes() }];
        all.extend_from_slice(chunks);
        let w = Writer::with_chunks(file, path, rate, format, channels as u16, &all)?;
        Ok(Out { w, buf: vec![] })
    }

    /// The next block, one slice a channel, each the same length.
    pub fn write(&mut self, block: &[&[f64]]) -> io::Result<()> {
        let n = block.first().map_or(0, |c| c.len());
        self.buf.clear();
        for k in 0..n {
            self.buf.extend(block.iter().map(|c| c[k]));
        }
        self.w.write_f64(&self.buf)
    }

    /// Finished: the header made whole and the file synced to the disk.
    pub fn close(self) -> io::Result<()> {
        self.w.close()
    }
}
