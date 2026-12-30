//! The faders' travel, Dexter's (`crates/panel/src/mix.rs`), and a level in words.

/// The dB at each point of the travel, straight between them.
const LAW: [(f32, f32); 6] =
    [(0.0, -80.0), (0.15, -50.0), (0.35, -30.0), (0.6, -12.0), (0.8, 0.0), (1.0, 6.0)];

/// Where `db` is on a fader, 0 to 1. −80 and under is off, at the bottom; +6 the top.
pub fn fader_pos(db: f32) -> f32 {
    if db <= -80.0 {
        return 0.0;
    }
    for w in LAW.windows(2) {
        let ((p0, d0), (p1, d1)) = (w[0], w[1]);
        if db <= d1 {
            return p0 + (p1 - p0) * (db - d0) / (d1 - d0);
        }
    }
    1.0
}

/// The dB at a place on a fader.
pub fn fader_db(p: f32) -> f32 {
    let p = p.clamp(0.0, 1.0);
    for w in LAW.windows(2) {
        let ((p0, d0), (p1, d1)) = (w[0], w[1]);
        if p <= p1 {
            return d0 + (d1 - d0) * (p - p0) / (p1 - p0);
        }
    }
    6.0
}

/// `OFF`, `-8.9`, `0.0`, `+3.0`.
pub fn db_text(db: f32) -> String {
    if db <= -80.0 {
        "OFF".into()
    } else if db > 0.04 {
        format!("+{db:.1}")
    } else if db > -0.05 {
        "0.0".into()
    } else {
        format!("{db:.1}")
    }
}
