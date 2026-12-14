//! Bitmap fonts, read at run time, so none is carried here: the Linux console's (PC Screen
//! Font, PSF1 and PSF2), as Debian's `console-setup` installs them under
//! `/usr/share/consolefonts`, and the X server's PCF, as `xfonts-terminus` installs it, gzipped
//! or not. Terminus is the one to want: sharp at every size from 12 to 32 pixels.

mod pcf;

use crate::{Image, Rect, Rgb, Surface};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

/// The body's size on a screen of the usual density, where none is set.
const BODY: f32 = 16.0;

/// A face and its bold, if there is one.
pub type Faced<'a> = (&'a Font, Option<&'a Font>);

/// How thick a drawn line is beside type `h` pixels tall.
fn line_width(h: i32) -> i32 {
    (h / 16).max(1)
}

pub struct Font {
    pub width: usize,
    pub height: usize,
    row_bytes: usize,
    glyphs: Vec<u8>,
    map: HashMap<char, usize>,
    count: usize,
}

fn gunzip(b: &[u8]) -> io::Result<Vec<u8>> {
    if b.len() < 18 || b[0] != 0x1f || b[1] != 0x8b || b[2] != 8 {
        return Err(io::Error::other("not gzip"));
    }
    let flags = b[3];
    let mut at = 10;
    if flags & 4 != 0 {
        let n = u16::from_le_bytes([b[at], b[at + 1]]) as usize;
        at += 2 + n;
    }
    for bit in [8u8, 16] {
        if flags & bit != 0 {
            while at < b.len() && b[at] != 0 {
                at += 1;
            }
            at += 1;
        }
    }
    if flags & 2 != 0 {
        at += 2;
    }
    let body = b.get(at..).ok_or_else(|| io::Error::other("gzip cut short"))?;
    miniz_oxide::inflate::decompress_to_vec(body).map_err(|e| io::Error::other(format!("gzip: {e:?}")))
}

impl Font {
    pub fn load(path: &Path) -> io::Result<Font> {
        let raw = std::fs::read(path)?;
        let data = if raw.starts_with(&[0x1f, 0x8b]) { gunzip(&raw)? } else { raw };
        Font::parse(&data).map_err(|e| io::Error::other(format!("{}: {e}", path.display())))
    }

