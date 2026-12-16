//! The keeper's logic without JACK: ports sorted, and the simulation playing what it's sent.
//! place's (`VENDORED.md`), with a player of the tests' own.

use std::sync::atomic::AtomicU32;
use std::time::Instant;

use super::*;

#[test]
fn ports_sort_the_sound_card_first_and_numbers_as_numbers() {
    let p = |n: &str, physical| PortInfo { name: n.into(), physical };
    let mut v = vec![
        p("dexter:in_02", false),
        p("other:in", false),
        p("system:playback_10", true),
        p("mixer:live_01", false),
        p("system:playback_2", true),
    ];
    sort_ports(&mut v);
    let names: Vec<&str> = v.iter().map(|i| i.name.as_str()).collect();
    assert_eq!(
        names,
        ["system:playback_2", "system:playback_10", "mixer:live_01", "dexter:in_02", "other:in"]
    );
}

/// A steady value while told to play one; its last sample left in `last`.
pub(crate) struct Steady {
    value: f32,
    last: Arc<AtomicU32>,
    done: Option<Box<[f32]>>,
}

impl Player for Steady {
    type In = (f32, Option<Box<[f32]>>);
    type Out = Box<[f32]>;

    fn take(&mut self, (v, b): Self::In) {
        self.value = v;
        self.done = b;
    }

    fn period(&mut self, l: &mut [f32], r: &mut [f32]) {
        l.fill(self.value);
        r.fill(-self.value);
        self.last.store(l[l.len() - 1].to_bits(), Ordering::Relaxed);
    }

    fn done(&mut self) -> Option<Box<[f32]>> {
        self.done.take()
    }
}

