use super::*;
use rtrb::RingBuffer;

/// A callback with rings of its own, and the other ends for the test.
struct Rig {
    rt: Rt,
    ctrl: Arc<Control>,
    cap_headers: Consumer<BlockHeader>,
    cap_samples: Consumer<f32>,
    play_headers: Producer<PlayHeader>,
    play_samples: Producer<f32>,
    n_in: usize,
}

const N: usize = 256; // frames per period

fn rig(n_in: usize, routes: Vec<Route>, cap_periods: usize) -> Rig {
    let ctrl = Arc::new(Control::default());
    let (cap_samples_p, cap_samples) = RingBuffer::new(cap_periods * N * n_in);
    let (cap_headers_p, cap_headers) = RingBuffer::new(64);
    let (play_samples, play_samples_c) = RingBuffer::new(8 * PBLOCK * n_in);
    let (play_headers, play_headers_c) = RingBuffer::new(8);
    let rings = RtRings {
        cap_headers: cap_headers_p,
        cap_samples: cap_samples_p,
        play_headers: play_headers_c,
        play_samples: play_samples_c,
    };
    Rig {
        rt: Rt::new(n_in, 1, 0, ctrl.clone(), rings, routes, 48000),
        ctrl,
        cap_headers,
        cap_samples,
        play_headers,
        play_samples,
        n_in,
    }
}

/// A track in the mix, whose direct out is output d.
fn mix(d: usize) -> Route {
    Route { direct: d, left: 0.5, right: 0.25 }
}

impl Rig {
    /// Queues a playback block of seek seek at pos: track c's sample k is c*1000 + pos + k.
    fn feed(&mut self, seek: u32, pos: i64) {
        for c in 0..self.n_in {
            for k in 0..PBLOCK {
                self.play_samples.push((c as i64 * 1000 + pos + k as i64) as f32).unwrap();
            }
        }
        self.play_headers.push(PlayHeader { seek, pos }).unwrap();
    }

    /// One period with inputs at 0.5, 0.25…; the outputs it played.
    /// Every track has its direct out: at least the monitor's two and one a track.
    fn period(&mut self, outs: usize) -> Vec<Vec<f32>> {
        let outs = outs.max(2 + self.n_in);
        let ins: Vec<Vec<f32>> = (0..self.n_in).map(|c| vec![1.0 / (c + 2) as f32; N]).collect();
        let ins: Vec<&[f32]> = ins.iter().map(|v| v.as_slice()).collect();
        let mut o: Vec<Vec<f32>> = vec![vec![9.0; N]; outs];
        let mut refs: Vec<&mut [f32]> = o.iter_mut().map(|v| v.as_mut_slice()).collect();
        self.rt.period(N, &ins, &mut refs, 0);
        o
    }

    /// The next capture block's header, with its samples checked and dropped.
    fn block(&mut self) -> Option<BlockHeader> {
        let h = self.cap_headers.pop().ok()?;
        let chunk = self.cap_samples.read_chunk(h.frames as usize * self.n_in).unwrap();
        let (a, _) = chunk.as_slices();
        assert_eq!(a[0], 0.5, "input 1's samples come first");
        chunk.commit_all();
        Some(h)
    }
}

#[test]
fn stopped_it_captures_and_plays_nothing() {
    let mut r = rig(2, vec![mix(2), mix(3)], 8);
    let o = r.period(2);
    assert!(o.iter().all(|v| v.iter().all(|&x| x == 0.0)), "the outputs are cleared");
    let h = r.block().unwrap();
    assert!(!h.rolling && h.frames == N as u32 && h.dropped == 0);
}

