//! The Dexter family's page kit, as one script each tool's server serves at `/page-kit.js` and
//! its page loads before its own (`page-kit.js`, moved in from place's page, `VENDORED.md`). The
//! command bar is a file of its own (`bar.js`), for a page that draws for itself.

/// The script: the kit, and the command bar told to draw with it.
pub const JS: &str = concat!(
    include_str!("page-kit.js"),
    include_str!("bar.js"),
    "kitBar.on({ ctx: () => ctx, C, rrect, text, key, hit, hits: () => HITS });\n"
);

/// The command bar alone, for a page with its own way of drawing: its head says what the page
/// gives it (`kitBar.on`). Two names are all it adds to the page, `kitBar` and `KIT_NOT_KEYS`.
pub const BAR: &str = include_str!("bar.js");

mod keys;
pub use keys::check_keys;

#[cfg(test)]
mod tests {
    #[test]
    fn it_has_what_pages_draw_with() {
        for f in [
            "function kitCanvas",
            "function setSkin",
            "function key(",
            "function ladder(",
            "function readout(",
            "const HITS",
            "const KEYS",
            "function kitKeysOver",
            "const kitBar",
            "function kitSection",
            "function kitWave(",
            "function kitWaveFollow",
        ] {
            assert_eq!(super::JS.matches(f).count(), 1, "{f}");
        }
        assert!(super::JS.trim_end().ends_with("hits: () => HITS });"), "the bar is told, last");
    }

    #[test]
    fn the_bar_alone_adds_two_names() {
        let names: Vec<&str> = super::BAR
            .lines()
            .filter_map(|l| {
                ["const ", "let ", "var ", "function ", "class "].iter().find_map(|d| l.strip_prefix(d))
            })
            .map(|l| l.split(|c: char| !c.is_alphanumeric() && c != '_').next().unwrap())
            .collect();
        assert_eq!(names, ["KIT_NOT_KEYS", "kitBar"]);
    }
}
