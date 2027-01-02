# Changes

What changed in an interface or a behaviour, newest first: a line for each, naming the crate and
what a tool has to do about it. Read it before moving a pin. Begun 2026-11-07; for before that,
the git log.

## 2027-01-02

- `dsp-control`: **new, the small things every unit had written for itself,** out of `dsp-mod` and ahead of `dsp-echo` (`BRIEF-futz-echo.md`,
  step E1): `row` (`switch`, `value`, `mix`), the rows of a control list; `by_id!(Settings, CONTROLS)`, which writes `set_by_id` and `held`;
  `fade`, a crossfade's sample; `retarget`, a ramp's new target if it is one; `settle` and `FLUSH`; and `Peaks`. Every unit in `dsp`, and
  `synth-fold`, `synth-lpg`, `synth-ladder` and `synth-spool`, are on them in place of their own. What each gives is the same to the bit,
  and its interface is too. It depends on `core-units` now. Nothing to do.
- `dsp-biquad`: **new: `First::lowpass`,** first order, −3 dB at its corner. `room-opening`'s `Wall` is the same filter and stays as it was,
  since its tangent is the machine's and not `libm`'s, and some corners would differ in the last bit. Nothing to do.
- `dsp-drive`, `dsp-crush`: their checks are assay specs, in `specs/`, 10 and 14 of them (`BRIEF-futz-drive.md`, step D5;
  `BRIEF-futz-crush.md`, step C4). Tests only, and what they give is the same to the bit. Nothing to do.
- `analyze-probe`: **new, for a crate's own tests: `Dials`, a spec that sets its unit,** by the recipe lines in its heading
  (`# drive.voicing = hard`); `not_run`, the specs in a folder that no test runs; and `Report::must_fail`, for a unit that's wrong
  on purpose. Out of `dsp-mod`'s tests, for three crates to share. Added to; nothing to do.

## 2027-01-01

- `web-ws`: **a server's `Writer::close` doesn't wait for a message that's stuck.** It waited for the write under way, 2 s or more with a client that reads nothing, and `web-serve` closes one that's
  fallen behind while it holds all its clients: so one stalled client stood every other still. Found by vkro's protocol 13. The write fails at once now. Nothing to do.
- `rec-sim`: **new: a simulated band and tape under a recorder's deck,** Dexter's, moved in for vkro's recorder. `SimAudio` is an `Audio` for `rec-deck`: a band plays into the inputs, its levels
  kept in memory, or recorded into a project's takes as tones. `demo` gives the takes the conformance scripts start from, by length and marks, and `record_demo` has the band on them too. What it
  plays is the same, to the bit. Nothing to do but for Dexter and vkro, whose own list of the demo's takes can go.

## 2026-12-31

- `rec-engine`: **a jump pressed just as frames are lost is kept.** A locate, a nudge or RTZ while playing, as the disk fell behind, left the deck where it was: `tracks::drain` placed the block after
  the lost frames by the old clock. **It changes what Dexter and vkro do,** for the better, with their next pin. Nothing to do; Dexter's `FIX-jump-undone.md` can go.
- `rec-engine`: **new: `Rt::with_fade`, how long a change of gain takes,** in frames, the same at every period: a mute, a punch, a fader, a flip, a start, and the fade before a stop or a seek, which waits
  for it. For vkro, 5 ms: a mute's click measures -56 dB under a 440 Hz tone at any period, where a fade of one period is -38 at 32. Left unsaid, a change takes the period it comes in, and what's played is the same to
  the bit, so Dexter has nothing to do.
- `rec-engine`: **new: what a recorder works out from its samples, with no JACK in it,** from Dexter's `crates/jack`, for vkro's recorder. `rt::Rt` is the audio callback over
  plain slices: the tape into the mixes and each track's own output, the whir, and the capture. `rings` makes the rings either side of it, sized for the period it's given, and
  `feeder::run` reads the take ahead. Each recorder keeps its own client and calls these. What's played and captured is the same. Nothing to do but for Dexter and vkro.
  And `tracks::Tracks`, a backend's recording half: a punch's windows, the lead-in's history, the tails, and when to seek; with `tracks::drain`, which hands each captured
  block to the deck. Where a recording goes is asked of the recorder, by its `Placing`: as a punch opens, and again at each block, where "as it was" is the default.
  For vkro, and none of it used by Dexter: a block is cut where a track's place moves in it (`Placing::arrived`, `part`); the lead-in's history keeps each stretch in its own place; inputs
  that aren't tracks travel in the capture ring beside them (`Sizes::extra`, `Rt::with_extra`, `Arrived::extra`), for a marker; the rings are sized for the shortest period there can be
  (`Sizes::shortest`); and `Tracks::rejoin` goes on with new rings under the same deck, when the server went and came back.
- `rec-import`: **new: audio files written onto a take's tracks,** Dexter's `dexter-import`, moved in for vkro's recorder. `job` checks a request, and `Imports` runs one
  at a time on a thread of its own: each file made ready, by `flac`, `sox` or `ffmpeg` where it has to be, its channels onto tracks from the first chosen, at 0:00,
  and the tracks named after it. The files wait in the project's `.import/`; putting them there is the tool's. Named as it was, and what's written and said is the same.
  Nothing to do but for Dexter and vkro.
- `rec-project`, `rec-tape`: **a recording's place can change in a pass,** for vkro's recorder. `Tape::write_placed` gives the word for a track's block (`Take::placed` can
  change from write to write). Another word than the track's file was begun under starts a new file there, though the write carries straight on, in the same pass and the same
  punch: its in-point and out-point hold in every file of it. A word that says `moved`, as `marker 700 moved +6`, joins the two hard: no fade, the later file from its first
  frame where they overlap, and silence for the gap where they don't meet. It's read from `segments.txt`, so it's so after a restart. Only a file begun because the word changed in a
  punch keeps `moved` in its line. Words without it read and play as they did, so Dexter's takes are the same. Nothing to do.
- `rec-tape`: **`Desk`, a project's settings as an engine with it open changes them,** moved in from Dexter: the tracks' names, mutes, Ø and list, the mixes and their
  levels, `project` and `project_set`. `Desk::restore` is given the client's name, whose ports the mixes' are: `dexter`, `capstan`. New: `Desk::settings_by`, where the
  settings are read from if `dexter.yaml` has gone from under the project, for Dexter's template. Nothing to do but for Dexter and vkro.
- `rec-tape`: **new: a project's takes, as a recorder's backend writes and reads them,** Dexter's `dexter-tape`, moved in for vkro's recorder, but for the
  Focusrite's side, which stays in Dexter. `Tape` (where a block is written, what's played, the marks, the reels, REVERT), `Scenes`, `Passing` and `take_op`, each named as it
  was. What's written is the same, byte for byte. One thing is new: `take_op` is given `exported`, which says of a take whether it has been exported. Nothing to do but for Dexter and vkro.
- `rec-protocol`, `rec-remote`: **an engine can add requests of its own** to its socket, for vkro's recorder (`marker`, `period`,
  `room_levels`): `Engine::extra` is asked a line that isn't one of the protocol's, and answers it, or doesn't know it, and then it's refused as
  before. What it answers with comes in `Message`'s new `extra`. The protocol is 5 still, and an engine that adds nothing, as Dexter's, says what it said.
  A `Message` written out field by field needs `extra`. Nothing to do.
- `rec-project`: **new: a recording project on disk,** Dexter's `dexter-project`, moved in for vkro's recorder, but for rigs, `--init` and the user's
  template, which stay in Dexter. What's in it is named as it was, and what's written is the same, byte for byte. New by name: `settings_or`, a
  project's settings, or else a template's; `write_new`, a new project's `dexter.yaml` and `notes.md`, was private; `parts`, what a rig's file shares with
  `dexter.yaml`; and `Loopback`, from Dexter's settings. It brings `serde-saphyr`, whose words for a misspelt key are Dexter's. Nothing to do but for Dexter and vkro.
- `rec-conformance`: **a script can say whose ports it expects,** `{client}`, put in by the runner: `dexter` unless `--client`, or
  `script::parse_for` in a test, says another. `mixes.dx` uses it, so vkro's recorder can pass it as `capstan`. `script::parse`
  is as it was. Nothing to do for Dexter.
- `rec-deck`: **new: the deck,** Dexter's transport and its rules, moved in for vkro's recorder. It was `dexter-deck`, and
  what's in it is named as it was. One thing is new: `Config::client`, whose ports the first mix's are, `dexter` unless
  said; a `Config` written out field by field needs it. The rules are the same. Nothing to do but for Dexter and vkro.
- `rec-protocol`, `rec-log`, `rec-remote`, `rec-conformance`: **new, and a new group, `rec`** (Warren): Dexter's engine
  protocol, its log, its socket's two ends, and the conformance runner with its 43 scripts, moved in for vkro's recorder.
  They were `dexter-protocol`, `dexter-eventlog`, `dexter-remote` and `dexter-conformance`; what's in them is named as it was, and what
  goes over the socket is the same, byte for byte. Three things differ: `Request::encode` sorts its fields itself
  (`by_name`), where it leaned on how serde_json was built; `Engine::spawn` fails with an `io::Error` of the same
  words; and the runner reads its arguments by hand. Still Dexter's by name: `dexter.log`, the default socket
  (`dexter.sock`), and the words of `listen`'s and `Client`'s refusals. Nothing to do for a tool that isn't Dexter or vkro.
- `hw-focusrite`: **the 8Pre's layouts with a marker,** `Layout::with_marker`, for vkro's own recorder: `PCM 20` goes to capture 9
  inside the interface and to no output, S/PDIF 1 and capture 10 are off, and `Layout::marker` says which capture it is.
  `Layout::of` lays out as it did, so nothing moves until a tool asks. vkro's `capstan` asks when it's
  started by its config; `capstan serve` lays out as it did. The 18i20 hasn't one yet. Nothing to do.

## 2026-12-30

- `ui-deck`: **new: 15ips's deck and MIX,** for vkro's panel and Dexter's. `reels` is the reel-to-reel: its rectangles, the plate
  with the turning reels (`Turn`, `Machine`), a strip of the eight, the marks' list, TRIM's larger knob, a scene's key, a
  lamp's key and the foot. `mix` is MIX's 24 strips (fader, meter, pan, Ø, SOLO, MUTE), its boxes and its tabs. As the rest of
  the crate: values in, drawing and hits out, a part not given not drawn. Moved in from Dexter's panel, which keeps its own
  until its session takes this up (`HANDOFFS.md`, "For Dexter"). Blues2's parts draw as they did. Nothing to do.
- `ui-panel`: `Bar::typing` gives the line being typed and its id, for a find that goes as it's typed. Nothing to do.

## 2026-12-29

- `ui-deck`: **new: the deck's parts, blues2's,** for vkro's TRACKS and Dexter's panel: a strip (name, tape bar, number, IN or
  TAPE, ladder, sends, route, pan, ARM, MUTE, SOLO), the column's keys, counter, tabs, marks' list, TRIM's knob and a punch's
  points, and their rectangles. Values in, drawing and hits out; a part not given isn't drawn. Moved in from Dexter's panel,
  which keeps its own until its session takes this up (`HANDOFFS.md`, "For Dexter"). Nothing to do.

## 2026-12-28

- `synth-spool`: **new: the sound of tape winding** (`RFC-spool.md`), for Dexter's REW and FF, then vkro's. It's told the tape's
  speed and gives samples; `cut` ends it in 20 ms, for PLAY and REC. Its figures wait on Warren's ears, so they may move.
  Nothing to do.
- `ui-meter`: **five scales, by the bottom of each:** `SCALES` has 48, 60, 72, 80 and 96 dB below full scale, `scale(60)` one's
  thresholds, and `Ladder::on(ballistics, thresholds)` a ladder on it. For Dexter's `:vu`. 48 and 80 are `THRESHOLDS` and
  `THRESHOLDS_DEEP` as they were, and `Ballistics` and `Ladder::new` go by `deep` as they did. Nothing to do.
- `ui-paint`: `Skin::R8` is called **15ips** (its `title`; Warren). Its `name` is `r8` still, in `MUNTIN_SKIN` and in what a tool
  keeps, so a skin already chosen is found. muntin's button says it at its next build. Nothing to do.
- `ui-page`: **the page's typed line, `kitBar.type`, is typed as the panel's is:** it has a caret (← →, Home, End, Delete), may be
  given the most characters it takes (a fifth argument, `most`), and a text box can do its typing, for a tablet (`typed`,
  `value`, as `line` has them). `refuse(why)` works on it too. For a note on a mark, on Dexter's page. BRR's page has the caret
  at its next build, in place of the block at the line's end. Nothing to do.