#[test]
fn cues_then_rolls_on_its_clock() {
    let mut r = rig(2, vec![mix(2), Route { direct: 3, left: 0.0, right: 0.0 }], 8);
    r.ctrl.play_mask.store(0b11, Ordering::Relaxed);
    r.ctrl.seek(1, true, 5000);
    r.period(3); // takes the seek
    r.period(3); // cueing: nothing queued yet, the position waits
    assert!(r.block().is_some_and(|h| !h.rolling));
    assert!(r.block().is_some_and(|h| !h.rolling));
    r.feed(1, 5000);
    let o = r.period(3);
    let h = r.block().unwrap();
    assert!(h.rolling && h.q == 5000 && h.seek == 1, "{h:?}");
    // The first period fades in from 0: frame k plays k/N of the sample.
    assert_eq!(o[3][0], 0.0);
    let k = 100;
    let want = (k as f32 / N as f32) * (1000.0 + 5000.0 + k as f32);
    assert!((o[3][k] - want).abs() < 0.5, "direct out {} vs {want}", o[3][k]);
    assert!((o[0][k] - 0.5 * (k as f32 / N as f32) * (5000.0 + k as f32)).abs() < 0.5, "mix left");
    assert!(o[1][k] > 0.0 && o[1][k] < o[0][k], "mix right at a quarter");
    let own = (k as f32 / N as f32) * (5000.0 + k as f32);
    assert!((o[2][k] - own).abs() < 0.5, "track 1, in the mix, on its own direct out at full level");
    assert!(h.play_peak[1] > 6000.0, "played peaks: {}", h.play_peak[1]);
    // Then full gain, one period on.
    let o = r.period(3);
    assert_eq!(r.block().unwrap().q, 5000 + N as i64);
    assert_eq!(o[3][0], 1000.0 + 5000.0 + N as f32);
}

#[test]
fn muted_tracks_are_silent_but_peaks_are_measured() {
    let mut r = rig(2, vec![mix(2), mix(3)], 8);
    r.ctrl.play_mask.store(0b10, Ordering::Relaxed); // only track 2 heard
    r.ctrl.seek(1, true, 0);
    r.period(2);
    r.feed(1, 0);
    r.period(2);
    let o = r.period(2);
    r.block();
    let h = r.block().unwrap();
    assert!(h.play_peak[0] > 0.0, "track 1's peak, though it isn't heard");
    // Only track 2's samples (1000 + pos) reach the mix.
    assert_eq!(o[0][0], 0.5 * (1000.0 + N as f32));
}

#[test]
fn mute_silences_a_track_everywhere_and_its_peak_is_still_measured() {
    let mut r = rig(2, vec![mix(2), Route { direct: 3, left: 0.0, right: 0.0 }], 8);
    r.ctrl.play_mask.store(0b11, Ordering::Relaxed);
    r.ctrl.mute_mask.store(0b10, Ordering::Relaxed); // track 2, on its own out
    r.ctrl.seek(1, true, 0);
    r.period(3);
    r.feed(1, 0);
    r.period(3);
    let o = r.period(3);
    r.block();
    let h = r.block().unwrap();
    assert!(h.play_peak[1] > 1000.0, "track 2's peak, though it's muted");
    assert_eq!(o[3][0], 0.0, "its own out is silent too");
    assert_eq!(o[0][0], 0.5 * N as f32, "track 1 in the mix as it was");
}

#[test]
fn a_flipped_track_plays_inverted_ramping_through_zero() {
    // Both tracks in the mix and on their own outs; track 2 is flipped part way.
    let mut r = rig(2, vec![mix(2), mix(3)], 8);
    r.ctrl.play_mask.store(0b11, Ordering::Relaxed);
    r.ctrl.seek(1, true, 0);
    r.period(3);
    r.feed(1, 0);
    r.period(3);
    let before = r.period(3); // steady: positions N..2N
    assert_eq!(before[3][0], 1000.0 + N as f32);
    assert_eq!(before[0][0], 0.5 * N as f32 + 0.5 * (1000.0 + N as f32), "both in the mix");
    r.ctrl.flip_mask.store(0b10, Ordering::Relaxed);
    let during = r.period(3); // the gain goes from +1 to -1 over the period
    let (start, mid) = (during[3][0], during[3][N / 2]);
    assert!(start > 1000.0, "it starts as it was: {start}");
    let at_mid = 1000.0 + (2 * N + N / 2) as f32;
    assert!(mid.abs() < at_mid * 0.02, "it passes through zero in the middle, not a jump: {mid}");
    let after = r.period(3); // steady: positions 3N..4N
    let v = 1000.0 + 3.0 * N as f32;
    assert_eq!(after[3][0], -v, "its own out is inverted");
    assert_eq!(after[2][0], 3.0 * N as f32, "the other track is as it was");
    assert_eq!(after[0][0], 0.5 * 3.0 * N as f32 - 0.5 * v, "and the mix has it inverted");
    r.feed(1, PBLOCK as i64); // the next block, for the periods after the first one's end
    r.ctrl.flip_mask.store(0, Ordering::Relaxed);
    r.period(3);
    let back = r.period(3);
    assert_eq!(back[3][0], 1000.0 + 5.0 * N as f32, "flipped back, it plays as recorded");
}

