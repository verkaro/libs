# Moved in from the siblings

The names below are the ones each crate had when it moved in. On 2026-12-13 every crate was
renamed for its group and folder (`as-wav` is `file-wav`, in `crates/file/wav`); the README has
the whole list. The panel and AES67 crates came with their repositories, history and all, and
where they came from is in `docs/suite-light-panel/` and `docs/suite-aes67/`.

What's below lives here now and is changed here. The siblings it came from keep their own
copies until they move over to the suite, each in its own session, through a handoff.

From `dexter-foley` at `9e1ea2226362e43f786c1d781d510e536fccb0a2` (2026-10-29), with `git
archive`, for BRR's step 1:

- `crates/wav` (`foley-wav`, now `as-wav`), with its tests and `testdata/`: renamed, its first
  comment and the tests' scratch name changed; as it was otherwise. foley had it from place,
  place from scape, scape from Dexter.
- `crates/flac` (`foley-flac`, now `as-flac`), with its tests: renamed, its first comment
  changed. foley had it from place.
- `crates/rate` (`foley-rate`, now `as-resample`, in `crates/resample`), with its tests and
  README: renamed, its first comment and the README's "Taking it" changed.
- `rustfmt.toml` and `.gitignore`, as they were.

dexter-foley moved onto `as-wav`, `as-flac` (its tags with it), `as-resample`, `as-http` and
`as-jack-keeper` on 2026-11-30, its copies gone. What its move found missing or changed here is
in `CHANGES.md` under that day.

From `dexter-scape` at `07ae205311e62ff153564bcca97816dc7649670a` (2026-10-29), with `git
show`, for BRR's step 2:

- `crates/core/src/seam.rs`, now `as-seam` (`crates/seam`): a sound is its channels, `&[Vec<f32>]`,
  where scape had its `Sample`; as it was otherwise. Its tests, from scape's
  `crates/core/src/tests.rs`, on synthetic noise and tones.
