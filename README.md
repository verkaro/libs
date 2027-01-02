# libs

The libraries the Dexter family shares: audio engineering, the plumbing every tool had written
for itself, a database engine, the front panel on a screen, and audio over a network. MIT. Its plan, and where each
tool stands, is `PLAN.md`.

It was three repositories until 2026-12-13: `suite-audio-libs` (renamed to this one),
`suite-light-panel` and `suite-aes67`, both merged in with their history. Their own READMEs and
plans are kept under `docs/`.

A tool depends on a crate by this repository's git address, pinned to a commit:

```toml
[workspace.dependencies]
file-wav = { git = "https://github.com/verkaro/libs", rev = "COMMIT" }
```

and, while working, patches that address to the clone beside it in a `.cargo/config.toml`
kept out of git, so a change here is live there at once:

```toml
[patch."https://github.com/verkaro/libs"]
file-wav = { path = "../libs/crates/file/wav" }
```

A fix goes in here, and each tool moves its pin when it's ready.

## What gets in

A crate is here when two tools use it, or when it is a file format or a protocol the family
uses, even if one tool uses it so far. A crate one tool uses is kept here too, rather than in
the tool, so the family's code is in one place.

## Names

Every crate is named for its group and its folder: `crates/GROUP/NAME` is the crate
`GROUP-NAME`, used in Rust as `GROUP_NAME`. The groups are `core`, `file`, `dsp`, `synth`, `room`,
`hw`, `jack`, `rec`, `analyze`, `web`, `db`, `ui` and `aes67`. A crate depends only on crates in its own
group, in `core`, or in a group listed before it below.

What each crate used to be called:

| Old name | New name |
|---|---|
| `a67-return` | `aes67-return` |
| `a67-send` | `aes67-send` |
| `a67-wire` | `aes67-wire` |
| `as-bands` | `analyze-bands` |
| `as-bay` | `jack-bay` |
| `as-bay-jack` | `jack-bay-jack` (now its `jack` module) |
| `as-bench` | `analyze-bench` |
| `as-biquad` | `dsp-biquad` |
| `as-control` | `dsp-control` |
| `as-conv` | `dsp-conv` |
| `as-defects` | `analyze-defects` |
| `as-draw` | `core-rng` |
| `as-dynamics` | `dsp-dynamics` |
| `as-envelope` | `analyze-testkit` |
| `as-eq` | `dsp-eq` |
| `as-flac` | `file-flac` |
| `as-focusrite` | `hw-focusrite` |
| `as-http` | `web-http` |
| `as-interfaces` | `hw-interfaces` |
| `as-ir` | `room-ir` |
| `as-jack-capture` | `jack-record` |
| `as-jack-client` | `jack-client` |
| `as-jack-keeper` | `jack-play` |
| `as-jackd` | `jack-server` |
| `as-keep` | `core-keep` |
| `as-localtime` | `core-time` |
| `as-loudness` | `analyze-loudness` |
| `as-mcu` | `hw-mcu` |
| `as-measure` | `room-sweep` |
| `as-meter` | `ui-meter` |
| `as-opening` | `room-opening` |
| `as-page-kit` | `ui-page` |
| `as-pitch` | `analyze-pitch` |
| `as-provenance` | `file-provenance` |
| `as-rawmidi` | `hw-midi` |
| `as-resample` | `dsp-resample` |
| `as-seam` | `dsp-seam` |
| `as-serve` | `web-serve` |
| `as-sfz` | `file-sfz` |
| `as-snapshot` | `core-settings` |
| `as-speech` | `analyze-speech` |
| `as-surface` | `hw-surface` |
| `as-tar` | `file-tar` |
| `as-tilt` | `dsp-tilt` |
| `as-transport` | `jack-transport` |
| `as-wav` | `file-wav` |
| `as-wave` | `analyze-wave` |
| `as-ws` | `web-ws` |
| `lp-keys` | `ui-keys` |
| `lp-kms` | `ui-kms` |
| `lp-paint` | `ui-paint` |
| `lp-panel` | `ui-panel` |
| `lp-term` | `ui-term` |
| `lp-wayland` | `ui-wayland` |

What a JACK client calls itself, the names of temporary files and the `a67-return` program kept
their old names, so nothing on a running machine changes.


## Errors

What fails because of the system (a file, a device, a socket, the kernel, the JACK server, the
compositor) is a `std::io::Error`, with the system's own kind kept where there is one. What's
refused because of what someone wrote or sent (a settings file, a patch line, a client's
command) is its words for a person, a `String`, or a type of its own that implements
`std::error::Error` when a caller needs to know where it went wrong.

## The crates

### core: the basics every tool uses: safe writes, a seeded random draw, settings, local time

- `core-keep`: nothing overwritten: exclusive numbered files, files (`Part`) and folders (`Folder`)
  written hidden and numbered only once they're whole, write-and-rename; and which of a tool's inputs
  are in the folder it's asked to write to (`inputs_in`), so it can refuse.
- `core-time`: local wall-clock time through the C library, in the formats Dexter's files
  use.
- `core-units`: decibels to a gain or a power and back, through `libm` so a number is the same on
  every machine; plain (−∞ for zero) or floored at −300 dB. The family's one copy: the crates
  that had their own now call it, and keep their old names for it (`analyze_loudness::db`).
- `core-settings`: detented settings: versioned detent tables with their plain words, strict TOML
  snapshots, and an ID that's the same for any two that sound the same. `panel`: a panel
  whose knobs turn, its dials' values in the file, the ID from values rounded to their steps.
