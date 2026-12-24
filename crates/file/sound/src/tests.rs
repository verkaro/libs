//! Sounds written and read back in a scratch folder: what's kept of them, what's refused and in
//! what words, and read from part way as from the start.

use super::*;
use core_scratch::Scratch;
use std::fs;

const ANY: Reads = Reads { who: "futz", rates: &[] };
const TAPE: Reads = Reads { who: "Tape", rates: &[44_100, 48_000, 88_200, 96_000, 176_400, 192_000] };

/// Two channels of 24-bit whole numbers, over their full scale, which a file holds exactly.
fn sides(n: usize) -> [Vec<f64>; 2] {
    let side = |by: usize| (0..n).map(|k| ((k * by) % 20_011) as f64 / 8_388_608.0 - 0.001).collect();
    [side(7), side(13)].map(|c: Vec<f64>| c.iter().map(|v| (v * 8_388_608.0).round() / 8_388_608.0).collect())
}

fn wav(path: &Path, rate: u32, format: Format, sides: &[Vec<f64>], bext: &Bext, chunks: &[Chunk]) {
    let f = File::create_new(path).unwrap();
    let mut w = Out::new(f, path.to_path_buf(), rate, format, sides.len(), bext, chunks).unwrap();
    // In blocks of uneven sizes, which make no difference.
    let n = sides[0].len();
    let mut at = 0;
    for size in [1, 700, 64, 5_000].iter().cycle() {
        let end = (at + size).min(n);
        w.write(&sides.iter().map(|c| &c[at..end]).collect::<Vec<_>>()).unwrap();
        at = end;
        if at == n {
            break;
        }
    }
    w.close().unwrap();
}

fn flac(path: &Path, rate: u32, sides: &[Vec<f64>]) {
    let x: Vec<Vec<i32>> =
        sides.iter().map(|c| c.iter().map(|v| (v * 8_388_608.0) as i32).collect()).collect();
    fs::write(path, file_flac::encode(&x, rate)).unwrap();
}

fn rest(s: &mut Source, channels: usize) -> Vec<Vec<f64>> {
    let mut outs = vec![vec![]; channels];
    while s.read(1_000, &mut outs).unwrap() == 1_000 {}
    outs
}

#[test]
fn what_is_kept_is_kept_in_its_order_and_written_back() {
    let d = Scratch::new("sound-kept");
    let chunk = |id: &[u8; 4], body: &[u8]| Chunk { id: *id, body: body.to_vec() };
    let mut bext = Bext::new();
    bext.set_time_reference(172_800_000);
    bext.push_history("A=PCM,F=48000,W=24");
    let (ixml, list) = (chunk(b"iXML", b"<BWFXML/>"), chunk(b"LIST", b"INFO"));
    let all = [
        chunk(b"JUNK", &[0; 28]),
        ixml.clone(),
        chunk(b"PEAK", &[1; 16]),
        chunk(b"levl", &[2; 8]),
        chunk(b"junk", &[0; 4]),
        list.clone(),
        chunk(b"PAD ", &[0; 6]),
    ];
    let x = sides(9_000);
    wav(&d.join("a.wav"), 48_000, Format::S24, &x, &bext, &all);
    let (h, mut s) = ANY.open(d.join("a.wav")).unwrap();
    assert_eq!((h.rate, h.channels, h.what.as_str(), h.had_bext), (48_000, 2, "WAV 24-bit", true));
    assert_eq!(h.bext, bext);
    assert_eq!(h.chunks, [ixml, list]);
    assert_eq!(rest(&mut s, 2), x);
    // And back, to float, by what was read.
    wav(&d.join("b.wav"), h.rate, Format::F32, &x, &h.bext, &h.chunks);
    let (b, mut s) = ANY.open(d.join("b.wav")).unwrap();
    assert_eq!((b.what.as_str(), &b.bext, &b.chunks), ("WAV 32-bit float", &h.bext, &h.chunks));
    assert_eq!(rest(&mut s, 2), x, "24 bits fit a float exactly");
    assert!(s.marks().is_empty());
}

#[test]
fn a_flac_reads_the_same_with_an_empty_bext() {
    let d = Scratch::new("sound-flac");
    let x = sides(9_000);
    flac(&d.join("a.flac"), 44_100, &x);
    let (h, mut s) = TAPE.open(d.join("a.flac")).unwrap();
    assert_eq!((h.rate, h.channels, h.what.as_str(), h.had_bext), (44_100, 2, "FLAC 24-bit", false));
    assert_eq!((h.bext, h.chunks), (Bext::new(), vec![]));
    assert_eq!(rest(&mut s, 2), x);
    assert_eq!(s.at(), 9_000);
}

#[test]
fn from_part_way_is_the_same_sound() {
    let d = Scratch::new("sound-part");
    let x = sides(20_000);
    let (w, f) = (d.join("a.wav"), d.join("a.flac"));
    wav(&w, 48_000, Format::S24, &x, &Bext::new(), &[]);
    flac(&f, 48_000, &x);
    for path in [&w, &f] {
        let (h, mut whole) = ANY.open(path).unwrap();
        rest(&mut whole, 2);
        assert_eq!(whole.marks().len() > 2, path == &f);
        for marks in [whole.marks(), &[]] {
            for from in [0, 1, 4_095, 4_096, 13_131, 19_999, 20_000] {
                let mut s = ANY.open_at(&h, from, marks).unwrap();
                assert_eq!(s.at(), from);
                let got = rest(&mut s, 2);
                assert!(got[0] == x[0][from as usize..] && got[1] == x[1][from as usize..], "{from}");
            }
            let mut past = ANY.open_at(&h, 30_000, marks).unwrap();
            assert_eq!(rest(&mut past, 2), [vec![], vec![]]);
        }
    }
}

#[test]
fn a_rate_the_tool_doesnt_take_is_refused_in_its_words() {
    let d = Scratch::new("sound-rates");
    let (w, f) = (d.join("a.wav"), d.join("a.flac"));
    wav(&w, 22_050, Format::S24, &sides(10), &Bext::new(), &[]);
    flac(&f, 22_050, &sides(10));
    for path in [w, f] {
        let e = TAPE.open(&path).err().unwrap();
        assert_eq!(e.kind(), io::ErrorKind::Unsupported);
        let list = "44.1, 48, 88.2, 96, 176.4 or 192 kHz";
        assert_eq!(e.to_string(), format!("{}: 22050 Hz, which Tape doesn't read ({list})", path.display()));
        let one = Reads { who: "x", rates: &[48_000] }.open(&path).err().unwrap().to_string();
        assert!(one.ends_with("(48 kHz)"), "{one}");
        assert_eq!(ANY.open(&path).unwrap().0.rate, 22_050);
    }
}

#[test]
fn what_wont_open_names_its_file_and_keeps_the_kind() {
    let d = Scratch::new("sound-bad");
    let said = |name: &str| {
        let e = ANY.open(d.join(name)).err().unwrap();
        assert!(e.to_string().contains(name), "{e}");
        e
    };
    assert_eq!(said("none.wav").kind(), io::ErrorKind::NotFound);
    for (name, bytes) in
        [("empty.wav", &b""[..]), ("text.wav", b"not a sound at all"), ("cut.flac", b"fLaC\0\0")]
    {
        fs::write(d.join(name), bytes).unwrap();
        said(name);
    }
    assert!(said("cut.flac").to_string().contains("not read as FLAC"));
}