    pub fn parse(d: &[u8]) -> Result<Font, String> {
        if d.starts_with(pcf::MAGIC) {
            return pcf::parse(d);
        }
        let u32at = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap()) as usize;
        if d.len() >= 32 && d[..4] == [0x72, 0xb5, 0x4a, 0x86] {
            let (hdr, flags, count, size, height, width) =
                (u32at(8), u32at(12), u32at(16), u32at(20), u32at(24), u32at(28));
            let end = hdr + count * size;
            let glyphs = d.get(hdr..end).ok_or("cut short")?.to_vec();
            let mut map = HashMap::new();
            if flags & 1 != 0 {
                // Each glyph's characters in UTF-8, then 0xFE and its sequences, ended by 0xFF.
                let mut g = 0;
                let mut at = end;
                let mut seq = false;
                let mut start = at;
                while at < d.len() && g < count {
                    match d[at] {
                        0xFF => {
                            if !seq {
                                add_utf8(&d[start..at], g, &mut map);
                            }
                            g += 1;
                            seq = false;
                            at += 1;
                            start = at;
                        }
                        0xFE => {
                            if !seq {
                                add_utf8(&d[start..at], g, &mut map);
                            }
                            seq = true;
                            at += 1;
                        }
                        _ => at += 1,
                    }
                }
            } else {
                for g in 0..count.min(256) {
                    map.insert(char::from(g as u8), g);
                }
            }
            Ok(Font { width, height, row_bytes: width.div_ceil(8), glyphs, map, count })
        } else if d.len() >= 4 && d[..2] == [0x36, 0x04] {
            let mode = d[2];
            let height = d[3] as usize;
            let count = if mode & 1 != 0 { 512 } else { 256 };
            let end = 4 + count * height;
            let glyphs = d.get(4..end).ok_or("cut short")?.to_vec();
            let mut map = HashMap::new();
            if mode & 2 != 0 {
                let mut g = 0;
                let mut at = end;
                let mut seq = false;
                while at + 1 < d.len() && g < count {
                    let u = u16::from_le_bytes([d[at], d[at + 1]]);
                    at += 2;
                    match u {
                        0xFFFF => {
                            g += 1;
                            seq = false;
                        }
                        0xFFFE => seq = true,
                        _ if !seq => {
                            if let Some(c) = char::from_u32(u as u32) {
                                map.entry(c).or_insert(g);
                            }
                        }
                        _ => {}
                    }
                }
            } else {
                for g in 0..256 {
                    map.insert(char::from(g as u8), g);
                }
            }
            Ok(Font { width: 8, height, row_bytes: 1, glyphs, map, count })
        } else {
            Err("not a PSF or PCF font".into())
        }
    }

    /// Takes `other`'s glyph for each character this font lacks, if their cells are the same.
    fn fill_from(&mut self, other: &Font) {
        if (self.width, self.height) != (other.width, other.height) {
            return;
        }
        let size = self.row_bytes * self.height;
        // Their glyph, and where it now is here: one glyph may draw several characters.
        let mut taken = HashMap::new();
        for (&c, &g) in &other.map {
            if self.map.contains_key(&c) {
                continue;
            }
            let Some(glyph) = other.glyphs.get(g * size..(g + 1) * size) else { continue };
            let here = *taken.entry(g).or_insert_with(|| {
                self.glyphs.truncate(self.count * size);
                self.glyphs.extend_from_slice(glyph);
                self.count += 1;
                self.count - 1
            });
            self.map.insert(c, here);
        }
    }

    fn glyph(&self, c: char) -> Option<&[u8]> {
        let g = self.map.get(&c).or_else(|| self.map.get(&'?')).copied()?;
        if g >= self.count {
            return None;
        }
        let size = self.row_bytes * self.height;
        self.glyphs.get(g * size..(g + 1) * size)
    }

    pub fn has(&self, c: char) -> bool {
        self.map.contains_key(&c)
    }

    /// Width in pixels of `s` at `scale` (each glyph pixel `scale` square).
    pub fn measure(&self, s: &str, scale: usize) -> i32 {
        (s.chars().count() * self.width * scale) as i32
    }

    /// Draws `s` with its top left at (x, y); returns the x after it.
    pub fn draw(&self, sf: &mut Surface, x: i32, y: i32, s: &str, c: Rgb, scale: usize) -> i32 {
        let mut cx = x;
        for ch in s.chars() {
            if let Some(g) = self.glyph(ch) {
                for row in 0..self.height {
                    for col in 0..self.width {
                        if g[row * self.row_bytes + col / 8] & (0x80 >> (col % 8)) != 0 {
                            let (px, py) = (cx + (col * scale) as i32, y + (row * scale) as i32);
                            for dy in 0..scale as i32 {
                                for dx in 0..scale as i32 {
                                    sf.put(px + dx, py + dy, c, 1.0);
                                }
                            }
                        }
                    }
                }
            }
            cx += (self.width * scale) as i32;
        }
        cx
    }

    /// As [`Font::draw`], but a cell a character whatever the font has: one it hasn't is a box,
    /// not a gap or a `?`. A space and a no-break space are left bare. From webber.
    pub fn write(&self, sf: &mut Surface, mut x: i32, y: i32, s: &str, c: Rgb, scale: usize) -> i32 {
        let (w, h) = ((self.width * scale) as i32, (self.height * scale) as i32);
        for ch in s.chars() {
            if !matches!(ch, ' ' | '\u{a0}') {
                if self.has(ch) {
                    self.draw(sf, x, y, ch.encode_utf8(&mut [0; 4]), c, scale);
                } else {
                    let t = line_width(h);
                    sf.frame(Rect::new(x + t, y + h / 8, w - 2 * t, h - h / 4), t, c);
                }
            }
            x += w;
        }
        x
    }

    /// As [`Font::write`], slanted, for emphasis, which Terminus has no italic for: each row of
    /// a letter moved over, more the higher it is, and the baseline's left where it was. A
    /// letter leans out of its cell, so draw the grounds first. From webber.
    pub fn slant(&self, sf: &mut Surface, mut x: i32, y: i32, s: &str, c: Rgb, scale: usize) -> i32 {
        let (w, h) = (self.width * scale, self.height * scale);
        let mut cell = Image::new(w, h);
        for ch in s.chars() {
            let mut buf = [0; 4];
            if !matches!(ch, ' ' | '\u{a0}') && self.has(ch) {
                cell.px.fill(0);
                // Any colour but the cell's own nothing: it's only looked for.
                self.draw(&mut cell.surface(), 0, 0, ch.encode_utf8(&mut buf), 0xff_ffff, scale);
                for (row, pixels) in cell.px.chunks(w).enumerate() {
                    let over = (h as i32 * 3 / 4 - row as i32).div_euclid(5);
                    for (col, _) in pixels.iter().enumerate().filter(|(_, p)| **p != 0) {
                        sf.put(x + col as i32 + over, y + row as i32, c, 1.0);
                    }
                }
            } else {
                self.write(sf, x, y, ch.encode_utf8(&mut buf), c, scale);
            }
            x += w as i32;
        }
        x
    }

    /// Draws `s` running up the screen (turned a quarter left), its baseline on the right:
    /// (x, y) is where the first character's bottom left lands.
    pub fn draw_up(&self, sf: &mut Surface, x: i32, y: i32, s: &str, c: Rgb) {
        let mut cy = y;
        for ch in s.chars() {
            if let Some(g) = self.glyph(ch) {
                for row in 0..self.height {
                    for col in 0..self.width {
                        if g[row * self.row_bytes + col / 8] & (0x80 >> (col % 8)) != 0 {
                            sf.put(x + row as i32, cy - col as i32 - 1, c, 1.0);
                        }
                    }
                }
            }
            cy -= self.width as i32;
        }
    }
}

