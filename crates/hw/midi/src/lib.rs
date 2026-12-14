//! ALSA raw MIDI: the ports under `/dev/snd` found by card, a port opened for writing, or for
//! reading and writing, and the messages a keyboard needs (note on and off, program change,
//! controllers, panic), written as bytes. No dependency but `libc`. Written for dexter-like110,
//! 2026-11-04, after the way dexter-surface finds its ports. 2026-11-25: [`Card`], [`Want`],
//! [`find_wanted`] and [`open`] from Dexter's `crates/mcu/src/port.rs`, for `hw-mcu`.
//! 2026-12-14: [`In`], a port read with each message's time, for midl.
//!
//! Every message carries its status byte (running status is never used). Channels are 0 to 15
//! here; a page shows them as 1 to 16.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use core_midi::{Midi, Parser};

#[cfg(test)]
mod tests;

/// A raw MIDI port: `/dev/snd/midiC<card>D<device>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Port {
    pub path: PathBuf,
    pub card: u32,
    pub device: u32,
    /// The card's id, in `/proc/asound/cards`' brackets, trimmed (`USB`).
    pub card_id: String,
    /// The card's name after " - " (`Clarett 2Pre USB`); `hw:N` if the card isn't listed.
    pub name: String,
}

/// A sound card, as `/proc/asound/cards` has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Card {
    pub number: u32,
    /// Its short id, in the brackets, trimmed (`FP2`).
    pub id: String,
    /// Its name after the driver and " - " (`PreSonus FP2`).
    pub name: String,
    /// The line under it.
    pub long: String,
}

/// The cards `root/proc/asound/cards` lists, in its order: the suite's one reader of that file
/// (`hw-interfaces` takes its cards from here).
pub fn cards(root: &Path) -> Vec<Card> {
    let text = fs::read_to_string(root.join("proc/asound/cards")).unwrap_or_default();
    let mut out: Vec<Card> = Vec::new();
    for line in text.lines() {
        // ` 2 [USB            ]: USB-Audio - Clarett 2Pre USB`, then the long name indented.
        let t = line.trim_start();
        let head = t
            .split_once(' ')
            .and_then(|(num, rest)| Some((num.parse::<u32>().ok()?, rest.trim_start().strip_prefix('[')?)));
        if let Some((number, rest)) = head {
            let Some((id, rest)) = rest.split_once(']') else { continue };
            // ": USB-Audio - Clarett 2Pre USB": the driver, then the card's name.
            let full = rest.trim_start_matches(':');
            let name = full.split_once(" - ").map_or(full, |(_, n)| n).trim();
            out.push(Card { number, id: id.trim().into(), name: name.into(), long: String::new() });
        } else if let Some(c) = out.last_mut().filter(|c| c.long.is_empty()) {
            c.long = t.trim().into();
        }
    }
    out
}

/// Every raw MIDI port under `root` (`/` on a machine, a scratch folder in tests): the files
/// `root/dev/snd/midiC*D*`, named from `root/proc/asound/cards`, sorted by card then device.
pub fn ports(root: &Path) -> Vec<Port> {
    let cards = cards(root);
    let mut out: Vec<Port> = fs::read_dir(root.join("dev/snd"))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let file = e.file_name().into_string().ok()?;
            let (c, d) = file.strip_prefix("midiC")?.split_once('D')?;
            let (card, device) = (c.parse().ok()?, d.parse().ok()?);
            let listed = cards.iter().find(|k| k.number == card);
            Some(Port {
                path: e.path(),
                card,
                device,
                card_id: listed.map_or(String::new(), |k| k.id.clone()),
                name: listed.map_or(format!("hw:{card}"), |k| k.name.clone()),
            })
        })
        .collect();
    out.sort_by_key(|p| (p.card, p.device));
    out
}

/// The port with this card id and device, if it's there now.
pub fn find(root: &Path, card_id: &str, device: u32) -> Option<Port> {
    ports(root).into_iter().find(|p| p.card_id == card_id && p.device == device)
}

/// A port as a person names it, as on a command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Want {
    /// Part of a card's id, name or long name, any case.
    Name(String),
    /// `hw:N,M` (a subdevice after it is ignored).
    Hw(u32, u32),
    /// A port's path.
    Path(PathBuf),
}

impl Want {
    pub fn parse(s: &str) -> Want {
        if s.starts_with('/') {
            return Want::Path(s.into());
        }
        let hw = s.strip_prefix("hw:").and_then(|r| {
            let mut n = r.split(',').map(|x| x.trim().parse::<u32>());
            match (n.next(), n.next()) {
                (Some(Ok(c)), Some(Ok(d))) => Some(Want::Hw(c, d)),
                (Some(Ok(c)), None) => Some(Want::Hw(c, 0)),
                _ => None,
            }
        });
        hw.unwrap_or_else(|| Want::Name(s.into()))
    }
}