- `ui-panel`, `ui-page`: a typed line that takes 30 characters or more says how many are left over its last sixth (`10 left`), as
  `STYLE.md`'s note on a mark asks. `Line::left`. belinda's kit name shows it. Nothing to do.
- `ui-page`: **the page's command bar takes a whole line** too, `kitBar.line(options, done)`, for Dexter's page. It does as
  `ui-panel`'s `Bar::line` does, both held to `testdata/bar-line.txt`: Enter gives `done(text)` the line as it stands, and the
  bar waits for `close()`, `refuse(why)`, `ask(said, yes)` or `which(said, lines)`. An option gains `writes` and `more`. A text
  box can do the typing, for a tablet (`typed`, `value`), and lines are remembered (`history`, `remember`). The uses it had act
  and draw as they did. Nothing for a tool to do.
- `ui-page`: the command bar is a script of its own, `ui_page::BAR` (`bar.js`), for a page that draws for itself: it says what
  with, once, by `kitBar.on({ ctx, C, rrect, text, key, hit, hits })`. For Dexter's page. `ui_page::JS` has the kit and the
  bar as it did, the bar already told, and it acts and draws as it did. Nothing for a tool on `JS` to do; one that reads
  `page-kit.js` from this folder finds no bar in it.
- `ui-paint`: `Skin::R8`'s readouts are neon blue, not red, and their well goes with them, as Dexter's page has had them since
  2026-12-27 (red is for warnings). Every panel in R8 shows it at its next build. Nothing to do.
- `ui-panel`: **the command bar takes a whole line,** `Bar::line`, for Dexter (`PLAN.md`, "Planned: a bar that takes a whole
  line"). The options write themselves into one line of text; Enter gives it as it stands (`Act::Typed`), a short word never
  finished, and the bar waits, open, for `close`, `refuse`, `ask` or `which`. `Bar::options` gives an open line others, and
  `is_waiting` says whether an answer is still wanted. `Opt` gains `writes` and `more`, so one built field by field needs
  `..Opt::default()`; none is. The other uses act and draw as they did. Added to; nothing to do. The page's half isn't built yet.

## 2026-12-26

- `ui-paint`: **a fourth skin, `Skin::R8`** (Warren, 2026-12-26, from Dexter's page): a black reel-to-reel, its colours alone, in
  `Skin::ALL` after `BLUES2`, so muntin's button goes `DARK`, `70s`, `BLUES2`, `R8` and round. **To do:** a test that goes round
  `Skin::ALL` meets it at the tool's next check; for Dexter, drop the panel's own `skin::R8` and its `named`. A panel built before
  this draws dark when muntin says `r8`. And the test that holds `BLUES2` to Dexter's page had looked in the wrong folder since
  the move of 2026-12-13, and passed without comparing: it compares again, both skins, and nothing had drifted.

## 2026-12-24

- `file-flac`: `Writer`, a 24-bit FLAC written a block at a time, for a sound too long to hold; closed, it's to the byte what
  `encode` gives, and one a crash cut off reads back to its last whole frame. For like110's captures. `encode` hasn't changed
  by a bit. Added to; nothing to do.
- `dsp-gain`, new: a gain in dB as a chain's `Stage`, for futz (the family's effects survey, step 3). Nothing for a tool to do.
- `dsp-tilt`: `stage::Tilt`, the tilt as a chain's `Stage`, in `f64`: its slope, through 1 kHz or only above it. What `Tilt::run`
  gives hasn't changed by a bit. Nothing for a tool to do; the crate depends on `dsp-control` and `libm` now, which a tool's
  `Cargo.lock` will show.
- `dsp-dynamics`: `controls_in_words` in `deess`, `opto` and `fet`, as `dsp-eq` has it: each `long` says what the control does to
  the sound. `controls` keeps its names. **To do, for lunchbox when it has them:** take `controls_in_words()`.
- `dsp-control`: `in_words`, which makes such a list. `dsp-eq` is on it, its words as they were. Added to; nothing to do.
- `file-sound`, new: a sound file for a tool that makes one from another, out of Tape's `tape-stem` (the family's effects
  survey, step 2). `Reads { who, rates }` opens a WAV or a FLAC in one call: `Head`, what it is and what's kept of it, and
  `Source`, its samples as `f64` a block at a time, or from part way with `open_at`. `Out` writes a WAV back, `bext` first.
  Tape is on it. **To do, for futz and for sonorack's `--render`:** open by it, and write by it into a `Part`; the `bext`
  is to be told it's a copy (`processed`) and given a line (`push_history`) before it's written.
- `core-keep`: `inputs_in(out, inputs)`, which of a tool's inputs are in the folder it's asked to write to, made yet or not
  and however it's said; the tool refuses if any are, in its own words. And `canonical_to_be`, which it stands on. Out of
  Tape's batch. Added to; nothing to do, but for futz and sonorack, as above.
- `file-flac`: `is_flac`, by the first four bytes. `analyze-wave` had its own, and takes this. Added to; nothing to do.
- `analyze-probe`: **`clicks` sees through a tone that moves.** It took a steady tone out and looked at what was left, so a
  unit that moves the tone hid a click 20 dB under it, and passed. On tones it now looks above 14 kHz as well (`ticks`), and
  is **invalid** where a click as loud as what came out could be missed. Found by `dsp-mod`'s specs. Every spec in libs reads as
  it did. A tool with a spec of its own that turns invalid there wasn't being told anything by it before.
- `dsp-mod`: its checks are assay specs, in `specs/`, 19 of them (`BRIEF-futz-modulation.md`, step M7). Tests only; nothing to do.
  A spec's heading has its unit's settings as a recipe would, and the test sets the unit by them.
- `dsp-mod`: `flanger::Flanger` and `phaser::Phaser` (`BRIEF-futz-modulation.md`, step M5), as the others are: the crate has all
  eight. Added to; nothing to do. **For futz at step M6:** with a lot of feedback both remember for seconds, and `Facts::memory`
  says so: 1,392 samples for the phaser at its defaults at 48 kHz, 25 s at its longest; the flanger 2,403, and 8 s.
- `dsp-mod`: `vibrato::Vibrato`, `tremolo::Tremolo` and `ring::Ring` (`BRIEF-futz-modulation.md`, step M4), as the chorus and
  ensemble are. Added to; nothing to do. **For futz at step M6:** the vibrato's `Facts::latency` goes with its rate, depth and
  shape, 26 samples at its defaults at 48 kHz and up to 1,429; a tremolo with a `lead` is `Channels::Two`, and with none `Either`.
- `dsp-mod`: new, futz's Modulation (`BRIEF-futz-modulation.md`, step M2). `chorus::Chorus` and `ensemble::Ensemble`, units
  with `Settings`, `controls`, `Readouts`, and, as Crush has, `seed` and `start_at`; and `parts`, solana's `chorus`, `ensemble` and
  `bbd` as it calls them. **To do, for solana at step M3:** its three files go, for
  `pub use dsp_mod::parts::{bbd, chorus, ensemble};`, which was tried on a copy with its goldens unchanged to the bit. **For
  futz at step M6:** the ensemble is `Channels::OneToTwo` and the chorus `Two`, the first units here that aren't
  `Either`; and with `line` at `bucket` the ensemble's memory is `FromStart`.
- `dsp-control`: `lfo`, a slow wave (`BRIEF-futz-modulation.md`, step M1): `Lfo`, its place worked out from the sample's
  number, with `start_at` for a part of a file and a rate that glides over 10 ms; `Shape`, a sine, a triangle or a square with 2 ms
  edges; and `Counted`, the place counted up as solana's chorus and ensemble count theirs, to the bit. Added to; nothing to do.
  Not at the crate's root: `dsp_control::lfo::Lfo`.
- `dsp-biquad`: `First::allpass`, for futz's phaser. Added to; nothing to do.
- `dsp-crush`: `Crush`, the unit (`BRIEF-futz-crush.md`, step C2), with its `Settings`, `controls`, `Readouts` and
  `LATENCY`, 6 samples. Beside `Stage`'s methods it has `seed`, for the dither, which the tool fills in from the recipe.
  `law`'s positions are `off`, `linear`, `mu-law` and `a-law`. Bits typed with a part are rounded to whole ones. Added to; nothing
  to do, but for futz at step C3 and lunchbox if it wants the unit.
