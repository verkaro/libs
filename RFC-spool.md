# RFC: the sound of a wind

From Dexter's session, 2026-12-28, at Warren's asking: a whirring on REW and FF "to fill in for REW
and FF tape pulled away from the heads". It's his note of 2026-11-11 (`../dexter-family/NOTES.md`, "the
sound of a wind"), made the suite's on 2026-11-27. The other half of what he asked the same day, the
meters showing the tape go by, is built in Dexter (`docs/screen.md`, "The meters on REW and FF").

**Settled 2026-12-28** (Warren): all four as suggested.

**Step 1 built the same day:** `synth-spool`, its tests, and `cargo run -p synth-spool --example winds -- OUT` for the
five files. **It waits on his ears.** He's away from the speakers and said to carry on (2026-12-28), so step 2, Dexter's
half, is built before he has heard it, off until it's turned on; the figures may still move. Found while building:

- A jump across a whole reel goes much faster than the table does: 55 minutes in 7.8 s peaks near 640x, where the
  rule gives a tone of 2.4 kHz and a band round 9.5 kHz. It's left to the rule, and is the fifth file. If it whistles,
  the rise wants a ceiling.
- It fades to nothing between 1/32x and 1/64x, so that being silent under 1/64x isn't a tick.

**Read for it:** libs at `a845c9e` (`synth-osc`, `dsp-svf`, `core-rng`), Dexter at `9c43b33` (its deck, its
JACK callback), and vkro's `docs/commands.md` only, not its code. The figures below are **starting
figures**, Claude's, chosen by arithmetic. Nobody has heard them.

## What it's for

The meters say what's on the tape. This says how fast it's going, which way, and that it's nearly
there, without looking. It's made from the tape's speed and nothing else: none of the recording is in it.

## The unit: `synth-spool`

*Spooling* is the tape word for it, and keeps it apart from a weather sound called wind.

It's given a speed, in times play speed: 8 is FF at 8x, −8 is REW, 0 is stopped. It gives back samples,
the same for both sides. It knows nothing of a transport, so each tool gives it its own speed.

**What it's made of.** A sine, for the motors, and white noise through a band-pass, for the tape and the
air. For a speed `v`, either way:

| | Rule | 1x | 2x | 4x | 8x | 32x | 128x |
|---|---|---|---|---|---|---|---|
| The tone | `180 · v^0.4` Hz | 180 | 238 | 313 | 414 | 720 | 1,254 |
| The band's middle, Q 1.5 | 4 times the tone | 720 | 950 | 1,254 | 1,654 | 2,880 | 5,014 |
| The level, tone and air together | 4 dB a doubling, no louder past 8x | −48 | −44 | −40 | −36 | −36 | −36 dBFS |

- **Why 0.4.** A pitch that doubled with the speed would be seven octaves up at 128x, a whistle. This is
  under three. Speeds like that are real: a jump of 10 minutes that winds in 7 s averages 86x.
- **REW is a tone lower** (× 0.891), its band with it. Enough to tell them apart, not enough to be two sounds.
- **Air** is 60% of the power: the tone 4 dB under the whole, the noise 2 dB under it.

**How it moves.** The speed is followed with a lag of 40 ms (one pole). So steps in the speed don't
step the pitch, and a stop runs down by itself: the pitch and the level fall together, and it's
silent under 1/64x. From 8x that's 250 ms, and from 128x 360 ms.

**`cut`** is the other way to end: gone in 20 ms, whatever the speed. It's for PLAY and REC, so nothing of
it lies over the music, or gets from a speaker into an open mic as a recording starts.

**Its controls,** as a `dsp-control` list:

| Control | Range | To begin with |
|---|---|---|
| `level` | −60 to −20 dBFS, at 8x and over | −36 |
| `pitch` | 90 to 360 Hz, at play speed | 180 |
| `air` | 0 to 100% of the power | 60 |

A tool need only offer `level`. The other two are for finding the sound.

