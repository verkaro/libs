# The suite: a plan

Written 2026-10-30 from Warren's answer ("a public pinned suite for audio engineering plus
whatever you see as common denominators"), in BRR as `suite-plan.md`; moved here 2026-11-07,
to the suite's own repository, with where each tool stands and the order of moving in.

## What it is

One public repository (MIT) holding the libraries the Dexter family shares: audio
engineering, and the plumbing every sibling has written for itself. Each tool depends on it by
git, pinned to a commit. A fix goes into the suite, and each tool bumps its pin when it's
ready. Tools never patch the suite from their own repositories, as they never patch each other
now.

Nothing is in the suite that's only one tool's: no deck, no player, no set format.

Its sister is `../suite-light-panel` (`lp-kms`, `lp-keys`, `lp-paint`): a tool's front panel on
a whole screen through KMS, under the same rules.

## Working locally (Warren, 2026-10-30)

Development is local, with Claude Code, on whichever of Warren's computers he's at. GitHub is
the only remote (his soft-serve retired, 2026-11-07), so work is pushed at the end of a session
and `../family.sh pull` brings a computer up to date. A tool names the suite by its
GitHub address and a pinned commit, so it builds as pushed. Locally, a `.cargo/config.toml`
kept out of git patches that address to the folder beside it:

```toml
[patch."https://github.com/verkaro/suite-audio-libs"]
as-wav = { path = "../suite-audio-libs/crates/wav" }
# one line for each crate the tool uses
```

A change to the suite is then live in the tool at once. The suite is pushed first, then the
tool's pin is moved to that commit and the tool pushed. A change to an interface or a behaviour
gets a line in `CHANGES.md`, which a tool reads before moving its pin.

## The first crates, most-copied first

| Crate | From | What |
|---|---|---|
| `wav` | Dexter, three drifted copies | The crash-safe writer (S24, S16 dithered, F32), interleaved writing, the reader, the reference files |
| `flac` | place | The 24-bit encoder with no dependencies; decoding stays `claxon` |
| `ws` | Dexter, via the mixer, three drifted copies | The WebSocket with its own SHA-1 and base64 |
| `http` | each its own | The small HTTP/1.1 with no framework, uploads streamed |
| `meter` | three copies | The LED ladders' ballistics |
| `keep` | each its own | Nothing overwritten: exclusive numbered files, write-and-rename, a render's note |
| `jack-keeper` | scape, via place | Connections made and kept, reattaching to jackd, `--sim`'s clock, the dummy-server test harness |
| `page-kit` | four copies by hand | The skins, LEDs, keys, ladders and the OUT window, as one script the pages load |

All eight are here now. Then the DSP, as BRR and the others need it:

- `resample`: one HQ converter found in ~/Documents/Github/dexter-foley (here);
- `conv`: place's zero-latency convolution (here);
- `tilt` (here);
- `seam`: likeness, the laws, FIND (here);
- `noise`: the floor measured and matched;
- `ir`: an IR's numbers (here);
- `measure`: the sweep and the deconvolution (here);
- `onsets`: rigcheck's correlation;
- `draw`: seeded variation (here).

And `serve` (here, 2026-11-09, from dexter-irma): the server every tool with a page or a panel
writes, over `http` and `ws`. BRR, Tape and ducky hold their own until they move onto it.

Since then, from Tape and ducky: `loudness`, `biquad`, `snapshot`, `envelope`, `provenance`,
`defects`, `bands`, `speech`, `transport`; and `jack-capture`, `pitch`, `sfz`, `rawmidi`, `tar`,
`opening`. Where each came from is `VENDORED.md`.

**The `db` group** (Warren, 2026-12-14): `db-core`, `db-store` and `db-serve`, debi's database
engine, so that till's work on it reaches debi (debi's commit and what changed on the way are in
`VENDORED.md`). Still to do in them:

- `db-store`'s `log`, `removed`, `push`, `pull`, `reread` and `git`, and `db-serve`'s `start`,
  `load` and `Remote`, return words where the system fails, against the errors rule (README,
  "Errors").
- till's asks of the engine, handed over by debi's session: send changed rows, not whole tables
  (`db-serve`, a protocol change), and `money()` in SQL (`db-core`).

## Settled

1. **The name** (2026-10-30): `verkaro/suite-audio-libs`, its crates `as-wav`, `as-ws` and so on.
2. **Moving in.** BRR was built on the suite from its first step, and Tape and ducky after it.
   **Dexter adopts the suite** (Warren, 2026-11-07). Dexter and place move over one crate at a
   time through their own sessions, each move a handoff, so neither is disturbed mid-work.
   **After Dexter: dexter-foley** (Dexter's move done 2026-11-29; foley's 2026-11-30, but for
   loudness). dexter-place and
   dexter-scape are held as they are, with no suite move, until it's decided whether they retire (Warren, 2026-11-11, `../CLAUDE.md`; this
   overturns 2026-11-07's place, foley, scape).
