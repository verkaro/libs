//! A period's events, in room made beforehand, so JACK's thread can fill, sort and read one.

/// One event: its bytes on a port, at a frame of the period.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Event<'a> {
    pub frame: u32,
    pub port: usize,
    pub bytes: &'a [u8],
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    frame: u32,
    port: u32,
    start: u32,
    len: u32,
}

/// Events held up to the room it was made with. It never grows: what doesn't fit is refused
/// and counted.
#[derive(Debug)]
pub struct Batch {
    list: Vec<Entry>,
    bytes: Vec<u8>,
    events: usize,
    size: usize,
    dropped: u32,
}

impl Batch {
    /// Room for `events` events of `bytes` bytes in all.
    pub fn with_capacity(events: usize, bytes: usize) -> Batch {
        Batch {
            list: Vec::with_capacity(events),
            bytes: Vec::with_capacity(bytes),
            events,
            size: bytes,
            dropped: 0,
        }
    }

    /// Adds a message; false if there's no room or it's empty.
    pub fn push(&mut self, port: usize, frame: u32, msg: &[u8]) -> bool {
        if msg.is_empty() || self.list.len() >= self.events || msg.len() > self.size - self.bytes.len() {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        let start = self.bytes.len() as u32;
        self.bytes.extend_from_slice(msg);
        self.list.push(Entry { frame, port: port as u32, start, len: msg.len() as u32 });
        true
    }

    /// Puts them in the order of their frames; those at one frame stay in the order pushed.
    pub fn sort(&mut self) {
        // Unstable sorts don't allocate, and `start` rises with each push, so the key is unique.
        self.list.sort_unstable_by_key(|e| (e.frame, e.start));
    }

    pub fn iter(&self) -> impl Iterator<Item = Event<'_>> {
        self.list.iter().map(|e| Event {
            frame: e.frame,
            port: e.port as usize,
            bytes: &self.bytes[e.start as usize..(e.start + e.len) as usize],
        })
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Pushes refused since the last [`Batch::clear`].
    pub fn dropped(&self) -> u32 {
        self.dropped
    }

    pub fn clear(&mut self) {
        self.list.clear();
        self.bytes.clear();
        self.dropped = 0;
    }
}
