//! A file chosen on a panel: a folder's folders and its files of the kinds asked for, walked by
//! key or by click. It reads folders and nothing else; what a file is, hearing it and keeping it
//! are the tool's. Written here (2026-12-16) for loot, which chooses its sounds and rooms with
//! it.
//!
//! The tool gives it the keys while it's up and draws it where it likes, and is told what was
//! asked: [`Took::Chose`] a file, [`Took::Point`] at one (Space, to hear it), or
//! [`Took::Closed`].

use std::fs;
use std::path::{Path, PathBuf};

use ui_paint::{Align, Cell, Column, Hits, List, ListLook, Pen, Rect, skin};

/// A row of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    pub folder: bool,
    pub bytes: u64,
}

/// What a key or a click came to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Took {
    /// Not one of its own.
    Nothing,
    /// It moved, or went to another folder: draw it again.
    Moved,
    /// The file under the cursor, pointed at: to be heard.
    Point(PathBuf),
    Chose(PathBuf),
    Closed,
}

/// The rows a page key goes.
const PAGE: usize = 10;

const LOOK: ListLook<'static> =
    ListLook { row_h: 22, size: 14.0, empty: "no folders here, and no files of these kinds" };
const COLS: [Column<'static>; 2] =
    [Column { head: "NAME", w: 0, align: Align::Left }, Column { head: "SIZE", w: 90, align: Align::Right }];

/// Where the hand is in the folders.
#[derive(Debug)]
pub struct Files {
    dir: PathBuf,
    /// The endings shown, without their dots, in lower case.
    kinds: &'static [&'static str],
    entries: Vec<Entry>,
    cursor: usize,
    list: List,
    /// Why the folder can't be read, if it can't.
    why: Option<String>,
}

