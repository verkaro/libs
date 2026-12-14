//! A one-voice keyboard: the keys held, which of them sounds, and when the contours start
//! again. A sustain pedal holds the gate after the keys are let go.

/// Which held key sounds.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Priority {
    /// The lowest, as early one-voice synths did.
    #[default]
    Low,
    /// The last one pressed.
    Last,
}

/// When the contours start again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Trigger {
    /// Only when a key goes down with none held: legato playing sings on.
    #[default]
    Single,
    /// At every press that changes which key sounds, or sounds the same one again.
    Multiple,
}

/// What the voice is to do now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    /// The key that sounds, or last did (a release falls away at its pitch).
    pub key: u8,
    /// Whether anything holds the note: a key, or the pedal.
    pub gate: bool,
    /// Start the contours again.
    pub trigger: bool,
}

/// The keys held, in the order they went down. Never allocates.
#[derive(Clone, Copy, Debug)]
pub struct Keys {
    held: [u8; 128],
    n: usize,
    pub priority: Priority,
    pub trigger: Trigger,
    pedal: bool,
    key: u8,
    gate: bool,
}

impl Default for Keys {
    fn default() -> Keys {
        Keys {
            held: [0; 128],
            n: 0,
            priority: Priority::default(),
            trigger: Trigger::default(),
            pedal: false,
            key: 60,
            gate: false,
        }
    }
}

impl Keys {
    /// A key down (0 to 127, a MIDI note's number).
    pub fn press(&mut self, key: u8) -> Now {
        let key = key.min(127);
        let none = self.n == 0;
        self.lift(key);
        self.held[self.n] = key;
        self.n += 1;
        let was = self.key;
        self.choose();
        self.gate = true;
        let trigger = match self.trigger {
            Trigger::Single => none,
            Trigger::Multiple => none || self.key != was || self.key == key,
        };
        self.now(trigger)
    }

    /// A key up. One not held does nothing.
    pub fn release(&mut self, key: u8) -> Now {
        self.lift(key);
        self.choose();
        self.gate = self.n > 0 || (self.pedal && self.gate);
        self.now(false)
    }

    pub fn pedal(&mut self, down: bool) -> Now {
        self.pedal = down;
        self.gate = self.n > 0 || (down && self.gate);
        self.now(false)
    }

    /// Every key let go, and the pedal.
    pub fn all_off(&mut self) -> Now {
        (self.n, self.pedal, self.gate) = (0, false, false);
        self.now(false)
    }

    /// How many keys are held.
    pub fn held(&self) -> usize {
        self.n
    }

    fn now(&self, trigger: bool) -> Now {
        Now { key: self.key, gate: self.gate, trigger }
    }

    fn lift(&mut self, key: u8) {
        if let Some(i) = self.held[..self.n].iter().position(|k| *k == key) {
            self.held.copy_within(i + 1..self.n, i);
            self.n -= 1;
        }
    }

    /// The sounding key from those held; unchanged with none.
    fn choose(&mut self) {
        let held = &self.held[..self.n];
        let chosen = match self.priority {
            Priority::Low => held.iter().min(),
            Priority::Last => held.last(),
        };
        if let Some(k) = chosen {
            self.key = *k;
        }
    }
}
