use core_midi::Short;

use crate::{Body, Chunk, Error, Event, Smf};

struct Reader<'a> {
    b: &'a [u8],
    /// How far into the file `b` starts, for errors.
    base: usize,
    i: usize,
}

impl<'a> Reader<'a> {
    fn err(&self, what: impl Into<String>) -> Error {
        Error { at: self.base + self.i, what: what.into() }
    }

    fn done(&self) -> bool {
        self.i >= self.b.len()
    }

    fn peek(&self) -> Result<u8, Error> {
        self.b.get(self.i).copied().ok_or_else(|| self.err("the file is cut short"))
    }

    fn byte(&mut self) -> Result<u8, Error> {
        let b = self.peek()?;
        self.i += 1;
        Ok(b)
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.i.checked_add(n).filter(|&e| e <= self.b.len());
        let end = end.ok_or_else(|| self.err("the file is cut short"))?;
        let out = &self.b[self.i..end];
        self.i = end;
        Ok(out)
    }

    /// A variable-length number: seven bits a byte, four bytes at most.
    fn vlq(&mut self) -> Result<u32, Error> {
        let mut n = 0u32;
        for _ in 0..4 {
            let b = self.byte()?;
            n = (n << 7) | u32::from(b & 0x7F);
            if b < 0x80 {
                return Ok(n);
            }
        }
        Err(self.err("a number longer than four bytes"))
    }

    fn u16(&mut self) -> Result<u16, Error> {
        let b = self.take(2)?;
        Ok(u16::from_be_bytes([b[0], b[1]]))
    }

    /// The next chunk's name and data, and where the data starts.
    fn chunk(&mut self) -> Result<([u8; 4], &'a [u8], usize), Error> {
        let id = self.take(4)?;
        let id = [id[0], id[1], id[2], id[3]];
        let n = self.take(4)?;
        let n = u32::from_be_bytes([n[0], n[1], n[2], n[3]]);
        let at = self.base + self.i;
        Ok((id, self.take(n as usize)?, at))
    }
}

impl Smf {
    /// A file's bytes. Type 2 is refused.
    pub fn parse(bytes: &[u8]) -> Result<Smf, Error> {
        let mut r = Reader { b: bytes, base: 0, i: 0 };
        if !bytes.starts_with(b"MThd") {
            return Err(r.err("not a Standard MIDI File"));
        }
        let (_, head, _) = r.chunk()?;
        let mut h = Reader { b: head, base: 8, i: 0 };
        let format = h.u16()?;
        let _tracks = h.u16()?; // what's there is counted instead
        let division = h.u16()?;
        let header_extra = head[6..].to_vec();
        if format > 1 {
            return Err(Error { at: 8, what: format!("a type {format} file; only 0 and 1 are read") });
        }
        let mut chunks = Vec::new();
        while !r.done() {
            let (id, data, at) = r.chunk()?;
            chunks.push(if &id == b"MTrk" {
                Chunk::Track(track(Reader { b: data, base: at, i: 0 })?)
            } else {
                Chunk::Other { id, data: data.to_vec() }
            });
        }
        let smf = Smf { format, division, header_extra, chunks };
        if format == 0 && smf.tracks().count() != 1 {
            return Err(Error { at: 8, what: "a type 0 file has one track".into() });
        }
        Ok(smf)
    }
}

fn track(mut r: Reader) -> Result<Vec<Event>, Error> {
    let mut out = Vec::new();
    // The last channel status, for running status. Kept across meta events and SysEx, which
    // the standard says end it: some files carry on regardless.
    let mut status = None;
    // Whether the standard would still allow it.
    let mut allowed = false;
    while !r.done() {
        let delta = r.vlq()?;
        let first = r.peek()?;
        let mut running = false;
        let body = match first {
            0xF0 | 0xF7 => {
                r.byte()?;
                let n = r.vlq()?;
                let data = r.take(n as usize)?.to_vec();
                allowed = false;
                if first == 0xF0 { Body::SysEx(data) } else { Body::Escape(data) }
            }
            0xFF => {
                r.byte()?;
                let kind = r.byte()?;
                let n = r.vlq()?;
                allowed = false;
                Body::Meta { kind, data: r.take(n as usize)?.to_vec() }
            }
            0xF1..=0xFE => return Err(r.err(format!("status {first:02X} has no place in a file"))),
            _ => {
                let st = if first >= 0x80 {
                    r.byte()?;
                    status = Some(first);
                    first
                } else {
                    let st = status.ok_or_else(|| r.err("data with no status before it"))?;
                    running = allowed;
                    st
                };
                allowed = true;
                let data = r.take(if st & 0xE0 == 0xC0 { 1 } else { 2 })?;
                let mut msg = [st, 0, 0];
                msg[1..=data.len()].copy_from_slice(data);
                let msg = Short::from_bytes(&msg[..=data.len()]);
                Body::Channel(msg.ok_or_else(|| r.err("a data byte above 7F"))?)
            }
        };
        out.push(Event { delta, body, running });
    }
    Ok(out)
}