- `dsp-control`: `Stage::start_at(n)`, the file's sample the next one in is, for a unit that goes by a sample's number (Crush's
  hold and dither; Modulation's LFOs to come). It does nothing unless a unit says so: `stage!(Crush, Settings, idle, start_at)`.
  `Memory::Short` now means once it's told that. No unit there was has changed. **To do, for futz:** a part of a file is run by
  calling it first; a whole file needs nothing.
- `analyze-probe`: `facts_hold` calls `start_at` for the part it runs. Nothing to do.
- `analyze-probe`: a print judged by the recipe it was made from (the prints brief's P5): `judge_recipe(recipe, print,
  against)`, and `PrintPlan::from_recipe` for the plan alone. The recipe's `expect` lines are the checks; a lunchbox print
  is held to the `print` pack too, a futz print isn't. The print is known by the tag in it (`patch=` or `chain=`, the last tag
  there) and, if there's a sidecar, by its `tag` and `recipe.id`; when notes start is its `starts.at_secs`.
  `PrintMeasure::in_a_recipe` is a line that asks for each. Nothing else judges any differently. **To do, for futz:** its prints
  and sidecars have to say those. It depends on `file-recipe` and `file-provenance`, which a tool's `Cargo.lock` will show.
- `file-recipe`: `expect ... counting over -46 dBFS`, for a sound whose own edges stand out (`Expect::counting`), and `for` as well
  as `to` between the two figures after a measure, `silences -60 dBFS for 0.5 s`. **To do, for a tool that makes an `Expect` by
  hand** (none does): it has a new field. A recipe that uses either is refused by a tool pinned to before this: lunchbox moves
  its pin first.
- `file-provenance`: `Tag::read`, a line as `line` writes it taken apart. Added to; nothing to do.
- `core-keep`: `Part`, a file written hidden (`.stem.incomplete-PID-N.ext`) and renamed to the next `stem-NNN.ext`
  only once it's whole and flushed; dropped unfinished, it's removed and takes no number. `Part::new` gives it and the
  `File` to write, which `file-wav`'s `Writer::with_chunks` takes. Added to; nothing for a tool to do. lunchbox's print is
  to use it, and Tape's batch, sonorack's render and vkro's bounce can put it in place of their own.
- `dsp-resample`: `read`'s kernel and its `speed` are worked out through `libm`, not `std`, so they're the same on every
  machine, and a test pins their bits. Here the kernel is the same to the bit, and 3 speeds in 4,801 (cents, two octaves either way)
  moved, by rounding. Nothing to do, but for a tool whose reference file is a sound read at one of those.
- `dsp-control`: `read` offers `dial 30` for a bare number only where the control has a dial's face. A time kept in seconds, or in
  octaves of one, is offered `30 ms or 30 s` alone. What's read is as it was. **To do, for lunchbox:** its test in
  `crates/cli/tests/read.rs` pins the old words for `recipe.length = 30`.
- `dsp-drive`: each control's `long` says what it does to the sound, where it was a label. Nothing to do: only
  lunchbox shows them.
- `dsp-eq`: `controls_in_words`, the list of `controls` with each `long` saying what it does to the sound. `controls` keeps
  its names, since sonorack's panel says them in its prompts and its protocol sends them. **To do, for lunchbox** (and futz, when
  it has the EQ): take `controls_in_words()` where it takes `controls()`.
- `synth-env`: `slope::time`, a control that's a time, goes to 10 minutes, where it stopped at 30 s (for lunchbox, whose
  drone swells for a minute). So do the lists made with it: `slope`'s rise and fall, `synth-random`'s
  `fluctuating` time, and `synth-lpg`'s `off.short` and `off.long`. No part's sound has changed by a bit: they took any
  time already. Nothing for a tool to do; a dial over one of these goes further round.
- `dsp-control`: text read strictly, for recipes (the family's `RFC-recipe.md`, step R2, and `BRIEF-core-resolve.md`, step 2).
  `Control::read` wants the unit, takes the figure exactly, and refuses what's out of range or a position's short name,
  with the words for it; `full` writes a value so that `read` gives the same bits back; `parse_held` is `parse`, and
  whether it was held. A dial's `Shows` can be a pitch (notes read), a rate (`120 bpm`, `3 min`), a percentage, cents,
  semitones, octaves or degrees, each shown alone; `Unit::itself` and `Unit::PART` make one. `with_names` makes
  `core-resolve`'s table from units' lists, and `check_names` looks one over in a unit's tests. `Stage` has `idle` and
  `most`, with defaults: `stage!(Drive, Settings, idle)`. `parse`, `format` and `step` are as they were. **To do, for a tool
  that matches on every `Shows`** (none does): it has seven more. `check` now holds a list to `full` and `read` too.
  It depends on `core-resolve`, which a tool's `Cargo.lock` will show.
- `dsp-drive`: `mix` is shown as a percentage, `50 %` where it was `50`; a bare number still reads. `Drive::idle`: the
  bias, but in lopsided. `dsp-svf` and `synth-ladder`: `stage::Filter::most`, where the cutoff stops at a rate. Nothing
  to do: no tool shows Drive yet.
- `file-recipe`, new: a recipe, the one text file futz and lunchbox print from, read and written back whole, every
  fault said with its line, and its ID (the family's `RFC-recipe.md`, step R1). It knows no units: values are text until
  R2 gives `dsp-control` the readings. Nothing for a tool to do; futz, lunchbox and assay will read recipes by it.

## 2026-12-23

- `analyze-probe`: a print held against the sound that went in (the prints brief's P4): `gain_against`,
  `band_against` and `length_against`. That sound is `against` in `[print]`, a file, or samples by
  `judge_against`; the two are laid over each other as `view::diff` does, or by `late_samples`. **To do, for a tool that
  makes a `Print` or a `Printed` by hand** (none does): they've new fields. `PrintMeasure::is_against` is new.
- `dsp-svf`, `synth-ladder`, `synth-fold` and `synth-lpg`: each has a `stage` module, the part as a chain's `Stage`
  with controls, settings and `Facts` (step S10 of the family's `BRIEF-lunchbox-libs.md`): `stage::Filter` in the
  first two, `stage::Folder` and `stage::Gate`. `synth-cv`, `synth-osc`, `synth-env`'s `slope`, `synth-clock` and
  `synth-random` say their `Facts` too, by a `FACTS` or a `facts()`. No part's sound has changed by a bit. Nothing for
  a tool to do; `synth-ladder` and `synth-osc` depend on `dsp-control` now, which a tool's `Cargo.lock` will show.
- `dsp-control`: `Facts::SOURCE`, for a part that makes a signal, and `Mark::of`, whether a sync mark gets through
  something linear. `dsp-svf`: `Coef::pole`. `synth-lpg`: `Vactrol::jump`. Added to; nothing for a tool to do.
- `analyze-probe`: a print's `ticks` takes `over_dbfs`: only what's as loud as a step of that is counted, for a sound
  whose own edges stand out, a saw's through a filter as it opens. How many were smaller, and the loudest, are said.
  Under a pack it needs a `why` (the prints brief's P3). Added to; assay says the key in its `explain`.
- `analyze-testkit`: `measure::begins` is the first sample's size and no longer the first 10 ms' peak (Warren), so a
  sound with a note at 0 isn't taken for one that begins with a step; it no longer takes a rate. `analyze-probe`'s
  `begins`, and the `print` pack's, are the same. `ends` is as it was. Nothing for a tool to do: none calls it.
- `analyze-probe`: a finished sound, a print or a sketch, held to a spec (`../dexter-family/BRIEF-assay-prints.md`,
  step P2). A spec with a `[print]` in place of `[process]` and `rate` is a `PrintPlan`; `judge` holds samples to it, in
  a crate's own tests, and `judge_file` a WAV. Sixteen measures, `PrintMeasure`, some with a process's names, each
  over a stretch and a channel if it's asked; the pack `print`; and the self-test's rows for prints go through
  `judge`. **To do, for a tool that reads a `Report`'s fields** (only assay does): `way`, `process` and `gates` are in
  `report.ran()`, which is `None` for a print, and what the process isn't is `report.is_not()`, in words.
  `Outcome::check` is an `Asked`, a process's check or a print's, and `Outcome::places` is new. `Pack` has `for_prints`.
  A process's report is the same JSON as before. The crate depends on `sha2` now.
- `analyze-loudness`: `true_peak_at`, a stretch's true peak and where it is, what's either side read too, so the cut
  isn't taken for a step. Added to; nothing for a tool to do.
- `analyze-testkit`: `Ticks::clear_to`, the least step that can't hide in more than a share of a sound, and
  `Ticks::by_high`. Added to; nothing for a tool to do.
- `analyze-testkit`: `measure::ticks`, the clicks and steps in a sound that moves, where `analyze-defects` finds none
  under a loud note; and for each millisecond how loud one would have to be to be found, so a bright sound can be
  told from a clean one. `by_start` tells those at a start from the rest. Also `begins`, `ends`, `falls_by`,
  `silences` and `not_a_number`. For prints (`../dexter-family/BRIEF-assay-prints.md`, step P1). Added to;
  nothing for a tool to do.
- `analyze-probe`: `self_test` has rows for what's read off a finished sound: those, and its peak, true peak,
  loudness, level, DC, length, pitch, bands and sameness. A tool that prints the rows has more of them; nothing to
  do. Nothing judges a print yet: that's step P2. The crate depends on `analyze-pitch` now.
- `synth-ladder`: `Ladder::run` takes two Newton steps a sample, not one. With one, the cutoff past about 0.14 of
  the rate and the sound loud, it could catch on a loud tone that never ended, with feedback well under where it
  sings by itself; with two it falls quiet. **Its sound changes**, by very little: in mogi's sheets the difference
  is at least 67 dB under the sound, but for a tone of its own, which is up to 0.2 cents sharper and so drifts in
  phase. It costs more: mogi's busy patch goes from 2.3% to 2.8% of a core here. A tool on it makes its reference
  files again (mogi's are done with this).
- `dsp-control`: `Stage`, what a chain runs, and `Facts`, what it has to know of a unit: channels, latency, tail,
  memory, the sync mark, aliasing (the effects survey's step 1, for futz and lunchbox). `stage!` writes the trait
  for a unit with the usual methods; `ring`, `TAIL_DB` and `MEMORY_DB` are for working the figures out. `dsp-eq`'s
  `Eq`, `dsp-dynamics`' `DeEsser`, `Opto` and `Fet`, and `dsp-drive`'s `Drive` are `Stage`s, each with a `facts()`
  that goes with its settings: switched out, a unit is `Facts::THROUGH`, and Drive isn't late. What each does to a
  sound hasn't changed by a bit. Nothing for a tool to do; sonorack's and loot's own traits can go over it
  (`../dexter-family/HANDOFFS.md`). A tool that brings `Stage` into scope and calls `Fet::settings` and the like
  still gets the unit's own.
- `analyze-probe`: `facts_hold`, a unit held to the `Facts` it declares, for its tests. Added to; nothing for a tool
  to do. The crate depends on `dsp-control` now.
- `dsp-biquad`: `Biquad::pole`, the size of a section's slowest pole. Added to; nothing for a tool to do.
- `analyze-probe`: the last four packs, `modulation`, `wear`, `pitch` and `deesser` (assay's milestone 4, its third
  part). New measures: `notches`, `wow`, `flutter`, `noise_band`, `crackle`, `shift`, `formant` and `length`; and
  `attack` and `release` are read on a new probe, `ess`, a tone switched under a steady voice. `[process]` may say
  `length = 1.5`, for what stretches a sound, with its mark off. Added to; nothing for a tool to do unless it
  matches on `Measure` or `Probe`, or writes a `Process` out in full.
- `analyze-testkit`: `signal::sung`, harmonics under one resonance. Added to; nothing for a tool to do.
- `analyze-probe`: five more packs, `limiter`, `expander`, `crush`, `echo` and `width` (assay's milestone 4, its
  second part), each held to a process of plain arithmetic, since libs has no unit of their kinds yet. Their
  measures are new: `product`, `bits`, `chatter`, `loudest`, `side`, `fold_down`, `null`, `repeat_time`,
  `repeat_level`, `darkening` and `tail`, each with known answers in the self-test. A check may say `tone_hz` and
  `repeat`. Added to; nothing for a tool to do unless it matches on `Measure` or writes a `Check` out in full.
- `analyze-probe`: packs, what every unit of a kind should pass (assay's milestone 4, its first part): `eq`,
  `compressor`, `distortion` and `synth`. A spec names one, `pack = "eq"`, and states the unit's own figures in
  `[stated]`; its own checks may take the pack's places, a looser one only with a `why`. What wasn't checked is
  in the report. `Pack`, `Packed` and `State` are new, `Plan` and `Report` have a `pack`, `Check` a `from_pack`,
  `Report::not_passed` names what failed or couldn't be read, and `Plan::only` keeps one measure's checks. A spec
  with no pack reads as it did. Nothing for a tool to do unless it writes a `Plan`, a `Check` or a `Report` out in full.
- `analyze-testkit`: `rigs::Broken`, a unit with a `Fault` put in it on purpose, to prove a check finds it.
  Added to; nothing for a tool to do.
- `analyze-probe`: `view`, any WAV looked at as on a scope and given as numbers (assay's milestone 3): `trace`
  (from a time, a level crossed, or the sync mark), `xy`, `spectrum`, `bands` and `diff`, each a `View`: JSON, a
  few lines in words, and what a front draws it from. It depends on `analyze-bands` now. A run reads as it
  did. Added to; nothing for a tool to do.
- `analyze-testkit`: `measure::Spectrum`, a spectrum through a `Window` with its peaks read between the bins and
  told from the window's own skirt; `measure::phasor`; and `measure::matched` and `lateness`, two signals laid
  over each other, moved (to a part of a sample) and scaled to fit. Added to; nothing for a tool to do.
- `analyze-probe`: by files as well as in-process (assay's milestone 2). `run_files` plays each probe
  through whatever reads one WAV and writes another; `make_files` and `measure_files` do it in two halves.
  A spec may have a `[process]`: `command`, `mark`, `latency_samples`, `channels`. `Plan::reading` reads with
  nothing expected, and its verdict is the new `Verdict::Read`; `Expect` has `Read` and `Report` has `way`,
  `process` and `also`. `Gates::list` gives a `Vec`, with `mark` and `length` in it by files. In-process, every
  row of the self-test reads as it did, but a process more than 0.2 s late can no longer be lined up for a
  loop or a burst. Nothing for a tool to do unless it matches on `Verdict` or `Expect`, or writes a `Plan` or a
  `Report` out in full.
- `file-wav`: `Writer::create_f64`, a WAV of 64-bit float, written exactly (for `analyze-probe`). It isn't a new
  `Format`, which is what a project records in and what Dexter matches on. Added to; nothing for a tool to do.

## 2026-12-22

- `synth-lpg`: a new crate, a low-pass gate, `Lpg`: a `Vactrol`, quick to light and slow to fade, closing a
  low-pass, a gain or both (`BRIEF-lunchbox-libs.md`, step S9; for lunchbox). `cargo run -p synth-lpg
  --example sketches -- OUT` writes five sketches made of the synth parts. Nothing for a tool to do.
- `synth-fold`: a new crate, a wavefolder, `Fold`, triangle or sine, its gain and bias free to move every
  sample, half a sample late (`BRIEF-lunchbox-libs.md`, step S8; for lunchbox). Nothing for a tool to do.
- `dsp-drive`: `curve::sine_fold` and `sine_fold_anti`, for it, and `curve::average`, the averaging that
  keeps a bent sound from folding back, which was `Drive`'s own. `Drive` calls it and gives the bits it did.
  Nothing for a tool to do.
- `dsp-svf`: a new crate, a two-pole state-variable filter: low, band, high and notch at once, its cutoff
  and Q free to move every sample (`BRIEF-lunchbox-libs.md`, step S7; for lunchbox). `dsp-dynamics`'
  `deess` runs on it, in place of a private one, and gives the bits it did, so that crate depends on this
  one. Nothing for a tool to do.
- `synth-random`: a new crate, a rack's source of uncertainty: `Hold`, a sample or a track and hold, and
  random values from a seed at each edge, `Stored`, `Quantized` and `Fluctuating` (`BRIEF-lunchbox-libs.md`,
  step S6; for lunchbox). `synth-env`'s `slope::time`, a time's control, is public for it. Nothing for a
  tool to do.
- `synth-clock`: a new crate, what a rack counts with: `Edge`, a gate's rise or fall found between two samples,
  `Pulse`, `Divide` and `Stepper` (`BRIEF-lunchbox-libs.md`, step S5; for lunchbox). `synth-env`'s `slope`
  reads its gate with `Edge` now, and gives the bits it did, so that crate depends on this one. Nothing for a
  tool to do.
- `synth-env`: a function generator, `slope::Slope`: a slew, an AD, an AR or a cycle, each way in a curve and
  a time of its own, which may move every sample (`BRIEF-lunchbox-libs.md`, step S4). `Contour`, `Glide`,
  `keys` and `keyer` are as they were. Nothing for a tool to do. The crate depends on `dsp-control` and
  `synth-osc` now.
- `synth-osc`: hard sync, `sync::Synced`, reset by a master's cycle and one sample behind it, and
  `Osc::wrapped`, where in the last step a cycle ended (`BRIEF-lunchbox-libs.md`, step S3). `Osc::next` and
  `next_tz` give the bits they did. Nothing for a tool to do.
- `synth-osc`: new `Shape::Sine` and `Osc::next_tz`, whose step may be negative, for FM through zero
  (`BRIEF-lunchbox-libs.md`, step S2). `Osc::next` gives the bits it did. Nothing for a tool to do
  unless it matches on `Shape`. The crate depends on `libm` now.
- `synth-cv`: a new crate, `synth`, a modular rack's arithmetic: a VCA by a linear or an exponential law,
  `mix`, `scale`, `offset`, `ring`, `am`, a pitch in octaves as Hz or Buchla's volts, and `quantize` to a
  scale (`BRIEF-lunchbox-libs.md`, step S1; for lunchbox). Nothing for a tool to do.
- `analyze-probe`: `self_test`, the engine on processes whose answers are known, at one of
  `SELF_TEST_RATES`: a `Known` for each, with what was wanted, what was read and how far off (assay's
  milestone 1, session C). A sweep is reduced once a run, however many points read it. Added to; nothing
  for a tool to do.
- `analyze-testkit`: `rigs::Held` has `at`, the first sample that stepped too far, and its fault says so.
  Nothing for a tool to do, unless it writes a `Held` out in full.
- `dsp-eq`, `dsp-dynamics`: their tests also run the EQ, the FET, the optical and the de-esser through
  `analyze-probe`, held to their specs' figures. Nothing for a tool to do.
- `analyze-probe`: new. An audio process measured against a written spec, in-process: a `Plan` read strictly
  from TOML, `run` on a unit, and a `Report` with pass, fail or invalid for each check, as JSON (assay's
  milestone 1, session B). It takes `analyze-bench` without `jack`. Nothing for a tool to do.
- `analyze-testkit`: new probes in `signal` (`pink`, `twin` with `ccif` and `smpte`, `multitone`, `loop_tone`,
  `stereo_set`, and `whole_cycles` and `telling` to choose a tone's length and frequency) and new measures in
  `measure` (`harmonics`, `even_odd`, `thd_n`, `beside`, `products`, `rms`, `rms_a`, `response`, `latency`,
  `transfer`, `loop_area`, `fit_knee`, `envelope`, `track`, `cents`, `modulation`). It depends on `synth-osc`
  now, for its pink filter. Added to; nothing for a tool to do.
- `analyze-testkit`: **the held key's tone is 997 Hz** (`rigs::HELD_HZ`), not 1 kHz, whose zero crossings every
  change fell on at 48 and 96 kHz, so an unramped gain could pass. Every unit in libs passes it as it is. A
  tool whose own unit uses `rigs::held_key` may find one that doesn't: that unit clicks. A test that makes its
  own tone for `held_key_on` should use `HELD_HZ`.
- `analyze-testkit`: each rig has one beside it that gives back what it found and doesn't panic: `try_blocks`,
  `try_finite`, `try_linked`, `try_held_key` with `Held::check`, `time_tail`. `Held` has two more fields,
  `line` and `above`. Nothing for a tool to do.
- `analyze-testkit`: a new module, `rigs`, the checks every shaping unit passes (assay's milestone 1): `Unit`,
  `blocks`, `finite` and its `trials`, `linked`, `held_key` and its kin, `grid`, `tail`, `same`, and the
  stepped sine, DC step and burst. Moved out of `dsp-dynamics`' tests; `dsp-eq`'s own copy is gone, and
  `dsp-drive` no longer takes the file by its path. `held_key_on` takes a signal longer than
  `held_key_len`, and gives back what it found (`Held`). The crate depends on `dsp-control` now. Added to;
  nothing for a tool to do. A new unit's tests use these rather than write their own.
- `analyze-bench`: its JACK client is behind a `jack` feature, on by default, so nothing changes for a tool that
  names the crate plainly. `default-features = false` leaves out `jack`, `jack-client` and libjack.
- `file-wav`: `info` reads a WAV's header alone: its rate, channels, bits, length and the loops in its `smpl`
  chunk (sfztidy's step 8). It takes 8-bit files, which `Reader` still doesn't. Added to; nothing for a tool
  to do.
- `core-resolve`: `one_slip` is public, for a tool whose names aren't a table `resolve` can take (sfztidy's
  have numbers in them). Added to; nothing for a tool to do.
- `file-sfz`: `resolve::Opcode::known` gives the documentation's name for an opcode, and the numbers in it,
  without looking it up again. Added to; nothing for a tool to do.
- `file-sfz`: `opcodes` has wider ranges where published instruments go past the old ones and players take
  it: `tune` to 2400 cents either way, `amplitude` and its controllers up to 10000 %, `fil_veltrack` and
  `cutoff_ccN` to 12000 cents. `amplfo_freq_onccN`, `fillfo_freq_onccN` and `pitchlfo_freq_onccN` are known,
  as other names for the ones without `_on`. What `instrument` takes is as it was.
- `file-sfz`: `opcodes` has `volume` up to 24 dB, not 6, and ARIA's `global_volume`,
  `master_volume` and `group_volume` up to 144, as the page says players take. What `instrument` takes is
  as it was. Nothing for a tool to do.
- `file-sfz`: `key` is public, a key's number from `60` or `c4`, so sfztidy reads one as `instrument` does.
  Added to; nothing for a tool to do.
- `file-sfz`: a path that isn't UTF-8 (an old SFZ's, in Latin-1) is kept in bytes, where `resolve` had it
  only as text with `\u{fffd}` in it, which names no file: `resolve::Opcode::bytes`,
  `Resolved::sample_bytes`, `Source::read_bytes` for an `#include`, `Region::path`. `Region` has a new
  field, `sample_raw`. To open a sample, use `Region::path` and not `sample` (belinda does, through
  `synth-sampler`). A `Region` written out in full wants the field; one with `..Default::default()` doesn't.
- `file-sfz`: an opcode passed over is listed once in `Instrument::passed`, however often its file is
  included. It was listed for each. Nothing for a tool to do.
- `synth-sampler`: `Loader::load` opens a sample whose name isn't UTF-8. Nothing for a tool to do.

## 2026-12-21

- `file-sfz`: `resolve`, an instrument with its files put together: `#include` and `#define` followed, each
  region with all that's said of it, known or not, and where each opcode was written (sfztidy's
  `BRIEF-sfztidy.md`, step 3; for sfztidy, belinda and pianola). `parse` and `instrument` are rebuilt on it
  and on `syntax`. **What changes for a tool that reads SFZ** (belinda):
  - `instrument` reads `#define`, and a value with spaces, so an opcode passed over may hold them.
    `instrument_in` is new, and follows `#include` through a `Source` (`resolve::Folder` for disk);
    `instrument`, given only a text, still refuses one. `parse` still refuses all three.
  - A second `<control>` forgets the first's `default_path`, as ARIA does. It was kept.
  - `default_path` isn't put in front of a `*sine` or a `*silence`. A `default_path` may be empty.
  - `/*` starts a comment wherever it is, in a path too, as in sfizz. It had to follow a space.
  - A line ends at a lone `\r` too.
