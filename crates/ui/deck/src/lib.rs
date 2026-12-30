//! The parts of a multitrack recorder's deck as blues2 lays it out: 16 strips in two banks of 8,
//! and the column at their right with the counter, the transport and the tabs. For Dexter's panel
//! and vkro's `takeup`, so the two decks are drawn by one hand.
//!
//! Moved in from Dexter's `crates/panel/src/sends.rs` and `draw.rs`, and `crates/layout`'s
//! `sends()`, at `fb0e60b` (2026-12-29), with every value now given: nothing here knows a
//! protocol, a command, or either tool's state. Dexter keeps its own drawing until its session
//! takes this up.
//!
//! - **Rectangles:** [`banks`], [`StripAt::new`] and [`Column`], on a canvas [`W`] × [`H`].
//! - **A strip:** [`boxes`], then [`strip`] draws a [`Strip`] and says where each [`Part`] of it was drawn. Which
//!   parts it has is the caller's: one send row or four, MUTE or none, SOLO's words.
//! - **The column:** [`key`], [`counter`], [`checkbox`], [`tab`], [`marks`], [`trim_knob`],
//!   [`point`] and [`level_knob`], each in a rectangle given.
//!
//! **15ips's deck,** a reel-to-reel of eight tracks, is [`reels`], and **MIX,** for any skin, is [`mix`]
//! (2026-12-30). Both take the parts here too.
//!
//! Colours are the skin's ([`ui_paint::skin`]). A part's clicks are the caller's to act on; where
//! two overlap, the later in the list is on top, as [`ui_paint::Hits`] has them.

use ui_paint::Rect;

mod column;
mod fader;
pub mod mix;
pub mod reels;
mod strip;

pub use column::{
    Key, MARK_LINE, MarkLine, Sign, TrimKnob, checkbox, counter, key, level_knob, marks, point, tab,
    trim_knob, trim_level_at,
};
pub use fader::{db_text, fader_db, fader_pos};
pub use strip::{Heard, Part, Send, Solo, Strip, boxes, empty, outline, strip};

/// The canvas the rectangles are on.
pub const W: i32 = 960;
pub const H: i32 = 540;
/// Strips in a bank, and on a page.
pub const PER_BANK: usize = 8;
pub const STRIPS: usize = 16;
/// The most send rows a strip has room for.
pub const SEND_ROWS: usize = 4;

const PITCH: i32 = 91;
const BANK_H: i32 = 239;
const ROW_PITCH: i32 = 18;

/// The status bar and the footer.
pub const STATUS: Rect = Rect { x: 6, y: 2, w: 948, h: 26 };
pub const FOOTER: Rect = Rect { x: 6, y: 518, w: 948, h: 20 };

/// The two banks' boxes.
pub fn banks() -> [Rect; 2] {
    [0, 1].map(|b| Rect::new(6, 32 + b * (BANK_H + 4), 730, BANK_H))
}

/// Where a strip's parts are.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StripAt {
    /// The whole strip: the cursor's outline.
    pub outline: Rect,
    pub name: Rect,
    pub tape: Rect,
    pub number: Rect,
    pub heard: Rect,
    /// The level in words, at the right of the number's row.
    pub level: Rect,
    pub ladder: Rect,
    pub sends: [Rect; SEND_ROWS],
    pub route: Rect,
    pub under: Rect,
    pub pan: Rect,
    pub arm: Rect,
    pub mute: Rect,
    pub solo: Rect,
}