impl Files {
    /// Open on `start`, or the nearest folder over it that's there.
    pub fn open(start: &Path, kinds: &'static [&'static str]) -> Files {
        let start = std::path::absolute(start).unwrap_or_else(|_| start.into());
        let dir = start.ancestors().find(|p| p.is_dir()).unwrap_or(Path::new("/")).to_path_buf();
        let mut files = Files { dir, kinds, entries: vec![], cursor: 0, list: List::default(), why: None };
        files.read();
        files
    }

    /// The folder it's in.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The rows: folders first, then files, each by name whatever its case.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// The file under the cursor, if it's a file.
    pub fn file(&self) -> Option<PathBuf> {
        let e = self.entries.get(self.cursor).filter(|e| !e.folder)?;
        Some(self.dir.join(&e.name))
    }

    /// Reads the folder. Names that begin with a dot aren't shown.
    fn read(&mut self) {
        (self.entries, self.cursor, self.list, self.why) = (vec![], 0, List::default(), None);
        let all = match fs::read_dir(&self.dir) {
            Ok(all) => all,
            Err(e) => {
                self.why = Some(e.to_string());
                return;
            }
        };
        for item in all.flatten() {
            let Ok(name) = item.file_name().into_string() else { continue };
            if name.starts_with('.') {
                continue;
            }
            // A link is what it leads to.
            let Ok(meta) = fs::metadata(item.path()) else { continue };
            let folder = meta.is_dir();
            let kind = name.rsplit_once('.').map(|(_, k)| k.to_ascii_lowercase());
            if folder || (meta.is_file() && kind.is_some_and(|k| self.kinds.contains(&k.as_str()))) {
                self.entries.push(Entry { name, folder, bytes: meta.len() });
            }
        }
        self.entries.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase(), e.name.clone()));
    }

    fn go(&mut self, by: isize) -> Took {
        let last = self.entries.len().saturating_sub(1);
        self.cursor = self.cursor.saturating_add_signed(by).min(last);
        Took::Moved
    }

    /// Into `dir`, the cursor on the row named `on` if it's there.
    fn enter(&mut self, dir: PathBuf, on: Option<String>) -> Took {
        self.dir = dir;
        self.read();
        if let Some(on) = on {
            self.cursor = self.entries.iter().position(|e| e.name == on).unwrap_or(0);
        }
        Took::Moved
    }

    /// The folder over this one, the cursor on the one come from.
    fn up(&mut self) -> Took {
        let Some(over) = self.dir.parent().map(Path::to_path_buf) else { return Took::Moved };
        let was = self.dir.file_name().and_then(|n| n.to_str()).map(str::to_string);
        self.enter(over, was)
    }

    /// Into the folder under the cursor, or the file under it chosen.
    fn choose(&mut self) -> Took {
        let Some(e) = self.entries.get(self.cursor) else { return Took::Moved };
        let at = self.dir.join(&e.name);
        if e.folder { self.enter(at, None) } else { Took::Chose(at) }
    }

    /// A key by its family name. `~` is home.
    pub fn key(&mut self, name: &str) -> Took {
        match name {
            "j" | "ArrowDown" => self.go(1),
            "k" | "ArrowUp" => self.go(-1),
            "PageDown" => self.go(PAGE as isize),
            "PageUp" => self.go(-(PAGE as isize)),
            "Home" => self.go(isize::MIN),
            "End" => self.go(isize::MAX),
            "Enter" | "l" | "ArrowRight" => self.choose(),
            "Backspace" | "h" | "ArrowLeft" => self.up(),
            "~" => match std::env::var_os("HOME") {
                Some(home) => self.enter(home.into(), None),
                None => Took::Moved,
            },
            " " => self.file().map_or(Took::Moved, Took::Point),
            "Escape" => Took::Closed,
            _ => Took::Nothing,
        }
    }

    /// A click on the thing of this id, as [`Files::draw`] named it: a row is taken in hand, and
    /// one already in hand is gone into or chosen.
    pub fn click(&mut self, id: &str) -> Took {
        match id {
            "files:up" => self.up(),
            "files:close" => Took::Closed,
            _ => {
                let Some(k) = id.strip_prefix("file:").and_then(|k| k.parse::<usize>().ok()) else {
                    return Took::Nothing;
                };
                let Some(e) = self.entries.get(k) else { return Took::Nothing };
                if k == self.cursor || e.folder {
                    self.cursor = k;
                    return self.choose();
                }
                self.cursor = k;
                self.file().map_or(Took::Moved, Took::Point)
            }
        }
    }

    /// The wheel: up is back.
    pub fn wheel(&mut self, notches: i32) -> Took {
        self.go(-(notches as isize) * 3)
    }

    /// Draws it in `r`: what's being chosen, the folder, UP and CLOSE, and the rows. Its places
    /// to click go in `hits`.
    pub fn draw(&mut self, pen: &mut Pen, hits: &mut Hits, r: Rect, title: &str) {
        pen.rrect(r, 6.0, skin().panel, skin().rule);
        let head = Rect::new(r.x + 12, r.y + 8, r.w - 24, 22);
        pen.text(head, title, 14.0, true, skin().text, Align::Left);
        let keys = [(r.right() - 156, "UP", "files:up"), (r.right() - 80, "CLOSE", "files:close")];
        for (x, text, id) in keys {
            let key = Rect::new(x, r.y + 6, 68, 24);
            pen.rrect(key, 3.0, skin().btn, skin().btn_edge);
            pen.text(key, text, 11.0, true, skin().on_key(skin().text), Align::Centre);
            hits.add(key, id);
        }
        let dir = self.dir.display().to_string();
        let at = Rect::new(r.x + 12, r.y + 34, r.w - 24, 18);
        match &self.why {
            Some(why) => pen.text(at, &format!("{dir}: {why}"), 12.0, false, skin().red, Align::Left),
            None => pen.text(at, &dir, 12.0, false, skin().dim, Align::Left),
        }
        let rows = Rect::new(r.x + 6, r.y + 58, r.w - 12, (r.h - 64).max(0));
        self.list.keep(self.cursor, self.entries.len(), List::rows(rows, &LOOK, &COLS));
        let entries = &self.entries;
        let row = |i: usize| {
            let e = &entries[i];
            if e.folder {
                vec![Cell::colored(format!("{}/", e.name), skin().amber), Cell::default()]
            } else {
                vec![Cell::new(e.name.clone()), Cell::colored(size(e.bytes), skin().dim)]
            }
        };
        let hits = Some((hits, "file"));
        self.list.draw(pen, rows, &LOOK, &COLS, entries.len(), Some(self.cursor), true, row, hits);
    }
}