- `crates/core/src/tilt.rs`, now `as-tilt` (`crates/tilt`): its glide, `GLIDE`, a constant of its
  own (512 frames, scape's DECLICK). Its tests, on the filter alone, and one more: the same at any
  block size.
- `draw` and `mix`, from `crates/core/src/lib.rs`, now `as-draw` (`crates/draw`): what's drawn is
  a number, where scape had its `What`; the layer's seed is `own_seed`; `spread` as scape's;
  `between` and `pick` (never the same twice running) written here.

From `dexter-place` at `784f1ba6ab09b492e68bde1aca56f5b724189664` (2026-10-28), with `git show`,
for BRR's step 4:

- `crates/core/src/conv.rs`, now `as-conv` (`crates/conv`): `touched` made public, for the
  callers' own buffers; as it was otherwise. Its tests, from place's `crates/core/src/tests.rs`.
- `crates/core/src/opening.rs`, now `as-opening` (`crates/opening`): as it was. Its tests, from
  place's, and one more: between two stops, each route theirs crossfaded.

- `crates/jack`, now `as-jack-keeper` (`crates/jack-keeper`), for BRR's step 5: `src/lib.rs`
  (the keeper), `src/client.rs`, `src/sim.rs`, and the tests (`src/tests.rs`,
  `tests/dummy.rs`, `SUITE_JACK_TEST=1`). Made generic: the client's name is the caller's, and
  what plays is a `Player` the keeper makes each time it opens the client, sent messages
  through one ring and handing back what it's done with through another; place's player, its
  controls and its rule for clearing what's waiting stay place's. The tests play a steady
  value of their own.

For BRR's step 6, with `git show`:

- From `dexter-foley` at `9e1ea22`: `crates/server/src/http.rs`, now `as-http`
  (`crates/http`), with place's `listen` added; and `docs/dev/cdp.py`, the DevTools client
  for testing a page in Falkon offscreen, now `tools/cdp.py`.
- From `dexter-place` at `784f1ba`: `crates/ws`, now `as-ws`, and `crates/meter`, now
  `as-meter`, as they were but for their first comments; and its page's skins and drawing
  (`crates/server/page/index.html`: the skins, `onKey`, the LEDs, keys, ladders, readouts,
  lamps and text), now `as-page-kit`'s `page-kit.js`: the page's state taken out of them (taps
  land in `HITS`, the skin in `SKIN`), and `kitCanvas`, `chooseSkin` and `savedSkin` for a
  page to use them.
- From Dexter at `7ae6dbd` (2026-11-07, Dexter's step 2): `crates/ws/tests/echo.rs`, now
  `as-ws`'s `tests/echo.rs`, as it was but for `dexter_ws` renamed `as_ws`.
- From dexter-kms at `b7ca423` (2026-11-07, for Tape's panel): `src/ws.rs`, the client, now
  `as-ws`'s `client` module. Changed on the way: `next` is `read`; the handshake's answer is
  checked and must come within 5 s; the key and the masks differ each time, where they were
  fixed; reading waits for ever unless the reader is given a timeout (dexter-kms's 5 s is now
  its own); a close is answered, and an opcode out of place is an error, where it was taken as
  a message; `send_binary` and `close` added. Its tests written here.

Written here, not moved:

- `crates/core/scratch` (`core-scratch`, 2026-12-14, Warren): a test's own folder. It takes the
  place of the five guards the library's tests had. Nothing was copied from a tool.
- `crates/core/resolve` (`core-resolve`, 2026-12-21): names found from the words typed, from
  `RFC-resolve.md`, for futz first. A slip is the textbook's optimal string alignment distance
  of 1. Its words are the command bar's (`ui-panel`) and `jack-bay`'s; no code is theirs.
- `crates/file/recipe` (`file-recipe`, 2026-12-24): recipes read, from the family's `RFC-recipe.md`, for
  futz, lunchbox and assay. The nine in its `testdata/` are copied from that RFC and `BRIEF-lunchbox.md`.
- `crates/core/units` (`core-units`, 2026-12-13): decibels to gain and power and back, to
  replace the copies in opening, ir, sweep, focusrite, speech, testkit, wave, loudness, defects,
  bench, eq, dynamics, biquad and their tests.
- `as-flac`'s `read` (2026-10-29, at BRR's code review): FLAC read through `claxon`, whole,
  as floats; a stream cut short keeps its whole frames.
- `crates/ir` (`as-ir`, 2026-10-29): true stereo folded, unit energy, the onset, and the echoes
  without the direct sound, after place's `crates/library/src/ir.rs`, `numbers.rs`'s `onset`
  and its design's "The outside's space".

- `crates/keep` (`as-keep`, 2026-10-29), after the way Dexter's export (`renameat2`'s
  `RENAME_NOREPLACE`), place's renders and scape's modules each kept from overwriting.
- `crates/tar` (`as-tar`, 2026-10-31, for BRR's packs, step 14): a tar written and read as it
  streams, ustar with PAX for long paths and big files. Written fresh.

For Tape (its RFC, section 9), 2026-11-01, each written fresh from its RFC and the standards
named in its header:

- `crates/loudness` (`as-loudness`): BS.1770-4 gated loudness at any rate, the per-channel mean
  beside the standard's sum (Tape's A1), the short-file rule (A8), true peak through
  `as-resample`, the trim to a reference; measured a piece at a time (`Meter`, `PeakMeter`).
- `crates/biquad` (`as-biquad`): first- and second-order sections in `f64` through `libm`: a
  first-order shelf and its exact inverse, a high-pass, the cookbook's peak, a matched low-pass
  after Vicanek (2016). Added 2026-11-02, for ducky: `bilinear` (any analog second-order
  section, prewarped at a frequency), second-order high- and low-passes, the cookbook's shelves
  (Bristow-Johnson) and shelves whose poles sit at the corner, `butterworth` sections and
  `q_from_octaves`.
- `crates/bands` (`as-bands`, 2026-11-02, for ducky): band powers on the ERB-number scale
  (Glasberg and Moore, 1990), a frame every 10 ms, streamed a piece at a time. Written fresh.
- `crates/speech` (`as-speech`, 2026-11-02, for ducky): voiced frames and phrases from band
  powers against a percentile noise floor, held across short gaps. Written fresh.
- `crates/transport` (`as-transport`, 2026-11-03, for ducky's task 24): JACK's transport read
  and never moved (a client of no ports, active so a dead server is noticed, polled every 10 ms
  into atomics; forgotten rather than closed when the server goes; reattached each second), and
  a simulated clock. Written fresh, opening and losing the client after `as-jack-keeper`.
- `crates/snapshot` (`as-snapshot`): versioned detent tables, strict TOML snapshots, and an ID
  that's the same for any two that sound the same.
- `crates/envelope` (`as-envelope`): test signals, a synthetic corpus of speech-like and other
  sounds from code, and the measurements (tone, THD, products, nulls). Added 2026-11-02, for
  ducky: `corpus::speech` (`voice` through a +30 dB shelf at 250 Hz) and `corpus::phrases`.
- `crates/provenance` (`as-provenance`): a CodingHistory line, a filename suffix, a sidecar
  log, and refusing a tool's own output.
- `crates/defects` (`as-defects`): clicks and single-sample errors found by where and how high.
- `crates/rawmidi` (`as-rawmidi`, 2026-11-04, for dexter-like110): raw MIDI ports found under
  `/dev/snd` by card id, opened write-only, the messages a keyboard needs, and panic. Written
  fresh, after the way dexter-surface's `mcu` finds its ports.
- `crates/pitch` (`as-pitch`, 2026-11-04, for dexter-like110): YIN (de Cheveigne and Kawahara,
  2002) with a staged long-lag refinement, and a per-frame track. Written fresh.
- `crates/sfz` (`as-sfz`, 2026-11-04, for dexter-like110): an SFZ written as text and checked.
  Written fresh.
- `as-seam`'s `sameness` made public (2026-11-04, for dexter-like110's splice).
- `crates/jack-capture` (`as-jack-capture`, 2026-11-04, for dexter-like110): a JACK client of two
  inputs, a ring read off JACK's thread, its connections kept, reattaching to jackd with a new
  ring (said as a gap). Written fresh, opening and losing the client after `as-jack-keeper`.
- `crates/jack-client` (`as-jack-client`, 2026-11-12, when `as-bench` made a third client; Warren
  chose a crate of its own): opening the client, locking memory, the notices, `reconcile`. Written
  here, not moved: gathered from the copies `as-jack-keeper` and `as-jack-capture` each had.
- `crates/bench` (`as-bench`, 2026-11-12, step 0 of `specs/shared.md`, for sonorack's measure):
  signals, alignment, the check, the reduction, figures, pictures as data, the sitting, and a
  JACK client of two outs and two ins. Written here, not moved. dexter-place's `place-measure`
  is the same idea; nothing was read from it or copied. Since 2026-11-29 its sweep and
  deconvolution are `as-measure`'s, which did come from there (below).
- `crates/control` (`as-control`, 2026-11-12, step 1 of `specs/shared.md`, for `as-eq` and
  `as-dynamics`, and sonofader2's desks later): the controls as data. Written here, not moved.
- `crates/eq` (`as-eq`, 2026-11-12, step 3 of `specs/shared.md`, for sonorack, then BRR, ducky,
  place and irma): the channel EQ. Written here, not moved.
- `crates/dynamics` (`as-dynamics`, 2026-11-12, step 4 of `specs/shared.md`, for sonorack, then
  BRR, ducky, place and irma): the core of the de-esser, optical and FET. Written here, not moved.
  `as-control`'s `Ramp` came out of `as-eq`, where it was private, the same day.

From `dexter-foley` at `9e1ea2226362e43f786c1d781d510e536fccb0a2` (2026-11-09), with `git
archive`, for dexter-irma's step 1:

- `crates/tags` (`foley-tags`), now `as_flac::tags` (`crates/flac/src/tags`), with its tests.
  Changed: the journal's JSON is written and read by its own code, where foley used
  `serde_json`, and a line is byte for byte what `serde_json` wrote; setting `SERIAL` is no
  longer refused here, since that rule is the tool's; the file written beside the old is
  `.NAME.tags-…`, where it was `.NAME.foley-…`.

From `dexter-place` at `784f1ba6ab09b492e68bde1aca56f5b724189664` (2026-11-09), with `git
show`, for dexter-irma's step 1:

- `crates/core/src/numbers.rs`, now `as_ir::numbers` (`crates/ir/src/numbers`): a sound is its
  channels, `&[Vec<f32>]`, where place had its `Sound`, and its gain is `as_ir::unit_energy`; as
  it was otherwise. Its tests, from place's `crates/library/src/tests.rs`.

From `dexter-place` at `2a7e82203951aa31c0fd22d3afd956b63b32ff4d`
(2026-11-29), with `git show`, for irma-sweep's step 1:

- `crates/measure` (`place-measure`), now `as-measure` (`crates/measure`): `sweep.rs`,
  `make.rs` and the tests of those two. Changed: the sweep at a peak of 1 is `Sweep`, which
  `Plan` plays and `as-bench` too, its arithmetic `libm`'s; the deconvolution is its own module
  (`deconvolve`, `Inverse`); a sound is its channels, where place had its `Sound`, and the
  numbers are `as_ir::numbers`; a `Take` holds its IR uncut and as the mics heard it, and the
  cut, the level and the M-S decoding are made on the way out. `lib.rs` (files, notes, names,
  clipping said) stayed: it's the tool's, and so are its tests. New tests: a sweep worked out
  as place did is still known, the IR uncut and at its level, the same bits twice. Place keeps
  its own: it's held as it is.

From `irma-sweep` at `8225bfc` (2026-12-20), read there, for moldymike's step 9:

- `crates/irma-sweep/src/check.rs`, now `room_sweep::check`, with its test. Changed: its first
  comment, and what to do about the sweep is asked of the tool (`Remedy`), irma-sweep's own words
  being `flags`. As it was otherwise. irma-sweep takes it at its next session.

From Dexter at `e98d44f77be270380e4d086240506777ac3c62f6` (2026-11-10), with `git archive`,
for focusrite-ctrl (Warren, 2026-11-10: contributed now, Dexter moving onto it later):

- `crates/focusrite` (`dexter-focusrite`), now `as-focusrite`, with its tests and `testdata/`
  (the 18i20 3rd gen's controls, read from Warren's, a list of controls and not a recording).
  Changed: renamed; its first comment; the tests' variables `SUITE_FOCUSRITE_TEST`,
  `SUITE_FOCUSRITE_JACK` and `SUITE_FOCUSRITE_PUT_BACK`, and `BLESS`, where Dexter's are
  `DEXTER_…`; the tests' scratch names. As it was otherwise: its comments still name Dexter's
  docs, its deck and its mixes. Dexter keeps its own copy until its step 7.

From Dexter at `e98d44f77be270380e4d086240506777ac3c62f6` (2026-11-11), read with `git show`,
for jackbay (Warren, 2026-11-11: the suite's half of Dexter's step 8 first, `RFC-as-jackd.md`):

- `crates/localtime` (`dexter-localtime`), now `as-localtime`, with its tests: renamed, its
  first comment. As it was otherwise.
- `crates/system/src/interfaces.rs`, now `as-interfaces` (`crates/interfaces`), with `cards` and
  `limit` from `crates/system/src/lib.rs` and its tests from `src/tests.rs` (the two Claretts
  faked under a scratch root): renamed, its first comment, `rates` tested directly. As it was
  otherwise.
- `crates/jack/src/jackd.rs`, now `as-jackd` (`crates/jackd`), and `JackConfig` and
  `jackd_args` from `crates/project/src/config.rs`, now `Settings` and `Settings::args`. Changed:
  the settings, interface and setup commands come in a `Start`, not a project's `Config`; the
  server's name is an argument of `args`; the probe's client name, and the clients that refuse
  a stop, are the caller's; the log is `$XDG_STATE_HOME/jack/jackd.log` (Warren, 2026-11-11);
  `Settings::on_dummy` takes the counts, which Dexter makes from its tracks; `watch`'s text stays
  Dexter's. Written here: `Monitor`'s notification handler (Dexter's is its engine's), `Follow`,
  `holder`, `clients`, `Dummy` and `eventually`. Its tests are Dexter's, and
  `tests/dummy.rs`, new. Dexter keeps its own copy until its step 8.

From Dexter at `e98d44f77be270380e4d086240506777ac3c62f6` (2026-11-11), with `git archive`,
for jackbay (Warren, 2026-11-11: the suite's half of Dexter's step 9 first, `RFC-as-bay.md`, b1):

- `crates/bay-core`, now `as-bay` (`crates/bay`), with its tests and `testdata/studio.fake`:
  renamed, its first comment. As it was otherwise.
- `crates/bay-jack`, now `as-bay-jack` (`crates/bay-jack`), with its live test. Changed:
  renamed; its first comment; `Jack::open_as(name)` added, `Jack::open()` still naming it `bay`;
  the live test on `as_jackd::Dummy` (`asbaytest-<pid>`) with `SUITE_JACK_TEST=1`, where it made
  a dummy of its own with `BAY_JACK_TEST=1`. As it was otherwise.

Both are Warren's bay, bay-rs's `crates/core` and `crates/jack` at
`af5c0c7bc5a332b06898c09cae700c0e45bd1e93`, which Dexter took with `git archive` on 2026-09-29
(its `crates/bay-core/VENDORED.md`: `studio.fake` moved beside the crate, then rustfmt). bay-rs
has no licence file; here, as in Dexter, they're MIT (Warren, 2026-10-03). bay-rs's `PLAN.md`
and `SYNTAX.md`, which the comments name, aren't here yet (`RFC-as-bay.md`, Settled 4). From
now on the bay is changed here. Dexter keeps its own copies until its step 9.

From vkro at `448b61ea3dca116ef2c558b6018b36243332bc02` (2026-11-17), read with `git show`
(2026-11-25, Warren: no copies; `../Vkro.md`, step 3). vkro's `as-focusrite` was this crate at
`a8db73f`, and what it added comes back:

- `crates/focusrite`'s `src/layout.rs` and `src/layout/tests.rs`, `examples/dump.rs` and
  `examples/layout.rs`, `testdata/clarett-plus-8pre.txt` (the Clarett+ 8Pre's controls, read
  from Warren's, a list of controls and not a recording), and their lines in `src/lib.rs`.
  Changed: in the two examples' comments, the device's serial number is `SERIAL`, since this
  repository is public. As it was otherwise: its comments still name vkro's steps and the
  documents it was designed from.

From vkro at `914c095ece8087a7fb43535ebf549f49e1597934` (2026-11-16), read with `git show`
(2026-11-25, Warren: no copies; `../Vkro.md`, step 4):

- `crates/jack-client`: vkro's `reconcile` made the new connections before it cut the old. It
  comes back as `reconcile_make_first`, an option, with its test; `reconcile` stays as it was
  (Warren, 2026-11-25). Changed: the two orders share their cutting and connecting; the test
  has a twin that pins the default's order, which none did.

From Dexter at `e98d44f77be270380e4d086240506777ac3c62f6` (2026-11-11), copied 2026-11-25
(`RFC-as-surface.md`, s1; its `crates/mcu` was unchanged up to Dexter's `90a40f5`). Dexter
took it on 2026-10-18 from `verkaro/dexter-surface` (archived) at
`87ea53a43e9a022d97ad9ea7926e975e5427a516`, under the MIT licence:

- `crates/mcu`, now `as-mcu` (`crates/mcu`), with its tests and `testdata/` (the FaderPort
  V2's capture, its findings and the machine's card list; `standard.txt`). Changed: renamed;
  its first comment, and `capture.rs`'s, which names Dexter's documents; `port.rs` gone into
  `as-rawmidi` (below), `surface.rs` using it, where a port gone between being found and being
  opened is now `Status::Missing`, not `Failed`; the test that found ports is `as-rawmidi`'s,
  with a short one here for the table's card names. As it was otherwise. The capture scripts
  stay Dexter's.
- Its `src/port.rs`, into `as-rawmidi`: `Card` and `cards` (`as-interfaces` takes its cards
  from here too, its own reader gone, so the suite reads `/proc/asound/cards` once), `Want`, `find` as `find_wanted` (the crate had a `find`), and
  `open`. Its `Refused` is `as-rawmidi`'s own: `NoAccess` is `Denied`, and `Other` keeps the
  `io::Error`. Its test is `finding_by_what_is_wanted`.

Dexter keeps its own copy until its step 11.

The same day and from the same commit (`RFC-as-surface.md`, s2; `crates/surface` unchanged up
to Dexter's `90a40f5`):

- `crates/surface`, now `as-surface` (`crates/surface`), with `desk`, `binding`, `run`,
  `testbed` and their tests: all but the adapter (`dexter.rs`, `dexter_tests.rs`), which stays
  Dexter's. Changed: renamed, first comments, and those that named dexter-surface's
  `docs/design.md`; `Taper` is data (`Taper::new`, `Taper::DEXTER`, two tests added);
  `testbed` public, its top fader level read from the taper; `process.rs` is `lock.rs`, its
  functions taking the lock file's path; `run_tests.rs` plays the testbed, where it played the
  adapter on `dexter-sim`, with a wrapper that adds what a desk with a screen does. As it was
  otherwise. Dexter keeps its own copy until its step 11.

From dexter-irma at `4fc58b4` (2026-11-25), read from its clone (`RFC-waveform.md`, w1):

- `crates/core/src/wave.rs`, now `as-wave`'s `Picture` and `picture` (`crates/wave`), with its
  test from `crates/core/src/tests.rs`. Changed: the onset is an `Option`, and `decay` is empty
  without one; a column's frames are worked out in one place, shared with the reading of a file
  a block at a time; a span that's infinite or not a number pictures nothing, and one past
  every frame can't overflow. Its original loop is kept in the tests as the reference the
  numbers are held to, to the bit. The rest of the crate was written here. irma keeps its own
  until w3.

Written here, not moved:

- `crates/bay/src/sheet.rs` (`as_bay::sheet`, 2026-11-11, `RFC-as-bay.md` b2, for jackbay):
  written from Dexter's `crates/patch` at `e98d44f`, its sheet without Dexter's rules, which
  stay Dexter's (its tracks and mixes, the guard, the loops, `studio`). A screen's own grouping
  (`View::grouping`, `Session::bundles_with`) is jackbay's, its `docs/dev/SPEC.md` 8.3. Its tests
  are the sheet's of Dexter's, on a graph written out here, and new ones. Dexter keeps its own
  until its step 9.
- `crates/serve` (`as-serve`, 2026-11-09, for dexter-irma): a tool's server over `as-http` and
  `as-ws`. Written fresh, after the shape BRR's, Tape's and ducky's servers share, each of which
  holds its own until it moves. Two things differ from theirs: a client that can't take what
  it's sent is closed, where theirs dropped the message and left it with part of the state;
  and the order of the tool's lock and the clients' is fixed by how a client is admitted.

From `debi` at `73fafdf13c15e1c53b9e5a3d9c4ab1826184cdb2` (2026-12-14), with `git archive`, when
Warren made its database engine the family's (`MOVE-engine-to-libs.md`):

- `crates/core`, now `db-core`; `crates/store`, now `db-store`; `crates/server`, now `db-serve`, with
  `docs/page-protocol.md`; each with its tests and golden files. Crate names changed, in code and
  comments; what's on disk and on the wire (`debi.toml`, `.debi/`, `DEBI_HOST`, the words in
  messages) didn't, and the golden files are byte for byte debi's. Changed on the way:
  `KeepError::Failed` and `OpenError::Failed` hold an `io::Error`, where they held its words; the
  error types implement `std::error::Error`; a header comment each; paths in comments and the
  protocol document; the tests' scratch names.
- New third-party crates, from crates.io at the versions debi had locked: `rusqlite` (with SQLite
  built in, public domain), `rust_decimal`, `serde_json`, `yaml-rust2`, `getrandom`.

Written for midl, 2026-12-14:

- `crates/core/midi` (`core-midi`): `src/wire.rs` is `hw-mcu`'s `src/midi.rs`, moved (it came
  from Dexter's `crates/mcu` at `e98d44f`), with `Midi::bytes` now going through `msg`; `msg`
  is `hw-midi`'s, moved, and added to. The rest written here, not moved.
- `crates/file/smf` (`file-smf`): written here, not moved. Its test files were written by
  `csvmidi` from made-up CSVs (`testdata/README.md`).
- `crates/jack/midi` (`jack-midi`): written here, not moved; its keeper is after
  `jack-record`'s.

Written for the shared text layout, 2026-12-14 (Warren: webber's approach to readable text made
a library):

- `crates/ui/text` (`ui-text`): written here, after webber's `src/layout.rs` at `368df5c` (its
  wrapping of text blocks, its measure and its reading position, not copied as they were: cells
  and byte positions, and no document tree) and `ui-paint`'s `Prose` (keys and code held
  whole, paging by line). Some of its tests say what webber's and `Prose`'s say.
- `crates/ui/paint`: `Font::write`, `Font::slant`, `Fonts::auto_size` and `Fonts::faces` are
  `write`, `slant`, `auto_size` and `faces` from webber's `src/panel.rs` at `368df5c`, moved
  (with a scale, for the first two). `src/reading.rs` is `Prose`'s setting of its blocks, on
  `ui-text`.

Moved for vkro's TRACKS, 2026-12-29 (Warren: TRACKS drawn as Dexter's deck):

- `crates/ui/deck` (`ui-deck`): from Dexter at `fb0e60b`: the strips, tabs and marks' list from
  `crates/panel/src/sends.rs`; the keys, counter, checkbox, TRIM's knob, TALKBACK's knob, a punch's
  points and the cursor's outline from `crates/panel/src/draw.rs`; the faders' law from its `mix.rs`;
  and the rectangles of `sends()` and `deck()` from `crates/layout`. Dexter's state and its JSON
  layout are out: values are given. Dexter has its own drawing still, until its session moves.
- Its `reels` and `mix`, 2026-12-30 (Warren: 15ips to be takeup's default look), from Dexter at `fdbdc5e`: `crates/panel/src/reels.rs`,
  `mix.rs`, and the rectangles of `reels()` and the classic deck in `crates/layout`. The same is left out.

Written for mogi, 2026-12-14, not moved:

- `crates/synth/osc` (`synth-osc`): the oscillators (polyBLEP and polyBLAMP in Välimäki and
  others' two-sample forms), noise (pink by Paul Kellet's published coefficients), drift, `exp2`.
- `crates/synth/ladder` (`synth-ladder`): the ladder after Huovilainen's model (DAFx 2004) and
  Zavalishin's *The Art of VA Filter Design*; `tanh` and `tan` by Lambert's continued fractions.
- `crates/synth/env` (`synth-env`): contours, glide, the one-voice keyboard.
- `crates/dsp/resample/src/twice.rs`: Valenzuela and Constantinides' polyphase IIR half-band,
  its coefficients by the elliptic filter's series as published; no GPL code read.

Written for solana, 2026-12-14, not moved:

- `crates/synth/osc/src/divide.rs`: an organ's divide-down, its edges rounded by the crate's
  own polyBLEP.
- `crates/synth/env/src/keyer.rs`: an attack and release linear in dB.
- `crates/dsp/delay` (`dsp-delay`): a delay line with third-order Lagrange interpolation, the
  textbook's weights.

`crates/synth/out` (`synth-out`), 2026-12-14, for solana: the ceiling is mogi's, moved from its
engine's `voice.rs` (`73b9253`) with the same arithmetic. mogi's copy goes when its session takes
this one.

Written for lunchbox, 2026-12-22 on, not moved (`BRIEF-lunchbox-libs.md`, in `dexter-family`):

- `crates/synth/cv` (`synth-cv`): a rack's arithmetic, plain formulas; Buchla's 1.2 V to an octave as
  commonly published.
- `synth-osc`'s sine and `next_tz`: plain formulas, over the crate's own polyBLEP and polyBLAMP.
- `crates/synth/osc/src/sync.rs`: hard sync, its jumps and corners rounded by the same two.
- `crates/synth/env/src/slope.rs`: a function generator, after what a Buchla 281 and a Serge dual slope
  are commonly said to do; its curves are plain formulas over the crate's own `step`.
- `crates/synth/clock` (`synth-clock`): a gate's two marks, a trigger, a divider and a stepper, plain
  counting; its random stages are `core-rng`'s.
- `crates/synth/random` (`synth-random`): sample and hold and random values, after what a Buchla 266 is
  commonly said to do; the draws are `core-rng`'s and the slew `synth-env`'s `slope`.
- `crates/dsp/svf` (`dsp-svf`): a state-variable filter, Zavalishin's trapezoidal form (*The Art of VA
  Filter Design*), in the arithmetic `dsp-dynamics`' de-esser had to itself, which stands on it now.
- `crates/synth/fold` (`synth-fold`): a wavefolder, over `dsp-drive`'s `curve`: its triangle fold, the
  sine fold written for this, and the averaging Drive had to itself, which both call now.
- `crates/synth/lpg` (`synth-lpg`): a low-pass gate, after what a Buchla 292 and its vactrols are commonly
  said to do; the cell's fade is the textbook's for a photoconductor, over `dsp-svf` and `synth-ladder`'s
  `coef`.
- `crates/synth/spool` (`synth-spool`, 2026-12-28): the sound of tape winding, over `synth-osc`'s sine and noise
  and `dsp-svf`; its figures are the RFC's own.

`jack-play`'s MIDI input, 2026-12-14, for solana and mogi: written here, the callback after
`jack-midi`'s.

`crates/dsp/drive` (`dsp-drive`), 2026-12-19, for futz's Drive (`BRIEF-futz-drive.md`, step D1):
written here, not moved. The offset tanh is the FET's stage, `dsp-dynamics::fet::stage`, with
the same operations in the same order; solana's `bbd::overload` is to follow (step D3). The
rest, textbook curves and their antiderivatives. The unit (step D2, the same day) is written here
too, over `dsp-resample::twice`; first-order ADAA is Parker, Zavalishin and Le Bivic's (DAFx-16),
from its published form.

`crates/dsp/crush` (`dsp-crush`), 2026-12-21, for futz's Crush (`BRIEF-futz-crush.md`, step C1):
written here, not moved. μ-law and A-law are G.711's formulas, not its segment tables; the dither is
the textbook's triangular one, over `core-rng`; the edge is Välimäki and others' two-sample
polyBLEP, the polynomial `synth-osc` has for its oscillators, written again as one edge's. The unit (step
C2, 2026-12-24) is written here too, over `dsp-resample::twice`.

`dsp-control`'s `lfo` and `dsp-biquad`'s `First::allpass`, 2026-12-24, for futz's Modulation
(`BRIEF-futz-modulation.md`, step M1): written here, not moved, but for `lfo::Counted`, which is the count in
solana's `chorus.rs` and `ensemble.rs` (13dd17e), the same operations in the same order. solana keeps
its own until step M3. The all-pass is the textbook's, by the bilinear transform.
And `First::lowpass`, 2027-01-02, for futz's Echo (`BRIEF-futz-echo.md`, step E1), the textbook's too. `dsp-control`'s `row.rs`,
`sample.rs`, `by_id!`, `fade` and `retarget` are `dsp-mod`'s, moved down that day.

`crates/dsp/mod` (`dsp-mod`), 2026-12-24, for futz's Modulation (`BRIEF-futz-modulation.md`, step M2). Its `parts` are
moved from solana's engine, `chorus.rs`, `ensemble.rs` and `bbd.rs` (13dd17e), the same operations in the same
order: a copy of solana on them passed its three goldens to the bit, and the rest of its tests. What changed: each
part has a body handed its LFOs' places, the count is `dsp-control`'s `lfo::Counted`, and the overload is `dsp-drive`'s
`offset_tanh`. solana keeps its own until step M3. The units over them are written here, and so are the vibrato, tremolo and ring
modulator (step M4, the same day), the flanger and the phaser (step M5, the same day), from the textbook's formulas.

Written for loot, 2026-12-16, not moved:

- `crates/dsp/hit` (`dsp-hit`): a hit's voice, over `dsp-resample`'s `read`.
- `crates/analyze/onset` (`analyze-onset`): a rise in power between two windows, its textbook form;
  no GPL code read.
- `crates/analyze/probe` (`analyze-probe`, 2026-12-22, for assay and the shaping units' tests): written here,
  not moved, from `../dexter-family/assay/BRIEF-assay.md`. So are `analyze-testkit`'s `measure/` and new
  probes, the same day; the A weighting is IEC 61672-1's formula, the two pairs of tones the standards'.
  Its self-test's bell is Bristow-Johnson's cookbook formula. Its `dials.rs` is out of `dsp-mod`'s tests (2027-01-02).
- `crates/analyze/testkit/src/measure/ticks.rs` and `made.rs`, and `crates/analyze/probe/src/print.rs` and `print/` (2026-12-23):
  written here, not moved, from `../dexter-family/BRIEF-assay-prints.md`.
- `crates/analyze/testkit/src/strikes.rs`: the coins, the till and the rest, made by code.
- `crates/dsp/conv/src/gate.rs`: a room that stops, over `Convolver` and its new `clear`.
- `crates/dsp/seam/src/settle.rs`: the round to keep of a loop that goes on settling.
- `crates/analyze/testkit/src/rooms.rs`: IRs with a known answer.
- `crates/synth/sampler` (`synth-sampler`, 2026-12-16, for belinda): written here, not moved. The
  list of hits sounding, the cutting of the oldest and the stop at a frame were belinda's mixer's,
  written that day and moved here before anything else took it. The same day `file-sfz` gained its
  reader, written here from `RFC-sfz-reader.md` and sfzformat.com's opcode pages.
- `crates/file/sfz/src/syntax.rs` (2026-12-21, for sfztidy and belinda): written here, not moved.
  How a text is cut follows sfizz's `Parser.cpp` at `8f58bd9` (BSD 2-clause), read and not copied. So
  does how `src/resolve.rs` (the same day) follows `#include` and `#define`.
- `crates/file/sfz/data/syntax.yml` (2026-12-21, for sfztidy and belinda): sfzformat.com's opcode data,
  copied and never edited: `data/sfz/syntax.yml` of `github.com/sfz/sfz.github.io` at
  `43addaf8f532bcdb9c268729c754a850280924ef` (2026-01-23), CC0 1.0, sha256 `6b6d82a6...2873ac`. What
  it has wrong is put right in `overlay.txt` beside it, written here from the site's pages at the
  same commit and, where they're silent, sfizz's `Defaults.cpp`, `Region.cpp` and `Synth.cpp` at
  `8f58bd9`, read and not copied. `src/opcodes/table.rs` is made from the two by
  `tests/opcode_table.rs`. To take a newer one: replace the file, `BLESS=1 cargo test -p file-sfz
  --test opcode_table`, and read the table's diff.

Written for moldymike, 2026-12-19, not moved:

- `crates/analyze/testkit/src/field/`: several mics in a room, from the formulas and figures in
  moldymike's `reference/` scripts, which are the family's own. Image sources are Allen and
  Berkley's (1979), from the published method; the covariance of first-order mics in a field from
  everywhere is worked out from the spherical Bessel functions. `testdata/field_reference.txt` is
  `array_reference.py`'s output, by `field_reference.py` beside it.
- `crates/dsp/stft` (`dsp-stft`): weighted overlap-add, from its textbook form (Griffin and Lim's
  synthesis window); no GPL code read.
- `crates/room/array` (`room-array`): written from the textbook forms: Cholesky's and Jacobi's
  methods, the MVDR filter with diagonal loading, the voice by a whitened covariance's main
  eigenvector, overlap-save, GCC-PHAT (Knapp and Carter, 1976), and weighted linear prediction for
  the room's tail (WPE: Nakatani and others, 2010; Yoshioka and Nakatani, 2012; no other's code
  read). Its noise filters were compared with moldymike's `hard_room.py`'s on the same takes
  (2026-12-19).
  `testdata/reach_reference.txt` is moldymike's `array_reference.py`'s output, by
  `reach_reference.py` beside it. No GPL code read.

Moved within libs, 2026-12-22, for assay:

- `crates/analyze/testkit/src/rigs.rs`: the shaping units' checks, out of `crates/dsp/dynamics/src/rigs.rs`,
  written here 2026-11-12.

From `dexter-family/tape` at `7ca7055` (2026-12-24), for futz (the effects survey's step 2):

- `crates/file/sound` (`file-sound`): `tape-stem`'s reader and writer (`open`, `Head`, `Source`, `Out`). The rates it
  takes and the name in its refusals were Tape's, and are the caller's; its errors were text, and are `io::Error`s with
  the same words. Its tests are written here. The samples' hash, the measuring pass and the defects stay in Tape.
- `core-keep`'s `canonical_to_be` and `inputs_in`: the check in `tape-batch` that `--out` is no input's folder.

Written here for futz, 2026-12-24, not moved:

- `crates/dsp/gain` (`dsp-gain`): a gain in dB, one multiply, as a chain's stage.
- `crates/dsp/tilt/src/stage.rs`: the tilt as a chain's stage, over the crate's own arithmetic.

From `dexter-family/dexter` at `a56d8c0` (2026-12-31), with `git archive`, for vkro's recorder (`dexter-family/vkro/Dexter.md`,
step 1). Their history up to then is Dexter's:

- `crates/rec/protocol` (`rec-protocol`, was `crates/protocol`), with its tests: renamed, its first comment, and `by_name`.
- `crates/rec/log` (`rec-log`, was `crates/eventlog`), with its tests: renamed, its first comment.
- `crates/rec/remote` (`rec-remote`, was `crates/remote`): renamed, its first comment. Its tests play on Dexter's
  simulated engine, which stays there, so they do too (`crates/sim/tests/remote`); those here are new, on a stand-in engine.
- `crates/rec/conformance` (`rec-conformance`, was `crates/conformance`, and `conformance/scripts`), with its tests: renamed,
  `scripts`, `src/args.rs` in place of clap, and `Engine::spawn`'s errors. The scripts are as they were.
- `crates/rec/deck` (`rec-deck`, was `crates/deck`), step 2, from Dexter's `8831401` the same day, with its tests:
  renamed, its first comment, `Config::client` and a test of it.
- `crates/rec/project` (`rec-project`, was `crates/project`), step 3, from Dexter's `e4a820e` the same day: `take.rs`, `trash.rs` and `edit.rs` as they
  were; `config.rs` and `lib.rs` but for rigs, `--init`, the template and `~/.jackdrc`, which stay in Dexter with their tests; `loopback.rs` from its
  `crates/prefs`, with a test of its own; `settings_or` in place of `settings`. 46 of its 58 tests, unedited but for a crate's name, and `testdata/rec`, a
  project an earlier Dexter recorded, byte for byte: never rewritten. New third-party crate: `serde-saphyr`.
- `crates/rec/tape` (`rec-tape`, was `crates/tape`), step 4, from Dexter's `2b9b3cd` the same day: `lib.rs`, `trash.rs`, `scenes.rs` and `passing.rs`, with their
  seven tests, unedited but for a crate's name: renamed, its first comment, and `take_op`'s `exported`, where it asked Dexter's `crates/export`. Then
  `settings.rs`, whole, with a test of its own: `restore`'s `client`, where it said `dexter`, and `settings_by`. `hardware.rs` and
  `panel.rs`, the Focusrite's, stay in Dexter with their tests.
- `crates/rec/import` (`rec-import`, was `crates/import`), step 5, from Dexter's `60a4162` the same day, with its six tests: unedited but for its name, the crates it
  names and its first comment. The upload, in Dexter's deck server, stays there.
- `crates/rec/engine` (`rec-engine`, from `crates/jack`), step 6, from Dexter's `c2034e8` the same day: `rt.rs` with its fifteen tests, and `feeder.rs`, unedited but for a
  crate's name; `rings.rs`, the rings and their ends, from its `client.rs`; `tests/no_alloc.rs` is written here. The JACK client, its ports, jackd and the Focusrite stay in Dexter. Then `tracks.rs`, from its
  `engine.rs`: the punches' windows, the history and the drain, their lines as they were but that the round trip is asked of a `Placing` and the word goes with each write; its tests are written here. What vkro needs besides, the slips, the extra inputs and `rejoin`, is written here.
- `crates/rec/sim` (`rec-sim`, from `crates/sim`), step 7, the last, from Dexter's `24796e2` on 2027-01-01: `band.rs` and `trouble.rs` with their test, unedited but that the band's hash is
  `core_rng::mix`, the same one; and the backend half of its `lib.rs`, its lines as they were but for its constructors, `demo` apart from `record_demo`, and `peak_db` from `rec-engine`. One test came
  with it, `voices`; the others are written here. `Sim`, the whole engine with the patch bay, the 18i20 and the exports, stays in Dexter with its tests.
