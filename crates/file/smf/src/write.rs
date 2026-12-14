use crate::{Body, Chunk, Error, Event, Smf};

/// The most a variable-length number can say.
pub(crate) const VLQ_MAX: u32 = 0x0FFF_FFFF;

fn err(what: impl Into<String>) -> Error {
    Error { at: 0, what: what.into() }
}

fn vlq(out: &mut Vec<u8>, n: u32) -> Result<(), Error> {
    if n > VLQ_MAX {
        return Err(err("a number too big for a file"));
    }
    for shift in [21, 14, 7] {
        if n >> shift != 0 {
            out.push(0x80 | (n >> shift) as u8);
        }
    }
    out.push((n & 0x7F) as u8);
    Ok(())
}

/// A length then the bytes.
fn counted(out: &mut Vec<u8>, data: &[u8]) -> Result<(), Error> {
    vlq(out, u32::try_from(data.len()).map_err(|_| err("too much in one event"))?)?;
    out.extend_from_slice(data);
    Ok(())
}

fn chunk(out: &mut Vec<u8>, id: &[u8; 4], data: &[u8]) -> Result<(), Error> {
    out.extend_from_slice(id);
    let n = u32::try_from(data.len()).map_err(|_| err("a chunk too big for a file"))?;
    out.extend_from_slice(&n.to_be_bytes());
    out.extend_from_slice(data);
    Ok(())
}

fn track(events: &[Event]) -> Result<Vec<u8>, Error> {
    let mut out = Vec::new();
    let mut last = None;
    for e in events {
        vlq(&mut out, e.delta)?;
        match &e.body {
            Body::Channel(m) => {
                if m.channel().is_none() {
                    return Err(err("a system message as a channel event"));
                }
                let skip = e.running && last == Some(m.status());
                out.extend_from_slice(&m.as_bytes()[usize::from(skip)..]);
                last = Some(m.status());
                continue;
            }
            Body::SysEx(d) => {
                out.push(0xF0);
                counted(&mut out, d)?;
            }
            Body::Escape(d) => {
                out.push(0xF7);
                counted(&mut out, d)?;
            }
            Body::Meta { kind, data } => {
                out.extend_from_slice(&[0xFF, *kind]);
                counted(&mut out, data)?;
            }
        }
        last = None;
    }
    Ok(out)
}

impl Smf {
    /// The file's bytes. A track is written as it is: end it with
    /// [`Body::end_of_track`], whose tick is how long it lasts.
    pub fn to_bytes(&self) -> Result<Vec<u8>, Error> {
        let n = self.tracks().count();
        if self.format > 1 || (self.format == 0 && n != 1) {
            return Err(err(format!("a type {} file can't have {n} tracks", self.format)));
        }
        let n = u16::try_from(n).map_err(|_| err("too many tracks"))?;
        let mut head = Vec::new();
        for v in [self.format, n, self.division] {
            head.extend_from_slice(&v.to_be_bytes());
        }
        head.extend_from_slice(&self.header_extra);
        let mut out = Vec::new();
        chunk(&mut out, b"MThd", &head)?;
        for c in &self.chunks {
            match c {
                Chunk::Track(t) => chunk(&mut out, b"MTrk", &track(t)?)?,
                Chunk::Other { id, data } => chunk(&mut out, id, data)?,
            }
        }
        Ok(out)
    }
}
