//! PCF, the X server's compiled bitmap font, which is how Debian's `xfonts-terminus` ships
//! Terminus: about 1,300 characters a face, where the console's PSF has 512. Only what a
//! fixed-width font with a Unicode (or Latin-1) encoding needs. Written here, 2026-12-13, for
//! webber.

use super::Font;
use std::collections::HashMap;

pub(super) const MAGIC: &[u8] = b"\x01fcp";

// The tables read.
const ACCELERATORS: u32 = 1 << 1;
const METRICS: u32 = 1 << 2;
const BITMAPS: u32 = 1 << 3;
const ENCODINGS: u32 = 1 << 5;
const BDF_ACCELERATORS: u32 = 1 << 8;

// A table's format word.
const GLYPH_PAD: u32 = 3;
const BYTE_MSB: u32 = 1 << 2;
const BIT_MSB: u32 = 1 << 3;
const SCAN_UNIT_SHIFT: u32 = 4;
const COMPRESSED: u32 = 0x100;

/// Past any bitmap font there is: a file that asks for more is broken.
const LARGEST: usize = 256;

fn short() -> String {
    "PCF cut short".into()
}

/// One table, read on from after its format word, in the byte order that word names.
struct Table<'a> {
    d: &'a [u8],
    format: u32,
}

impl<'a> Table<'a> {
    fn find(file: &'a [u8], kind: u32) -> Option<Result<Table<'a>, String>> {
        let le = |at: usize| Some(u32::from_le_bytes(file.get(at..at + 4)?.try_into().ok()?));
        let count = le(4)?.min(64) as usize;
        let entry = (0..count).map(|i| 8 + 16 * i).find(|&at| le(at) == Some(kind))?;
        let table = || {
            let offset = le(entry + 12)? as usize;
            Some(Table { format: le(offset)?, d: file.get(offset + 4..)? })
        };
        Some(table().ok_or_else(short))
    }

    fn bytes(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, rest) = self.d.split_at_checked(n).ok_or_else(short)?;
        self.d = rest;
        Ok(head)
    }

    fn i16(&mut self) -> Result<i32, String> {
        let b: [u8; 2] = self.bytes(2)?.try_into().unwrap();
        let msb = self.format & BYTE_MSB != 0;
        Ok(if msb { i16::from_be_bytes(b) } else { i16::from_le_bytes(b) }.into())
    }

    fn i32(&mut self) -> Result<i32, String> {
        let b: [u8; 4] = self.bytes(4)?.try_into().unwrap();
        let msb = self.format & BYTE_MSB != 0;
        Ok(if msb { i32::from_be_bytes(b) } else { i32::from_le_bytes(b) })
    }

    /// A count or an offset, which is never negative.
    fn size(&mut self) -> Result<usize, String> {
        usize::try_from(self.i32()?).map_err(|_| short())
    }
}

/// Where a glyph's ink lies against its origin, and how far it moves on.
struct Metric {
    left: i32,
    right: i32,
    advance: i32,
    ascent: i32,
    descent: i32,
}

fn metrics(mut t: Table) -> Result<Vec<Metric>, String> {
    let compressed = t.format & COMPRESSED != 0;
    let count = if compressed { t.i16()?.max(0) as usize } else { t.size()? };
    let mut all = Vec::new();
    for _ in 0..count {
        let [left, right, advance, ascent, descent] = if compressed {
            let b = t.bytes(5)?;
            std::array::from_fn(|i| i32::from(b[i]) - 0x80)
        } else {
            let m = [t.i16()?, t.i16()?, t.i16()?, t.i16()?, t.i16()?];
            t.i16()?; // attributes
            m
        };
        all.push(Metric { left, right, advance, ascent, descent });
    }
    Ok(all)
}