/// The first port under root that any of wants names, in the order of wants.
pub fn find_wanted(root: &Path, wants: &[Want]) -> Option<Port> {
    let ports = ports(root);
    let cards = cards(root);
    let named = |p: &Port, n: &str| {
        let n = n.to_lowercase();
        cards
            .iter()
            .filter(|c| c.number == p.card)
            .any(|c| [&c.id, &c.name, &c.long].iter().any(|s| s.to_lowercase().contains(&n)))
    };
    wants
        .iter()
        .find_map(|w| {
            ports.iter().find(|p| match w {
                Want::Name(n) => named(p, n),
                Want::Hw(c, d) => p.card == *c && p.device == *d,
                Want::Path(path) => p.path.ends_with(path.strip_prefix("/").unwrap_or(path)),
            })
        })
        .cloned()
}

/// Why a port couldn't be opened.
#[derive(Debug)]
pub enum Refused {
    Missing,
    Busy,
    Denied,
    Other(io::Error),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::Missing => write!(f, "no such port (unplugged?)"),
            Refused::Busy => write!(f, "held by another program (jackd started with -X raw, or a2jmidid?)"),
            Refused::Denied => write!(f, "not allowed (is this user in the audio group?)"),
            Refused::Other(e) => write!(f, "{e}"),
        }
    }
}

fn refused(e: io::Error) -> Refused {
    match e.raw_os_error() {
        Some(libc::ENOENT | libc::ENODEV | libc::ENXIO) => Refused::Missing,
        Some(libc::EBUSY) => Refused::Busy,
        Some(libc::EACCES | libc::EPERM) => Refused::Denied,
        _ => Refused::Other(e),
    }
}

/// Opens a port without waiting for one another program holds (ALSA would wait until it's let
/// go), then makes its reads and writes block as usual.
fn open_blocking(how: &mut OpenOptions, path: &Path) -> Result<File, Refused> {
    let f = how.custom_flags(libc::O_NONBLOCK).open(path).map_err(refused)?;
    // SAFETY: fcntl only reads and sets the flags of a descriptor this holds.
    let cleared = unsafe {
        let flags = libc::fcntl(f.as_raw_fd(), libc::F_GETFL);
        flags >= 0 && libc::fcntl(f.as_raw_fd(), libc::F_SETFL, flags & !libc::O_NONBLOCK) >= 0
    };
    if cleared { Ok(f) } else { Err(refused(io::Error::last_os_error())) }
}

/// Opens a port for reading and writing, never creating it: a reader and a writer on the one
/// opening, for a surface that's read and written to. Its reads and writes block.
pub fn open(path: &Path) -> Result<(File, File), Refused> {
    let f = open_blocking(OpenOptions::new().read(true).write(true), path)?;
    let w = f.try_clone().map_err(refused)?;
    Ok((f, w))
}

/// A port open for writing.
pub struct Out {
    file: File,
}

impl Out {
    /// Opens the port write-only, never creating it. Its writes block.
    pub fn open(path: &Path) -> Result<Out, Refused> {
        open_blocking(OpenOptions::new().write(true), path).map(|file| Out { file })
    }

    /// Writes one message whole, and nothing else.
    pub fn send(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.file.write_all(bytes)
    }
}

/// A message read, and when: `Instant` is `CLOCK_MONOTONIC`. Messages that came in one read
/// share a time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Stamped {
    pub at: Instant,
    pub msg: Midi,
}

/// A port open for reading, its bytes made into messages. For a thread that may wait.
pub struct In {
    file: File,
    parser: Parser,
}

impl In {
    /// Opens the port read-only, never creating it. It's opened with `O_NONBLOCK`, so a port
    /// another program holds is [`Refused::Busy`] at once rather than waited for.
    pub fn open(path: &Path) -> Result<In, Refused> {
        let mut o = OpenOptions::new();
        o.read(true).custom_flags(libc::O_NONBLOCK);
        o.open(path).map(|file| In { file, parser: Parser::default() }).map_err(refused)
    }

    /// Waits up to `wait` for bytes, and returns the messages they complete (none if nothing
    /// came). An error means the port has gone.
    pub fn read(&mut self, wait: Duration) -> io::Result<Vec<Stamped>> {
        let mut fd = libc::pollfd { fd: self.file.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let ms = i32::try_from(wait.as_millis()).unwrap_or(i32::MAX);
        // SAFETY: one pollfd, for a file this holds open.
        match unsafe { libc::poll(&mut fd, 1, ms) } {
            0 => return Ok(Vec::new()),
            n if n < 0 => {
                let e = io::Error::last_os_error();
                return if e.kind() == io::ErrorKind::Interrupted { Ok(Vec::new()) } else { Err(e) };
            }
            _ => {}
        }
        let at = Instant::now();
        let mut buf = [0u8; 256];
        let n = match self.file.read(&mut buf) {
            Ok(0) => return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "the port has gone")),
            Ok(n) => n,
            Err(e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted) => 0,
            Err(e) => return Err(e),
        };
        Ok(self.parser.feed(&buf[..n]).into_iter().map(|msg| Stamped { at, msg }).collect())
    }
}

/// The messages as bytes, `core-midi`'s since 2026-12-14.
pub use core_midi::msg;

/// All sound off, all notes off, then a note off for every key 0 to 127 (cheap keyboards ignore
/// the controllers): 2 + 128 messages.
pub fn panic(out: &mut Out, ch: u8) -> io::Result<()> {
    out.send(&msg::all_sound_off(ch))?;
    out.send(&msg::all_notes_off(ch))?;
    for key in 0..=127 {
        out.send(&msg::note_off(ch, key))?;
    }
    Ok(())
}