impl StripAt {
    /// The strip in `slot`, 0 to [`STRIPS`] − 1.
    pub fn new(slot: usize) -> StripAt {
        let bank = banks()[(slot / PER_BANK).min(1)];
        let (x, y) = (bank.x + 1 + (slot % PER_BANK) as i32 * PITCH, bank.y);
        let at = |dx, dy, w, h| Rect::new(x + dx, y + dy, w, h);
        StripAt {
            outline: at(1, 0, 90, BANK_H - 2),
            name: at(2, 3, 87, 17),
            tape: at(5, 23, 81, 2),
            number: at(5, 29, 18, 12),
            heard: at(25, 29, 26, 12),
            level: at(51, 29, 35, 12),
            ladder: at(5, 46, 9, 160),
            sends: [0, 1, 2, 3].map(|k| at(17, 46 + k * ROW_PITCH, 72, ROW_PITCH)),
            route: at(19, 124, 70, 12),
            under: at(19, 138, 70, 12),
            pan: at(65, 184, 21, 26),
            arm: at(2, 212, 27, 21),
            mute: at(31, 212, 29, 21),
            solo: at(62, 212, 27, 21),
        }
    }
}

/// Where the column's parts are. All of them, whatever a tool draws there.
pub struct Column;

impl Column {
    pub const BOX: Rect = Rect { x: 742, y: 32, w: 212, h: 482 };
    /// SAFE and TAKE, over the counter; TAKE alone may have both ([`Column::TOP`]).
    pub const SAFE: Rect = Rect { x: 752, y: 42, w: 93, h: 26 };
    pub const TAKE: Rect = Rect { x: 851, y: 42, w: 93, h: 26 };
    pub const TOP: Rect = Rect { x: 752, y: 42, w: 192, h: 26 };
    pub const COUNTER: Rect = Rect { x: 752, y: 76, w: 192, h: 44 };
    /// The line under the counter.
    pub const HEALTH: Rect = Rect { x: 752, y: 126, w: 192, h: 12 };
    pub const TRANSPORT_RULE: Rect = Rect { x: 752, y: 146, w: 192, h: 12 };
    pub const TALK_RULE: Rect = Rect { x: 752, y: 268, w: 192, h: 12 };
    pub const TALK: Rect = Rect { x: 752, y: 288, w: 64, h: 26 };
    pub const TALK_LEVEL: Rect = Rect { x: 904, y: 284, w: 40, h: 34 };
    /// What the tab in sight has, under the tabs.
    pub const BODY: Rect = Rect { x: 752, y: 348, w: 192, h: 92 };
    pub const TRIM_KNOB: Rect = Rect { x: 752, y: 348, w: 44, h: 44 };
    pub const TRIM: Rect = Rect { x: 858, y: 348, w: 86, h: 20 };
    pub const TRIM_BACK: Rect = Rect { x: 858, y: 371, w: 41, h: 20 };
    pub const TRIM_ON: Rect = Rect { x: 903, y: 371, w: 41, h: 20 };
    pub const PUNCH_RULE: Rect = Rect { x: 752, y: 397, w: 116, h: 12 };
    pub const REHEARSE: Rect = Rect { x: 874, y: 397, w: 70, h: 12 };
    pub const PRE: Rect = Rect { x: 752, y: 413, w: 56, h: 26 };
    pub const PUNCH_IN: Rect = Rect { x: 812, y: 413, w: 30, h: 26 };
    pub const PUNCH: Rect = Rect { x: 846, y: 413, w: 64, h: 26 };
    pub const PUNCH_OUT: Rect = Rect { x: 914, y: 413, w: 30, h: 26 };

    /// RTZ, REW, FF, then STOP, PLAY, REC.
    pub fn transport(i: usize) -> Rect {
        let (row, col) = ((i / 3) as i32, (i % 3) as i32);
        Rect::new(752 + col * 66, 162 + row * 52, 58, 44)
    }

    /// The three tabs over [`Column::BODY`].
    pub fn tab(i: usize) -> Rect {
        Rect::new(752 + i as i32 * 64, 320, 64, 20)
    }

    /// The two rows at the foot, three keys to a row.
    pub fn low(row: usize, col: usize) -> Rect {
        Rect::new(752 + col as i32 * 66, 444 + row as i32 * 34, 60, 26)
    }
}

#[cfg(test)]
mod tests;