- `core-rng`: variation from a seed, a pure function of the seed, the voice and the pass.
- `core-resolve`: words typed, found in a table of names: this one, one of these, did you mean
  this, or nothing by that name. For a prompt or a command bar, where short words do, and,
  strictly, for a file or a script, where only whole names at their full path do. A slip is
  offered and never taken. `check` and `clashes` look a tool's table over in its tests, and
  `say` has the usual words.
- `core-scratch`: a test's own folder, removed when the test passes, read-only folders and all, and
  kept when it fails. For tests only: a `[dev-dependencies]` line, and `Scratch::new("tool-what")`,
  held for as long as the folder is used.
- `core-midi`: MIDI messages as values and as bytes, a parser (running status, SysEx,
  real-time bytes anywhere), and for JACK's thread a message that allocates nothing, a period's
  events in room made beforehand, and ticks against frames in whole numbers.

### file: file formats: WAV, FLAC, tar, SFZ, recipes, and what a processed file says about itself

- `file-wav`: WAV written crash-safe (24-bit, 16-bit dithered, float; 64-bit float for measuring) and
  read, exactly into `f64` if asked, its other chunks kept and written back, BWF's `bext`.
- `file-flac`: FLAC written, 24-bit, with no dependencies, whole or a block at a time; and read, or its header alone, through `claxon`.
  `tags`: its Vorbis comments read, and rewritten without risking the audio (a new file, checked
  against the old, journalled, renamed over).
- `file-sound`: a sound file for a tool that makes one from another: WAV or FLAC opened in one call and
  read into `f64` a block at a time, or from part way; its `bext` read apart, its other chunks kept but for padding
  and what describes the old samples; the rates a tool takes its own to say; and a WAV written back a block at a time.
- `file-tar`: a tar written and read as it streams (ustar, with PAX for long paths and big
  files), for packing a tool's work.
- `file-sfz`: an SFZ instrument written as text, its headers, opcodes and values checked; and read
  back (`parse`), or read into regions with the headers above them resolved (`instrument`), an
  unknown opcode refused with its line, or passed over and listed. `syntax`: any file as it's
  written, every byte and comment kept with its place, and what won't read marked, never refused.
  `resolve`: a file and all it includes put together, its variables in, each region with every opcode
  that holds over it and where each was written.
  `opcodes`: every header and opcode that's documented, what each takes, and `find` for a name as
  written.
- `file-smf`: Standard MIDI Files, types 0 and 1, read and written with everything in them
  kept: a conforming file comes back byte for byte.
- `file-recipe`: a recipe, the text file futz and lunchbox print a sound from (the family's
  `RFC-recipe.md`): its stages and their settings, its cables, and what assay should find, as text,
  since it knows no units. Every fault is said with its line. `id` is the same whatever the
  comments and spacing, `set` changes a value and no other byte, and `seed_of` is each stage's own chance.
- `file-provenance`: what a processed file says about itself: a CodingHistory tag, written and read, a filename
  suffix, a sidecar log, and refusing a tool's own output.

### dsp: processing a signal: filters, EQ, dynamics, convolution, resampling, loops

- `dsp-biquad`: minimum-phase first- and second-order filters in `f64`, the same on every
  machine: a shelf and its exact inverse, a peak, a high-pass, a first-order low-pass and all-pass (not minimum-phase), a
  matched low-pass; any analog second-order section matched at DC, Nyquist and a chosen frequency, and from it a bell and
  shelves that keep their analog shape to Nyquist, each cut the boost's exact inverse; any analog
  second-order section by the bilinear transform, with second-order high- and low-passes,
  cookbook shelves and shelves with their poles at the corner, Butterworth sections, and Q
  from a bandwidth in octaves.
- `dsp-svf`: a two-pole state-variable filter, low, band, high and notch at once, its cutoff free to
  move every sample. The de-esser's band is this one, and `stage` is it as an effect in a chain.
- `dsp-eq`: a four-band channel EQ in a console's manner: a Butterworth high-pass, shelves that
  switch to bells, two overlapping mids with proportional Q, a trim; every bell and shelf matched,
  each change crossfaded from a set run over the last 100 ms, the curve drawn from the same
  coefficients. `controls_in_words` is its list with what each does to the sound, for a recipe's
  writer. Its ranges are the E-series channel EQ's as commonly published, not checked
  against a manual (LF 30 to 450 Hz, LMF 0.2 to 2.5 kHz, HMF 0.6 to 7 kHz, HF 1.5 to 16 kHz).
- `dsp-dynamics`: gain reduction for the shaping units: soft-knee gain computers fed forward and
  back, the static curve a panel draws, a feedback loop whose attack is corrected for the loop's
  gain so a step measures the dial's time at any ratio, peak and mean-square detectors, a reduction
  of none passing to the bit, and the 10 ms crossfade. Its units are modules: `deess`, a
  de-esser with a relative threshold, split (a bell exactly as deep as the reduction) or wide, and
  Listen; `opto`, an optical compressor with a light, a cell of two releases and a memory, its
  RACK voicing; `fet`, a FET compressor with an offset-tanh stage whose colour rises with the
  reduction, its RACK voicing on the 1176's figures as commonly published, not checked against a
  manual (attack 20 µs to 800 µs, release 50 ms to 1.1 s, 4, 8, 12, 20 and ALL). And `gate`, not a unit: a
  gate run once over a sound that's a file, with a look ahead, hold, release and depth (loot's noise floors).
  Each unit has `controls_in_words`, as the EQ does.