#[test]
fn the_monitor_mix_has_its_level_and_latches_a_clip() {
    let mut r = rig(1, vec![Route { direct: 2, left: 1.0, right: 1.0 }], 8);
    r.ctrl.play_mask.store(1, Ordering::Relaxed);
    r.ctrl.seek(1, true, 0);
    r.period(2);
    r.feed(1, 0);
    r.period(2);
    // Rolling from 0 last period: this one plays position N, at full level.
    let full = r.period(2)[0][0];
    assert_eq!(full, N as f32);
    assert!(r.ctrl.mix_clip.load(Ordering::Relaxed), "samples of hundreds are past full scale");
    // −6.02 dB: half, from the next period on (this one ramps to it).
    r.ctrl.mix_centi_db.store(-602, Ordering::Relaxed);
    r.feed(1, PBLOCK as i64);
    let ramp = r.period(2);
    assert_eq!(ramp[0][0], N as f32 * 2.0, "the ramp starts where the level was");
    let half = r.period(2)[0][0];
    assert!((half - N as f32 * 3.0 / 2.0).abs() < 0.5, "{half}");
}

#[test]
fn a_late_block_is_silence_and_the_clock_goes_on() {
    let mut r = rig(1, vec![mix(2)], 8);
    r.ctrl.play_mask.store(1, Ordering::Relaxed);
    r.ctrl.seek(1, true, 0);
    r.period(2);
    r.feed(1, 0);
    for _ in 0..4 {
        r.period(2); // 4 periods of 256: the one block of 1024
    }
    r.ctrl.grace.store(0, Ordering::Relaxed);
    let o = r.period(2); // nothing queued for 1024..1280
    assert!(o[0].iter().all(|&x| x == 0.0));
    assert_eq!(r.ctrl.underruns.load(Ordering::Relaxed), 1);
    let qs: Vec<i64> = std::iter::from_fn(|| r.block()).filter(|h| h.rolling).map(|h| h.q).collect();
    assert_eq!(qs, [0, 256, 512, 768, 1024], "the position advances regardless");
    r.feed(1, 1280); // blocks are placed by the position they carry
    let o = r.period(2);
    assert_eq!(r.block().unwrap().q, 1280);
    assert_eq!(o[0][10], 0.5 * (1280.0 + 10.0));
}

#[test]
fn a_seek_fades_out_then_drops_the_old_blocks() {
    let mut r = rig(1, vec![mix(2)], 16);
    r.ctrl.play_mask.store(1, Ordering::Relaxed);
    r.ctrl.seek(1, true, 0);
    r.period(2);
    r.feed(1, 0);
    r.feed(1, 1024);
    r.period(2);
    r.period(2);
    // A locate to 48000 while old blocks are still queued.
    r.ctrl.seek(2, true, 48000);
    r.feed(2, 48000);
    let o = r.period(2); // fades out over this period, from position 512
    assert!(o[0][0] > 0.0 && o[0][N - 1] < o[0][0] / 10.0, "fading out: {} … {}", o[0][0], o[0][N - 1]);
    // The next period drops the old blocks, finds the new one there, and rolls at once, fading
    // in from 0.
    let o = r.period(2);
    assert!(
        o[0][0] == 0.0 && o[0][N - 1] > 0.49 * 48000.0,
        "fading in at 48000 (left gain 0.5): {} … {}",
        o[0][0],
        o[0][N - 1]
    );
    r.period(2);
    let hs: Vec<BlockHeader> = std::iter::from_fn(|| r.block()).collect();
    let rolled: Vec<(u32, i64)> = hs.iter().filter(|h| h.rolling).map(|h| (h.seek, h.q)).collect();
    assert_eq!(rolled, [(1, 0), (1, 256), (1, 512), (2, 48000), (2, 48256)]);
}

