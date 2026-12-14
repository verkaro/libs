use core_midi::{Short, msg};

use crate::{Body, Chunk, Event, Smf, from_timed, timed};

/// Written by csvmidi (`testdata/README.md`).
const FILES: [&[u8]; 2] = [include_bytes!("../testdata/notes.mid"), include_bytes!("../testdata/type0.mid")];

fn short(b: &[u8]) -> Body {
    Body::Channel(Short::from_bytes(b).unwrap())
}

#[test]
fn another_programs_files_round_trip_byte_for_byte() {
    for file in FILES {
        assert_eq!(Smf::parse(file).unwrap().to_bytes().unwrap(), file);
    }
}

#[test]
fn what_another_program_wrote_is_what_is_read() {
    let f = Smf::parse(FILES[0]).unwrap();
    assert_eq!((f.format, f.ticks_per_quarter(), f.tracks().count()), (1, Some(960), 3));
    let tracks: Vec<Vec<_>> = f.tracks().map(|t| timed(t).collect()).collect();
    assert_eq!(tracks[0][1].1.as_tempo(), Some(500_000));
    assert_eq!(*tracks[0].last().unwrap(), (7680, &Body::end_of_track()));
    assert_eq!(*tracks[1][2].1, short(&msg::note_on(0, 60, 90)));
    // A note on with velocity 0 stays one: pairing is the reader's business.
    assert!(tracks[1].contains(&(960, &short(&msg::note_on(0, 60, 0)))));
    assert!(tracks[1].contains(&(1920, &short(&msg::note_off_vel(0, 67, 33)))));
    assert_eq!(*tracks[2][0].1, Body::SysEx(vec![126, 127, 9, 1, 247]));
    assert_eq!(tracks[2][3], (20_000, &Body::Escape(vec![1, 247])));
    assert_eq!(tracks[2][4].0, 3_000_000);
    // The file uses running status, so reading it took that.
    assert!(f.tracks().any(|t| t.iter().any(|e| e.running)));
}

#[test]
fn a_track_built_from_ticks_reads_back() {
    let events = vec![
        (0, Body::tempo(461_538)),
        (0, short(&msg::note_on(2, 60, 1))),
        (200, short(&msg::note_on(2, 60, 0))),
        (1 << 20, Body::end_of_track()),
    ];
    let track = from_timed(events.clone()).unwrap();
    let f = Smf { format: 0, division: 960, header_extra: vec![], chunks: vec![Chunk::Track(track)] };
    let back = Smf::parse(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(back, f);
    assert!(timed(back.tracks().next().unwrap()).eq(events.iter().map(|(at, b)| (*at, b))));
    assert!(from_timed([(5, Body::end_of_track()), (4, Body::end_of_track())]).is_err());
    assert!(from_timed([(1 << 28, Body::end_of_track())]).is_err());
}

#[test]
fn unknown_chunks_and_a_long_header_are_kept() {
    let mut bytes = b"MThd\0\0\0\x08\0\x01\0\x01\0\x60XY".to_vec();
    bytes.extend_from_slice(b"Junk\0\0\0\x03abc");
    bytes.extend_from_slice(b"MTrk\0\0\0\x04\0\xFF\x2F\0");
    let f = Smf::parse(&bytes).unwrap();
    assert_eq!(f.header_extra, b"XY");
    assert_eq!(f.chunks[0], Chunk::Other { id: *b"Junk", data: b"abc".to_vec() });
    assert_eq!(f.to_bytes().unwrap(), bytes);
}

/// One type 1 file of one track.
fn file(track: &[u8]) -> Vec<u8> {
    let mut bytes = b"MThd\0\0\0\x06\0\x01\0\x01\0\x60MTrk".to_vec();
    bytes.extend_from_slice(&(track.len() as u32).to_be_bytes());
    bytes.extend_from_slice(track);
    bytes
}

#[test]
fn a_sloppy_file_reads_and_is_written_properly() {
    // A padded delta, and running status carried across a meta event.
    let f = Smf::parse(&file(&[0x80, 0x00, 0x90, 60, 1, 0, 0xFF, 6, 0, 0, 60, 0, 0, 0xFF, 0x2F, 0])).unwrap();
    let t = f.tracks().next().unwrap();
    assert_eq!(t[2], Event::new(0, short(&msg::note_on(0, 60, 0))));
    let again = Smf::parse(&f.to_bytes().unwrap()).unwrap();
    assert_eq!(again, f);
    assert_eq!(
        f.to_bytes().unwrap(),
        file(&[0, 0x90, 60, 1, 0, 0xFF, 6, 0, 0, 0x90, 60, 0, 0, 0xFF, 0x2F, 0])
    );
}

#[test]
fn what_is_wrong_is_said_with_where() {
    let why = |b: &[u8]| Smf::parse(b).unwrap_err().to_string();
    assert_eq!(why(b"RIFF...."), "not a Standard MIDI File (at byte 0)");
    assert_eq!(why(b"MThd\0\0\0\x06\0\x02\0\x01\0\x60"), "a type 2 file; only 0 and 1 are read (at byte 8)");
    assert_eq!(why(b"MThd\0\0\0\x06\0\x00\0\x00\0\x60"), "a type 0 file has one track (at byte 8)");
    assert_eq!(why(&file(&[0, 60, 1])), "data with no status before it (at byte 23)");
    assert!(why(&file(&[0, 0x90, 60, 0x80])).starts_with("a data byte above 7F"));
    assert!(why(&file(&[0, 0xF8])).starts_with("status F8"));
    assert!(why(&file(&[0xFF, 0xFF, 0xFF, 0xFF, 0])).starts_with("a number longer"));
    assert!(why(&file(&[0, 0xFF, 1, 0x7F])).starts_with("the file is cut short"));
}

#[test]
fn what_no_file_can_say_is_refused() {
    let mut f = Smf { format: 0, division: 96, header_extra: vec![], chunks: vec![] };
    assert!(f.to_bytes().is_err(), "type 0 with no track");
    f.format = 1;
    f.chunks = vec![Chunk::Track(vec![Event::new(0, short(&msg::CLOCK))])];
    assert!(f.to_bytes().is_err(), "a system message");
    f.chunks = vec![Chunk::Track(vec![Event::new(1 << 28, Body::end_of_track())])];
    assert!(f.to_bytes().is_err(), "a delta too big");
}

#[test]
fn a_file_cut_or_spoiled_anywhere_is_words_and_never_a_panic() {
    for file in FILES {
        for n in 0..file.len() {
            let _ = Smf::parse(&file[..n]);
        }
        for seed in 0..20_000 {
            let mut b = file.to_vec();
            for k in 0..1 + seed % 4 {
                let at = (core_rng::draw(seed, k, 0, 0) * b.len() as f64) as usize;
                b[at] = (core_rng::draw(seed, k, 0, 1) * 256.0) as u8;
            }
            // What still reads can be written, and reads the same again.
            if let Ok(f) = Smf::parse(&b) {
                let out = f.to_bytes().unwrap();
                assert_eq!(Smf::parse(&out).unwrap(), f, "seed {seed}");
            }
        }
    }
}