fn add_utf8(b: &[u8], g: usize, map: &mut HashMap<char, usize>) {
    if let Ok(s) = std::str::from_utf8(b) {
        for c in s.chars() {
            map.entry(c).or_insert(g);
        }
    }
}

impl Font {
    /// Every pixel of every letter made two by two: a size past the largest there is, as sharp.
    pub fn doubled(&self) -> Font {
        let (width, row_bytes) = (self.width * 2, (self.width * 2).div_ceil(8));
        let mut glyphs = Vec::with_capacity(self.count * row_bytes * self.height * 2);
        for row in self.glyphs.chunks(self.row_bytes).take(self.count * self.height) {
            let mut wide = vec![0u8; row_bytes];
            for x in 0..width {
                if row[x / 16] & (0x80 >> (x / 2 % 8)) != 0 {
                    wide[x / 8] |= 0x80 >> (x % 8);
                }
            }
            glyphs.extend_from_slice(&wide);
            glyphs.extend_from_slice(&wide);
        }
        Font { width, height: self.height * 2, row_bytes, glyphs, map: self.map.clone(), count: self.count }
    }
}

/// A family of one font in several sizes, regular and bold, to pick from by pixel height.
pub struct Fonts {
    regular: Vec<Font>,
    bold: Vec<Font>,
}

/// Where Debian keeps the console's fonts.
pub const CONSOLE_FONTS: &str = "/usr/share/consolefonts";

/// Where Debian's `xfonts-terminus` puts its faces.
pub const X11_FONTS: &str = "/usr/share/fonts/X11/misc";