#[test]
fn stop_fades_out_and_stops() {
    let mut r = rig(1, vec![mix(2)], 8);
    r.ctrl.play_mask.store(1, Ordering::Relaxed);
    r.ctrl.seek(1, true, 0);
    r.period(2);
    r.feed(1, 0);
    r.period(2);
    r.ctrl.seek(2, false, 0);
    r.period(2); // the fade
    let o = r.period(2);
    assert!(o[0].iter().all(|&x| x == 0.0));
    let rolled = std::iter::from_fn(|| r.block()).filter(|h| h.rolling).count();
    assert_eq!(rolled, 2, "the period played and the fade-out");
}

#[test]
fn a_full_capture_ring_counts_the_dropped_frames() {
    let mut r = rig(1, vec![mix(2)], 2); // room for two periods
    for _ in 0..4 {
        r.period(2);
    }
    assert_eq!(r.ctrl.dropped.load(Ordering::Relaxed), 2 * N as i64);
    assert_eq!(r.block().unwrap().dropped, 0);
    assert_eq!(r.block().unwrap().dropped, 0);
    assert!(r.block().is_none());
    r.period(2);
    assert_eq!(r.block().unwrap().dropped, 2 * N as u32, "the next block says what was lost before it");
}

/// Two tracks, two mixes: outputs 0–1 the first mix, 2–3 the second (the control room's), then
/// the direct outs 4 and 5. Playing, from two blocks (eight periods) where every sample of track
/// 1 is 1 and of track 2 is 2; the rings' other ends.
struct TwoMixes {
    rt: Rt,
    ctrl: Arc<Control>,
    play_samples: Producer<f32>,
    play_headers: Producer<PlayHeader>,
    _cap: (Consumer<BlockHeader>, Consumer<f32>),
}

fn two_mixes() -> TwoMixes {
    let ctrl = Arc::new(Control::default());
    let (cap_samples_p, cap_samples) = RingBuffer::new(8 * N * 2);
    let (cap_headers_p, cap_headers) = RingBuffer::new(64);
    let (mut play_samples, play_samples_c) = RingBuffer::new(8 * PBLOCK * 2);
    let (mut play_headers, play_headers_c) = RingBuffer::new(8);
    let rings = RtRings {
        cap_headers: cap_headers_p,
        cap_samples: cap_samples_p,
        play_headers: play_headers_c,
        play_samples: play_samples_c,
    };
    let routes = vec![Route { direct: 4, left: 0.0, right: 0.0 }, Route { direct: 5, left: 0.0, right: 0.0 }];
    let rt = Rt::new(2, 2, 1, ctrl.clone(), rings, routes, 48000);
    ctrl.play_mask.store(0b11, Ordering::Relaxed);
    ctrl.seek(1, true, 0);
    for pos in [0, PBLOCK as i64] {
        for c in 0..2 {
            for _ in 0..PBLOCK {
                play_samples.push((c + 1) as f32).unwrap();
            }
        }
        play_headers.push(PlayHeader { seek: 1, pos }).unwrap();
    }
    TwoMixes { rt, ctrl, play_samples, play_headers, _cap: (cap_headers, cap_samples) }
}

impl TwoMixes {
    fn period(&mut self) -> Vec<Vec<f32>> {
        let ins = [vec![0.0; N], vec![0.0; N]];
        let ins: Vec<&[f32]> = ins.iter().map(|v| v.as_slice()).collect();
        let mut o = vec![vec![9.0; N]; 6];
        let mut refs: Vec<&mut [f32]> = o.iter_mut().map(|v| v.as_mut_slice()).collect();
        self.rt.period(N, &ins, &mut refs, 0);
        o
    }
}