/// The glyphs' bitmaps, each row's first pixel made its first byte's top bit, and where each
/// glyph starts.
fn bitmaps(mut t: Table) -> Result<(Vec<u8>, Vec<usize>), String> {
    let count = t.size()?;
    let mut offsets = Vec::new();
    for _ in 0..count {
        offsets.push(t.size()?);
    }
    let sizes = [t.size()?, t.size()?, t.size()?, t.size()?];
    let mut data = t.bytes(sizes[(t.format & GLYPH_PAD) as usize])?.to_vec();
    let (byte, bit) = (t.format & BYTE_MSB != 0, t.format & BIT_MSB != 0);
    if byte != bit {
        let unit = 1 << ((t.format >> SCAN_UNIT_SHIFT) & 3);
        data.chunks_exact_mut(unit).for_each(<[u8]>::reverse);
    }
    if !bit {
        data.iter_mut().for_each(|b| *b = b.reverse_bits());
    }
    Ok((data, offsets))
}

/// Which glyph draws which character.
fn encodings(mut t: Table, glyphs: usize) -> Result<HashMap<char, usize>, String> {
    let (first_low, last_low, first_high, last_high) = (t.i16()?, t.i16()?, t.i16()?, t.i16()?);
    t.i16()?; // the default character
    let byte = 0..=255;
    if ![first_low, last_low, first_high, last_high].iter().all(|v| byte.contains(v)) {
        return Err("PCF encoding out of range".into());
    }
    let mut map = HashMap::new();
    for high in first_high..=last_high {
        for low in first_low..=last_low {
            let glyph = t.i16()? as u16;
            if glyph == 0xFFFF || usize::from(glyph) >= glyphs {
                continue;
            }
            if let Some(c) = char::from_u32((high << 8 | low) as u32) {
                map.insert(c, usize::from(glyph));
            }
        }
    }
    Ok(map)
}