- `dsp-control`: a unit's controls as data: ranges, detents, fine and coarse steps on a grid
  anchored at the detent, values shown and read as text (`1.2k`, `1k2`, `+3 dB`, `330us` on a
  dial), and `check`, which a unit's tests run over its list. For a file, `read` is strict: the unit
  there, the figure exact, and out of range refused with the words for it; `full` writes what it reads
  back to the bit. `with_names` makes `core-resolve`'s names from units' lists. And `Ramp` and `Fade`, a setting's
  linear ramp and a crossfade, over whole samples. And `lfo`, a slow wave: a sine, a triangle or a rounded square, its
  place worked out from the sample's number, so a part of a file has the whole's, and a rate that glides.
  And the small things every unit wants: `row` and `by_id!` for its control list and its settings, `fade`, `retarget`, `settle`, `Peaks`.
  And `Stage`, what a chain runs, with its `Facts`:
  the channels it takes, how late it is, its tail, how much it remembers, whether a sync mark passes;
  and which of its controls are idle, how far one goes at a rate, and which sample of the file it starts at.
- `dsp-tilt`: TILT, one slope in dB an octave through 1 kHz. `stage` is it as an effect in a chain, in `f64`,
  through 1 kHz or only above it.
- `dsp-gain`: a sound turned up or down by so many dB, ramped so nothing clicks, as an effect in a chain.
- `dsp-drive`: futz's Drive. `Drive`, a sound bent through a curve, soft, lopsided, hard or fold,
  its quiet parts left as they were: worked at eight times the rate and averaged between samples
  (ADAA), so little folds back; a drive, a bias, an output trim and a mix whose dry side stays in
  phase; 7 samples late. And `curve`: the curves and their antiderivatives as pure functions, a sine
  fold among them that's `synth-fold`'s, and the averaging (`average`) for any of them.
  `dsp-dynamics`' FET stage is its offset tanh. Its `specs/` are assay's, one a way of setting it, run by its tests.
- `dsp-crush`: futz's Crush. `Crush`, a sound held at a lower rate and rounded to fewer bits, either
  half alone or both: worked at four times the rate, with an output trim and a mix; 6 samples late; its
  dither from a seed, and `start_at` for a part of a file. Its halves are pure functions too.
  `quantize`: a sound rounded to 1 to 16 bits, evenly or by a phone line's μ-law or A-law, with
  triangular dither drawn by the value's number. `hold`: a value kept at a lower rate, any rate, its
  place worked out from the sample's number and its edges put between samples, so the host's own rate
  doesn't show through. Its `specs/` are assay's too.
- `dsp-mod`: futz's Modulation, eight effects that a slow wave moves. `chorus`: each side beside a copy of itself, swept
  slowly and a little duller, the two sides' sweeps opposed; its rate, sweep, base, darkening and mix. `ensemble`:
  one sound made three and swept, set left, middle and right, its lines clean or bucket brigades; one channel in,
  two out. Each starts its sweep from a seed and has `start_at` for a part of a file; with the bucket brigades a
  part is run from the file's start. `vibrato`: the pitch up and down by a depth in cents, as late as the delay it
  sweeps round. `tremolo`: the level up and down, by a sine, a triangle or a square, the right side ahead of the left if
  it's asked. `ring`: the sound times a tone of 1 Hz to 2 kHz. `flanger`: the sound with itself up to 20 ms late, the
  delay swept and fed back, either way up. `phaser`: 2 to 12 all-passes about a corner swept in octaves, fed back with no
  delay in the loop. Its `specs/` are assay's, one a way of setting a unit, run by its tests. `parts`: solana's own chorus, ensemble and bucket brigade, which the first two are built on.
- `dsp-conv`: zero-latency convolution, the same at any block size, and a room that's shut in time
  and opened fresh (`gate`).
- `dsp-hit`: a sound played once from a place, its beat on the place and its lead-in before it:
  trimmed, tuned, and stopped by a cut or a fade. It keeps nothing between blocks, so any size
  gives the same bits and there are no voices to run out of.
- `dsp-delay`: a delay line read between its samples (third-order Lagrange), its read free to
  move every sample, as a chorus's does.
- `dsp-resample`: a whole sound converted to another rate, as sox's `rate -v`, its taps the
  same on every machine (through `libm`); and a stream read at any speed (`read`), as a
  sampler tunes, about 100 dB clean; and twice the rate and back (`twice`), a polyphase IIR
  half-band a few samples late, for an instrument run at twice the rate.
- `dsp-seam`: a LOOP's seam: its join, the crossfade's law matched to how alike its sides are,
  and FIND; and which round of a loop is the one to keep, once it has settled (`settle`).
- `dsp-stft`: a sound as short spectra and back, exactly, its ends too: any frame and hop, several
  sizes at once, a piece at a time with the same bits at any size of piece.

### synth: an instrument's parts: its sources, filters and contours, and what a rack patches between them

The group is Warren's of 2026-12-14, for mogi and the string ensemble engine after it. The parts
of a modular synth are for lunchbox (2026-12-22). Each runs a sample at a time on JACK's thread
and gives the same bits on every machine.

- `synth-osc`: an oscillator of six shapes (triangle, shark's tooth, saw either way, a pulse
  of any width, a sine), its jumps and corners rounded by polyBLEP and polyBLAMP; a step that may be
  negative, for FM through zero (`next_tz`); hard sync, a slave reset between samples by a master's
  cycle, one sample late (`sync::Synced`); white and pink noise and a slow pitch drift from a seed;
  a fast `2^x`; and an organ's divide-down, one master and the octaves halved from it, as squares and
  as saws built from them.