#[test]
fn each_mix_has_its_gains_and_solo_is_the_control_rooms() {
    let mut t = two_mixes();
    let ctrl = t.ctrl.clone();
    ctrl.mix_gains.set(0, 0, 1.0, 0.0); // track 1 left in the first mix
    ctrl.mix_gains.set(0, 1, 0.0, 1.0); // track 2 right
    ctrl.mix_gains.set(1, 0, 0.5, 0.5); // both in the middle of the second, at half
    ctrl.mix_gains.set(1, 1, 0.5, 0.5);
    t.period(); // takes the seek
    t.period(); // fades in, and the gains ramp from 0
    let o = t.period();
    assert_eq!((o[0][0], o[1][0]), (1.0, 2.0), "the first mix: track 1 left, track 2 right");
    assert_eq!((o[2][0], o[3][0]), (1.5, 1.5), "the second: both, at half");
    assert_eq!((o[4][0], o[5][0]), (1.0, 2.0), "the direct outs at full level");
    // SOLO track 2: the control room's mix hears it alone, from the next period; the other
    // mix doesn't change.
    ctrl.solo_mask.store(0b10, Ordering::Relaxed);
    let o = t.period();
    assert_eq!(o[2][0], 1.5, "the ramp starts where it was");
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (1.0, 1.0), "track 2 alone in the control room's");
    assert_eq!((o[0][0], o[1][0]), (1.0, 2.0), "the first mix as it was");
    // A fader moved: a ramp over one period, then the level.
    ctrl.solo_mask.store(0, Ordering::Relaxed);
    ctrl.mix_gains.set(0, 0, 0.25, 0.0);
    let o = t.period();
    assert!(o[0][N / 2] < 1.0 && o[0][N / 2] > 0.25, "ramping: {}", o[0][N / 2]);
    let o = t.period();
    assert_eq!(o[0][0], 0.25);
    // The second mix's output level (docs/monitor-page.md): −6.02 dB halves it from the next
    // period, the first mix and the direct outs as they were; then off.
    for c in 0..2 {
        for _ in 0..PBLOCK {
            t.play_samples.push((c + 1) as f32).unwrap();
        }
    }
    t.play_headers.push(PlayHeader { seek: 1, pos: 2 * PBLOCK as i64 }).unwrap();
    ctrl.mix_out_centi[1].store(-602, Ordering::Relaxed);
    let o = t.period();
    assert_eq!(o[2][0], 1.5, "the ramp starts where it was");
    // Each mix's peak, what goes out after its level, kept until taken (docs/screen.md).
    assert_eq!(ctrl.take_mix_peak(1), 1.5, "the ramp's first sample, the loudest");
    ctrl.take_mix_peak(0);
    let o = t.period();
    assert!((o[2][0] - 0.75).abs() < 0.001 && (o[3][0] - 0.75).abs() < 0.001, "{} {}", o[2][0], o[3][0]);
    assert_eq!((o[0][0], o[4][0], o[5][0]), (0.25, 1.0, 2.0), "the first mix and the direct outs");
    assert!((ctrl.take_mix_peak(1) - 0.75).abs() < 0.001);
    let first = o[0][..N].iter().chain(&o[1][..N]).fold(0f32, |p, v| p.max(v.abs()));
    assert_eq!(ctrl.take_mix_peak(0), first, "the first mix's: the louder of its pair");
    assert_eq!((ctrl.take_mix_peak(1), ctrl.take_mix_peak(0)), (0.0, 0.0), "taken: 0 until the next period");
    ctrl.mix_out_centi[1].store(MIX_OUT_OFF, Ordering::Relaxed);
    t.period();
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (0.0, 0.0), "off");
    assert_eq!(o[0][0], 0.25);
    ctrl.take_mix_peak(1);
    t.period();
    assert_eq!(ctrl.take_mix_peak(1), 0.0, "off: nothing goes out");
}

#[test]
fn mono_sums_the_control_rooms_mix() {
    // Track 1 hard left and track 2 hard right in both mixes.
    let mut t = two_mixes();
    for m in 0..2 {
        t.ctrl.mix_gains.set(m, 0, 1.0, 0.0);
        t.ctrl.mix_gains.set(m, 1, 0.0, 1.0);
    }
    t.period(); // takes the seek
    t.period(); // fades in
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (1.0, 2.0));
    // MONO: (L+R)/2 on both sides of the control room's mix, ramped over a period; the other
    // mix and the direct outs as they were.
    t.ctrl.mono.store(true, Ordering::Relaxed);
    let o = t.period();
    assert!(o[2][N / 2] > 1.0 && o[2][N / 2] < 1.5, "ramping: {}", o[2][N / 2]);
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (1.5, 1.5), "mono");
    assert_eq!(
        (o[0][0], o[1][0], o[4][0], o[5][0]),
        (1.0, 2.0, 1.0, 2.0),
        "the first mix and the direct outs"
    );
    // SOLO track 2 with it: track 2 alone, in the middle at half.
    t.ctrl.solo_mask.store(0b10, Ordering::Relaxed);
    t.period();
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (1.0, 1.0));
    t.ctrl.solo_mask.store(0, Ordering::Relaxed);
    t.ctrl.mono.store(false, Ordering::Relaxed);
    t.period();
    let o = t.period();
    assert_eq!((o[2][0], o[3][0]), (1.0, 2.0), "stereo again");
}