- `synth-sampler`: `Loader::load` follows `#include`. What's wrong in an included file, or passed over there,
  names the file after it. A file that isn't UTF-8 is read, where it was refused. Nothing for a tool to do.
- `file-sfz`: `opcodes`, every header and opcode sfzformat.com documents, with what each takes, its
  default, its other names and the dialect it came from; `find` takes a name as written, numbers and
  all (`eg01_time3_oncc7`) (sfztidy's `BRIEF-sfztidy.md`, step 2; for sfztidy and belinda). Made from
  `data/syntax.yml` and `data/overlay.txt` by a test, so only the tests read YAML. `parse`,
  `instrument` and the writer are as they were. Added to; nothing for a tool to do.
- `file-sfz`: `syntax`, an SFZ file as it's written, every byte, comment and place kept, printed back
  byte for byte, with what won't read marked and never refused (sfztidy's `BRIEF-sfztidy.md`, step 1;
  for sfztidy and belinda). `parse`, `instrument` and the writer are as they were, so `#include`,
  `#define` and a value with a space are still refused there until step 3. Added to; nothing for a tool
  to do.
- `core-resolve`: a new crate, `core`: `resolve`, the words typed found in a table of names, `check` and
  `clashes` for a tool's tests, and the usual words for each answer (`RFC-resolve.md`; the family's
  `BRIEF-core-resolve.md`, step 1). For futz's errors first (step 3). Nothing for a tool to do.
- `dsp-crush`: a new crate, `dsp`, for futz's Crush: `quantize` (linear, μ-law and A-law rounding, and
  its dither) and `hold` (a lower rate's places and edges), as pure functions
  (`BRIEF-futz-crush.md`, step C1). The unit is step C2. Nothing for a tool to do.
- `room-ir`: `split`, an IR in two at a moment, its tail with the gap before it kept as zeros, the two adding up
  to the whole to the bit; and `shorten`, a decay made steeper, irma's LENGTH as its `shape.rs` has it (moldymike's
  `BRIEF-moldymike.md`, step 10). irma takes `shorten` in place of its own at its next session, its goldens
  as they are. Added to; nothing for another tool to do.
- `room-sweep`: `Inverse::held`, the deconvolution held up by as much as is asked, for dividing one room response
  by another (the same step). `Inverse::new` is as it was, to the bit. Nothing for a tool to do.

## 2026-12-20

- `web-http`: `respond_within`, what `respond` sends, at a `Pace` and with the body sent from where it is
  (for egzz's milestone 4). `respond` copies the body for each reader and gives each write 10 s afresh;
  it's as it was. Added to; nothing for a tool to do.
- `room-sweep`: `check`, a take judged OK, LOOK or REDO, line by line, moved here from irma-sweep for
  moldymike too (its `BRIEF-moldymike.md`, step 9). The bars and the words are irma-sweep's, but that what
  to do about the sweep is asked of the tool (`Remedy`); `flags` says it as irma-sweep does. irma-sweep
  takes it at its next session, in place of its own `check.rs`. Added to; nothing for another tool to do.
- `room-array`: `arrival::Heard::along`, how much of one mic's first arrival another hears, and which way
  up: for aiming a figure-8 (the same step). Added to; nothing for a tool to do.
- `analyze-testkit`: `field::Room::talker`, a room with the talker somewhere else (the same step). Added
  to; nothing for a tool to do.
- `web-http`: `send_file`, with `Pace` (the same RFC, step 6): an open file with the caller's headers
  and ETag, `Range`, `If-Range` and `HEAD`, dropping a reader that stalls and waiting for a slow one.
  `file` is as it was, to the byte. Added to; nothing for a tool to do.
- `web-http`: `encoding` picks what to send from `Accept-Encoding`, and `etag_matches` reads
  `If-None-Match` (the same RFC, step 5). Added to; nothing for a tool to do.
- `web-http`: `read_head`, and so `read_request`, gives the whole head 5 s, as its comment said (the
  same RFC, step 4). It was 5 s a read, so a head dripped a byte at a time held its connection for as
  long as it liked. One too slow is now an error of kind `TimedOut`, where it was `WouldBlock`; no tool
  looks. Nothing for a tool to do but move its pin, to have the fix.
- `web-http`: `read_head_within`, with `Limits` and `HeadError` (the same RFC, step 3): a request's
  head within a most in bytes and a time for the whole of it, and an error that says too long, too
  slow, malformed or nothing asked. Added to; nothing for a tool to do.
- `web-http`: `respond` has the words for 304, 308, 408, 431 and 503, which all said "Internal Server
  Error" (`RFC-web-http-sites.md`, step 2, for egzz). A 304 goes out with no body and no
  `Content-Length`. No tool sent any of them: nothing to do.
- `jack-record`: any number of named inputs (moldymike's `BRIEF-moldymike.md`, step 7):
  `Capture::inputs`, `Capture::read_into`, `Capture::input_names`, `links_for` and `check_inputs`.
  The two-input calls, `Capture::jack`, `read`, `links` and `IN`, are as they were; `read` panics on
  a capture that hasn't two inputs. Nothing for a tool to do.
- `jack-record`: a loss read while the ring was full is one `Chunk::Gap`, not two. A period the
  callback dropped between the count and the emptying of the ring had been taken for a second loss,
  and the good frames after the first thrown away (found by the eight-channel test). Nothing for a
  tool to do but move its pin, to have the fix.
- `room-array`: the room's tail taken off the anchor (moldymike's `BRIEF-moldymike.md`, step 6): `Tail`,
  learned on what a `Filter` leaves of a take, and put with it by `Filter::with`, so it's still one fixed
  filter a take. `Filter::mics` is new. With a tail, `Filter::taps` are longer than a frame and
  `Filter::centre` can be more than half of one; without, everything is as it was, to the bit. Nothing for
  a tool to do.
- `analyze-testkit`: `field::Room` has `voice_at`, what every mic hears of the mouth where it has swayed to,
  and `early_and_late`, what a filter does to a voice before and after so many ms (the same step). All
  added to; nothing for a tool to do.
- `web-serve`: a connection that says nothing for 5 seconds is closed with nothing said, where it was
  answered "400 Bad Request". Browsers open spare connections, and took that for the answer to the
  next click (found in quire). Nothing for a tool to do but move its pin, to have the fix.

## 2026-12-19

- `room-array`: `witness::Verdict` has `frames`, which of the pauses' frames it goes by (moldymike, its
  step 5). Nothing for a tool to do, unless it makes a `Verdict` of its own.