3. **A clone builds with the network**, not with nothing else: cargo fetches the pinned suite.
   That's fine for public code.
4. **Rooms get a tool of their own** (Warren, 2026-11-07): recording an IR and convolution are
   broken out of dexter-place into a new tool: **irma-sweep** measures (Warren, 2026-11-26;
   convolution is irma's). It's born on the suite, so
   place's `measure` crate and `numbers.rs` come into the suite first (`as-measure`, and the
   numbers into `as-ir`); `as-conv` is here already. What place keeps when they leave is for
   place's next session to settle with Warren.
5. **JACK and the patch bay are a tool of their own,** **jackbay** (Warren, 2026-11-07; named
   so, not `dexter-jack`, which is Dexter's own JACK crate): starting and stopping jackd, the
   rigs, finding the interfaces, and the bay. Dexter keeps its own, as JACK is part of the deck,
   but both run on the same suite crates. **Dexter makes them first and uses them itself**
   (`Dexter.md`, steps 7 to 10: `focusrite`, `jackd.rs`, the bay, the rig's JACK half), so
   there's never a second copy; jackbay starts once they're done. A Focusrite app of its own
   may follow on `as-focusrite`. No other tool controls JACK.
   - **`as-focusrite` came first** (Warren, 2026-11-10): moved in from Dexter for
     focusrite-ctrl, the Focusrite app, without Dexter moving onto it yet. Until Dexter's step
     7, Dexter's `crates/focusrite` is a second copy: a fix either needs goes here, and Dexter's
     copy follows at its step 7.
   - **The rest go first too** (Warren, 2026-11-10): the suite's half of steps 8 to 10
     (`as-jackd`, `as-bay`, the rig's JACK half) is moved in for jackbay ahead of Dexter, the
     same way, each proposed first. jackbay starts on them, not after Dexter's step 10.
     `../Jackbay.md` has the order.
   - jackbay has a panel, and it's the one muntin sends you to when JACK is down, so it runs
     without JACK: it's what starts it.
6. **KMS panels** (Warren, 2026-11-07): place and scape stay on their pages, with no KMS panel.
   BRR, foley, Tape, ducky, jackbay and the rooms tool are candidates for one: a panel a
   tool, run from one frame (see "Panels for the rest of the family" below).

## Where each tool stands

The numbers are never kept here (they were, until 2026-11-11, and were behind within days):
`../family.sh pins` prints each tool's pin on each suite, the suite's head and how far behind;
`../family.sh copies` lists the crates a tool still holds that a suite also has, by name; a
tool's `Cargo.toml` says which crates it's on. A pin behind the head is fine: a tool moves its pin
when it's ready, reading `CHANGES.md` on the way. What `pins` can't say (and `family.sh` lists none of the office family's tools):

- **debi** (office family) still holds its `crates/core`, `store` and `server`, second copies of
  `db-core`, `db-store` and `db-serve`, until its own session moves (2026-12-14; its line in
  `../office-family/HANDOFFS.md`). A change to the engine is made here.
- **till** (office family) is to start on `db-core` and `db-serve`.
- **BRR, Tape, ducky, irma, like110, focusrite-ctrl** were born on the suite and hold no copies.
- **midl** (2026-12-14) was born on libs and holds no copies: `core-midi`, `file-smf` and
  `jack-midi` were written for it. Its panel is on `ui-panel`, `ui-paint` and `ui-keys`, and its
  tests on `core-scratch`.
- **mogi** (2026-12-14) was born on libs and holds no copies: the `synth` group and
  `dsp-resample`'s `twice` were written for it. `jack-play` takes MIDI (written for solana) and
  an audio input (written for mogi, `ac0054a`). Its server is on `web-serve` and `jack-play`,
  its panel file on `core-settings`, its sound's ceiling on `synth-out`, and its tests on
  `core-scratch` and `jack-server`.
- **solana** (2026-12-14) was born on libs and holds no copies: `synth-osc`'s `divide` and
  `synth-env`'s `keyer` were written for it, and `dsp-delay`; `synth-out`'s ceiling came from
  mogi.
- **loot** (2026-12-16) was born on libs and holds no copies: `dsp-hit`, `analyze-onset` and
  `analyze-testkit`'s `strikes` were written for it, then `dsp-conv`'s `gate`, `dsp-seam`'s `settle`
  and `analyze-testkit`'s `rooms`.
- **moldymike** (2026-12-19, not yet a crate) is being built libs first, by its
  `BRIEF-moldymike.md`, section 8. Step 1, `analyze-testkit`'s `field`, step 2,
  `dsp-stft`, and steps 3 and 4, `room-array`, measuring and cleaning, are done (2026-12-19);
  step 5 is the tool itself, in its own repository. Step 6, the room's tail in `room-array`, and
  step 7, `jack-record` with any number of inputs, are done (2026-12-20). Step 10's part, `room-ir`'s
  `split` and `shorten`, is done (2026-12-21).
- **lunchbox** (a working title, no code yet) is being built libs first, by `../dexter-family/`'s
  `BRIEF-lunchbox-libs.md`, on the branch `modular`, in a folder of its own, `../libs-modular`. Steps
  S1 to S5 are done and merged (2026-12-22): `synth-cv`, `synth-osc`'s sine, `next_tz` and `sync`,
  `synth-env`'s `slope`, and `synth-clock`. S6 to S10 are done on the branch
  (2026-12-23), S10 giving futz four stages: the filter, the ladder, the folder and the gate. **Merged to `main`
  2026-12-23,** once assay had passed the five sketches (Warren's word). The ladder's fault that S10 found is mended (`CHANGES.md`, 2026-12-23).
- **vkro** (in the family from 2026-11-25) holds no copy of a suite crate since that day
  (`../Vkro.md`, steps 1 to 4).
- **Dexter** holds no copy, on its branch `family` (2026-11-29, `Dexter.md`, "The run"; its
  draft PR #118), merged once Warren has tested the whole deck. Until then its `main` is on
  `meter` alone. On the branch it takes `suite-light-panel` too: `dexter-kms` is in it, as
  `crates/panel`. Its own JACK client, its server and its page stay its own (the run's R9 has
  proposals for the last two, in Dexter's `docs/dev/`).
  Its recording core is moving here as the `rec` group, a step at a time, for vkro's recorder: the protocol, the log, the
  socket, the conformance scripts, the deck, the project, the tape, the import and recording itself since 2026-12-31, and the simulated band and the demo's takes since 2027-01-01, which is the last of it (`../dexter-family/vkro/Dexter.md` has the steps).
- **dexter-place** holds `wav`, `flac`, `ws`, `meter`, `jack` (the keeper), its server's `http.rs`,
  and in `core` `conv.rs`, `opening.rs`, `tilt.rs`, `convert.rs` (a resampler of its own); in
  `library` `ir.rs`, the onset in `numbers.rs`, its save-and-rename (`as-keep`), and, since
  2026-11-29, `measure` (`as-measure`).
- **dexter-foley** moved 2026-11-30 and holds one copy, `library/src/loudness.rs`:
  `as-loudness` would change figures its user sees at rates other than 48 kHz, which is
  Warren's to answer (its `QUESTIONS.md`, 8). Its `crates/jack` is its own player on the
  keeper, and its `crates/tags` the suite's tags with its SERIAL rule in front.
- **dexter-scape** holds `wav`, `ws`, `meter`, `jack`, its server's `http.rs`; in `core` `seam.rs`,
  `tilt.rs`, draw and mix (`as-draw`); `module/src/carry.rs` (a tar of its own, now `as-tar`).

Each tool's `VENDORED.md` says where its copies came from and how they've drifted. The rows for
place, foley and scape were checked against the suite's crates on 2026-11-07 by module and
import, not yet diffed.

## Moving a tool in

One crate a step, in the tool's own session (`claude --add-dir ../suite-audio-libs` from the
tool's folder), each step its own commit:

1. Diff the tool's copy against the suite's crate. What the copy has that the suite lacks goes
   into the suite first, with a test, as a suite commit.
2. Depend on the `as-` crate (pin plus the local patch), delete the copy, and say so in the
   tool's `VENDORED.md`.
3. The tool's own tests pass unchanged, and reference files match byte for byte (`BLESS=1` is
   never the way through a move).
4. Move this file's table.

For Dexter, in this order: `meter` (the code is the same apart from comments, so it proves the
pin, the patch and CI at no risk), `ws`, `wav` (the reference files are the gate: the suite's
came from Dexter's), then `http` (the server's upload changes). The page's script is a decision
for after, against `as-page-kit`. Dexter's own JACK client is the engine's, not the keeper, and
it stays. The path, step by step, with what proves each step: `Dexter.md`.

## Next for the suite

Found 2026-11-07, most wanted first. Each comes in through the tool that has it, in that tool's
move, never copied from one tool to another.

- **TUNE**, a sample read faster or slower through a windowed sinc: written twice, in scape's
  `core/src/tune.rs` and BRR's `core/src/play.rs`. One crate, and BRR moves onto it.
  (`as-resample` is for fixed ratios of whole-number rates; this isn't.)
- **FLAC tags** (Vorbis comments rewritten without risking the audio), from foley's
  `crates/tags`, into `as-flac`. Place asked for it, and Dexter's DATE_RECORDED on export
  needs it. **Here, 2026-11-09** (`as_flac::tags`), brought by dexter-irma.
- **WALK**, the distance law (quieter, duller, to the side), from scape's `core/src/walk.rs`.
  Place's `core/src/distance.rs` is a copy of it.
- **Measuring a room and its numbers**, from place's `measure` crate and `numbers.rs`, for the
  rooms tool (Settled, 4). **The numbers are here, 2026-11-09** (`as_ir::numbers`), brought by
  dexter-irma. **Measuring is here, 2026-11-29** (`as-measure`), for irma-sweep, with one sweep
  and one deconvolution between it and `as-bench`. Place keeps its own, held as it is.
- **JACK control, the rigs, the interfaces and the bay**, out of Dexter, for jackbay
  (Settled, 5): `Dexter.md`'s steps 7 to 10, after step 5, at Dexter's pace.
- **`noise`**, a recording's floor matched, from scape's `core/src/noise.rs`, when a second tool
  wants it.
- **The shaping units,** for sonorack first: `as-bench` (measuring hardware against a model,
  built first so the rig can start early), `as-control`, `as-biquad`'s matched designs, `as-eq`
  and `as-dynamics` (`deess`, `opto`, `fet`). Written here, not moved. Shaped by `RFC-shaping.md`
  and the four unit RFCs; specified in `specs/` (2026-11-12), read from `specs/shared.md`, eight
  steps (0 to 7), one a session, each naming its model. Step 0 waits only on Warren's word. The
  EQ's steps, 1 to 3, go ahead of s1, s2 and the waveform (Warren, 2026-11-12: nothing needs his
  ear until sonorack's panel), and so do 4 to 7: the RACK voicings are built and heard as the
  specs have them, before anything is modelled on Warren's units (Warren, 2026-11-12). **Steps
  done:** 0 (`as-bench`, 2026-11-12), 1 (`as-control`, 2026-11-12), 2 (`as-biquad`'s matched
  designs, 2026-11-12), 3 (`as-eq`, 2026-11-12), 4 (`as-dynamics`' core, 2026-11-12), 5 (`deess`, 2026-11-12), 6 (`opto`, RACK, 2026-11-12), 7 (`fet`, RACK, 2026-11-12): all eight built.

- **What a chain runs,** for futz and lunchbox, as `dsp-control`'s `Stage` and `Facts`
  (`../dexter-family/SURVEY-effects-2026-12-17.md`, section 7, whose steps are one a session).
  **Step 1 done 2026-12-23:** the trait, and the facts of the EQ, the de-esser, the optical, the FET
  and Drive, each held to them in its tests. sonorack's and loot's own traits go over it in their
  sessions. **Step 2 done 2026-12-24:** the file rules, out of Tape's batch: `core-keep`'s `Part` and
  `inputs_in`, and `file-sound`. Tape renders through them, its golden render (made first, at Tape's old pin)
  the same to the byte. sonorack's `--render` can take them now (`HANDOFFS.md`, "For sonorack"). **Step 3's part here done
  2026-12-24:** the two stages futz's skeleton wanted and libs hadn't, `dsp-gain` and `dsp-tilt`'s `stage`, and
  the dynamics' controls in words. The skeleton itself is futz's.
- **Drive,** futz's first new effect, as `dsp-drive` (`../dexter-family/BRIEF-futz-drive.md`,
  steps D1 to D6, one a session). **D1 done 2026-12-19:** the four curves
  and their antiderivatives, and `fet::stage` on `offset_tanh`. **D2 done 2026-12-19:** the `Drive`
  unit, at 8× and not 4× (Warren; the brief's section 5 has why), with no advisor asked (Warren).
  **D4 done 2026-12-24,** in futz. **D5 done 2027-01-02:** the checks as assay specs, in the crate's `specs/`. What's
  left: D3 (solana's `overload`), which Modulation's M3 closes, in solana's own session; and D6 (fuzz that starves), on
  Warren's word.
- **Crush,** futz's second, as `dsp-crush` (`../dexter-family/BRIEF-futz-crush.md`, steps C1 to C4,
  one a session). **C1 done 2026-12-21:** the rounding and the hold, as pure functions. **C2 done
  2026-12-24:** the `Crush` unit at 4×, with no advisor asked (Warren's rule of 2026-12-22); what it
  measured is in the brief, after section 10's table. **C3 done 2026-12-24,** in futz. **C4 done 2027-01-02:** the
  checks as assay specs, in the crate's `specs/`. Nothing is left here.
- **Modulation,** futz's third, as `dsp-mod` (`../dexter-family/BRIEF-futz-modulation.md`, steps M0 to
  M7, one a session). M0 is done, in solana. **M1 done 2026-12-24:** `dsp-control`'s `lfo` and
  `First::allpass`, with no advisor asked. **M2 done 2026-12-24:** the crate, with solana's parts and the units for the
  chorus and the ensemble; what it found is in the brief, after section 10's table. **M4 done
  2026-12-24:** the vibrato, tremolo and ring. **M5 done 2026-12-24:** the flanger and phaser, so all eight are built.
  **M7 done 2026-12-24:** the checks as assay specs, in the crate's `specs/`. Nothing is left here. M3 is solana's own
  session, onto the parts, and waits on nothing; M6 (futz's stages) waits on futz.
- **Echo,** futz's fourth (`../dexter-family/BRIEF-futz-echo.md`, steps E1 to E3). Briefed 2027-01-02, and its 12
  choices settled that day. **E1 done 2027-01-02:** `First::lowpass`, and the units' small things in `dsp-control`. Next: E2, `dsp-echo`,
  which waits on nothing.
- **Reverse,** for futz (Warren, 2027-01-02, asked for if it was tractable; it is. The design is Claude's, for him to change).
  The survey's section 5, Row 0, has it as a step over a whole file, and that stands: a sound can't be turned round a block at a time,
  so it's no `Stage`, and it can't run live. **Nothing is needed in libs:** `file-wav`'s `read_f64_at` reads from any frame, and only
  futz wants it, so it's a stage of futz's own beside `resample`, one session. Not started, and waits on nothing.
  - **How:** blocks read from the end backwards, each turned round, so a long sound needs no more memory than a block. First in a
    chain, the source is still read forwards, for its hash and since a FLAC can't be read backwards, into a file in the cache that's then read back.
  - **Checks:** twice is the sound it began as, to the bit, as 32-bit float; the same bits at any block size; mono and stereo,
    WAV and FLAC; the length unchanged.
  - **To get right:** in `reverse`, a unit with its tail on, `reverse`, the tail comes out in front of the sound, which is the point.
    The print then starts before its source, so its time reference moves back by the tail, and `--from` and `--to` count from there.
  - **What it opens:** a reverse echo once Echo is built, and a reverse reverb once Convolve is a stage. Each is a recipe, not a unit.
- **Measuring a process against a written spec,** for assay (`../dexter-family/assay/BRIEF-assay.md`;
  milestone 1 in three sessions, A, B and C: its `docs/dev/TODO.md`). **A done 2026-12-22:** the rigs in
  `analyze-testkit`, and `analyze-bench`'s `jack` feature. **B done 2026-12-22:** the new probes and
  measures, and `analyze-probe`. **C done 2026-12-22:** the self-test against known answers, and the eq,
  fet, opto and deess run through it in their own tests. Milestone 1 is done, so Drive's D5 and Crush's
  C4 no longer wait on it. **Milestone 2's half in libs done 2026-12-23:** `file-wav` writes 64-bit
  float, and `analyze-probe` plays its probes by files. The other half is assay's own, its CLI. **Milestone 3's
  half done 2026-12-23:** `analyze-probe`'s `view`. **Milestone 4, the packs, begun
  2026-12-23:** how one works, and `eq`, `compressor`, `distortion` and `synth`, each proved on units here and
  on the same broken on purpose. Then `limiter`, `expander`,
  `crush`, `echo` and `width`, with eleven new measures, each proved on plain arithmetic until a unit of its
  kind is here. Then `modulation`, `wear`, `pitch` and
  `deesser`, the last on `deess` here, so milestone 4 is done. Milestone 5 (compare and bless) is optional.
- **Judging a finished sound,** a print or a sketch, for assay, futz and lunchbox
  (`../dexter-family/BRIEF-assay-prints.md`, P1 to P5, one a session). **P1 done 2026-12-23:** `ticks` and the plain
  measures in `analyze-testkit`, and the self-test's rows for them. **P2 done 2026-12-23:** `[print]`
  in a spec, `judge` and `judge_file`, and the `print` pack, in `analyze-probe`; the command, `assay judge`, is assay's.
  **P3 done 2026-12-23:** the sketches' check is five specs. **P4 done
  2026-12-23:** a print against what went in, `judge_against`. Next: P5, a recipe's own block, which waits on nothing now.
- **Recipes,** the text file futz and lunchbox print from (`../dexter-family/RFC-recipe.md`). **R1 done 2026-12-24:** the
  reader, `file-recipe`. **R2 done the same day,** with step 2 below: `dsp-control`'s `read` and `full`. What's left of it is
  futz's (R3) and assay's P5 (R4). For lunchbox's prints (its L3), a file written hidden and then numbered,
  `core-keep`'s `Part`, done 2026-12-24.
- **Names that resolve,** as `core-resolve` (`RFC-resolve.md`,
  `../dexter-family/BRIEF-core-resolve.md`, six steps, one a session). **Step 1 done 2026-12-21:** the
  crate. **Step 2 done 2026-12-24:** `dsp-control`'s held value, strict reading, idle and names. Next: step 3, futz's
  errors, inside its skeleton (the effects survey's step 3, after its step 2).
- **`web-http` for a public site,** for egzz (`RFC-web-http-sites.md`, seven steps, one session):
  a head read within limits, the missing reasons, `Accept-Encoding` and `If-None-Match` read
  properly, and a file sent with the caller's headers. Agreed 2026-12-20 (Warren). Built the
  same day, all seven steps. egzz's milestone 2 is next, in its own repository.

Staying in their tools: foley's UCS table, place's positions and its opening played by hand,
and Tape's and ducky's engines.

## Panels for the rest of the family

**A panel a tool, and a frame that runs them** (Warren, 2026-11-07, over one client linking
every panel). Settled, 6 names the tools.

- **Each tool's panel** is its own binary, kept in the tool, as dexter-kms is for the deck,
  speaking the tool's page protocol (so each protocol's clients list grows by one).
- **The frame** is `muntin` (named 2026-11-07), its own repository on `suite-light-panel`'s
  crates, and stays running: a menu of the tools, each one's
  state (running or not, JACK's state). It starts a tool's panel and gives it the screen
  (dropping DRM master), and takes the screen back when the panel exits. A key every panel
  shares (in `lp-keys`) leaves the panel for the frame.
- **The shared face:** `lp-paint` drawing what `page-kit.js` draws, the same keys meaning the
  same things, the same skins, and the ws client (`as-ws`'s client half).
- **What a panel is built on** (moved out of dexter-kms, 2026-11-07, so Tape's panel, the
  second, starts on them): `as-ws::client` for its server; `lp-panel`'s `run` for the screen
  loop and `snapshot` for testing it without a screen; `lp_paint::Pen` and `lp_paint::dark`,
  page-kit's dark skin, for drawing.

Starting a tool when it's needed, as a sketch to settle when the frame is built:

- The frame reads what it knows of each tool from one file: its server's binary and port, its
  panel's binary, and whether it needs JACK. It asks the port whether the server is up.
- Choosing a tool that isn't running starts its server, headless, connected to nothing, then
  its panel once the server answers.
- A tool that needs JACK, with JACK down, opens jackbay's panel first. The frame itself
  never starts jackd (the baseline's rule).
- Leaving a panel leaves its tool running, so what's playing keeps playing. Stopping a tool is
  its own choice in the frame, asked first.

**The frame comes early** (Warren, 2026-11-07): it's small beside the tools, and built now it
stays tested as the family grows. Its first version runs the one panel there is, dexter-kms,
and starts the deck's server when it's down; the screen handed over and taken back is the part
to prove first, on a real screen (Warren's gate). Each new panel is added to it as it comes.

## The keys and the command bar (Warren, 2026-11-09)

What's wanted is in `../STYLE.md`: "Keys" (the common keys, and how they change) and "The command
bar". This is how it gets built, and in what order. Items 1 to 4 below are built, and BRR is on them
(2026-11-09, `661ffbf`). Item 5 is built (2026-11-10, `suite-light-panel` `3e35a39`), and no panel
is on it yet. Item 6 isn't.

### What's built, and where

1. **The table of common keys.** `KEYS` in `page-kit.js`, data only: each common key and what it
   means. It's not a key handler. It starts with the keys already settled, and grows as where mute,
   solo, loop, arm and record sit gets decided.
2. **Each tool's declared list.** A tool says what its keys are, once, as data:
   - `keys.json` in the tool, served to its page and included by its panel, so both read one list.
   - An entry has the key, what it does, the screen it's on, and `differs`, the reason, when it
     uses a common key for something else.
   - **`?` and the command bar draw from it,** which is what keeps it honest: a key left out shows
     up as help that's missing.
3. **The test.** `as_page_kit::check_keys`, for a tool's own tests: it fails on a common key used
   for something else with no `differs`, and on a page handling a key it hasn't declared. The second
   is a scan for the page's literal key comparisons, so it's a net with holes in it. A session that
   finds a better way says so.
4. **The bar.** `kitBar` in `page-kit.js`: the two uses (a yes or no question, a choice or command),
   greyed options, levels, Esc up a level, a note on a mark. It's drawn along the footer and takes
   every key while it's open.
   - A level comes from the screen first, so `key()` keeps its label beside its place and id in
     `HITS`, and `kitSection()` says the section it falls in (BRR, 2026-11-09: `label()` is also
     column heads and counters, so it can't be the section).
   - A tool adds levels of its own for what has no place on the screen.
5. **The panel's half,** in `suite-light-panel`: the table held by value and compared to
   `page-kit.js` by a test, as `lp_paint::dark` is, and the bar drawn with `Pen`. **Built
   2026-11-10,** brought by dexter-irma: `lp_keys::common` (the table, `check`, a key named as a
   page names it), `lp_panel::bar::Bar` and `lp_panel::keys::keys_over`. A panel reads its
   `keys.json` itself and hands the suite the entries. In place of the page's scan for key
   comparisons, a panel's test presses every key there is (`lp_keys::common::every`) and fails on
   one that does something and isn't listed.
6. **The terminal's half,** for `--tty`: the same bar on the bottom row, in ASCII.

Every change to the kit gets its line in `CHANGES.md`. A key that changes reaches a tool only when
its pin moves.

### The order

A session changes its own repository and the suites it depends on (`../CLAUDE.md`), so each piece
is built by the first tool that needs it.

| | Tool | Brings | Why then |
|---|---|---|---|
| 1 | BRR | The table, the declared list, the test and the bar (items 1 to 4); the note on a mark | On the kit, has vi's keys already, a time line to prove the note on, and its pace doesn't stop between steps. **Done 2026-11-09** (`../Brr.md`). |
| 2 | ducky | Takes them up, with marks in time from the start | Early, so a change is cheap. |
| 3 | dexter-irma | The panel's half (item 5), with its panel | Ahead of Tape (Warren, 2026-11-09): a new panel, with a list, a search and fields to prove the bar on. **Built 2026-11-10;** irma's panel takes it up next. |
| 4 | Tape | Takes up the panel's half | Has a panel, and its page has few keys of its own. |
| 5 | foley's panel | Takes up the panel's half | When Warren wants it. Needs 70s in `lp-paint` first (`../Foley.md`). |
| 6 | Dexter, then dexter-kms | The terminal's half (item 6) | Last: the recorder in use, one step at a time with Warren's go-ahead, and after its move onto the suite. |
| | place, scape | Nothing yet | Until `../NOTES.md`'s question of whether they stay is settled. |

**Warren's gates:** the bar and the keys on a real screen. The two drafted details in "The command
bar", ignoring a click just after a level opens and how many levels, are settled by trying them.
Both are still drafts, not yet Warren's decision: the first is in use on BRR, and the second is
guidance only, not enforced by the kit.

### Planned: a bar that takes a whole line (for Dexter; 2026-12-27; done 2026-12-28)

**Done 2026-12-28: both halves are built, and both families' checks passed with `--slow` before the push.** Nothing is
left here; Dexter's own step 2, its pin, is next. Step 1 of Dexter's command bar (`../dexter-family/dexter/docs/dev/RFC-command-bar.md`,
section 8): the bar's part, on the panel and on the page. Dexter's own steps come after it.
Settled by Warren that day: Dexter's server reads the line, not the bar, and "No short word is accepted with
ENTER unless there is no ambiguity". The design below is Claude's, for him to change. Read against the code
and gone over 2026-12-28 (Warren: "write the fixes into PLAN.md and build commit 1"); what that added says so.

**What's wanted.** A new use beside the four the bar has, called `line`. `ask`, `offer`, `type_in`, `choose`
and `choose_or` stay as they are, and so does every tool on them.

**One line of text, and nothing else.** In `choose` the levels opened and the words typed are kept apart, and
`choose_or` hands over the words without the levels. In `line` it's all one text, `patch ad 3 > 1`. Which
options show is worked out from the text each time, by walking down the options as far as whole names go.

- **An option writes itself into the line.** `Opt` gains `writes`, what goes in when it isn't the name:
  the option `ad 3` writes `ad 3 >`, and `1 kick in` writes `1`. Empty means the name.
- **A click, or Tab, writes the option in.** Tab goes through those that fit, and round.
- **An option clicked with no level under it** sends the line. One with a level shows the level.
- **Words that are in no list** (2026-12-28): `Opt` gains `more` too, a hint such as `dB` or `text`. Clicked, an
  option with one writes itself in, shows the hint faint, and waits. Without it, clicking `level` and then `5` would
  send `level 5` with no dB, and `note`, `3` would ask to take the note off.
- **An option is whole** once what it writes is there, with a space after or nothing (2026-12-28). So `take` is whole
  though `takes` begins with it, and `1` beside `10`.
- **Tab goes round from the letters it began with** (2026-12-28), or once `patch` is written in only `patch` would
  fit. Where one alone fits, it's written with its space, so the next Tab is at the next level.
- **The options can come late** (2026-12-28): `options(...)` gives an open line others, keeping what's typed. Dexter
  asks its server for them when `:` opens the bar.

| Key | Does |
|---|---|
| Enter, after the whole name of a level and no more | Opens the level, as choosing it does |
| Enter, otherwise | Hands the line over **as it stands.** The bar never finishes a short word itself |
| Enter, with nothing typed | Nothing |
| Tab, Shift+Tab | The next that fits, the one before |
| Esc | Takes back the last option or the letters begun; from an empty line, closes |
| Up, down | Earlier lines, as `choose_or` has |
| Left, right, Home, End, Delete | Move and mend, since the line is a `Line` |

- **The dim ending** shows only when one name fits. With several, nothing is shown dim: Tab says them.
- **A faint option can be sent,** a faint level too, which doesn't open. The tool refuses it with its reason, which
  says more than `not now`.
- **A click elsewhere leaves the line,** as it does one from `type_in` (2026-12-28).

**After Enter the bar waits, still open,** for the tool's answer, taking the keys meanwhile. If it closed and
opened again, a key pressed between would reach the recorder. Esc leaves without waiting. The tool then says one of:

| Call | The bar |
|---|---|
| `close()` | Closes: it's done, or it went wrong in a way only the footer can say |
| `refuse(why)` | Keeps the line, to mend, with why in red until the next key |
| `ask(said, id)` | Asks, as now. After `y` it waits again with the line kept, since the tool may still say no, or ask again (2026-12-28). Anything else lets it go |
| `which(said, lines)` | Says what it couldn't tell, and Tab goes through whole lines to send in place of it |

How long to wait is the tool's: Dexter's clients close it with `no answer` after 3 s. `is_waiting()` says whether an
answer is still wanted, so one that comes after Esc opens nothing.

**No new `Act`.** Fourteen files in both families match on it. A line comes back as `Act::Typed`, with the id
given to `line`.

**The page's half.** `kitBar` moves out of `page-kit.js` into `bar.js`, and gets `line`, `which`, `refuse` and the
remembered lines.

- **It's told what to draw with,** once, by `kitBar.on({...})`: the canvas's context, the colours, `rrect`, `text`,
  `key`, `hit` and the hit list. Today it finds those seven by their names. Dexter's page has a `hit` of its own that
  does something else, and `C` and `ctx` already. The context is given as a function, `() => ctx` (2026-12-28): the
  kit's is null until `kitCanvas`, after the script has loaded. So is the hit list, `hits: () => HITS`: Dexter's page
  makes a new one each draw.
- **`ui_page::JS` stays the whole kit,** the two files joined, with the `on` call at the end. BRR, ducky, like110, Tape
  and moldymike serve that and change nothing. **`ui_page::BAR`** is `bar.js` alone, for Dexter.
- **A text box can do the typing,** for a tablet's keyboard, whose letters don't all come as key presses.
  `kitBar.typed(text, caret)` takes what the box holds. `kitBar.value()` gives `{ text, caret }` back after a Tab, a
  click or an earlier line, and null when no line is being typed. Making the box is the page's, as Dexter's FIND does it.
  A question is answered by a key or a tap on its `y`, never from the box: the page takes the box away for it.
- **The page's calls** (2026-12-28) are `kitBar.line(options, done)`, `options`, `refuse`, `which`, `isWaiting`, `history`
  and `remember`, as the panel's are, but that `done(text)` is given the line where the panel gets an `Act`.

**One table holds both halves,** as `wave-view.txt` does for the waveform: `crates/ui/page/testdata/bar-line.txt`,
a set of options, then keys pressed, and after each the text, what's dim, and what was handed over. Its head says how it's written. A unit
test in `ui-panel` reads it, and Falkon runs the same lines on the page.

**In order, a commit each:**

1. **Built 2026-12-28. The table, and `line` in `ui_panel::bar`,** with `which`, `refuse` in this use, and the drawing. Tests: the
   table; a short word that fits several, never finished; the wait, with keys taken and Esc leaving; the
   narrow bar; and all the tests there are, unchanged.
2. **Built 2026-12-28. `bar.js` split out,** with nothing changed in what it does. Tests: `JS` still has all it had; a page with `C`,
   `ctx` and `hit` of its own loads `BAR` alone with no error, in Falkon; BRR's, ducky's, like110's, Tape's and moldymike's tests.
3. **Built 2026-12-28. `line` in `bar.js`,** and the text box. Tests: the table again, in Falkon (`SUITE_PAGE_TEST=1`), and the box.
4. **The README's entries and `CHANGES.md`'s line** (with 1 and 3, as each lands): added to, nothing for a tool to do.
   Then both families' `family.sh check libs`, with `--slow`, and the push.

**Done** when the table passes on both, both checks are green, and no other tool's file has changed. Nothing here
wants Warren's hands: he tries it in Dexter.

**Not in it:** the words, or finding a name, which are Dexter's (`core-resolve`); the terminal's half (item 6);
Dexter's pin, which is its own next step; `STYLE.md`, which goes on saying Enter takes the first match, for the
bars that do. `../dexter-family/BRIEF-core-resolve.md`, step 6, wants `choose_or` to hand over its levels: this leaves
that to it.