/// The loudest sample of a period's outputs i and i + 1.
fn loudest(o: &[Vec<f32>], i: usize) -> f32 {
    o[i].iter().chain(&o[i + 1]).fold(0.0, |m, v| m.max(v.abs()))
}

/// Periods of winding at speed, said at each; the loudest of the control room's in the last.
fn wind_for(t: &mut TwoMixes, periods: usize, speed: f32) -> f32 {
    let mut last = 0.0;
    for _ in 0..periods {
        t.ctrl.wind(speed);
        let o = t.period();
        assert_eq!((loudest(&o, 0), loudest(&o, 4)), (0.0, 0.0), "the performers' mix and the direct outs");
        last = loudest(&o, 2);
    }
    last
}

#[test]
fn a_wind_is_heard_in_the_control_room_alone() {
    let mut t = two_mixes(); // the second is the control room's
    t.ctrl.seek(2, false, 0);
    assert_eq!(wind_for(&mut t, 100, 8.0), 0.0, "off until it's turned on");
    t.ctrl.wind_level.0.store(-3600, Ordering::Relaxed);
    let v = wind_for(&mut t, 200, 8.0);
    assert!((0.005..0.08).contains(&v), "about -36 dBFS: {v}");
    // STOP: it runs down, not at once, and then there's nothing at all.
    assert!(wind_for(&mut t, 4, 0.0) > 0.0);
    assert_eq!(wind_for(&mut t, 200, 0.0), 0.0);
    // REW too, and turned off as it winds.
    assert!(wind_for(&mut t, 200, -8.0) > 0.005);
    t.ctrl.wind_level.0.store(MIX_OUT_OFF, Ordering::Relaxed);
    assert_eq!(wind_for(&mut t, 8, -8.0), 0.0, "20 ms is 4 periods");
}

#[test]
fn play_cuts_the_whir_and_a_stuck_engine_ends_it() {
    let mut t = two_mixes();
    t.ctrl.wind_level.0.store(-3600, Ordering::Relaxed);
    t.ctrl.seek(2, false, 0);
    assert!(wind_for(&mut t, 200, 8.0) > 0.005);
    // Nobody says the speed again: it stops by itself, after half a second and its run-down.
    let mut last = 1.0;
    for _ in 0..300 {
        last = loudest(&t.period(), 2);
    }
    assert_eq!(last, 0.0);
    // PLAY, with the speed as it was: cut while it cues, so it's gone before the tape's heard.
    assert!(wind_for(&mut t, 200, 8.0) > 0.005);
    t.ctrl.seek(3, true, 0);
    assert_eq!(wind_for(&mut t, 8, 8.0), 0.0);
}

#[test]
fn the_whir_is_never_captured() {
    let mut r = rig(2, vec![mix(2), mix(3)], 512);
    r.ctrl.wind_level.0.store(-2000, Ordering::Relaxed);
    for _ in 0..200 {
        r.ctrl.wind(8.0);
        r.period(4);
    }
    let mut blocks = 0;
    while let Ok(h) = r.cap_headers.pop() {
        let chunk = r.cap_samples.read_chunk(h.frames as usize * 2).unwrap();
        let (a, b) = chunk.as_slices();
        assert!(a.iter().chain(b).all(|v| *v == 0.5 || *v == 1.0 / 3.0), "the inputs, and no more");
        chunk.commit_all();
        blocks += 1;
    }
    assert!(blocks > 0);
}

const TONE: f32 = 0.25;
/// 5 ms at 48 kHz.
const FADE: usize = 240;