- `synth-ladder`: a four-pole ladder, zero-delay feedback with a tanh in each stage, two Newton
  steps a sample; its own tone on the key; a linear mode for measuring; `stage`, it as an effect in a chain.
- `synth-env`: an attack, decay, sustain and release in RC curves; glide as the same lag; `slope`,
  a function generator: slew, AD, AR or cycling, linear, exponential or logarithmic, its times free
  to move every sample; a one-voice keyboard's note priority, single or multiple triggering and
  sustain pedal; and an organ key's keyer, rising and falling by dB.
- `synth-cv`: a rack's arithmetic: VCAs by a law, mixing, scaling, ring and AM, pitch in octaves
  and Buchla's 1.2 V, and pitch quantized to a scale.
- `synth-clock`: edges found between samples, triggers, dividers and a sequencer's stepper. It has
  no clock of its own: an oscillator, a cycling `slope`, MIDI's or JACK's is one.
- `synth-random`: sample and hold, and random values stored, quantized or slewed, from a seed.
- `synth-fold`: a wavefolder, triangle or sine, its gain and bias free to move every sample,
  anti-aliased by its antiderivative; `stage`, it as an effect in a chain.
- `synth-lpg`: the low-pass gate: a vactrol's light and slow fade, closing a low-pass and a gain
  together; `stage`, it as an effect in a chain, its light held. Its example `sketches` renders lunchbox's five sign-off sounds from these parts,
  and holds each to a spec beside it, which `assay judge` takes too.
- `synth-spool`: the sound of tape winding, a whir made from the tape's speed alone, for REW and FF
  (`RFC-spool.md`). Its example `winds` writes five to listen to.
- `synth-out`: what's between an instrument's sound and its outputs: so far a soft ceiling,
  which leaves what's short of it alone and keeps the rest under full scale.
- `synth-sampler`: SFZ instruments played one-shot: the regions a note picks (keys, velocity,
  round robin, random), the hits sounding on `dsp-hit`, each one's envelope and level, and
  `group` and `off_by`. Loops are refused. Nothing allocates once it's made.

### room: rooms: an opening, a sweep measured, an IR made ready

- `room-sweep`: a room measured by a sine sweep: the sweep and the file played in the room, the
  suite's one deconvolution, and the IR made from a recording, kept uncut with its numbers.
  `check`: the take judged, so a spoiled one is done again before the room is left.
- `room-ir`: an IR made ready: true stereo folded, unit energy, its echoes without its direct
  sound, its tail with its gap kept, its decay shortened. `numbers`: what it measures as, after ISO 3382-1 (RT, EDT, clarity, by octave).
- `room-opening`: an opening between the outside and a room: its stops, its wall, its routes.
- `room-array`: several mics in one room, measured: the noise they share, over a stretch or
  forgetting as it goes; the most the rest could cancel from one of them with the voice left as
  it was, under a limit on what it does to noise it never heard, and what each is worth; each
  one's delay, polarity and level from a voice, and its distance and direct sound alone from a
  looped sweep. And cleaned: one fixed filter a take (`clean`) takes the noise out of that mic,
  learned from room tone, the voice held still by its phrases and a room print (`voice`); the
  room's tail after the voice comes off in the same pass (`tail`); and
  what came off in the take's own pauses, and whether the noise has changed (`witness`). With the
  Hermitian solver under it (`matrix`).

### hw: hardware: Focusrite interfaces, MIDI, Mackie Control surfaces

- `hw-interfaces`: the audio interfaces by what they are (a USB box by its `/dev/snd/by-id`
  name, with its serial), their rates and channels at each, found again at their `hw:N`;
  whether JACK may run realtime. Only reads, under a root tests fake. No JACK.
- `hw-focusrite`: a Focusrite interface on the kernel's `scarlett2` driver, through its
  controls: the card's ioctls, the controls as text and a fake card from that text (the 18i20
  3rd gen's and the Clarett 2Pre's), the interface as its controls describe it (inputs, mixer,
  outputs, meters), its own switches (48V, AIR, INST, the clock, DIM and MUTE, the lines,
  standalone), a plan of mixes set on it, the mixer kept on a thread of its own, routing and
  the mixer set by hand with its inputs shared out by need, every control put back as it was
  found, and the 18i20's and the Clarett+ 8Pre's sixteen channels laid out for internal or
  external monitoring (`layout`, from vkro).
