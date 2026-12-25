//! A 24-bit FLAC written a block at a time (for like110's captures, hours long, 2026-12-24): what
//! [`encode`](crate::encode) makes of the whole sound, without holding it.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};

use crate::{BLOCK, Md5, Totals, block_of, frame, header};

/// The largest and smallest 24-bit samples.
const RANGE: std::ops::RangeInclusive<i32> = -(1 << 23)..=(1 << 23) - 1;

/// A FLAC being written. Until [`Writer::close`] its STREAMINFO says neither how long it is nor its
/// MD5, as FLAC allows, so a file a crash cut off reads back to its last whole frame.
///
/// Up to 4,095 samples a channel wait in memory for their frame to be full: [`Writer::sync`] can't
/// write those. Dropping a Writer without closing it leaves the file as a crash would.
pub struct Writer {
    w: BufWriter<File>,
    path: PathBuf,
    rate: u32,
    /// One a channel: what's waiting for a whole frame.
    held: Vec<Vec<i32>>,
    /// Whole frames written.
    number: u64,
    totals: Totals,
    md5: Md5,
}

impl Writer {
    /// Makes a new file of `channels` (1 to 8). It never overwrites one.
    pub fn create(path: impl AsRef<Path>, rate: u32, channels: usize) -> io::Result<Writer> {
        let path = path.as_ref();
        let file = OpenOptions::new().write(true).create_new(true).open(path)?;
        Writer::with_file(file, path, rate, channels)
    }

    /// Writes into a file already made, new and empty (as `core-keep`'s `numbered` makes one, at
    /// `path`).
    pub fn with_file(file: File, path: impl AsRef<Path>, rate: u32, channels: usize) -> io::Result<Writer> {
        if !(1..=8).contains(&channels) || rate == 0 || rate >= 1 << 20 {
            let what = format!("a FLAC can't have {channels} channels at {rate} Hz");
            return Err(io::Error::new(io::ErrorKind::InvalidInput, what));
        }
        let mut w = BufWriter::new(file);
        w.write_all(&header(channels, rate, BLOCK, &Totals::default()))?;
        Ok(Writer {
            w,
            path: path.as_ref().to_path_buf(),
            rate,
            held: vec![Vec::with_capacity(BLOCK); channels],
            number: 0,
            totals: Totals::default(),
            md5: Md5::default(),
        })
    }

    /// Adds samples: one slice a channel, all one length, each sample from −2²³ to 2²³ − 1. Refused
    /// whole, with nothing added, if they aren't.
    pub fn write(&mut self, channels: &[&[i32]]) -> io::Result<()> {
        let n = channels.first().map_or(0, |c| c.len());
        let fits = channels.len() == self.held.len() && channels.iter().all(|c| c.len() == n);
        if !fits || channels.iter().any(|c| c.iter().any(|v| !RANGE.contains(v))) {
            let what = "the samples don't fit the FLAC: its channels, one length, 24 bits";
            return Err(io::Error::new(io::ErrorKind::InvalidInput, what));
        }
        let mut at = 0;
        while at < n {
            let take = (BLOCK - self.held[0].len()).min(n - at);
            for (h, c) in self.held.iter_mut().zip(channels) {
                h.extend_from_slice(&c[at..at + take]);
            }
            at += take;
            if self.held[0].len() == BLOCK {
                self.frame()?;
            }
        }
        Ok(())
    }

    /// Writes what's held as a frame.
    fn frame(&mut self) -> io::Result<()> {
        let n = self.held[0].len();
        let mut raw = Vec::with_capacity(n * self.held.len() * 3);
        for i in 0..n {
            for c in &self.held {
                raw.extend_from_slice(&c[i].to_le_bytes()[..3]);
            }
        }
        self.md5.update(&raw);
        let channels: Vec<&[i32]> = self.held.iter().map(Vec::as_slice).collect();
        let f = frame(&channels, self.rate, self.number);
        self.w.write_all(&f)?;
        self.totals.frame(f.len());
        self.totals.frames += n as u64;
        self.number += 1;
        self.held.iter_mut().for_each(Vec::clear);
        Ok(())
    }

    /// Hands every whole frame to the system. With `durable`, it also waits for them to reach the disk.
    pub fn sync(&mut self, durable: bool) -> io::Result<()> {
        self.w.flush()?;
        if durable { self.w.get_ref().sync_all() } else { Ok(()) }
    }

    /// Writes the last, short frame, then how long the sound is and its MD5, syncs durably and closes the
    /// file, which is then to the byte what [`encode`](crate::encode) gives. The error names the file.
    pub fn close(mut self) -> io::Result<()> {
        self.finish().map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", self.path.display())))
    }