/// A size as it's read at a glance.
fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{:.0} kB", bytes as f64 / 1e3),
        _ => format!("{:.1} MB", bytes as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: &[&str] = &["wav", "flac"];

    /// A folder of this test's own, taken away when it's done.
    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Folder {
            let at = std::env::temp_dir().join(format!("ui-panel-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&at);
            fs::create_dir_all(at.join("tills")).unwrap();
            fs::create_dir_all(at.join(".hidden")).unwrap();
            for (file, many) in [("Bell.WAV", 12), ("coins.flac", 2000), ("notes.txt", 1), (".x.wav", 1)] {
                fs::write(at.join(file), vec![0; many]).unwrap();
            }
            fs::write(at.join("tills/drawer.wav"), [0]).unwrap();
            Folder(at)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn names(f: &Files) -> Vec<&str> {
        f.entries().iter().map(|e| e.name.as_str()).collect()
    }

    #[test]
    fn folders_then_the_files_of_the_kinds_asked_for_whatever_their_case() {
        let dir = Folder::new("files-list");
        let f = Files::open(&dir.0, KINDS);
        assert_eq!(names(&f), ["tills", "Bell.WAV", "coins.flac"]);
        // Somewhere that isn't there opens on the nearest that is.
        let f = Files::open(&dir.0.join("gone/further"), KINDS);
        assert_eq!(f.dir(), dir.0);
    }

    #[test]
    fn keys_walk_the_folders_and_choose() {
        let dir = Folder::new("files-walk");
        let mut f = Files::open(&dir.0, KINDS);
        assert_eq!(f.key(" "), Took::Moved, "a folder isn't heard");
        assert_eq!(f.key("Enter"), Took::Moved);
        assert_eq!(names(&f), ["drawer.wav"]);
        assert_eq!(f.key(" "), Took::Point(dir.0.join("tills/drawer.wav")));
        assert_eq!(f.key("Enter"), Took::Chose(dir.0.join("tills/drawer.wav")));
        // Back up, on the folder come from.
        f.key("Backspace");
        assert_eq!((f.dir(), f.cursor()), (dir.0.as_path(), 0));
        f.key("j");
        f.key("j");
        f.key("j");
        assert_eq!(f.cursor(), 2, "it stops at the end");
        f.key("Home");
        assert_eq!(f.cursor(), 0);
        assert_eq!(f.key("Escape"), Took::Closed);
        assert_eq!(f.key("x"), Took::Nothing);
    }

    #[test]
    fn a_click_takes_a_file_in_hand_and_a_second_chooses_it() {
        let dir = Folder::new("files-click");
        let mut f = Files::open(&dir.0, KINDS);
        assert_eq!(f.click("file:2"), Took::Point(dir.0.join("coins.flac")));
        assert_eq!(f.click("file:2"), Took::Chose(dir.0.join("coins.flac")));
        assert_eq!(f.click("file:0"), Took::Moved);
        assert_eq!(f.dir(), dir.0.join("tills"));
        assert_eq!(f.click("files:up"), Took::Moved);
        assert_eq!(f.click("files:close"), Took::Closed);
        assert_eq!(f.click("play"), Took::Nothing);
    }

    #[test]
    fn sizes_are_read_at_a_glance() {
        assert_eq!([size(12), size(2000), size(3_400_000)], ["12 B", "2 kB", "3.4 MB"]);
    }
}