pub(super) fn parse(file: &[u8]) -> Result<Font, String> {
    let table =
        |kind: u32, name: &str| Table::find(file, kind).unwrap_or_else(|| Err(format!("PCF with no {name}")));
    let mut lines =
        Table::find(file, BDF_ACCELERATORS).unwrap_or_else(|| table(ACCELERATORS, "accelerators"))?;
    lines.bytes(8)?; // flags
    let (ascent, descent) = (lines.i32()?, lines.i32()?);

    let metrics = metrics(table(METRICS, "metrics")?)?;
    let (data, offsets) = bitmaps(table(BITMAPS, "bitmaps")?)?;
    let pad = 1 << (table(BITMAPS, "bitmaps")?.format & GLYPH_PAD);
    let count = metrics.len();
    if offsets.len() != count {
        return Err("PCF metrics and bitmaps don't match".into());
    }
    let map = encodings(table(ENCODINGS, "encodings")?, count)?;

    let width = metrics.first().map_or(0, |m| m.advance);
    if metrics.iter().any(|m| m.advance != width) {
        return Err("not a fixed-width font".into());
    }
    let (width, height) = (width.max(0) as usize, ascent.saturating_add(descent).max(0) as usize);
    if !(1..=LARGEST).contains(&width) || !(1..=LARGEST).contains(&height) {
        return Err(format!("PCF cell of {width} × {height}"));
    }

    let row_bytes = width.div_ceil(8);
    let size = row_bytes * height;
    let mut glyphs = vec![0u8; count * size];
    for (g, (m, &at)) in metrics.iter().zip(&offsets).enumerate() {
        let across = (m.right - m.left).clamp(0, LARGEST as i32);
        let down = m.ascent.saturating_add(m.descent).clamp(0, LARGEST as i32);
        let stride = (across as usize).div_ceil(8).next_multiple_of(pad);
        for row in 0..down {
            let from = at.saturating_add(row as usize * stride);
            let ink = data.get(from..from.saturating_add(stride)).ok_or_else(short)?;
            // Placed in the cell by the baseline; what would hang outside it is dropped.
            let y = ascent - m.ascent + row;
            for col in 0..across {
                let x = m.left + col;
                if ink[col as usize / 8] & (0x80 >> (col % 8)) != 0
                    && (0..width as i32).contains(&x)
                    && (0..height as i32).contains(&y)
                {
                    glyphs[g * size + y as usize * row_bytes + x as usize / 8] |= 0x80 >> (x % 8);
                }
            }
        }
    }
    Ok(Font { width, height, row_bytes, glyphs, map, count })
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A font of one glyph, 'é', in a cell 10 wide and 4 tall with its baseline 3 down. The
    /// glyph is 9 × 2 of ink, one pixel in from the left, sitting on the baseline: its left
    /// and right pixels set in the upper row, its second in the lower.
    pub(crate) fn file(format: u32) -> Vec<u8> {
        let msb = format & BYTE_MSB != 0;
        let i16 = |v: i16| if msb { v.to_be_bytes() } else { v.to_le_bytes() };
        let i32 = |v: i32| if msb { v.to_be_bytes() } else { v.to_le_bytes() };

        let mut accel = vec![0u8; 8];
        for v in [3, 1, 0] {
            accel.extend(i32(v));
        }

        let mut metrics = Vec::new();
        let m: [i16; 5] = [1, 10, 10, 2, 0];
        if format & COMPRESSED != 0 {
            metrics.extend(i16(1));
            metrics.extend(m.map(|v| (v + 0x80) as u8));
        } else {
            metrics.extend(i32(1));
            for v in m.into_iter().chain([0]) {
                metrics.extend(i16(v));
            }
        }

        let pad = 1 << (format & GLYPH_PAD);
        let stride = 2usize.next_multiple_of(pad);
        let mut ink = vec![0u8; 2 * stride];
        ink[0] = 0x80; // column 0
        ink[1] = 0x80; // column 8
        ink[stride] = 0x40; // column 1, below
        if (format & BIT_MSB != 0) != msb {
            let unit = 1 << ((format >> SCAN_UNIT_SHIFT) & 3);
            ink.chunks_exact_mut(unit).for_each(<[u8]>::reverse);
        }
        if format & BIT_MSB == 0 {
            ink.iter_mut().for_each(|b| *b = b.reverse_bits());
        }
        let mut bitmaps = Vec::new();
        for v in [1, 0] {
            bitmaps.extend(i32(v));
        }
        for p in [1usize, 2, 4, 8] {
            bitmaps.extend(i32((2 * 2usize.next_multiple_of(p)) as i32));
        }
        bitmaps.extend(ink);

        let mut encodings = Vec::new();
        for v in [0xE8, 0xE9, 0, 0, 0, -1, 0] {
            encodings.extend(i16(v));
        }

        let tables = [(ACCELERATORS, accel), (METRICS, metrics), (BITMAPS, bitmaps), (ENCODINGS, encodings)];
        let mut out = MAGIC.to_vec();
        out.extend((tables.len() as u32).to_le_bytes());
        let mut at = out.len() + 16 * tables.len();
        let mut body = Vec::new();
        for (kind, table) in &tables {
            for v in [*kind, format, table.len() as u32 + 4, at as u32] {
                out.extend(v.to_le_bytes());
            }
            body.extend(format.to_le_bytes());
            body.extend(table);
            at += table.len() + 4;
        }
        out.extend(body);
        out
    }

    /// Every way a PCF may order its bits, bytes and rows.
    fn formats() -> Vec<u32> {
        let mut all = Vec::new();
        for order in [0, BYTE_MSB, BIT_MSB, BYTE_MSB | BIT_MSB] {
            for pad in 0..3 {
                for unit in 0..=pad {
                    for compressed in [0, COMPRESSED] {
                        all.push(order | pad | unit << SCAN_UNIT_SHIFT | compressed);
                    }
                }
            }
        }
        all
    }

    #[test]
    fn a_glyph_is_placed_in_its_cell_whatever_the_files_ordering() {
        for format in formats() {
            let f = parse(&file(format)).unwrap_or_else(|e| panic!("{format:#x}: {e}"));
            assert_eq!((f.width, f.height), (10, 4), "{format:#x}");
            // Columns 1 and 9 of the second row, column 2 of the third.
            let want: &[u8] = &[0, 0, 0x40, 0x40, 0x20, 0, 0, 0];
            assert_eq!(f.glyph('é'), Some(want), "{format:#x}");
            assert!(f.has('é') && !f.has('è'), "{format:#x}");
        }
    }

    #[test]
    fn a_broken_file_is_refused_and_never_panics() {
        let whole = file(BYTE_MSB | BIT_MSB);
        for n in 0..whole.len() {
            assert!(parse(&whole[..n]).is_err(), "cut to {n}");
        }
        for at in 0..whole.len() {
            let mut bent = whole.clone();
            bent[at] ^= 0xFF;
            let _ = parse(&bent);
        }
    }
}