    fn finish(&mut self) -> io::Result<()> {
        if !self.held[0].is_empty() {
            self.frame()?;
        }
        self.w.flush()?;
        self.totals.md5 = std::mem::take(&mut self.md5).finish();
        let block = block_of(self.totals.frames as usize);
        let head = header(self.held.len(), self.rate, block, &self.totals);
        self.w.get_ref().write_all_at(&head, 0)?;
        self.w.get_ref().sync_all()
    }

    /// Samples a channel taken so far, those still held too.
    pub fn frames(&self) -> u64 {
        self.totals.frames + self.held[0].len() as u64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{encode, info, read_f64};

    /// Noise, silence and a tone at full scale, in `ch` channels.
    fn sound(ch: usize, n: usize) -> Vec<Vec<i32>> {
        let mut x = 7u64;
        (0..ch)
            .map(|c| {
                (0..n)
                    .map(|i| {
                        x ^= x << 13;
                        x ^= x >> 7;
                        x ^= x << 17;
                        match i * 3 / n.max(1) {
                            0 => (x >> 48) as i32 - (1 << 15),
                            1 => 0,
                            _ => ((i as f64 * 0.02 * (c + 1) as f64).sin() * 8_388_607.0) as i32,
                        }
                    })
                    .collect()
            })
            .collect()
    }

    #[test]
    fn in_any_pieces_it_is_what_encode_gives() {
        let dir = core_scratch::Scratch::new("flac-write");
        for (k, (ch, n, rate)) in
            [(1, 0, 48_000), (1, 1, 48_000), (2, 300, 44_100), (2, 4096, 48_000), (1, 30_001, 96_000)]
                .into_iter()
                .enumerate()
        {
            let x = sound(ch, n);
            for step in [1, 512, 4096, 50_000] {
                let p = dir.join(format!("{k}-{step}.flac"));
                let mut w = Writer::create(&p, rate, ch).unwrap();
                for from in (0..n).step_by(step) {
                    let part: Vec<&[i32]> = x.iter().map(|c| &c[from..(from + step).min(n)]).collect();
                    w.write(&part).unwrap();
                    if from % 3 == 0 {
                        w.sync(false).unwrap();
                    }
                }
                assert_eq!(w.frames(), n as u64);
                w.close().unwrap();
                assert!(std::fs::read(&p).unwrap() == encode(&x, rate), "{ch} by {n}, {step} at a time");
            }
        }
    }

    #[test]
    fn one_never_closed_is_read_to_its_last_whole_frame() {
        let dir = core_scratch::Scratch::new("flac-cut");
        let x = sound(2, 10_000);
        let p = dir.join("a.flac");
        let mut w = Writer::create(&p, 48_000, 2).unwrap();
        w.write(&[&x[0], &x[1]]).unwrap();
        w.sync(true).unwrap();
        // As a crash leaves it: nothing more is written.
        std::mem::forget(w);
        assert_eq!(info(&p).unwrap().frames, 0, "it doesn't say");
        let got = read_f64(&p).unwrap().channels;
        assert_eq!(got[0].len(), 8192);
        for (g, x) in got.iter().zip(&x) {
            assert!(g.iter().zip(x).all(|(a, b)| *a == *b as f64 / 8_388_608.0));
        }
        let mut outs = vec![vec![]; 2];
        crate::Frames::open(&p).unwrap().read(usize::MAX, &mut outs).unwrap();
        assert_eq!(outs, got);
        // Cut again in the middle of a frame.
        let bytes = std::fs::read(&p).unwrap();
        let q = dir.join("b.flac");
        std::fs::write(&q, &bytes[..bytes.len() - 100]).unwrap();
        assert_eq!(read_f64(&q).unwrap().channels[1].len(), 4096);
    }

    #[test]
    fn what_does_not_fit_is_refused() {
        let dir = core_scratch::Scratch::new("flac-refused");
        let p = dir.join("a.flac");
        assert!(Writer::create(dir.join("none.flac"), 48_000, 9).is_err());
        let mut w = Writer::create(&p, 48_000, 2).unwrap();
        assert!(Writer::create(&p, 48_000, 2).is_err(), "never written over");
        for bad in [&[&[1][..]][..], &[&[1], &[1, 2]], &[&[1 << 23], &[0]], &[&[0], &[-(1 << 23) - 1]]] {
            assert!(w.write(bad).is_err());
        }
        assert_eq!(w.frames(), 0);
        w.write(&[&[(1 << 23) - 1], &[-(1 << 23)]]).unwrap();
        w.close().unwrap();
        assert_eq!(read_f64(&p).unwrap().channels[1], [-1.0]);
    }
}