- `room-array`: the cleaning (moldymike's `BRIEF-moldymike.md`, step 4): `Filter`, one fixed
  filter a take, learned from room tone, the phrases and a room print, and run a piece at a time;
  `Print`, `Phrases`, and `Witness`, which says what came off in the pauses and whether the noise
  has changed. `matrix::Cholesky` has `whiten` and `colour`. All added to; nothing for a tool to do.
- `room-array`: a new crate, `room`, for moldymike (its `BRIEF-moldymike.md`, step 3): several mics in
  one room measured, live or over a file with the same code: covariance, coherence, ceiling,
  reach, stray and what each mic is worth; delay, polarity and level; distance and the direct
  sound alone from a looped sweep; a Cholesky solve and a Hermitian eigen-decomposition. The
  cleaning is step 4. All added to; nothing for a tool to do.
- `dsp-stft`: a new crate, `dsp`, for moldymike (its `BRIEF-moldymike.md`, step 2): a sound as short
  spectra and back, exactly, at any frame and hop, a piece at a time. Anything that wants a
  spectrum over time can use it. All added to; nothing for a tool to do.
- `analyze-testkit`: a new module, `field`, for moldymike (its `BRIEF-moldymike.md`, step 1): several
  first-order mics in a shoebox room, the voice's direct, early and late parts, the breaths, the
  room tone and each mic's own noise kept apart. An ideal room and a hard one, as files or as it
  runs, at any rate; and the closed-form covariance. It now depends on `core-rng`. A tool that
  tests with it wants `analyze-testkit` optimised for tests, as here (`[profile.dev.package]`).
  All added to; nothing for a tool to do.
- `dsp-drive`: the `Drive` unit, with `Settings`, `Voicing`, `Readouts`, `controls` and `LATENCY` (7
  samples) (`BRIEF-futz-drive.md`, step D2). The curves are as they were. All added to; nothing for
  a tool to do.
- `dsp-control`: `Fade`, `FADE_S`, `RAMP_S` and `samples`, moved from `dsp-dynamics`, which still gives
  them by the same names; `dsp-eq` uses them in place of its own two constants. The same bits.
  Nothing for a tool to do.
- `analyze-testkit`: `measure::worst_product_below`, `worst_product` counting only up to a frequency:
  for what's run at twice the rate or more, whose half-band promises nothing over 20 kHz. All added
  to; nothing for a tool to do.
- `dsp-drive`: a new crate, `dsp`, for futz's Drive: the soft, offset-tanh, hard and fold curves
  and an antiderivative for each, as pure functions (`BRIEF-futz-drive.md`, step D1). The unit is
  step D2. All added to; nothing for a tool to do.
- `dsp-dynamics`: `fet::stage` is now a call to `dsp_drive::curve::offset_tanh`: the same operations in
  the same order, every output the same bits (a test pins it). `dsp-dynamics` depends on
  `dsp-drive`. Nothing for a tool to do. solana's `bbd::overload` is the same curve and is to move
  onto it after its BBD golden (step D3).

## 2026-12-16

- `ui-panel`: the command bar remembers. In a bar opened with `choose_or`, `↑` and `↓` bring back
  the lines typed as they are before, and `Bar::history` and `Bar::remember` give and take them,
  for a tool that keeps them between runs. A bar opened with `choose` is as it was. All added to;
  nothing for a tool to do.

- `dsp-dynamics`: a new module, `gate`: a gate run once over a sound that's a file, for loot's noise
  floors. Threshold, attack (also the look ahead, so a strike's first edge is whole), hold, release
  and depth; both channels follow one gain; the length is as it was. It isn't one of the shaping
  units and has none of their state. All added to; nothing for a tool to do.

- `ui-panel`: a new module, `files`: a file chosen from the folders, by key or click, for loot's
  sounds and rooms. All added to; nothing for a tool to do.
- `ui-paint`: a new `Pen::bare_wave`, a sound's columns in a box of any size with no well, axis or
  markers, for loot's lanes and Tape's outline of a stem. Nothing else is drawn differently;
  nothing for a tool to do.
- `jack-play` and `jack-client`, for belinda: the timebase. `Audio::timebase` takes it if no
  client has it, `Status::master` says whether it's held, and `Player` gains `bbt` and
  `mastering`, both with defaults. `jack-client` gains `Ruler`, `take_timebase`,
  `release_timebase` and `Bbt::bar_start_tick` (a `Bbt` built by hand needs it; no tool does but
  belinda). `jack-client` now depends on `jack-sys`. Nothing for a tool to do.
- `jack-play`, for belinda: `Audio::jack_more` and `sim_more` with `More` (outputs of a tool's
  own naming, a MIDI output, the transport), `Audio::midi_sinks`, and five `Player` methods that
  have defaults (`frames`, `position`, `extra`, `midi_out`, `moves`). `jack-client` gains `position`,
  `Position` and `Bbt`, which `jack-midi` now reads the transport through. All added to; nothing
  for a tool to do.
- New: `synth-sampler`, SFZ instruments played one-shot, written for belinda. `file-sfz` reads as
  well as writes (`parse`, `instrument`, and types for them); what it writes, and `Sfz` and
  `Section`, are as they were. Nothing for a tool to do.
- `dsp-conv`: a new `Convolver::clear`, as new to the bit with nothing allocated, and a new module,
  `gate`: a room that's shut in time and opened again fresh, for loot's ROOM OFF. A convolver now
  passes over what it hasn't heard yet, so it costs less until it has run its IR's length. The bits
  are the same, and there's nothing for a tool to do.
- `dsp-seam`: a new module, `settle`: a loop played round after round until a round is the same as the
  one before to a set level, and from which round that's so. `analyze-testkit` has `signal::levels`,
  a tone in steps of level, and a new module, `rooms`: IRs whose echoes or decay are known. Nothing
  for a tool to do.
- New: `dsp-hit`, a sound played once from a place (its beat, lead-in, trim, tune, and a cut or a
  fade), and `analyze-onset`, a sound's strikes and a guess at its beat, both for loot.
  `analyze-testkit` has a new module, `strikes`: sounds whose strikes are known to the frame, and
  one that counts its own frames. Nothing for a tool to do.
- `jack-midi`: `Transport` has a new `starting`: JACK holding the transport before it rolls, a period
  or more, at a start and when it's moved as it rolls. Not `rolling` was read as stopped, and isn't
  always: stopped is neither. A tool that makes a `Transport` itself gives the field.

## 2026-12-15

- `jack-midi`: a processor is told where JACK's transport is, before each period, in a new
  `Process::transport` (`Transport`: rolling, and the frame). One that doesn't say has nothing to
  do. For a processor that plays in time with it, which `jack-transport`'s look every 10 ms is too
  coarse for. Read, never moved.
- `ui-keys`: a new `Pointer::Motion { dx, dy }`, how far a mouse or a touchpad's one finger
  asked the cursor to go, in screen pixels, before the screen's edge held it. It comes ahead of
  the `Move` it goes with, and alone when the cursor is held at an edge, so a control held by the
  pointer can go on turning there (sonorack's EQ knobs, in the top left corner). A touchscreen,
  an absolute pointer and two fingers' scroll send none, and under sway `wayland` sends none, as
  the compositor goes on sending positions while a button is held. **A tool that matches
  `Pointer` with no `_` arm adds one:** none in libs did; `kms-fed` has matches on `Pointer`
  (it handles `Scroll`) and needs the arm, and isn't in `family.sh check`'s run. A touchpad's
  one-finger move now sends a `Motion` before its `Move`: a test that counts a panel's pointer
  events sees one more.

## 2026-12-14

- `jack-play`: an optional audio input. A player with `const AUDIO_IN: bool = true` has a port,
  `in`, and is handed each period's samples in `Player::input`, or `None` when nothing is
  plugged in, before `period`. `Audio::audio_sources` lists what can be, and `Audio::fed` says
  whether something is. A player that doesn't say has no port and nothing to do.
- `db-core`: an `Add` with a reference to a record that isn't there is refused by the field typed
  (`lines 3, product: refers to …`), with every other problem, where it named the new record by an
  id never kept and only once the fields passed. Nothing for a tool to do.
- `jack-play`: an optional MIDI input. `Audio::jack_with` and `sim_with` take `Inputs`, and a
  player that asks is handed each period's messages in `Player::midi`, at their frames, before
  `period`. `Audio::midi_sources` lists what it can be connected from, and `Audio::load` is
  JACK's DSP load. `jack` and `sim` are as they were: a tool that doesn't ask has no MIDI port
  and has nothing to do. The crate now takes `core-midi`. In `--sim` there's a fake MIDI source.
- New: `synth-out`, an instrument's soft ceiling (`ceiling`), moved from mogi's engine, for
  solana. mogi: take it and delete your own; the bits are the same.
- New: `dsp-delay`, a fractional delay line with a read that may move every sample, for
  solana's ensemble. Nothing for a tool to do.
- `synth-osc`: new module `divide`, one master divided down into its octaves (`Divider`,
  `saws`), for solana. `synth-env`: new module `keyer`, an organ key's rise and fall in dB
  (`Keyer`, `Rates`); the crate now takes `core-units`. Nothing for a tool to do.
- New group `synth`, after `dsp` in the order: `synth-osc`, `synth-ladder`, `synth-env`, written
  for mogi. Nothing for a tool to do.
- `dsp-resample`: new module `twice`, twice the rate and back with a few samples' delay. Nothing
  for a tool to do.
- `core-settings`: new module `panel`, a panel of dials and switches as a file, its ID from
  values rounded to each dial's step. Detented snapshots are as they were.
- `dsp-control`: `Shows` has a third variant, `Hz`, a dial that shows a frequency. A tool that
  matches `Shows` without a `_` arm adds one (none did on 2026-12-14).
- New: `core-scratch`, a test's own folder (`Scratch::new(name)`, or `under(base, name)`),
  removed when the test passes, kept when it fails, read-only folders made writable first. For a
  tool's tests, in place of its own scratch helper: move its pins to a commit that has it, name
  `core-scratch` under `[dev-dependencies]`, and add its line to the tool's `.cargo/config.toml`
  by hand (`family.sh patches` leaves a config that's there). The library's tests are on it;
  nothing else changed, so no tool has to move.
- New group `db`: `db-core`, `db-store`, `db-serve`, debi's `debi-core`, `debi-store` and
  `debi-server` moved in from its `73fafdf`. debi, to move: pin this, name these in place of its own
  and delete `crates/core`, `crates/store`, `crates/server`; `debi_core::` is `db_core::`,
  `debi_store::` is `db_store::`, `debi_server::` is `db_serve::`. Files, messages and protocol
  version 3 are as they were. Its `[profile.dev.package.debi-core]` becomes `db-core`, or the
  tests run it unoptimised. A tool new to these (till) takes the same three opt-levels:
  `libsqlite3-sys` 3, `rusqlite` 3, `db-core` 2.
- `db-store`: `KeepError::Failed` and `OpenError::Failed` hold an `io::Error`, the system's own
  where there is one, where they held a `String`. They print the same. Still words where the
  system fails, against the errors rule, for a later change: `Store::log`, `removed`, `push`, `pull`,
  `reread` and `git`, and `db-serve`'s `start`, `load` and `Remote`.
- New: `core-midi`, `file-smf`, `jack-midi`, written for midl. Nothing for a tool to do.
- `hw-mcu`: its parser and `Midi` moved to `core-midi`. `hw_mcu::{Midi, Parser, hex}` and
  `hw_mcu::midi` still name them, so nothing to do. `Midi::bytes` now masks a channel or value
  too big for its byte, where it wrote it as it was.
- `hw-midi`: `msg` is now `core-midi`'s, under the same name, with more messages in it
  (`note_off_vel`, pressure, bend, song position, the real-time bytes). New: `In`, a port read
  with each message's time. Nothing for a tool to do.
- `hw-midi` (so `hw-mcu`'s and `hw-surface`'s ports too): `open` and `Out::open` waited, for as
  long as it took, on a port another program held (seen on a UMC204HD with jackd's `-X raw` and
  `-X seq`), so `Refused::Busy` never came. They now return it at once. Reads and writes block
  as before. Nothing to do.
- `jack-midi`: a new example, `loopback`, times MIDI out and back in through a cable.
- `jack-midi`: new `Client::ports`, the graph's MIDI ports. Nothing for a tool to do.
- New: `ui-text`, text wrapped in cells, positions there and back, and scrolling by line: the
  layout webber, grr and an EditML editor are to share. Nothing for a tool to do until it moves.
- `ui-paint`: new `Reading`, `Prose` set by `ui-text`, with its blocks, look and methods.
  **`Prose` and `Reading` both exist until grr has moved**, then `Prose` goes. To move, grr
  calls `Reading::set` for `Prose::set`. It draws the same pixels, but for: a no-break space
  holds its words together, zero-width marks and control characters take no cell, and a page
  back in a box under a line tall goes back a line, where `Prose` goes to the top. Snapshot
  its screens before moving, to compare.
- `ui-paint`: new `Font::write` (a box for a letter the font lacks), `Font::slant`,
  `Fonts::auto_size` and `Fonts::faces` (with `Faced`), from webber's `panel.rs`, so that it can
  drop its own `write`, `slant`, `auto_size` and `faces` when it moves. To move its layout onto
  `ui-text`, it wraps each block with `ui_text::wrap` (a control is a `Hold::Unit` span, a cut
  marked with `Wrap::mark`); its positions become bytes, not characters. Boxes, tables, forms
  and folding stay webber's.

## 2026-12-13

- `ui-kms`, `ui-panel`, `ui-keys`: a screen plugged in, unplugged or swapped on the console is
  followed. `ui_panel::run` does it, so nothing for a tool on it to do but expect a `draw` at
  another size (and `scale`), as in a window. Once running, it no longer quits for want of a screen:
  it waits for one. A tool that runs `ui_kms::Screen` in a loop of its own (muntin) can take the new
  `Screen::watch` (poll `Watch::fd`, then `Watch::read`) and `Screen::replug`, which returns
  `Plug`. `ui_keys::Pointers::resize` is new.
- The servers' contract (`RFC-serve-contract.md`, "Amended 2026-12-13"): a tool one person works
  at takes no `oldest` or `speaks`, and its panel says when the server speaks another version. No
  crate changes.
- `ui-panel`: a panel can size itself by how dense the screen is. `Panel` has two new methods
  with defaults, so nothing for a tool to do: one that returns true from `scales` is told
  `scale(n)` before its first draw and when it changes, and on a scaled output its window has the
  screen's own pixels. `ui-kms` has `scale_for` and `Screen::{mm, scale}` (the console's, from
  the screen's millimetres), `ui-wayland` `Window::{own_pixels, scale}` (the compositor's), and
  `ui-paint` `Fonts::with_doubled` (sizes past 32). On the console, `run` says the screen's
  millimetres and scale at start for a panel that scales. `ui-wayland` now takes `wayland-protocols`' `staging` feature.
- `ui-keys`, `ui-wayland`: two fingers on a touchpad scroll. `Pointer` has a new variant,
  `Scroll { x, y, right, down }`, in pixels, so a tool that matches `Pointer` without a `_` arm
  adds one, and one that should scroll by touchpad takes it. On the console two fingers no
  longer move the cursor, and a two-finger tap whose fingers land at once is a right click (it
  was a left one).
- `ui-wayland`: after `hide_cursor` (a key pressed), clicks and the wheel are still heard where
  the pointer was; they were dropped until it moved. Nothing for a tool to do.
- `ui-panel`: on a bar too narrow to type in beside them (under 20 characters), `Bar` draws no
  DONE or CANCEL and gives the line their room; Enter and Esc are as they were. Wider bars are
  unchanged, so nothing for a tool to do.
- `ui-paint` reads PCF fonts: `Font::load` and `Font::parse` take either kind,
  `Fonts::terminus_pcf` loads `xfonts-terminus`'s Unicode faces (about 1,300 characters each) and
  `Fonts::filled_from` adds what they lack from the console's, which hold some they don't.
  `Fonts::terminus` is as it was, so nothing for a tool to do unless it wants the more.
- **One rule for errors** (`CLAUDE.md`, "Errors"): what fails because of the system is now a
  `std::io::Error`. These returned `Result<_, String>` and now return `io::Result`:
  `jack_client::open` and `Graph::connect`, `jack_server::{probe, start, stop}` and
  `Monitor::open`, `jack_record::sources`, `analyze_bench::jack::Bench::open`,
  `aes67_wire::{join, listen_sap}`, `hw_interfaces::resolve` (a `NotFound` when it isn't
  plugged in), `ui_panel::run`, and `ui_wayland::Window::{open, poll, present}`. The words are
  the same. A tool whose own function returns `Result<_, String>` and uses `?` on one of these
  adds `.map_err(|e| e.to_string())`, or moves that function to `io::Result`. A tool's own
  `Graph` (a simulation) returns `io::Result<()>` from `connect`. What's refused for what
  someone wrote (bay's patch lines, settings, a server's refusals) is as it was.
- `core-units`, new: `db_to_gain`, `gain_to_db`, `db_to_power`, `power_to_db`, the `_floored`
  pair (never below `FLOOR_DB`, −300). The crates that had their own dB helpers call it. The
  public ones stay under their old names as re-exports (`analyze_loudness::db`,
  `analyze_testkit::{db, level}`, `dsp_dynamics::rigs::{db, level}`, `room_opening::db`), so
  nothing for a tool to do; a tool with its own copy can take `core-units` when it next moves.
  Where a crate used the standard library's `log10` or `powf` it now goes through `libm`, like
  the rest: every test and reference file still matches.
- **Every crate renamed, and the suites merged into one repository, `libs`** (Warren,
  2026-12-13). `suite-audio-libs` is now `https://github.com/verkaro/libs` (GitHub forwards the old
  address); `suite-light-panel` and `suite-aes67` are merged in with their history, and stay
  where they are on GitHub until the tools have moved. Each crate is named for its group and
  folder, `crates/GROUP/NAME` as `GROUP-NAME`; the README has the table of old and new names. A
  tool moving its pin here has to:
  - change each dependency's name and address (`as-wav = { git = ".../suite-audio-libs" }` becomes
    `file-wav = { git = ".../libs" }`, and likewise for `lp-` and `a67-` crates);
  - rename the paths in code (`as_wav::` becomes `file_wav::`);
  - patch `https://github.com/verkaro/libs` in its `.cargo/config.toml`, at the new folders.
  Nothing in what the crates do changed. JACK client names, temporary files' names and the
  `a67-return` program keep their old names.
- `jack-bay` (was `as-bay` and `as-bay-jack`): **the bay's JACK backend is now `jack_bay::jack`**,
  behind the `jack` feature, on by default. A tool that used `as_bay_jack::X` uses
  `jack_bay::jack::X` and drops the second dependency. A tool that wants the bay without JACK
  turns default features off.

## 2026-12-12

- `as-serve`: `Tool::allows(&Request)`, a tool's own word on a request after `same_site`, for
  one stricter than it (Quoin, against DNS rebinding by this machine's own name). All pass by
  default: nothing for a tool to do.

## 2026-12-03

- `as-focusrite`: **a layout with a remote talkback** (vkro's decision 11): `Layout::with_talkback`
  (the internal way: a cue, Mix G·H on LINE 3·4, and `TALKBACK_SOURCE`, `PCM 19`, on a mixer
  input, in no mix; the Clarett+ 8Pre's channel 16 gives up its live input for it), `unheard`,
  `CUE`, and `Layout`'s new field `talkback`. `Layout::of` is as it was: nothing to do unless a
  tool wants a talkback.

## 2026-12-02

- `as-serve`: `hostname()`, this machine's name as one word, and `Who::here()`, this login on
  it, for a server's `host` and a client's `who`. For folio taking the servers' contract. New:
  nothing for a tool to do. callboard has its own of each, and may take these when next there.

## 2026-12-01

- `as-serve`: **the servers' contract's common parts** (`RFC-serve-contract.md`, settled by
  Warren 2026-12-01). All new; `Tool`, `Joining`, `Server` and `Clients` are as they were, so
  nothing for a tool to do until it takes the contract, in the order callboard, debi, folio,
  vkro, each at its next protocol change.
  - `Who::new(user, host)`, each one word without `@`; `May::new(list)`, names and addresses in
    one list (an entry that reads as an IP address is an address, matched exactly), empty for
    anyone; `Versions { version, oldest }` and `check(speaks)`, the words for a client outside
    them, for a panel's check too.
  - `People<P>`, kept in the tool's state with whatever it keeps for each client: `join` in
    `hello`, `who(id, who, speaks, watch)` for `done`'s words (a second `who`, or one without
    `speaks`, refused), `may_change(id)` for a watcher's refusal, `on` and `present` for
    `presence`, `left` in `Tool::left`. It replaces callboard's `peers` and vkro's `may` and
    `from` maps.
  - `stale(what, By, when, verb)` and `when(at, now)`: `5msp changed since you began, by
    bo@deckbox at 10:02: look at it again, then edit`, or `on disk at 10:02`. `as-serve` now
    depends on `as-localtime`.
  - `Watch::new(dir, pass)`, `look()`, `wrote(path)`: files made, changed or gone under a
    folder, looked for on the tick; the tool's own writes said, so they don't come back.
  - The `kit` feature, for a tool's dev-dependencies: `Kit::start`, `client(name)`, `send`,
    `read`, `skip`, `quiet`, `leave`, a `Transcript`, and `golden(path, text)` (`BLESS=1`
    writes it).

## 2026-11-30

- `as-jack-keeper`: **`Player` gains three methods, each with a default that changes nothing**,
  for dexter-foley's move, none called on JACK's thread: `supersedes(new, waiting)`, whether a
  message just sent takes the place of one not yet handed to the player (by default every one
  arrives); `when_lost()`, asked of each new player, what to run if JACK goes away under it,
  before `attached()` says false; and `say(client, line)`, how the keeper's lines reach stderr
  (by default `client: line`). Nothing for a tool to do.
- `as-flac`: a backspace or form feed in a tag is journalled as `\b` and `\f`, as `serde_json`
  wrote them for dexter-foley, where it wrote `\u0008` and `\u000c`: the 2026-11-09 entry's
  "byte for byte" now holds. Either reads the same. Nothing for a tool to do.
- `as-wav`: **the reader finds the audio as it did when it came from dexter-foley**, found on
  foley's move. Since it learnt to keep other chunks (2026-11-01), a RIFF size that stopped short
  of the `data` chunk read as "no audio data"; a second `data` chunk replaced the first; and a
  `fmt ` after the audio changed the format, or gave one to a file that had none before it. Now
  the audio is looked for whatever the RIFF size says, and the first `data` and the `fmt `
  before it stand. Every file written well reads as before: nothing for a tool to do.

## 2026-11-29

- `as-measure`: **truer** (Warren, 2026-11-29: the sweep measurement "as accurate and true to
  itself as possible"), measured on synthetic rooms known exactly, 30 Hz to 18 kHz. The uncut
  IR was −44 to −48 dB from its room, and is now within −90 to −111 dB with no noise
  and a clean speaker. Two causes. The division was held up by 1e-5 of its strongest bin, which
  read 0.08 dB low at 16 kHz: now 1e-10 (`Inverse`, so `as-bench` has it too). And only 50 ms
  was kept before the arrival, which cut the low edge's ringing: now 0.25 s, or half the second
  harmonic's lead on a short sweep (`make::lead`, `Take::pre`; `PRE` is the most). The trimmed
  IR is about −40 to −46 dB, as before: the cut's own cost, under 40 Hz most of all. The IRs no
  longer match dexter-place's to the sample.
- `as-measure`: **only a sweep's spoiled slices are left out** (agreed by Warren, 2026-11-27),
  from three sweeps on, where the whole sweep was; a sweep spoiled in over a fifth of the band
  still goes whole, and two are only averaged. With nothing spoiled the IR is the plain average,
  to the bit. `Found` gains `share` and `spoiled` (where, in the recording), `Take` gains
  `pre`, `quieter` (how far under one sweep's noise the IR's is) and `harmonic_lead` is new.
  It takes memory: measured on the default plan (four sweeps of 10 s) at 96 kHz, about 1.2 GB
  at its most in M-S (the test, its made-up recording with it) and 0.9 GB in mono. It grows
  with the sweeps' length and count. No tool was on it yet.
- `as-measure`: `lead` and `harmonic_lead` are named from the crate's top; a slice 100 dB under
  what's there on average is never counted as spoiled, so a digital copy, whose sweeps differ
  only by their rounding, has nothing left out. irma-sweep is on it: nothing else to do.
- `as-measure`, new (`irma-sweep`'s step 1, `../IrmaSweep.md`): dexter-place's measuring, moved
  in. `Sweep`, the sweep as a function of time; `Plan`, the file played in a room (a file place
  wrote is still known by `Plan::of`); `Inverse`, the suite's one deconvolution; `make`, the IR
  from a recording. **One change from place's:** a `Take` holds its IR uncut, at its level
  against the sweep, as the mics heard it (M-S not yet decoded), with `onset`, `cut` and `range`
  beside it. `Take::ir` decodes it, and `Take::trimmed` makes place's cut on the way out. Run
  beside place's own code on synthetic recordings, the trimmed IRs matched within 2.4e-10 a
  sample. Reading and writing files didn't come: that's the tool's. Nothing for a tool to do.
- `as-bench`: its sweep and deconvolution are `as-measure`'s, so the suite has one of each for
  measuring. `Signal`s with a sweep now fade it out over 5 ms, not 10. `response::deconvolve`
  divides in the frequency domain, where it convolved with the sweep reversed; its signature and
  what it gives are as they were, its numbers not to the bit. New: `response::sweep_of`. No tool
  is on `as-bench`: nothing to do.
- `as-envelope`: `corpus::sweep`, and so the "sweep" item of `corpus::all`, is
  `as_measure::Sweep`, so the suite has one sweep. It fades out over 5 ms, not 10; its length,
  top and 100 ms fade-in are as they were. Tape reads the corpus: its quick envelope, E1 to E16,
  passed on it (`./family.sh check --slow`). Nothing for a tool to do.
- `as-bay`: **`Sheet::last_snapshot()`**, new: the graph as it was last taken, without asking
  the backend again, for Dexter's step 9. Dexter keeps its tracks' `out:` and its mixes from
  the graph, and a JACK that has stopped must not read as one with nothing patched. Nothing for
  a tool to do.

## 2026-11-27

- `as-bay`: **studio names show:** `Session::names` takes a client's studio alias as its shown
  name, after the session's, and `Session::bundles` declares the studio's bundles, so a row
  named in the studio is labelled by it. Nothing to do for a tool without studio names.

- `as-bay`: **studio names**, new (Warren, 2026-11-27; bay-rs `docs/dev/DESIGN-studio-names.md`):
  `as_bay::studio`'s `Studio` reads and writes a studio file, patch syntax in blocks, each
  started by `interface ID` (an `as-interfaces` id), with only `alias` and `bundle` in them.
  `Session::set_studio(studio, present)` takes the names of the boxes the caller says are here,
  below the session's own names and above the shown ones, and gives back the ids away;
  `Session::studio()` reads them. `Statement` gains no variant: nothing to do for a tool.

- `as-bay`: **`Resolver::candidates(name)` and `Session::candidates(snap, name)`**, new: the
  clients a name could mean when it means more than one (`ambiguous_name`), by raw name, so a
  front end can ask which (bay's D3). Nothing to do for a tool. A bundle's name has none: it means the bundle.
- `as-bay`: a shown name never takes over what a name already meant. A generated alias the
  session's own resolving takes to another client (`focusrite-out`, a substring of a short
  `focusrite-out-mix`) isn't shown, so it keeps that meaning, and is typed by its raw name.
  So the entry above holds as written: nothing that resolved reads differently.

- `as-bay`: **the names views show resolve too** (Warren, 2026-11-27, for bay's dialog:
  `bay-rs/docs/dev/DESIGN-front-end.md`, D1). A generated alias (`focusrite-in`) reads as typed
  while no other client's generated alias shares its base; with two Scarletts plugged in,
  neither does, since which is `-2` depends on the clients' order, and a staged line naming one
  goes stale rather than meaning the other. Below the session's own names, so those still win.
  New: `Session::shown(snap)` (the scope), `Session::client_of(snap, name)`,
  `Compiler::with_shown(scope)`, `Names::shown` and `Names::is_shown`. `Session::compile`,
  `compile_tolerant`, `Stage` and `Matrix` use them. **What a tool sees:** what was
  `unknown_name` may now resolve, nothing that resolved reads differently, and `Names::typable`
  gives the shown name, so a `Matrix` axis's `typed` and every staged text get shorter
  (`REAPER[5-6] > focusrite-out`, where it spelled out `alsa_output.usb-…`). A golden file
  holding a staged line to a long-named client changes when its pin moves here. Printed
  patches still carry each `alias` line, so files don't count on it. `Compiler::new` alone, and
  the free `compile_tolerant`, resolve as before.

## 2026-11-25

- `as-page-kit`: **`kitWave(r, msg, o)`**, the waveform on a page (`RFC-waveform.md`, w2), from
  the `wave` message `as-wave`'s doc has: straight or dB, times, markers, a curve, and with the
  whole sound's picture a window that's empty past its ends over an overview strip. With it:
  `kitWaveOpen`, `kitWaveFollow` (the window that follows a mark, `KIT_WAVE.steps` of its
  nudge steps across), `kitWaveSplit`, `kitWavePlot`, `kitWaveTimeAt`, `kitWaveStripTimeAt`.
  Every new name starts `kitWave` or `KIT_WAVE`. No key is added to `KEYS`. Its panel half is
  `lp-paint`'s `Wave`, `Window` and `Whole`; both halves are held to
  `crates/page-kit/testdata/wave-view.txt`. `SUITE_PAGE_TEST=1 cargo test -p as-page-kit
  --test wave` runs it in Falkon offscreen. Nothing for a tool to do until it takes it.
- `as-wave`, new (`RFC-waveform.md`, w1): `picture` (irma's, to the bit; **the onset is now
  `Option<usize>`**, and with `None` there's no decay), `file_picture` (a WAV's span, only its
  frames read), `overview` (a whole WAV or FLAC), `cached_overview` (kept in a folder the tool
  names, never the source's own), and `MAX_COLUMNS`, `OVERVIEW_COLUMNS`. Its doc has the
  `view` and `wave` messages, with `whole` as the whole sound's picture. **A FLAC's span is
  refused** until `as-flac` can seek (irma's `RFC-flac-from-disk.md`). irma takes it at w3:
  `picture(.., onset)` becomes `picture(.., Some(onset))`. Nothing else for a tool to do.
- `as-surface`, new: Dexter's `crates/surface` less its adapter (`RFC-as-surface.md`, s2), for
  sonofader2 first. Nothing for a tool to do until it takes it. Dexter, at its step 11: its
  crate becomes the adapter alone on this one, and three things differ. **`Taper` is data:**
  `Taper::Dexter` is `Taper::DEXTER`, and a desk may give its own (`Taper::new`). **`testbed`
  is public.** **`process` is `lock`:** `take`, `running` and `stop` take the lock file's own
  path, and `lock_path` is gone, so Dexter passes `<socket>.surface`. Dexter's open asks on
  the surface's rules are built here from now on (RFC, question 5).
- `as-mcu`, new: Dexter's `crates/mcu` (`RFC-as-surface.md`, s1). Mackie Control, the
  FaderPort V2's table, and the surface's port kept open. A port that goes between being found
  and being opened reads `Status::Missing`, where Dexter's said `Failed`. Nothing for a tool
  to do until it takes it: sonofader2 first, Dexter at its step 11.
- `as-rawmidi`: **`Card`, `cards`, `Want`, `find_wanted` and `open`** (read and write), from
  Dexter's port finder. `ports`, `find`, `Out` and `Refused` are as they were, but a card
  listed with no " - " is named by the whole text, where it had no name (ALSA writes the
  " - "). Nothing for a tool to do.
- `as-interfaces`: its cards come from `as_rawmidi::cards`, the one reader of
  `/proc/asound/cards` now, where it had its own (one of each thing). What it returns is as it
  was. It brings `as-rawmidi` with it: a tool that patches the suite by crate may want that
  line too (`../family.sh patches`).
- `as-jack-client`: **`reconcile_make_first`**, from vkro: `reconcile` in the other order, the
  new connections made before the old are cut. `reconcile` still cuts first (Warren,
  2026-11-25), and so do `as-jack-keeper` and `as-jack-capture`. Nothing for a tool to do.
- `as-focusrite`: **`layout`**, from vkro: the 18i20's and the Clarett+ 8Pre's sixteen channels
  laid out for internal or external monitoring: `Layout` (`of`, `writes`, `apply`, `tape_of`),
  `Rig`, `Way`, `Monitor`, `Channel`, `Write`, `Unfit`, `LOOP_SOURCE`, `LOOP_OUT`, `RETURN`.
  Also `CLARETT_PLUS_8PRE`, the 8Pre's controls for `Fake`, and the `dump` and `layout`
  examples, which only read a card. Additions only: nothing for a tool to do.

## 2026-11-12

- `as-dynamics`: **`fet`**, the FET, its RACK voicing (step 7 of `specs/shared.md`; its spec is
  `crates/dynamics/docs/spec-fet.md`): `Fet` (`new`, `set`, `process`, `process2`, `settings`,
  `settled`, `readouts`), `Settings` (`on`, `voicing`, `rack`), `Rack`, `Voicing`, `Figures`,
  `RACK`, `Button`, `Readouts`, `controls`, `curve`, `stage`, `attack_time`, `attack_dial`,
  `release_time`, `release_dial`. Nothing for a tool to do: sonorack takes it at its step 7.
- `as-dynamics`: **`opto`**, the optical, its RACK voicing (step 6 of `specs/shared.md`; its spec
  is `crates/dynamics/docs/spec-opto.md`): `Opto` (`new`, `set`, `process`, `process2`,
  `settings`, `settled`, `readouts`), `Settings` (`on`, `voicing`, `rack`), `Rack`, `Voicing`,
  `Figures`, `RACK`, `Position`, `Readouts`, `controls`, `curve`, `threshold`, `reduce_for`.
  `Follower::attack_time` and `release_time`, new. Nothing for a tool to do: sonorack takes it at
  its step 6.
- `as-dynamics`: **`deess`**, the de-esser (step 5 of `specs/shared.md`; its spec is
  `crates/dynamics/docs/spec-deess.md`): `DeEsser` (`new`, `set`, `process`, `process2`,
  `settings`, `settled`, `readouts`), `Settings`, `Mode`, `Listen`, `Readouts`, `controls`,
  `response`, `band_q`. Nothing for a tool to do: sonorack takes it first, at its step 5.
- `as-dynamics`, new (step 4 of `specs/shared.md`; its spec is `crates/dynamics/docs/spec.md`):
  the core the de-esser, optical and FET share: `Knee` (`ff`, `fb`, their slopes, `curve`,
  `curve_ff`), `Follower`, `peak_db`, `MeanSquare`, `one_pole`, `gain`, `Fade`, `samples`,
  `MAX_GR_DB`, `FADE_S`, `RAMP_S`; `Ramp` re-exported. No unit yet. Nothing for a tool to do.
- `as-control`: `Ramp` (`new`, `retarget`, `jump`, `advance`, `now`, `target`, `done`), moved out
  of `as-eq`, where it was private; `as-eq`'s output is unchanged, bit for bit. Nothing for a tool
  to do.
- `as-eq`, new (step 3 of `specs/shared.md`; its spec is `crates/eq/docs/spec.md`): `Eq`
  (`new`, `set`, `process`, `process2`, `settings`, `settled`, `readouts`), `Settings` (`get`,
  `set_by_id`, `held`), `Layout::CHANNEL`, `controls`, `response`, `band_response`, `marker`,
  `q_eff`. Nothing for a tool to do: sonorack takes it first, at its step 1.
- `as-biquad`: `Biquad::matched`, `peak_matched`, `low_shelf_matched`, `high_shelf_matched` and
  `inverse`, added (step 2 of `specs/shared.md`, for `as-eq`). `lowpass_matched` unchanged, bit for
  bit. Nothing for a tool to do.
- `as-control`, new (step 1 of `specs/shared.md`; its spec is `crates/control/docs/spec.md`):
  `Control`, `Kind`, `Scale`, `Unit`, `Law`, `Shows`, `Size`; `clamp`, `step`, `grid`, `format`,
  `parse`, `find`, `check`. Nothing for a tool to do: `as-eq` and `as-dynamics` take it first.
- `as-bench`, new (step 0 of `specs/shared.md`; its spec is `crates/bench/docs/spec.md`):
  signals under a ceiling with a sync mark, `align::find`, `check::{calibrate, check}`,
  `figures` (TOML), `picture` (as data), `sitting` (the measuring list, resume, redo),
  `jack::Bench` (two outs, two ins, never connecting a port), and `run_model`. Nothing for a tool
  to do until it takes it: sonorack's `measure` first.
- `as-jack-keeper`, `as-jack-capture`, `as-transport`: their dummy tests run on
  `as_jackd::Dummy`, the servers now `keepertest-<pid>`, `capturetest-<pid>` and
  `transporttest-<pid>`; keeper and capture no longer depend on `libc`. Nothing for a tool to do.
- `as-jack-client`, new: `open(name)`, `lock_memory(note)`, `Notices`/`Notify` over a `Counts`,
  `Graph`, `JackGraph`, `reconcile`, the one copy of what `as-jack-keeper` and
  `as-jack-capture` each had (Warren, 2026-11-12). Their interfaces don't move: nothing for a
  tool to do. `as-jack-capture` now says why a client couldn't open in `as-jack-keeper`'s words
  ("another … is running", "is jackd running?"), and notes once if memory can't be locked.
- `as-serve`: `Tool::left(id)`, called when an admitted client has gone (it left, was closed for
  falling behind, or the server is ending), once, after its last command, with nothing locked.
  A default that does nothing: nothing for a tool to do (jackbay's `SPEC.md` 8.1).

## 2026-11-11

- `as-bay`: **`as_bay::sheet`**, new (`RFC-as-bay.md`, b2): `Sheet::new(backend, grouping)` or
  `with_rules(…, rules)`, `op(screen, Op) -> Result<Matrix, Refused>`, `forget`, `define`,
  `undefine`, `set_names`, `snapshot`, `count`. Nothing to do for a tool until it takes it.
  - **`Rules`**: `check`, `warnings(now, after)`, `shown`, `reserved`, `favourites`, `log`, each
    letting everything by unless a tool says otherwise. A warning that `ask`s refuses APPLY
    with `Refused::Ask(lines)` until `anyway`; one that doesn't is only said. So `Refused` has
    `Ask` beside the RFC's `Patch`, `Rule` and `Other`, and Dexter's loops and prints are one
    `warnings` list.
  - **The speaker mark is the tool's** (jackbay's ask 2): each staged line carries its `links`
    by full port name, and the tool marks it over the `Matrix`. The sheet marks nothing.
  - **`Matrix`** has `PatchMatrix`'s fields, with `warnings` for `loops` and `prints`, rows'
    and columns' `declared` for `track`, and `grouping`. A line's `words` are as said when it
    was staged.
  - **A screen's own grouping** (jackbay's `SPEC.md` 8.3): `Op::View` carries `grouping`, None
    being the sheet's own. Under it, `View::grouping` and `Session::bundles_with(snap,
    grouping)`; None as before. Nothing to do for a tool that writes `View`s with
    `..View::default()`; one written field by field adds `grouping: None`.
  - On the fake backend it needs no JACK: a tool's `--sim` runs it as it is.
- `as-bay` and `as-bay-jack`, new crates, moved in from Dexter at `e98d44f` for jackbay
  (`RFC-as-bay.md`, b1; the sheet, b2, is still to come). Nothing to do for a tool until it takes
  them. Dexter keeps its own copies until its step 9, which has these to follow:
  - **`as_bay`** is `bay_core`, and **`as_bay_jack`** is `bay_jack`, as they were.
  - **`Jack::open_as(name)`**, new: the backend's client under a tool's own name. `Jack::open()`
    is `bay`, as before.
  - **The live test** runs with `SUITE_JACK_TEST=1` on `as_jackd::Dummy`, where Dexter's is
    `BAY_JACK_TEST=1`.
- `as-page-kit`: the common keys gain tier 3's letters (Warren, 2026-11-11, `../STYLE.md`, "Keys"):
  `m` "mark here", `-` "mute", `=` "solo", `o` "the loop on or off", as `lp-keys` has them. **What
  a tool has to do** when its pin moves here: a `keys.json` that uses one of the four for
  something else fails the keys test until it moves the key or says why in `differs`. BRR (mark
  on `t`, mute and solo on `m` and `M`), foley (loop on `l`) and irma (LOOP with no key) have
  moves listed in `../STYLE.md`, "Not yet the same", item 17. irma's `m` already reads "mark here". irma's `o` (the outs) and focusrite-ctrl's `o` (the scenes) move
  off it (Warren, 2026-11-11). Patched to this folder, BRR, irma and focusrite-ctrl fail their keys
  test at once, not only when their pins move; each deals with it in its next session.
- `as-jackd`, `as-interfaces` and `as-localtime`, new crates, moved in from Dexter at `e98d44f`
  for jackbay (`RFC-as-jackd.md`). Nothing to do for a tool until it takes them. Dexter keeps
  its own copies until its step 8, which has these to follow:
  - **`Settings`** is `JackConfig`; `args(server)` is `jackd_args()`, with the server's name
    passed; `on_dummy(captures, playbacks)` takes the counts a project's tracks make.
  - **`start(&Start, probe, log, out)`** for `start_server(&Config, log, out)`. `Start` holds the
    settings, the interface's id and the setup commands. `Start::interface_missing` is the test
    in `without_interface`.
  - **`stop(probe, refuse, force)`** for `stop_server(force)`: Dexter passes its engine's name.
  - **The log** is `$XDG_STATE_HOME/jack/jackd.log`, shared by whoever starts JACK (Warren,
    2026-11-11). `run_start`, `tail` and `noise` as before; `Follow` reads new lines.
  - **`Monitor`** has `graph()` beside `xruns`, `shut_down`, `dsp_load` and `clients`; Dexter's
    `watch` text is built on it and `Follow`.
  - `find`, `running_io`, `running_driver`, `running_alsa_device` and `started` as before.
- `as-jackd`: `Dummy`, the tests' JACK server (`<tool>test-<pid>`, dummy driver, stopped by its
  own pid), and `eventually`. Every tool, and `as-jack-keeper`, `as-transport` and
  `as-jack-capture` here, writes its own today: each can move onto it when it wants.

## 2026-11-10

- `as-focusrite`: `Focusrite::spdif_source` (a Clarett's `S/PDIF Source Capture Enum`, the
  8Pre's, from the driver), `Now::digital_mode` and `spdif_source`, and `Change::Clock`,
  `DigitalMode` and `SpdifSource`, each by its item's name. *Breaks* a `match` on `Change`
  with no `_` arm, and a `Now { … }` written in full.
- `as-meter`: `Ladder::level_db` and `peak_db`, the bar's level and the held peak in dBFS, for
  focusrite-ctrl's ring after a knob's gain. Nothing to do.
- `as-serve`: `Joining::from`, the address a client connected from, for a tool that lets
  only some addresses change things (focusrite-ctrl's `--controller`). Nothing to do.
- `as-focusrite`, for focusrite-ctrl (its step 1). Nothing to do for a tool that doesn't use
  it; Dexter, moving onto it at its step 7, has the items marked *breaks* to follow:
  - **The meters:** `Focusrite::meter` (`Meter`: `db`, `full`), `meter_dests`, `meter_of`,
    `read_meters`. One value for each routing destination in the driver's order (analogue,
    S/PDIF, ADAT outputs, mixer inputs, captures), each the level of its source.
  - **The Clarett 2Pre:** `CLARETT_2PRE`, `testdata/clarett-2pre.txt`, rewritten by the card
    test's `BLESS=1` on a 2Pre as the 18i20's is on an 18i20.
  - **`Focusrite`** gains `standalone`, `firmware`, `validity`, and `Line` gains `label`
    (`Monitor L`). *Breaks* a `Line { … }` written out in full.
  - **`Panel`:** `Now` gains `lines` (`LineNow`), `standalone`, `firmware` and `validity`;
    `Change` gains `LineHw`, `LineVolume`, `LineMute` and `Standalone`. *Breaks* a `match` on
    `Change` with no `_` arm.
  - **`hand`, new:** `Dest`, `route`, `routes`, the destinations by name (`dest_named`:
    `LINE 1`, `MIXER 3`, `CAPTURE 2`), and `Mixing`: a mix's sources added, cut or made the only
    one, the mixer's inputs shared out by need and freed when no mix hears them, gains kept as
    written and `write_all` after a panel scrambled the driver's copy. `MixError` says why not.
  - **On the interface:** `sets_by_hand_and_puts_it_back`, under `SUITE_FOCUSRITE_TEST=1`, on
    any Focusrite, touching only a mix nothing plays.

- `as-focusrite`, a new crate: Dexter's `dexter-focusrite`, moved in for focusrite-ctrl. The
  same interface as Dexter's at `e98d44f`. Its tests on the interface itself are
  `SUITE_FOCUSRITE_TEST=1` (and `SUITE_FOCUSRITE_JACK=1` for `landing`); the fake's file is
  rewritten with `BLESS=1` on an 18i20 3rd gen. Nothing to do for a tool until it takes it.

## 2026-11-09

- `as-serve`, a new crate: a tool's server over `as-http` and `as-ws`. `Server::serve` runs the
  listener, the checks on each connection (`same_site`, `GET` and `HEAD` only), the WebSocket at
  `/ws` and a tick; `Clients::send` and `send_to` reach the clients; a tool implements `Tool`
  (`hello`, `command`, `refusal`, and `tick`, `get`, `note` if it wants them). A client whose
  queue of 256 fills is closed. Nothing to do for a tool that has its own. BRR, Tape and ducky
  can each replace theirs with it, in their own sessions (`../HANDOFFS.md`).
- `as-flac`: `tags`, a FLAC's Vorbis comments read (`tags::read`), set safely (`tags::set`,
  `set_as`: a new file, every other block and every audio byte checked against the old,
  journalled, renamed over) and put on a stream in memory (`tags::with_tags`), from dexter-foley's
  `foley-tags`. No field is refused by name: foley, when it moves, keeps its own check that
  `SERIAL` is never set. The journal's lines are as foley's. Nothing to do until a tool takes it.
- `as-ir`: `numbers`, an IR's numbers after ISO 3382-1 (`numbers::describe`, `span`, `onset`,
  `weight`, `BANDS`), from dexter-place's `core/src/numbers.rs`. It takes `&[Vec<f32>]`. `as-ir`
  now depends on `realfft`. Nothing to do until a tool takes it.
- `as-page-kit`: `kitBar`, the command bar (`STYLE.md`): `ask`, `offer`, `type` (a line, with a
  `check` that keeps it open), `choose`, and `screen` for the screen's levels. `key()` now keeps its
  name and section in `HITS`, and a disabled key lands in `HITS` too, with an empty rect, so the bar
  can dim it; a page's own hit test still can't reach it. `kitSection(name)` says which section the
  keys drawn next fall in, in place of `label()`, which is also used for column heads and counters.
  To take it up: call `kitBar.key` first in the key handler, `kitBar.tap` for `bar:` hits,
  `kitBar.letGo` for other clicks, `kitBar.draw` last, in a footer of its own.
- `as-page-kit`: `KEYS`, the family's common keys as data, and `check_keys(declared, pages)` for a
  tool's tests: a common key meaning something else with no `differs`, and a key a page compares
  against that isn't declared, both fail. `kitKeysOver(list, screens, r)` draws a tool's `?`. To take
  it up: a `keys.json`, a test calling `check_keys`, and a `?` (`PLAN.md`, "The keys and the command
  bar"). Nothing changes for a tool until then.

## 2026-11-07

- `as-ws`: `client`, the client's half (`connect`, `Reader::read`, `Writer::send_text`,
  `send_binary`, `close`), from dexter-kms. Reading waits for ever unless
  `Reader::set_read_timeout` says otherwise. Nothing to do for a server; a panel uses it in
  place of a copy of its own.
- `as-http`: `read_body(r, &mut req, max)`, a body read after `read_head` up to a cap of the
  caller's. `read_request` is `read_head` and `read_body` at `MAX_BODY`, as before. Nothing to do.
- `as-ws`: `tests/echo.rs` from Dexter (an echo server over a real socket). Nothing changed in
  the crate; nothing to do.
- No crate changed. `PLAN.md`, `Dexter.md`, `CLAUDE.md` and this file added.