/// Track 1, a 440 Hz tone at the position it's played at, to its own output and into one mix, in
/// periods of any length.
struct Tone {
    rt: Rt,
    ctrl: Arc<Control>,
    play: crate::Playback,
    capture: crate::Capture,
    seek: u32,
    at: i64,
    /// The mix's left, and the track's own output, from the start.
    heard: [Vec<f32>; 2],
    /// Each period's seek, position and whether it rolled.
    said: Vec<(u32, i64, bool)>,
}

impl Tone {
    fn new(fade: Option<usize>) -> Tone {
        let ctrl = Arc::new(Control::default());
        let (ends, capture, play) =
            crate::rings(crate::Sizes { tracks: 1, extra: 0, rate: 48_000, shortest: 16, seconds: 0.2 });
        let rt =
            Rt::new(1, 1, 0, ctrl.clone(), ends, vec![Route { direct: 2, left: 0.5, right: 0.5 }], 48_000);
        let rt = if let Some(f) = fade { rt.with_fade(f) } else { rt };
        ctrl.play_mask.store(1, Ordering::Relaxed);
        Tone { rt, ctrl, play, capture, seek: 0, at: 0, heard: Default::default(), said: Vec::new() }
    }

    fn seek(&mut self, on: bool, pos: i64) {
        (self.seek, self.at) = (self.seek + 1, pos);
        self.ctrl.seek(self.seek, on, pos);
    }

    fn period(&mut self, n: usize) {
        while self.play.space() {
            let tone = |k| TONE * ((self.at + k) as f32 * std::f32::consts::TAU * 440.0 / 48_000.0).sin();
            self.play.write(self.seek, self.at, &(0..PBLOCK as i64).map(tone).collect::<Vec<_>>());
            self.at += PBLOCK as i64;
        }
        let mut o = vec![vec![9.0f32; n]; 3];
        let mut outs: Vec<&mut [f32]> = o.iter_mut().map(|v| v.as_mut_slice()).collect();
        self.rt.period(n, &[&vec![0.0; n]], &mut outs, 0);
        self.heard[0].extend(&o[0]);
        self.heard[1].extend(&o[2]);
        let h = self.capture.read(&mut Vec::new()).unwrap();
        self.said.push((h.seek, h.q, h.rolling));
    }

    /// So many frames, in periods of n.
    fn run(&mut self, frames: usize, n: usize) {
        assert_eq!(frames % n, 0);
        (0..frames / n).for_each(|_| self.period(n));
    }
}

/// The loudest of x above 5 kHz from a frame on, in dB under the tone: a click, and not the tone itself. As
/// vkro's trial of its streams measures a switch.
fn click(x: &[f32], from: usize) -> f64 {
    let mut x: Vec<f64> = x.iter().map(|v| *v as f64).collect();
    let high = dsp_biquad::Biquad::highpass(5000.0, std::f64::consts::FRAC_1_SQRT_2, 48_000.0);
    high.run(&mut x);
    high.run(&mut x);
    20.0 * (x[from..].iter().fold(0.0f64, |m, v| m.max(v.abs())) / TONE as f64).log10()
}