**The family's rules,** as every unit here keeps them: it runs on JACK's thread; the noise is from a seed;
the same speeds at the same samples give the same bits at any block size. A live wind isn't repeatable
to the bit, since a tool's speeds arrive when they arrive. Silent, it costs a comparison.

## What says it's done

Figures from the rules above, never read off the output. The steady tone, by assay, `air` at 0 and the speed
held at 9.61, where the rule gives 445 Hz. (As written first, it asked for 8x and 413.5 Hz, which has no whole
number of cycles for assay to read; put right 2026-12-28.)

```toml
schema = 1
name = "a wind at 9.61x, its tone alone"
rate = 48000
pack = "synth"

[stated]
hz = 445
level_dbfs = -36
thd_db = -100
aliasing_db = -100
dc_fs = 0.00001
```

The pack leaves a source's own promises to its crate's tests:

- The tone within 1% and the whole level within 0.5 dB, at 1, 2, 4, 8, 32 and 128x, and REW × 0.891.
- From 8x to 0: under −90 dBFS in 300 ms, exactly 0 after, and never louder on the way down.
- `cut` at 128x: exactly 0 after 20 ms.
- No tick when the speed steps from 0 to 8, 8 to −8 and 128 to 0, nor at `cut`: with `air` at 0, no sample to the
  next differs by more than the highest tone at that level could make.
- The same bits in blocks of 1, 64 and 1,024.
- At 96 kHz, the same tone and level.

## Where Dexter hears it

- **In the control room's mix only,** never the performers' mixes, never a direct out, never recorded or
  exported. It's added before the mix's own level, so turning the control room down turns it down. That
  mix's output meter shows it, since it's going out.
- **Off until it's turned on,** by the family's rule. WIND SOUND, off or a level, on UTILITY's DECK tab beside
  the wind's speeds, kept in `settings.yaml`. An engine with no deck server is silent.
- **The speed** is known already: the deck tells the backend how far the tape went in each block
  (`Audio::wound`). Today it does so only when a track's meter is showing the tape, so it has to do so on
  every wind. JACK's thread reads the speed from an atomic. It's up to about 20 ms late, the drain's pace.
- **REW, FF and jumps that wind** all sound. Jumps brake, so they're heard arriving. A jump that's at once
  is silent: no tape goes by.
- **PLAY and REC cut it.** STOP lets it run down, and the deck has already stopped.
- **`--sim` is silent:** it plays no samples.
- **What moves:** `set_wind` takes one more field, and the page protocol's version goes up by one, for the DECK tab.

## The steps

1. **`synth-spool` here,** with its tests, and an example that prints five WAVs: FF held for ten seconds and
   stopped; REW the same; a near jump; a jump across a reel; and FF, then PLAY into a synthetic band, to judge
   the level against music. **Warren listens,** once: is it a tape machine, is it too much, does arriving sound
   like arriving? They're files, so any machine with speakers will do.
2. **Dexter,** as above. Then his try of it on his interface.
3. **vkro,** in its own time and by its own design. Its panel counts the wind, and the endpoint never sees the
   speed (`net-research`'s to say where the sound is made). `synth-spool` asks only for a speed, so either will do.

## What's out

- Any of the recording in the sound, and scrubbing.
- Reels that change the pitch as they fill and empty, clunks of a brake or a solenoid, tape slap. They could come
  later, if he misses them.
- A choice of machines.

## For Warren (settled, all as suggested)

1. **The control room only?** *Suggested:* yes. The performers would hear it in their headphones between
   takes otherwise.
2. **PLAY and REC cut it dead, STOP lets it run down?** *Suggested:* yes. A run-down under the first quarter
   second of music would blur it.
3. **The wind's own curve** (Dexter: 1x for 2 s, then up to 8x over 5 s; vkro: up to 8x over 3 s): shared here
   too, or each tool's? *Suggested:* each tool's, as now. Dexter's is a setting of his.
4. **Dexter first?** *Suggested:* yes. In November it was left open that vkro might be.