#[test]
fn the_simulation_plays_what_its_sent_and_hands_back_what_its_done_with() {
    let last = Arc::new(AtomicU32::new(0));
    let l2 = last.clone();
    let audio =
        Audio::sim("brr", BTreeSet::new(), move |_| Steady { value: 0.0, last: l2.clone(), done: None });
    let start = Instant::now();
    while !audio.attached() {
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(audio.rate(), SIM_RATE);
    thread::sleep(Duration::from_millis(50));
    assert_eq!(f32::from_bits(last.load(Ordering::Relaxed)), 0.0, "nothing unasked");
    audio.send((0.5, Some(vec![0.0; 1000].into_boxed_slice())));
    let start = Instant::now();
    while f32::from_bits(last.load(Ordering::Relaxed)) != 0.5 {
        assert!(start.elapsed() < Duration::from_secs(3), "played");
        thread::sleep(Duration::from_millis(10));
    }
    let (_, ports) = audio.ports();
    assert_eq!(ports[0].name, "system:playback_1");
    audio.stop();
}

/// A player whose every message takes the place of those waiting, and who says its own lines.
struct Latest;

static SAID: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

impl Player for Latest {
    type In = u32;
    type Out = ();
    fn take(&mut self, _: u32) {}
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
    fn supersedes(_: &u32, _: &u32) -> bool {
        true
    }
    fn say(client: &str, line: &str) {
        SAID.lock().unwrap().push(format!("{client} says {line}"));
    }
}

/// What waits for the player after these are sent, and the keeper that holds them.
fn waiting<P: Player>(send: impl IntoIterator<Item = P::In>, make: fn() -> P) -> Keeper<P> {
    let (tx, rx) = channel();
    let mut k = Keeper {
        name: "tool".into(),
        inputs: Inputs::default(),
        more: More::default(),
        status: Arc::default(),
        stop: Arc::default(),
        rx,
        links: BTreeSet::new(),
        waiting: VecDeque::new(),
        master: false,
        asked: None,
        make: Box::new(move |_| make()),
    };
    for m in send {
        tx.send(Msg::Play(m)).unwrap();
    }
    k.wait(Duration::ZERO);
    k
}

#[test]
fn a_message_waits_unless_the_player_says_a_later_one_takes_its_place() {
    let k = waiting([(0.1, None), (0.2, None), (0.3, None)], || Steady {
        value: 0.0,
        last: Arc::default(),
        done: None,
    });
    assert_eq!(k.waiting.iter().map(|m| m.0).collect::<Vec<_>>(), [0.1, 0.2, 0.3]);
    let k = waiting([1, 2, 3], || Latest);
    assert_eq!(k.waiting, [3]);
}

#[test]
fn the_keepers_lines_are_said_as_the_player_says_them() {
    waiting([], || Latest).note("attached");
    assert_eq!(*SAID.lock().unwrap(), ["tool says attached"]);
}

/// A player counting the periods it was handed MIDI for, and the periods played.
struct Counts(Arc<[AtomicU32; 2]>);

impl Player for Counts {
    type In = ();
    type Out = ();
    fn take(&mut self, _: ()) {}
    fn midi(&mut self, events: &Batch) {
        assert!(events.is_empty(), "nothing comes from the simulated keyboard");
        self.0[0].fetch_add(1, Ordering::Relaxed);
    }
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {
        self.0[1].fetch_add(1, Ordering::Relaxed);
    }
    fn done(&mut self) -> Option<()> {
        None
    }
}

#[test]
fn midi_is_handed_over_only_when_asked_for() {
    for midi in [false, true] {
        let counts: Arc<[AtomicU32; 2]> = Arc::default();
        let c = counts.clone();
        let link = ("system:midi_capture_1".to_string(), format!("synth:{MIDI_IN}"));
        let links = BTreeSet::from([link]);
        let audio = Audio::sim_with("synth", Inputs { midi }, links, move |_| Counts(c.clone()));
        let start = Instant::now();
        while counts[1].load(Ordering::Relaxed) < 4 {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(audio.midi_sources().len(), usize::from(midi));
        assert_eq!(audio.load(), 0.0);
        audio.stop();
        let [handed, played] = [0, 1].map(|i| counts[i].load(Ordering::Relaxed));
        assert_eq!(handed, if midi { played } else { 0 });
    }
}

/// Counts what it's told of its input.
struct Plugged(Arc<AtomicU32>);

impl Player for Plugged {
    type In = ();
    type Out = ();
    const AUDIO_IN: bool = true;
    fn take(&mut self, _: ()) {}
    fn input(&mut self, input: Option<&[f32]>) {
        assert!(input.is_none(), "nothing is heard in the simulation");
        self.0.fetch_add(1, Ordering::Relaxed);
    }
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
}

#[test]
fn the_simulation_has_an_input_to_plug_into() {
    let told = Arc::new(AtomicU32::new(0));
    let t = told.clone();
    let audio = Audio::sim("mogi", BTreeSet::new(), move |_| Plugged(t.clone()));
    let start = Instant::now();
    let wait = |ok: &dyn Fn() -> bool| {
        while !ok() {
            assert!(start.elapsed() < Duration::from_secs(3));
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&|| told.load(Ordering::Relaxed) > 0);
    assert_eq!(audio.audio_sources(), ["system:capture_1", "system:capture_2"]);
    assert!(!audio.fed());
    audio.want(BTreeSet::from([("system:capture_1".to_string(), format!("mogi:{AUDIO_IN}"))]));
    wait(&|| audio.fed());
    audio.want(BTreeSet::new());
    wait(&|| !audio.fed());
    audio.stop();
}

/// What the simulation told and took: frames rolled to, extra outputs asked for, and the MIDI
/// output's sinks.
struct Full {
    moves: VecDeque<Move>,
    seen: Arc<std::sync::Mutex<Seen>>,
}

#[derive(Default, Clone)]
struct Seen {
    at: Position,
    extra: [usize; 2],
    midi: usize,
}

impl Player for Full {
    type In = Move;
    type Out = ();
    fn take(&mut self, m: Move) {
        self.moves.push_back(m);
    }
    fn period(&mut self, _: &mut [f32], _: &mut [f32]) {}
    fn done(&mut self) -> Option<()> {
        None
    }
    fn position(&mut self, at: Position) {
        self.seen.lock().unwrap().at = at;
    }
    fn extra(&mut self, port: usize, out: &mut [f32]) {
        assert!(out.iter().all(|v| *v == 0.0), "silent unless written");
        out.fill(1.0);
        self.seen.lock().unwrap().extra[port] += 1;
    }
    fn midi_out(&mut self, out: &mut Batch) {
        assert!(out.is_empty(), "it comes empty");
        out.push(0, 0, &[0xf8]);
        self.seen.lock().unwrap().midi += 1;
    }
    fn moves(&mut self) -> Option<Move> {
        self.moves.pop_front()
    }
}

#[test]
fn the_simulation_has_more_outputs_midi_out_and_a_transport() {
    let seen: Arc<std::sync::Mutex<Seen>> = Arc::default();
    let s = seen.clone();
    let more = More { outs: vec!["kick".into(), "snare".into()], midi_out: true, transport: true };
    let audio = Audio::sim_more("drum", Inputs::default(), more, BTreeSet::new(), move |_| Full {
        moves: VecDeque::with_capacity(8),
        seen: s.clone(),
    });
    let start = Instant::now();
    let wait = |ok: &dyn Fn(Seen) -> bool| {
        while !ok(seen.lock().unwrap().clone()) {
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
    };
    wait(&|s| s.extra[1] > 2 && s.midi > 2);
    assert_eq!(seen.lock().unwrap().at, Position::default(), "stopped, unmoved");
    assert_eq!(audio.midi_sinks(), ["system:midi_playback_1"]);
    audio.send(Move::Locate(1000));
    audio.send(Move::Start);
    wait(&|s| s.at.rolling && s.at.frame > 1000);
    audio.send(Move::Stop);
    wait(&|s| !s.at.rolling);
    audio.stop();
}