- `hw-midi`: ALSA raw MIDI: ports found by card under `/dev/snd`, or by what a person
  names (a card's name, `hw:N,M`, a path); a port opened for writing, or for reading and
  writing, saying busy from not allowed; a port read, each message with its time; the
  messages as bytes (`core-midi`'s `msg`) and panic.
- `hw-mcu`: Mackie Control: a surface's bytes to its events and back (LEDs, the motor, the
  ring), a table only where a device differs (the FaderPort V2's, with its capture), a capture
  file checked, and the surface's port kept open on a thread of its own.
- `hw-surface`: a surface playing a desk: the seam (`desk`: strips and a transport, each
  strip's fader law as data, `Taper::DEXTER` one of them), the surface's rules as pure
  functions (`binding`), the loop between the device and the desk (`run`), a silent desk to
  try them on (`testbed`), and one program at a time as the surface (`lock`, on a file the
  tool names).

### jack: JACK: the server, a client, playing, recording, transport, the patch bay

- `jack-client`: what the suite's JACK clients do alike: opening on the server named,
  never starting one; locking memory; JACK's notices counted; the wanted connections kept, cut first, or made first when
  asked; and JACK's transport read, with its bar and beat, and said as its timebase master.
- `jack-play`: a JACK client of two outputs and, if asked, outputs of its own naming, MIDI in and
  out, an audio input and JACK's transport, told and moved; its player on JACK's thread, its
  connections kept, reattaching to jackd; the timebase taken if asked and free; and `--sim`.
- `jack-midi`: a JACK client of MIDI ports, as many as named: a processor on JACK's thread,
  handed what arrived at its frames and saying what goes out at its frames; connections kept
  (none unasked), reattaching to jackd; JACK's transport told it each period, to the frame, and
  never moved. Its `loopback` example times a cable from out to in.
- `jack-record`: a JACK client of two inputs, or any number named, read into a ring off JACK's
  thread, its connections kept, reattaching to jackd; it says when frames were lost or a new ring
  began.
- `jack-server`: the JACK server itself: jackd started from settings (the interface found, setup
  commands run, its own session, a dated marker in the family's jackd log), found by
  `JACK_DEFAULT_SERVER`, watched (xruns, the graph, its going away), stopped by its pid unless a
  named client holds it, and `Dummy`, the tests' server of their own.
- `jack-transport`: where JACK's transport is, read and never moved: a client of no ports and no
  sync callback, polled from a thread of its own, `None` while the server is away and
  reattaching when it returns; and a simulated clock of the same shape.
- `jack-bay`: the patch bay's core, Warren's bay: the graph as a snapshot, bundles and their
  names, the patch syntax parsed, compiled to a plan and printed back, the matrix and its views,
  staged lines, the session and its undo, and a fake backend with its fixture format. No I/O.
  `jack_bay::sheet` is a tool's patch bay over it: one bay shared by several screens, each with
  its view, its grouping and its staged lines, TO, CUT and ONLY, APPLY and UNDO, and the tool's
  own rules through a trait. It runs on the fake backend for a tool's `--sim`.
  With the `jack` feature (on by default), `jack_bay::jack` is its JACK backend: the graph read
  from any `jack::Client`, a plan run through one, a counter of graph notices, and a backend on a
  client of its own (`bay`, or the tool's name).

### rec: a multitrack recorder's core: its protocol, its socket, its log, a simulated band, and the scripts an engine is held to

Dexter's recording core, moving in a step at a time from 2026-12-31 (the group is Warren's, that day), so that vkro's
recorder is the same one. The steps are `../dexter-family/vkro/Dexter.md`'s; the protocol's document is Dexter's
`docs/engine-protocol.md`.

- `rec-protocol`: the engine's protocol, version 5: its types, decoded strictly, a refusal and its code, `Engine` (what
  a socket serves) and `Console` (an engine as one client sees it), `InProcess` for both in one program, and the words
  screens share for what a track records.
- `rec-deck`: the deck's transport and all its rules (arming, punching, marks, reels, winding, takes, TRIM, REVERT, the
  mixes' levels), over a backend's `Audio`, which does the sound, and a `Store`, which keeps the marks. No sound, disk or
  thread of its own: a backend calls `advance`, or `advance_at` by its own clock. It's an `Engine`, for `rec-remote` to serve.
- `rec-project`: a recording project on disk, Dexter's format: all of `dexter.yaml`, read strictly, written, and changed line by
  line; the lock; takes, their segments, marks and notes; the tracks' names, mutes and polarity; the trash and the reels.
  `Take::read` plays the latest recording at each place, with a fade where two meet, but none where a recording's own place moved. Nothing recorded is written over. Each
  recorder opens the other's projects, so a tool keeps the lines it has no use for, and a new key goes in here.
- `rec-tape`: an open project's takes, as a backend sees them: where a recording track's block is written, and how it was
  placed (`write_placed`); where a playing one's is read; the marks' `Store` for the deck, the reels, and files kept current
  against a crash; the keepers and the trash (`take_op`); the mixes' scenes (`scenes.txt`); the levels of the tape going by in
  a wind (`Passing`); and the project's settings, changed while it's open and kept for the next start (`Desk`): the tracks'
  names, mutes, polarity and list, the mixes and their levels. It reads and writes, so never on JACK's thread.
- `rec-engine`: what a recorder's audio callback does, over plain slices, with no JACK in it (`rt::Rt`): plays the tape into the mixes and
  each track's own output, with ramps (a period long, or `with_fade`'s length), mutes, polarity, SOLO and MONO, keeps the take's time, and captures the inputs stamped with it. And
  the rings either side of it (`rings`), and the thread that reads the take ahead (`feeder`). Off that thread, `tracks` records: each
  punch with its lead-in and its tail, as far back as the recorder's `Placing` says, which may move at any frame, into `rec-tape`. A recorder brings its own client. The
  callback allocates nothing, which a test counts.
- `rec-import`: audio files onto a take's tracks, from 0:00: a WAV at the project's rate as it is, FLAC through `flac`, anything else
  through `sox` or `ffmpeg`, a channel to a track. One import at a time, on a thread of its own, waiting while the tape rolls. How
  the files get into the project's `.import/` is the tool's.
- `rec-log`: what happened, for the engine's output, `dexter.log` in the project, and the clients, who read on from
  where each got to. It locks and writes, so never on JACK's thread.
- `rec-remote`: both ends of the engine's socket: `listen` (one engine a socket, seen without connecting) and `serve`,
  up to 16 clients, pushed to if they subscribe; and `Client`, a `Console` that redials by itself.
- `rec-sim`: a simulated backend for the deck, with no JACK and no sound: a band plays into the inputs, by level, and is kept in memory or
  recorded into a project's takes as tones (`SimAudio`), with trouble now and then if it's asked for. And `demo`, the takes the conformance
  scripts start from. The engine round it is the recorder's own.
- `rec-conformance`: the 43 scripts an engine passes (`scripts()` is their folder), the language they're in, and an engine
  started afresh for each, for an engine's own tests. The program `rec-conformance` runs them by hand, or taps a live connection.

### analyze: measuring a sound: loudness, pitch, bands, speech, defects, test signals, hardware against a model

- `analyze-bands`: a sound's power in ERB-spaced bands (a Hann window of 2048 or 4096, a frame every
  10 ms), computed a piece at a time: pieces of any size give the same bits as the whole.
- `analyze-speech`: where a voice is speaking: voiced frames and phrases from a stem's band powers
  (`analyze-bands`), against the stem's own noise floor.
- `analyze-loudness`: integrated loudness (BS.1770-4, gated) at any rate, its per-channel mean
  beside the standard's sum, a linked group's, true peak, and the trim to a reference.
- `analyze-onset`: where a sound strikes, to the frame, and a guess at which strike is its beat,
  which says when it isn't sure (noise that swells).
- `analyze-pitch`: a tone's pitch by YIN and a staged long-lag refinement, good to a few cents from
  A0 to C8; and a frame-by-frame track for vibrato.
- `analyze-defects`: clicks and single-sample errors found by where and how high, so they're fixed
  upstream.
- `analyze-wave`: a waveform's numbers: the lowest and highest sample a column over any span, from
  memory (with an IR's decay) or from a WAV a block at a time; a whole WAV's or FLAC's overview,
  with a cache in the tool's own folder; and, in its doc, the `view` and `wave` messages.
- `analyze-testkit`: acceptance tests for a process: test signals, a synthetic corpus of
  speech-like and other sounds (including `speech`, a voice with speech's long-term spectrum,
  and `phrases`, that gated into phrases), short sounds whose strikes are known to the frame
  (`strikes`), IRs whose echoes or decay are known (`rooms`), several mics in a room with every
  part of what they hear kept apart (`field`: an ideal room and a hard one, as files or as it
  runs, its mics moved while it does), the measurements (tone, THD, products, nulls, a spectrum
  through a window with the peaks in it, two signals lined up and one taken from the other; and, in any
  finished sound, ticks and how loud one would have to be to be found, its edges, its gaps), and the
  checks every shaping unit passes (`rigs`: the same bits at any block size, finite, no click on
  a held key; and `Broken`, a unit with a fault put in, to prove a check finds it).
- `analyze-probe`: a process measured against a written spec, for assay and for any unit's tests:
  a list of checks in TOML, each a measure, where to read it and what to expect; the probes played
  through the process; what it is found first (finite, linear, the same later, how late), so a
  measure that doesn't hold for it is said to be invalid and never quietly read; and a report in
  JSON, each reading with its method, its floor and its verdict. In-process, or by files
  (`run_files`, `make_files`, `measure_files`): each probe a WAV of 64-bit float with a sync mark in
  front, for any program that reads one file and writes another. Its `self_test` reads processes
  whose answers are known, and finished sounds too, and says how far off each was. Its `view` looks at any WAV as a scope
  does, and gives numbers: a trace from a trigger, one file against another, a spectrum, bands every
  10 ms, and what's left of one file when another is taken from it. A `Pack` is what every unit of a kind
  should pass (`eq`, `compressor`, `deesser`, `limiter`, `expander`,
  `distortion`, `crush`, `echo`, `modulation`, `wear`, `pitch`, `width`, `synth`): a spec names one and states its own figures.
  `judge` and `judge_file` hold a sound that's already made, a print or a sketch, to a spec with a `[print]`: its peak,
  loudness, edges, fall, pitch, bands, gaps and ticks, or whether it's the same as another; `print` is the pack for any.
  `judge_against` has the sound that went in too: the print's level, bands and length against it. `Dials` is for a spec
  kept beside its unit: the unit set by the recipe lines in the spec's heading, so what it says is what's run.
  `judge_recipe` holds a futz or lunchbox print to the `expect` lines of its own recipe, and refuses another's.
  And `facts_hold` holds a unit to the `Facts` it declares for a chain (`dsp-control`'s `Stage`).
- `analyze-bench`: measuring hardware against a model: known signals under a ceiling, played and
  recorded sample-locked over JACK (never connecting a port), each capture checked at once,
  and the unit's captures and a model's reduced the same way to figures, pictures as data,
  and a sitting kept to resume. Its JACK client is behind the `jack` feature, on by default.

### web: a tool's server: HTTP, the WebSocket, the server over them

- `web-http`: just enough HTTP for a tool's page, and since 2026-12-20 for a public site: a head
  read within a size and a time, `Accept-Encoding` and `If-None-Match`, a file sent with the
  caller's headers, or a body from memory with no copy made, and dropped if its reader stalls.
- `web-ws`: the WebSocket; `web-ws::client` is its other end, for a panel (or anything else)
  talking to a tool's server: the handshake checked, fragments joined, pings answered, frames out masked.
- `web-serve`: a tool's server over the two: the listener, each connection's checks, the WebSocket
  at `/ws`, the clients and what's sent to them, a tick. A tool brings its hello, its commands, the
  words of a refusal, and what it does when a client leaves. And the servers' contract's common
  parts (`RFC-serve-contract.md`), for a tool to keep in its own state: `Who` and `May`, who a
  client is and whether it may change; `Versions`, served fully or watching only; `People`, each
  client's bookkeeping and presence; `stale` and `when`, a stale refusal's words; `Watch`, files
  changed under the server. With the `kit` feature, `kit`: a server in a thread, clients by name,
  and a transcript for a golden file.

### db: a database designer's engine: plain text in git, a server on the LAN and its client

debi's engine, made the family's on 2026-12-14 (Warren) so that till's work on it reaches debi.

- `db-core`: the database with no disk, network or git: schemas, ids, values and their checks,
  the canonical CSV and TOML, views compiled to SQL, layouts (structure, drawn as text), import,
  export, templates, `Change` and `Database::apply`, and SQLite in memory over it all.
- `db-store`: a database on disk, a folder in git: the order a kept change is written in, the
  journal, recovery at start, history read back, push and pull. It runs the `git` command.
- `db-serve`: `debi serve`, the home of databases on the LAN, over `web-serve`, and `Remote`, the
  client that keeps a copy of each one it opens. Its protocol is
  `crates/db/serve/docs/page-protocol.md`, pinned by `tests/golden.txt` and `tests/contract/`.

### ui: what a person sees: the page's kit and meters, and the front panel on the screen or in Wayland

- `ui-meter`: the LED ladders' ballistics.
- `ui-page`: the skins and drawing as one script the page loads (`JS`), with the waveform among it
  (`kitWave`, its window following a mark) and the command bar (`kitBar`), which is also a script of its own (`BAR`) for a page
  that draws for itself and tells it what with (`kitBar.on`). The bar takes a whole line as the panel's does (`kitBar.line`),
  from keys or from a text box. `tools/cdp.py` drives a page in Falkon offscreen, for its tests.
- `ui-keys`: every keyboard under `/dev/input`, read with evdev, optionally grabbed so the keys
  reach the panel alone. Press, repeat and release, the modifiers, and the character on a US
  layout. A keyboard is grabbed only once no key is down on it: grabbed between a press and its
  release, the console never sees the release and is left thinking Ctrl or Alt is held.
  `Pointers`: the mice, touchpads (a tap clicks, two fingers scroll), touchscreens and absolute pointers (a tablet,
  a virtual machine's), as one position on the screen, with clicks, the wheel and two fingers' travel. `Hotplug`:
  `/dev/input` watched with inotify (no udev), so a keyboard or pointer plugged in later is
  taken (`Keyboards::add`, `Pointers::add`) once udev has given it to the `input` group; one
  unplugged is dropped when reading it fails. `common`: the family's common keys, held by
  value and compared with `page-kit.js`, a key named as a page names it, and a tool's own list
  of keys held to the table. Only `libc`.
- `ui-kms`: the screen through DRM/KMS. The first card with a screen connected, the first
  connected output at its preferred mode, two dumb buffers (XRGB8888) flipped on the vertical
  blank, and what was showing put back on exit. `Console` puts the VT in graphics mode, and
  takes VT switches by signal (`VT_PROCESS`) so the card is given up and taken back politely.
  A screen plugged in, unplugged or swapped is followed: `Screen::watch` hears the kernel say so
  (netlink, no udev) and `Screen::replug` moves to it at its own size. `outputs()` lists a
  card's outputs without being its master. `scale_for` says how much bigger
  than usual type wants to be, by a screen's pixels and millimetres. Only `libc`: the ioctls are
  declared here and checked against the kernel's headers.
- `ui-text`: text set in cells, for reading and editing (Warren, 2026-12-14): one block wrapped
  to a number of columns, a position to its line and column and back, and the reading position
  and paging over the lines (`scroll`). A block is spans that hold at spaces, not at all, or are
  hidden; white space runs together, is kept as written, or is kept and wrapped at words, as an
  editor wants. No fonts or pixels, so a terminal is a cell of 1 by 1. After `webber`'s layout
  and `ui-paint`'s `Prose`. Only the standard library.
- `ui-paint`: drawing into pixels: rectangles, rounded ones, discs, rings and arcs (a dial's
  sweep) with smoothed edges, lines, glows, text in Terminus bitmap fonts read at run time (the console's PSF from
  `/usr/share/consolefonts`, or the fuller PCF of `xfonts-terminus`, which `Fonts::filled_from` fills out from the console's; `Fonts::with_doubled` adds sizes past 32), the family's dark skin (`dark`: the colours `page-kit.js` gives
  the page, checked against `ui-page`'s script), a `Pen` that places
  rectangles and text in a box on a logical canvas, a `View` that fits a logical canvas (Dexter's 960 × 540) to the
  screen and takes a click back to it, prose on a panel (`Prose`, and `Reading`, the same set by
  `ui-text`, which takes its place), Terminus's size for a screen's scale and its heading faces
  (`Fonts::auto_size`, `faces`), a box for a letter a font lacks and slanted emphasis
  (`Font::write`, `slant`), the pointer's arrow (nothing else draws one), a PNG writer for snapshots, and the family's two meters:
  - `ladder`: the LED ladder, bottom up, green, amber, red (Dexter's deck);
  - `disc_led`: one LED a track, white brighter as it's louder, then yellow, then red, held with
    the peak, ringed when armed, recording or clipped (Dexter's remote). For a small screen, or
    many tracks: 64 fit on 800 × 480.
- `ui-deck`: a multitrack recorder's deck, on `ui-paint`, with its rectangles on 960 × 540. Values in, drawing and
  where each part is out; a strip has the parts it's given. No protocol, no commands. For Dexter's panel and vkro's.
  - the crate itself: Dexter's blues2, 16 strips in two banks, and the column's parts (keys, counter, tabs, the marks' list,
    TRIM's knob);
  - `reels`: its 15ips, 8 strips a page beside a small reel-to-reel that turns, over a control panel;
  - `mix`: MIX, 24 strips a page of fader, meter and pan, with tabs.
- `ui-panel`: the loop a panel runs on `ui-kms`, `ui-keys` and `ui-paint`. A tool's panel is a `Panel` (what it
  takes from its own threads, its keys, the pointer, a tick, its drawing), and `run` does the
  rest: the console in graphics mode, the screen, the keys and pointers grabbed, VTs switched
  by signal with the card and keys given up and taken back, devices and screens plugged in, the
  screen's scale told to a panel that sizes itself by it (`Panel::scales`), one `poll` woken by
  a `Wake` pipe the panel's threads write to, a frame drawn only when something changed, and
  everything put back on the way out. Under muntin, its shared key quits
  (`Options::frame_key`). `snapshot` runs the same panel with no screen, for its tests: the
  tool's `--snapshot PNG` with `--size`, `--click`, `--drag` and `--keys`, played through the
  panel's own key and pointer handling, then drawn once. What takes keys is here too: the
  command bar along the footer (`bar::Bar`), a line being typed (`line::Line`), and `?`, a
  tool's keys over the screen (`keys::keys_over`), and the patch sheet, FROM, the verb and TO
  with the lines staged (`sheet::Picker`). `files::Files` is a file chosen from the folders, by key or click (loot's, 2026-12-16). The bar remembers the lines typed as they are (`Bar::history`, `remember`; `↑` `↓`), and takes a whole
  line that its options write themselves into, handed over as it stands and waited on until the tool answers (`Bar::line`, for Dexter, 2026-12-28). `cargo run -p ui-panel --example parts --
  out.png` draws every part.
- `ui-term`: a terminal's emulator, written fresh for transom (Warren, 2026-11-13), with no
  dependencies. `Term` reads the bytes a shell writes and keeps what they draw: a grid of cells
  (a character, the marks joined to it, two colours, the attributes, a wide character's two
  halves), the cursor, the modes, the scroll region, the tabs, the alternate screen and a
  scrollback of fixed length, with the rows changed since last asked and the answers a program
  asked for waiting to be written back. Its parser is DEC's state machine as vt100.net
  publishes it, in UTF-8; widths are glibc's (`width.sh` writes the table), so the grid counts
  cells as the programs drawing into it do. It holds what `TERM=linux` claims, each of
  `infocmp linux`'s capabilities tested. `Pty` runs a program on a pseudo-terminal of its
  own, given its environment whole; `key_bytes` is what a key sends, as terminfo's `linux`
  says. `ui_paint::grid` draws the rows at the screen's own pixels.
- `ui-wayland`: a panel in a Wayland window (Warren, 2026-11-25), for running under sway as
  well as on the console. `ui-panel`'s `run` takes it, with the `wayland` feature, when started
  under a compositor and not under muntin. The same panel, called the same way. On a scaled
  output it can have the screen's own pixels (`Window::own_pixels`).
  `cargo run -p ui-panel --example term` is a terminal standing alone on a screen.
  Needs only `libc` and `ui-keys`.

### aes67: audio over a network

- `aes67-wire`: audio on the network, as received: SAP announcements (RFC 2974) heard, RTP
  headers (RFC 3550) and 24-bit samples read, a multicast group joined, streams counted, and one
  stream's samples put in place by timestamp. Its full reference is `docs/suite-aes67/README.md`.
- `aes67-send`: audio on the network, as sent.
- `aes67-return`: a proof of concept's program, not a shared crate: no tool pins it
  (`docs/suite-aes67/POC.md`). Its binary is still called `a67-return`.

Where each came from is `VENDORED.md`.

## Commands

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test -p CRATE NAME     # one test
BLESS=1 cargo test -p file-wav reference_files   # rewrites wav's testdata/, on purpose only
BLESS=1 cargo test -p db-serve --test server     # rewrites db-serve's golden files, likewise
SUITE_JACK_TEST=1 cargo test -p jack-play --test dummy   # on a dummy JACK of its own
SUITE_JACK_TEST=1 cargo test -p jack-transport --test dummy     # likewise
SUITE_JACK_TEST=1 cargo test -p jack-record --test dummy    # likewise
SUITE_JACK_TEST=1 cargo test -p analyze-bench --test dummy           # likewise
SUITE_PAGE_TEST=1 cargo test -p ui-page                      # in Falkon offscreen, scratch HOME
```

Building needs JACK2's dev package, `libjack-jackd2-dev`, and a C compiler for the SQLite built
into `db-core`. `db-store` runs `git`, and its tests and `db-serve`'s need it. `ui-paint`'s tests need Debian's
`console-setup-linux` for the Terminus fonts, and check the PCF ones too where `xfonts-terminus` is. A panel on the console needs its user in the
`video` and `input` groups, and no display server holding the card.