/// What can be pressed as the tape plays, and its name.
type Change = (&'static str, fn(&mut Tone));
const CHANGES: [Change; 6] = [
    ("a mute", |t| t.ctrl.mute_mask.store(1, Ordering::Relaxed)),
    ("a punch", |t| t.ctrl.play_mask.store(0, Ordering::Relaxed)),
    ("a flip", |t| t.ctrl.flip_mask.store(1, Ordering::Relaxed)),
    ("a fader", |t| t.ctrl.mix_gains.set(0, 0, 0.0, 0.0)),
    ("the mix off", |t| t.ctrl.mix_out_centi[0].store(MIX_OUT_OFF, Ordering::Relaxed)),
    ("a stop", |t| t.seek(false, 0)),
];

/// The worst click of a change, over where in the tone's cycle it comes, at a period.
fn worst(fade: Option<usize>, n: usize, change: fn(&mut Tone)) -> f64 {
    let at = |start: i64| {
        let mut t = Tone::new(fade);
        t.seek(true, start);
        t.run(4096, n);
        change(&mut t);
        t.run(2048, n);
        t.heard.iter().map(|x| click(x, 3000)).fold(f64::MIN, f64::max)
    };
    (0..12).map(|k| at(k * 9)).fold(f64::MIN, f64::max)
}

#[test]
fn a_fade_of_its_own_length_doesnt_click_at_any_period() {
    for (what, change) in CHANGES {
        for n in [32, 64, 128, 256, 512] {
            let db = worst(Some(FADE), n, change);
            println!("{what} at {n}: {db:.1} dB");
            assert!(db < -45.0, "{what} at {n}: {db:.1} dB");
        }
    }
    // The measure hears what it's for: a fade of one period, at the shortest, is over vkro's -40.
    let db = worst(None, 32, CHANGES[0].1);
    println!("a mute in a period of 32: {db:.1} dB");
    assert!(db > -40.0, "{db:.1}");
}

/// Where a seek's first period is, once the one before has faded: it waits a period at most, for its blocks to
/// reach the head of the ring.
fn first_of(seek: u32, after: &[(u32, i64, bool)]) -> i64 {
    let i = after.iter().position(|s| s.2).unwrap();
    assert!(i <= 1 && after[i].0 == seek, "{after:?}");
    after[i].1
}

#[test]
fn a_locate_fades_out_then_in_over_its_own_length() {
    for n in [32, 64, 128, 256, 512] {
        let mut t = Tone::new(Some(FADE));
        t.seek(true, 0);
        t.run(4096, n);
        let played = t.said.last().unwrap().1 + n as i64;
        t.seek(true, 48_000);
        t.run(2048, n);
        let db = click(&t.heard[1], 3000);
        println!("a locate at {n}: {db:.1} dB");
        assert!(db < -45.0, "at {n}: {db:.1} dB");
        // The old place is played on for as many periods as the fade takes, and then the new one from its start.
        let after = &t.said[4096 / n..];
        let old = FADE.div_ceil(n);
        for (i, s) in after[..old].iter().enumerate() {
            assert_eq!(*s, (1, played + (i * n) as i64, true));
        }
        assert_eq!(first_of(2, &after[old..]), 48_000, "at {n}");
        let gone = 4096 + FADE;
        assert!(t.heard[1][gone..4096 + old * n].iter().all(|v| *v == 0.0), "silent once it has faded");
    }
}

#[test]
fn the_last_of_two_jumps_in_one_fade_wins() {
    let mut t = Tone::new(Some(FADE));
    t.seek(true, 0);
    t.run(4096, 32);
    t.seek(true, 48_000);
    t.run(96, 32);
    t.seek(true, 96_000);
    t.run(1024, 32);
    let after = &t.said[4096 / 32..];
    assert!(after[..8].iter().all(|s| s.0 == 1 && s.2), "the fade isn't begun again: {after:?}");
    assert_eq!(first_of(3, &after[8..]), 96_000);
    assert!(click(&t.heard[1], 3000) < -45.0);
}

/// The same things pressed at the same frames sound the same to the bit, however it's cut into periods.
#[test]
fn a_fade_of_its_own_length_is_the_same_at_any_period() {
    let heard = |periods: &[usize]| {
        let mut t = Tone::new(Some(FADE));
        t.seek(true, 1000);
        t.period(512);
        let mut periods = periods.iter().cycle();
        for step in 0..12 {
            match step {
                2 => t.ctrl.mute_mask.store(1, Ordering::Relaxed),
                3 => t.ctrl.mute_mask.store(0, Ordering::Relaxed),
                5 => t.ctrl.mix_gains.set(0, 0, 0.1, 0.9),
                6 => t.ctrl.flip_mask.store(1, Ordering::Relaxed),
                8 => t.ctrl.mix_centi_db.store(-777, Ordering::Relaxed),
                10 => t.seek(false, 0),
                _ => {}
            }
            let mut left = 512;
            while left > 0 {
                let n = left.min(*periods.next().unwrap());
                t.period(n);
                left -= n;
            }
        }
        t.heard
    };
    let whole = heard(&[512]);
    assert!(whole[0].iter().any(|v| v.abs() > 0.05));
    for periods in [&[32][..], &[64], &[240], &[256], &[17, 64, 100, 5]] {
        assert!(heard(periods) == whole, "in periods of {periods:?}");
    }
}