impl Fonts {
    /// Terminus from `dir` (default [`CONSOLE_FONTS`]): every `Uni2-Terminus*` and
    /// `Uni2-TerminusBold*` there, the VGA-shaped variants left out.
    pub fn terminus(dir: Option<&Path>) -> io::Result<Fonts> {
        let dir = dir.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(CONSOLE_FONTS));
        let mut regular = Vec::new();
        let mut bold = Vec::new();
        for e in std::fs::read_dir(&dir)? {
            let p = e?.path();
            let Some(n) = p.file_name().and_then(|n| n.to_str()) else { continue };
            if !n.starts_with("Uni2-Terminus") || n.contains("VGA") {
                continue;
            }
            let f = Font::load(&p)?;
            if n.starts_with("Uni2-TerminusBold") { bold.push(f) } else { regular.push(f) }
        }
        if regular.is_empty() && bold.is_empty() {
            return Err(io::Error::other(format!(
                "no Terminus fonts in {} (Debian: apt install console-setup-linux)",
                dir.display()
            )));
        }
        Ok(Fonts::by_height(regular, bold))
    }

    /// Terminus from `xfonts-terminus`'s PCF files in `dir` (default [`X11_FONTS`]): the Unicode
    /// faces, `ter-u*n` and `ter-u*b`, which hold far more characters than the console's. An
    /// error of kind `NotFound` when there are none, for a caller to fall back on
    /// [`Fonts::terminus`].
    pub fn terminus_pcf(dir: Option<&Path>) -> io::Result<Fonts> {
        let dir = dir.map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from(X11_FONTS));
        let none = || {
            io::Error::new(
                io::ErrorKind::NotFound,
                format!("no Terminus PCF fonts in {} (Debian: apt install xfonts-terminus)", dir.display()),
            )
        };
        let mut regular = Vec::new();
        let mut bold = Vec::new();
        for e in std::fs::read_dir(&dir)? {
            let p = e?.path();
            let Some(n) = p.file_name().and_then(|n| n.to_str()) else { continue };
            let n = n.strip_suffix(".gz").unwrap_or(n);
            let Some(face) = n.strip_prefix("ter-u").and_then(|n| n.strip_suffix("_unicode.pcf")) else {
                continue;
            };
            let set = if face.ends_with('n') {
                &mut regular
            } else if face.ends_with('b') {
                &mut bold
            } else {
                continue;
            };
            set.push(Font::load(&p)?);
        }
        if regular.is_empty() && bold.is_empty() {
            return Err(none());
        }
        Ok(Fonts::by_height(regular, bold))
    }

    /// Each face with the characters it lacks taken from `other`'s of the same size and weight.
    /// The PCF faces hold hundreds more than the console's, but not all the console's: filled
    /// from those, they lose none.
    pub fn filled_from(mut self, other: &Fonts) -> Fonts {
        for (mine, theirs) in [(&mut self.regular, &other.regular), (&mut self.bold, &other.bold)] {
            for face in mine {
                theirs.iter().for_each(|f| face.fill_from(f));
            }
        }
        self
    }

    /// With each size doubled that comes out past the largest, so that a dense screen has sizes
    /// to choose among: Terminus's 32 goes on to 36, 40, 44, 48, 56 and 64.
    pub fn with_doubled(mut self) -> Fonts {
        for set in [&mut self.regular, &mut self.bold] {
            let largest = set.iter().map(|f| f.height).max().unwrap_or(0);
            let more: Vec<Font> = set.iter().filter(|f| f.height * 2 > largest).map(Font::doubled).collect();
            set.extend(more);
            set.sort_by_key(|f| f.height);
        }
        self
    }

    fn by_height(mut regular: Vec<Font>, mut bold: Vec<Font>) -> Fonts {
        regular.sort_by_key(|f| f.height);
        bold.sort_by_key(|f| f.height);
        Fonts { regular, bold }
    }

    /// For a terminal's grid on a screen of `w` × `h` pixels: the largest regular Terminus that
    /// still gives at least `cols` × `rows` cells (else the smallest there is), with its bold of
    /// the same size where there is one. Drawn at its own pixels, never scaled.
    pub fn for_grid(&self, w: usize, h: usize, cols: usize, rows: usize) -> (&Font, Option<&Font>) {
        let set = if self.regular.is_empty() { &self.bold } else { &self.regular };
        let f = set.iter().rev().find(|f| w / f.width >= cols && h / f.height >= rows).unwrap_or(&set[0]);
        (f, self.bold_of(f))
    }

    /// The regular Terminus `height` pixels tall (`--font 24`), with its bold, if there is one.
    pub fn sized(&self, height: usize) -> Option<(&Font, Option<&Font>)> {
        let set = if self.regular.is_empty() { &self.bold } else { &self.regular };
        set.iter().find(|f| f.height == height).map(|f| (f, self.bold_of(f)))
    }

    fn bold_of(&self, f: &Font) -> Option<&Font> {
        self.bold.iter().find(|b| (b.width, b.height) == (f.width, f.height))
    }

    /// The body's size for a screen of this scale: the size there is nearest 16 pixels times
    /// it, the smaller of two as near. Never by a window's width. From webber; ask
    /// [`Fonts::with_doubled`] for the sizes past 32.
    pub fn auto_size(&self, scale: f32) -> usize {
        let want = BODY * scale;
        let far = |h: &usize| (*h as f32 - want).abs();
        let have = (8..=64).filter(|&h| self.sized(h).is_some());
        have.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap_or(BODY as usize)
    }

    /// The body's face at `body` pixels, and two levels of heading's: the sizes there are
    /// nearest one and a half times it and one and a quarter, never smaller than the body,
    /// each with its bold. From webber.
    pub fn faces(&self, body: usize) -> Result<[Faced<'_>; 3], String> {
        let have: Vec<usize> = (8..=64).filter(|&h| self.sized(h).is_some()).collect();
        let near = |to: usize| {
            // In quarters of a pixel, so it's all whole numbers. Of two as near, the smaller.
            let at = have.iter().filter(|&&h| h >= body).min_by_key(|&&h| (4 * h).abs_diff(to));
            at.and_then(|&h| self.sized(h))
        };
        let all = || have.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        let none = || format!("no Terminus {body} among the fonts, which have {}", all());
        let plain = self.sized(body).ok_or_else(none)?;
        Ok([plain, near(6 * body).ok_or_else(none)?, near(5 * body).ok_or_else(none)?])
    }

    /// The largest font no taller than `px` (or the smallest there is), and the whole-number
    /// scale that brings it nearest to `px` past the largest size.
    pub fn pick(&self, px: f32, bold: bool) -> (&Font, usize) {
        let set = if bold && !self.bold.is_empty() { &self.bold } else { &self.regular };
        let set = if set.is_empty() { &self.bold } else { set };
        let largest = set.last().unwrap();
        if px > largest.height as f32 * 1.5 {
            let scale = (px / largest.height as f32).round().max(1.0) as usize;
            return (largest, scale);
        }
        let f = set.iter().rev().find(|f| f.height as f32 <= px + 0.5).unwrap_or(&set[0]);
        (f, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_doubled_face_has_each_pixel_four_times() {
        // Two glyphs ten wide and two tall, so a row is two bytes and doubled is three.
        let mut map = HashMap::new();
        map.insert('a', 0);
        map.insert('b', 1);
        let glyphs = vec![0x80, 0x40, 0x00, 0x00, 0x00, 0x00, 0x40, 0x00];
        let f = Font { width: 10, height: 2, row_bytes: 2, glyphs, map, count: 2 };
        let d = f.doubled();
        assert_eq!((d.width, d.height, d.row_bytes), (20, 4, 3));
        assert_eq!(d.glyph('a').unwrap(), [0xc0, 0, 0x30, 0xc0, 0, 0x30, 0, 0, 0, 0, 0, 0]);
        assert_eq!(d.glyph('b').unwrap(), [0, 0, 0, 0, 0, 0, 0x30, 0, 0, 0x30, 0, 0]);
        // Past the largest only, each once.
        let sizes = Fonts::by_height(vec![f.doubled(), f], Vec::new()).with_doubled();
        assert_eq!(sizes.regular.iter().map(|f| f.height).collect::<Vec<_>>(), [2, 4, 8]);
    }

    /// A font of one glyph, a column down the left of an 8 by 16 cell.
    fn bar() -> Font {
        let map = HashMap::from([('l', 0)]);
        Font { width: 8, height: 16, row_bytes: 1, glyphs: vec![0x80; 16], map, count: 1 }
    }

    #[test]
    fn a_missing_letter_is_a_box_and_a_slanted_one_leans_right_at_the_top() {
        let f = bar();
        for k in [1, 2] {
            let (w, h) = (8 * k, 16 * k);
            let ink = |draw: &dyn Fn(&mut Surface)| {
                let mut img = Image::new(4 * w, h);
                draw(&mut img.surface());
                let px = img.px;
                move |x: usize, y: usize| px[y * 4 * w + x] != 0
            };
            let at = ink(&|s| assert_eq!(f.write(s, 0, 0, " x\u{a0}l", 7, k), 4 * w as i32));
            // The spaces bare, `x` a frame an eighth in from top and bottom, `l` as it is.
            assert!((0..w).all(|x| (0..h).all(|y| !at(x, y))));
            assert!(at(w + k, h / 8) && at(2 * w - k - 1, h - h / 8 - 1) && !at(w + w / 2, h / 2));
            assert!((0..h).all(|y| at(3 * w, y)));
            let at = ink(&|s| {
                f.slant(s, w as i32, 0, "l", 7, k);
            });
            let left = |y: usize| (0..4 * w).find(|&x| at(x, y)).unwrap();
            assert_eq!(left(h * 3 / 4), w, "the baseline where it was");
            assert!(left(0) > w && left(h - 1) < w);
            assert!((1..h).all(|y| left(y) <= left(y - 1)));
        }
    }

    #[test]
    fn the_size_goes_by_the_scale_and_headings_are_bigger_still() {
        let sizes = [16, 18, 20, 24, 28, 32];
        let fonts = Fonts::by_height(sizes.map(|h| Font { height: h, ..bar() }).into(), Vec::new());
        let at = [0.5, 1.0, 1.1, 1.25, 1.5, 1.75, 2.0, 9.0].map(|s| fonts.auto_size(s));
        assert_eq!(at, [16, 16, 18, 20, 24, 28, 32, 32]);
        let heights = |body| fonts.faces(body).map(|f| f.map(|(f, _)| f.height));
        assert_eq!(heights(16), Ok([16, 24, 20]));
        assert_eq!(heights(32), Ok([32, 32, 32]));
        assert_eq!(
            heights(17).unwrap_err(),
            "no Terminus 17 among the fonts, which have 16, 18, 20, 24, 28, 32"
        );
    }

    #[test]
    fn pcf_faces_are_found_by_name_and_read_gzipped_or_not() {
        let dir = std::env::temp_dir().join(format!("ui-paint-pcf-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let none = Fonts::terminus_pcf(Some(&dir)).err().unwrap();
        assert_eq!(none.kind(), io::ErrorKind::NotFound);
        let face = pcf::tests::file(0);
        // A gzip of one stored block: all that's asked of it is to be unpacked.
        let mut gz = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff, 1];
        gz.extend((face.len() as u16).to_le_bytes());
        gz.extend((!(face.len() as u16)).to_le_bytes());
        gz.extend(&face);
        gz.extend([0; 8]);
        std::fs::write(dir.join("ter-u16n_unicode.pcf.gz"), &gz).unwrap();
        std::fs::write(dir.join("ter-u16b_unicode.pcf"), &face).unwrap();
        std::fs::write(dir.join("ter-u16n_iso-8859-1.pcf.gz"), b"not read").unwrap();
        let fs = Fonts::terminus_pcf(Some(&dir)).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        let (f, b) = fs.sized(4).unwrap();
        assert!(f.has('é') && b.is_some_and(|b| b.has('é')));
        assert_eq!((fs.regular.len(), fs.bold.len()), (1, 1));
    }

    #[test]
    fn a_face_takes_what_it_lacks_from_one_of_its_size() {
        // PSF1, 2 high: glyph 0 is 'A' and glyph 1 both 'B' and 'b'.
        let psf1 = |height: u8, rows: [u8; 2]| {
            let mut d = vec![0x36, 0x04, 2, height];
            let mut glyphs = vec![0; 256 * height as usize];
            glyphs[0] = rows[0];
            glyphs[height as usize] = rows[1];
            d.extend(glyphs);
            for u in [0x41u16, 0xFFFF, 0x42, 0x62, 0xFFFF] {
                d.extend(u.to_le_bytes());
            }
            Font::parse(&d).unwrap()
        };
        let mut face = psf1(2, [1, 2]);
        face.map.remove(&'B');
        face.map.remove(&'b');
        face.fill_from(&psf1(3, [7, 8]));
        assert!(!face.has('B'), "not from another size");
        face.fill_from(&psf1(2, [3, 4]));
        assert_eq!(face.glyph('A'), Some(&[1, 0][..]), "its own are kept");
        assert_eq!(face.glyph('B'), Some(&[4, 0][..]));
        assert_eq!(face.glyph('b'), face.glyph('B'));
        assert_eq!(face.count, 257, "a glyph drawing two characters is taken once");
    }

    /// The same design from two packages: where both are installed, the PCF faces draw ASCII
    /// as the console's do, and filled from those lack nothing they have. The grave accent is
    /// left out: Terminus 4.49 redrew it from 18 px up, and a system may have that in one
    /// package and 4.48 in the other (Ubuntu 26.04).
    #[test]
    fn the_pcf_terminus_agrees_with_the_consoles() {
        if !Path::new(X11_FONTS).join("ter-u16n_unicode.pcf.gz").exists()
            || !Path::new(CONSOLE_FONTS).join("Uni2-Terminus16.psf.gz").exists()
        {
            return;
        }
        let psf = Fonts::terminus(None).unwrap();
        let pcf = Fonts::terminus_pcf(None).unwrap();
        for (bold, consoles) in [(false, &psf.regular), (true, &psf.bold)] {
            for console in consoles {
                let (regular, b) = pcf.sized(console.height).unwrap();
                let f = if bold { b.unwrap() } else { regular };
                assert_eq!(f.width, console.width, "{}", console.height);
                for c in (' '..='~').filter(|&c| c != '`') {
                    assert_eq!(f.glyph(c), console.glyph(c), "{c:?} at {} {bold}", console.height);
                }
            }
        }
        let filled = pcf.filled_from(&psf);
        for console in &psf.regular {
            let (f, b) = filled.sized(console.height).unwrap();
            assert!(b.is_some(), "a bold at {}", console.height);
            assert!(console.map.keys().all(|&c| f.has(c)), "{}", console.height);
        }
    }

    #[test]
    fn psf2_with_unicode_table() {
        // Two glyphs of 8 × 2: glyph 0 for 'A', glyph 1 for 'B' and 'b'.
        let mut d = vec![0x72, 0xb5, 0x4a, 0x86];
        for v in [0u32, 32, 1, 2, 2, 2, 8] {
            d.extend(v.to_le_bytes());
        }
        d.extend([0xff, 0x81, 0x18, 0x18]);
        d.extend(b"A\xffBb\xff");
        let f = Font::parse(&d).unwrap();
        assert_eq!((f.width, f.height), (8, 2));
        assert_eq!(f.glyph('A'), Some(&[0xff, 0x81][..]));
        assert_eq!(f.glyph('b'), Some(&[0x18, 0x18][..]));
    }

    #[test]
    fn the_systems_terminus_loads_if_installed() {
        if !Path::new(CONSOLE_FONTS).join("Uni2-Terminus16.psf.gz").exists() {
            return;
        }
        let fs = Fonts::terminus(None).unwrap();
        let (f, s) = fs.pick(16.0, false);
        assert_eq!((f.height, s), (16, 1));
        assert!(f.has('—') && f.has('·') && f.has('A'));
        let (f, s) = fs.pick(64.0, true);
        assert_eq!((f.height, s), (32, 2));
        let (f, b) = fs.for_grid(1920, 1080, 80, 24);
        assert_eq!((f.width, f.height), (16, 32), "120 × 33 on 1920 × 1080");
        assert_eq!(b.map(|b| (b.width, b.height)), Some((16, 32)));
        let (f, _) = fs.for_grid(800, 480, 80, 24);
        assert_eq!((f.width, f.height), (10, 20), "80 × 24 on 800 × 480");
        assert_eq!(fs.sized(24).map(|(f, _)| f.width), Some(12));
        assert!(fs.sized(25).is_none());
    }
}
