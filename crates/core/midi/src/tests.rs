use crate::{Batch, Midi, Parser, Short, Tempo, Timebase, msg};

#[test]
fn every_channel_message_round_trips_in_both_forms() {
    for st in 0x80..=0xEFu8 {
        let b: &[u8] = if (0xC0..=0xDF).contains(&st) { &[st, 5] } else { &[st, 5, 99] };
        let s = Short::from_bytes(b).unwrap();
        assert_eq!(s.as_bytes(), b);
        assert_eq!(s.channel(), Some(st & 0x0F));
        assert_eq!(s.to_midi().bytes(), b);
        assert_eq!(Parser::default().feed(b), [s.to_midi()]);
    }
}

#[test]
fn short_takes_one_whole_message_and_nothing_else() {
    for bad in [&[][..], &[0x40], &[0x90, 60], &[0x90, 60, 90, 1], &[0x90, 0x80, 1], &[0xF0, 0xF7], &[0xF7]] {
        assert_eq!(Short::from_bytes(bad), None, "{bad:02X?}");
    }
    assert_eq!(Short::from_bytes(&msg::CLOCK).unwrap().channel(), None);
    assert_eq!(Short::from_bytes(&msg::CLOCK).unwrap().to_midi(), Midi::System(vec![0xF8]));
    assert_eq!(Short::from_bytes(&[0xF6]).unwrap().on_channel(3).as_bytes(), [0xF6]);
    let moved = Short::from_bytes(&msg::note_on(0, 60, 1)).unwrap().on_channel(9);
    assert_eq!(moved.as_bytes(), [0x99, 60, 1]);
}

#[test]
fn messages_mask_what_a_byte_cannot_say() {
    assert_eq!(msg::note_off(17, 200), [0x81, 72, 0x40]);
    assert_eq!(Midi::Cc { ch: 16, cc: 0x80, value: 0xFF }.bytes(), [0xB0, 0, 0x7F]);
    assert_eq!(msg::bend(0, 8192), [0xE0, 0, 0x40]);
    assert_eq!(msg::song_position(200), [0xF2, 72, 1]);
}

#[test]
fn a_batch_sorts_by_frame_and_keeps_the_order_pushed() {
    let mut b = Batch::with_capacity(8, 64);
    assert!(b.push(1, 20, &[0x90, 1, 1]));
    assert!(b.push(0, 5, &[0x80, 2, 2]));
    assert!(b.push(1, 5, &[0x90, 2, 2]));
    assert!(b.push(0, 0, &msg::CLOCK));
    b.sort();
    let got: Vec<_> = b.iter().map(|e| (e.frame, e.port, e.bytes[0])).collect();
    assert_eq!(got, [(0, 0, 0xF8), (5, 0, 0x80), (5, 1, 0x90), (20, 1, 0x90)]);
}

#[test]
fn a_full_batch_refuses_and_counts() {
    let mut b = Batch::with_capacity(2, 4);
    assert!(b.push(0, 0, &[1, 2, 3]));
    assert!(!b.push(0, 0, &[1, 2, 3]), "no room for the bytes");
    assert!(!b.push(0, 0, &[]));
    assert!(b.push(0, 0, &[1]));
    assert!(!b.push(0, 0, &[1]), "no room for the event");
    assert_eq!((b.len(), b.dropped()), (2, 3));
    b.clear();
    assert!(b.is_empty() && b.dropped() == 0 && b.push(0, 0, &[1]));
}

#[test]
fn ticks_and_frames_agree_and_do_not_drift() {
    let t = Timebase::new(48_000, 960, Tempo::DEFAULT).unwrap();
    // 120 a minute: a quarter is half a second.
    assert_eq!(t.frame_of(960), 24_000);
    assert_eq!(t.tick_at(24_000), 960);
    assert_eq!(t.tick_at(23_999), 959);
    // A day in, still exact.
    assert_eq!(t.frame_of(960 * 2 * 86_400), 48_000 * 86_400);
    // A tempo that doesn't divide: the frame found is the first that has the tick.
    let t = Timebase::new(44_100, 960, Tempo::from_bpm(133.0).unwrap()).unwrap();
    for tick in (0..100_000).step_by(7).chain([u64::from(u32::MAX) * 1000]) {
        let f = t.frame_of(tick);
        assert!(t.tick_at(f) >= tick, "{tick}");
        assert!(f == 0 || t.tick_at(f - 1) < tick, "{tick}");
    }
}

#[test]
fn a_tempo_in_hundredths_comes_back_from_a_file() {
    for hundredths in 2000..=40_000u32 {
        let t = Tempo::from_bpm(f64::from(hundredths) / 100.0).unwrap();
        assert_eq!((t.bpm() * 100.0).round() as u32, hundredths);
    }
    assert_eq!(Tempo::from_bpm(0.0), None);
    assert_eq!(Tempo::from_bpm(f64::NAN), None);
    assert_eq!(Tempo::from_us(0), None);
    assert_eq!(Tempo::from_us(1 << 24), None);
    assert_eq!(Timebase::new(0, 960, Tempo::DEFAULT), None);
}
