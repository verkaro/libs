# RFC: names that resolve, so a tool needs fewer menu levels

> **As placed** (2026-12-22): Warren's draft 1, below, unchanged but for the settled line in section 11. Read it with
> `../dexter-family/BRIEF-core-resolve.md`, which checked it against the code and corrects it in
> its section 2: `HANDOFFS.md` is the family's; the survey's questions were answered 2026-12-21;
> sonorack's file holds values and takes prefixes; `jack-bay` matches a substring, not a prefix;
> the bar's Enter takes a shown first match; a terminal is ASCII; `out` clashes with `output`;
> `μ-law` needs an alias. **Section 11 settled 2026-12-22 (Warren): all eight as picked,** with the
> brief's revisions to 1 (ASCII), 5 (a held value named on stderr) and 8 (the words already in use).

Draft 1 · 2026-12-21 · from a chat with Warren, for the brief writer. **Nothing here is settled.**
What Warren asked is under the next heading. Everything after it is proposed, and each choice that
is his is in section 11 with a pick.

> **Written against:** `libs` `1da6495`, `dexter-family` `3409466`, `futz` `7fc6438` (no code yet).
> **Read:** `BRIEF-futz.md`; the effects survey's sections 4 (most), 7 and 8; `STYLE.md`'s "Keys", "In a
> terminal" and "The command bar"; `dsp-control`'s `lib.rs`; `dsp-drive`'s controls and settings;
> `ui-panel`'s `bar.rs` and `ui-page`'s `kitBar`; `core-settings`; parts of `jack-bay`'s `resolve.rs`.
> **Not read:** sonorack, Tape, loot, bay-rs, any office tool, and `jack-bay`'s `forgiving` itself
> (only its callers). Grep found no edit-distance matching in libs.
> **Run:** a typo count in Python over the family's control names, and a small Rust program calling
> `Control::parse`. Both were scratch. Nothing in any repository was changed.

## What Warren asked for

- Ways to make a CLI, terminal or KMS interface **need fewer menu levels**: typo checking,
  suggestions, drilling down through conversation, memory.
- **"Not something cute, just surprisingly appropriate"** for complicated CLI tools such as futz and
  the processors it manages.
- It began with a question: is an ELIZA-style chatbot, with a script and terms for each tool, a good
  addition to libs? Section 9 says where that stands.

## 1. The short answer

- **One small crate, `core-resolve`.** Given a table of names and the words typed, it answers: this
  one, one of these, did you mean this, or nothing by that name. It has no I/O, no clock and no
  dependencies, and it does nothing itself.
- **Levels stay, for looking. A typed line skips them, for knowing.** `drive bias .3`, or just
  `lopsided`, lands without opening a level.
- **A typo is offered and never acted on.** At a prompt it asks. In a script it fails and names the
  suggestion.
- **Memory is what you last touched, and it's always said back.** It never reaches a script or a print.
- **futz is the first user,** from its skeleton (survey step 3). Panels come second.
- **What a change will cost, and what was done before, are futz's own.** They aren't in the crate.

## 2. What's there already

| Piece | What it does now | What it lacks |
|---|---|---|
| `dsp_control::Control` | Each control's id, label, range, steps and default as data. `parse` reads `1.2k`, `-3 dB`, and a switch position by a unique prefix | It can't say why text failed, or that a value was held to the range |
| `ui-panel`'s `Bar` | Levels, narrowing by prefix in the open level, Tab, `↑` `↓` through typed lines. `choose_or` hands the tool any line that matches no option | Doesn't look in other levels. `choose_or` hands over the words **without the path of levels opened** |
| `ui-page`'s `kitBar` | The same levels and narrowing | No `choose_or` and no remembered lines |
| The terminal's bar | Not built (libs' `PLAN.md`, item 6) | All of it |
| `core-settings::panel` | Refuses an unknown key or a value off its range, saying where | Suggests nothing |
| `core-settings::Table` | Each detent has `words`, what it sounds like. `Collapse` says which controls a detent makes idle | Tape's kind of table only; `Control` has neither |
| `jack-bay`'s `resolve` | Forgiving client and port names: one, none, or many with the names listed | Its own, for ports |

**Two things the code decides,** both checked by running `Control::parse`:

1. **`+3` means the value 3, not three more.** `parse` drops the plus, and `format` shows gains as
   `+3.0 dB`. So a relative change can't be written `+3`: `output +3` already means +3 dB. The chat's
   sketch had it as relative; that was wrong. Use `up 3` and `down 3`.
2. **A value out of range is held, never refused.** `drive 40` gives 30 dB. That is `dsp-control`'s
   written rule (`docs/spec.md`), so this RFC keeps it and only asks that the tool say so. The chat's
   sketch refused it.

## 3. What it should feel like

A sketch of futz at a prompt. The words are for the brief to settle.

```
> drive 14
stage 2 drive, drive: +12.0 → +14.0 dB
> up 3
stage 2 drive, drive: +14.0 → +17.0 dB
> undo
stage 2 drive, drive: +17.0 → +14.0 dB
> drive 40
stage 2 drive, drive: +14.0 → +30.0 dB, its top (you typed 40)
> lopsidded
no lopsidded. lopsided, stage 2's voicing?  y
stage 2 drive, voicing: soft → lopsided
> output -3
stage 2 drive, output: 0.0 → −3.0 dB
> ratio 4
which ratio: 1 opto, or 3 fet?
```

And from a script, on stderr, with a failing exit code and nothing printed to file:

```
phone.chain, line 6: no lopsidded in drive.voicing. Did you mean lopsided?
```

The rules behind it:

- **The stage last touched comes first.** `output` is Drive's here, though FET has one too. Drive has no
  `ratio`, so that one asks.
- **Every answer names the stage, the control, the old value and the new one.** That's what makes
  short words safe.
- **One question at a time, one line long.** `y` does it and anything else lets it go, as the bar has it.
- **It speaks up only when something is refused, held, idle, slow or unclear.** No tips.
- **Names never reorder by use** (`STYLE.md`: "Names stay put from day to day").

## 4. The crate: `core-resolve`

In `core`, since office tools would use it too. It's handed a table and gives back an answer.
Not settled code:

```rust
pub struct Name<'a> {
    pub path: &'a [&'a str],     // ["2", "drive", "bias"]
    pub aliases: &'a [&'a str],
    pub kind: Kind,              // Verb, Place, Control, Position
}

pub enum Answer<'a> {
    Is { name: &'a Name<'a>, by: By, rest: &'a str },  // rest: the value, not read here
    Which(Vec<&'a Name<'a>>),    // several fit
    Mean(Vec<&'a Name<'a>>),     // none fits; these are one slip away
    No,                          // nothing near
}

pub enum By { Whole, Alias, Prefix, Elsewhere }
```

It never reads a value: `rest` goes to `Control::parse`. It writes no sentences either, though one
shared function for the usual wording would keep the tools alike (question 8).

### The order it looks in

"Here" is the open level, or the stage last touched. The first line that gives an answer wins.

1. A whole name or alias, here.
2. A prefix of one name, here. More than one: `Which`.
3. A whole name or alias, anywhere. More than one: `Which`.
4. One slip from a name, here, then anywhere: `Mean`.
5. `No`. The tool then lists what can go here.

A slip is one letter added, dropped or changed, or two neighbours swapped. **A prefix is never
followed outside "here",** or a new control in one unit would change what a short word does in another.

### How well one slip works

Every one-letter slip of every name in EQ, de-esser, opto, FET, Drive and Crush (Crush from its
settled brief), with ten sample verbs:

| Looking in | Length of name | One clear answer | A tie | Is another real name |
|---|---|---|---|---|
| All six units at once | 4 and up | 98.0% | 1.9% | 0.05% |
| All six units at once | 2 or 3 | 85.0% | 14.5% | 0.53% |
| Drive alone | 4 and up | 99.9% | 0.1% | none |
| Drive alone | 2 or 3 | 98.4% | 1.6% | none |

So one slip is enough, and looking here first is worth more than cleverer matching. The last column
is why every answer says what it did: `bias` and `bits`, and `fold` and `hold`, are one letter apart.
These figures treat every slip as equally likely, and count a name shared by several units once. They
aren't a measure of how Warren types.

### Names the family already shares

- `in` is a control in all six units, `output` in three, and `freq`, `gain`, `ratio` and `mix` in two each.
- `drive` is a stage and its own control.
- A chain may hold the same stage twice.

So **a stage always has its number, and the number always works** (`2 bias .3`). A stage may name one
**main control**, so `drive 14` needs no second word.

## 5. What `dsp-control` needs

Small, and each is a `CHANGES.md` line:

1. **Say when a value was held.** A second function beside `parse`, giving the value and whether it
   was held. `parse` stays as it is.
2. **Say when a control is idle.** Drive's `bias` does nothing unless the voicing is lopsided, and
   today only its long name hints at it. A unit should say which controls are idle under these
   settings and what would wake them, as `Collapse` does for Tape. Setting an idle control is allowed;
   the tool says "does nothing until the voicing is lopsided" and offers the switch.
3. **Turn a list of controls into names** for the resolver. `dsp` may depend on `core`, so it goes here.

**Timing:** survey step 1 adds the `Stage` trait to this same crate and isn't built. Item 2 could be
a method on it with a default of "never idle". The brief should say whether it goes in with step 1 or
after. It isn't done in the same libs session as step 1.

## 6. Memory

| Kind | Holds | Lives |
|---|---|---|
| **Focus** | The stage and control last touched, for `up`, `down`, `skip` and a bare value | Until the prompt closes |
| **Undo** | The chain's earlier states | Until the prompt closes |
| **Typed lines** | What `↑` brings back; the panel's bar has it already | As each tool chooses |
| **What was printed** | Chain files and print sidecars, already planned | On disk, readable |

- **No hidden state.** Focus is shown in the prompt or the answer. Nothing remembered changes what a
  chain file means.
- **Focus moves only when something is changed or named,** never by a failed line.
- **After a stage is added, removed or moved, focus follows the stage** and not its number.

## 7. futz's part, not the crate's

- **A prompt.** `BRIEF-futz.md` rules out a GUI and doesn't mention a prompt (question 1). If there is
  one, everything done at it ends in an ordinary chain file, and that file alone makes the same print.
- **What a change costs, before it runs:** "Stages 1 to 3 are cached. 4 and 5 run again." A time is
  given only for a stage that has been timed. Today that's Tape alone, 3.3× real time on one core.
- **What was done before:** the last chain used on this file, and what differs between two prints, both
  read from the sidecars.
- **Warren's own words.** `find phone` or `find broken speaker` searches the recipes' names and a plain
  text file of words he has attached to them. **futz never guesses what "warmer" means.** How a word
  sounds is his to say.

`up` and `down` alone move one coarse step. With a number they move that much in the control's own
unit. On a log control such as a frequency a bare number is refused, since three what isn't clear.

## 8. Scripts

- A script, a chain file and an argument take **whole names and written aliases only.** No prefixes,
  no focus, no "anywhere". A prefix that's unique today may not be after a pin moves.
- `Control::parse` already takes a prefix for a switch position, and the survey's sketch reads the
  chain file through it. So the chain file needs a stricter reading, or an exception (question 5).
- No match is an error with the line, the name and the suggestion. It fails before anything prints.
- With stdin not a terminal, nothing is ever asked.

## 9. ELIZA

**Not in this.** The useful half of it, a script of names and replies for each tool, is what the table
here is. What's left is loose sentences ("the left channel is dead"), and that wants a tool with real
state to answer from. The likely first is a patchbay's fault-finding. If it's built, it's a crate that
hands its words to this one, and it never acts by itself. Decide after futz's prompt has been used.

## 10. What's out

- Correcting a typo without asking, anywhere.
- Learning from use, reordering, or guessing at meaning. No language model.
- Reading sentences. This takes names, values and a few verbs.
- Any use while recording: `:` stays refused during REC on Dexter.
- Rewriting `jack-bay`'s resolver. Its rules belong to a patch language with files in use. The brief
  writer should read its `forgiving` and take its wording where it fits.
- The page's bar and the terminal's bar. `kitBar` is JavaScript and the terminal's isn't built.

## 11. Questions for Warren

**Settled 2026-12-22 (Warren): all eight as picked.** See the brief's section 8 for the final wording.

1. **May futz have a prompt?** *Pick: yes, opened by `futz` with no arguments or by name, and always
   ending in a chain file.*
2. **The crate's name and group.** *Pick: `core-resolve`.*
3. **Relative changes as `up 3` and `down 3`?** *Pick: yes. `+3` is taken.*
4. **An idle control: set it and say so, or refuse?** *Pick: set it and say so.*
5. **Do chain files take whole names only?** *Pick: yes, switch positions included.*
6. **Does a typed line in the panel's bar look in every level?** Today it looks in the open one. This
   changes `STYLE.md` for every tool, so it's his. *Pick: yes, for whole names only, once futz has
   proved it. Options still show as they do now.*
7. **Is idle a method on the `Stage` trait, in survey step 1?** *Pick: yes, with a default, so step 1
   stays small and no unit has to answer yet.*
8. **One shared wording for the four answers?** *Pick: yes, in the crate, with a tool free to write its own.*

## 12. Done, as checks

Expected results come from this RFC's rules and not from the code. Names in tests are made up, except
where a check says otherwise.

| Check | Expect |
|---|---|
| The order in section 4 | One test for each line, and one for each pair where two lines could answer |
| Every name in the table, typed whole with its full path | Itself, always |
| Every one-letter slip of every real control name | Never `Is` through a slip. `Is` only where the slip is itself a whole name or a prefix |
| The same words, table and focus, twice | The same answer |
| The table in another order | The same answer, the lists in the table's order |
| A name added to one stage | No whole name elsewhere changes its meaning |
| `drive 40`, on Drive's real list | 30 dB, and said to be held |
| `output +3` | +3 dB, whatever it was before |
| A prefix, a slip and a shared name in a chain file | Each an error with its line number; nothing printed |
| No terminal on stdin | Never waits for an answer |
| A session at the prompt, saved, then run as a chain file | The same print, bit for bit |

A guard for the brief to add: empty input, one letter, a very long line, and letters outside ASCII
(`μ-law` is a real position in Crush's brief, and needs an alias that can be typed).

## 13. Steps

One a session. Models and effort are the brief writer's to set. No step needs Warren's ears.

| Step | What | Where | Waits on |
|---|---|---|---|
| 1 | `core-resolve`: the table, the order, the slips, the wording | libs | Questions 2 and 8 |
| 2 | `dsp-control`: held, idle, names from controls; Drive says when `bias` is idle | libs | Step 1; question 7. Not in a session with survey step 1 |
| 3 | futz's errors: unknown names, suggestions and strict chain files | futz | Survey step 3, or as part of it; question 5 |
| 4 | futz's prompt: focus, `up`, `down`, `undo`, the cost line, saving the chain | futz | Step 3; questions 1, 3 and 4 |
| 5 | **Warren tries the prompt** on real work, and says which words he reached for that weren't there | | Step 4 |
| 6 | The panel's bar: `choose_or` hands over its path; whole names from every level | libs, then one panel | Step 5; question 6 |

**Step 3 is worth doing even if nothing after it is.** Good errors need no prompt.

## For the brief writer

- Settle the questions with Warren first. 1, 5 and 7 change what the others build.
- Read what the header lists as not read, sonorack's settings file and `jack-bay`'s `forgiving` first.
  Check section 2 against libs as it stands that day.
- Keep the crate small. If it starts to need the tool's state, that part belongs in the tool.
- When this is taken up it goes in `libs` as `RFC-resolve.md`, with a line in `HANDOFFS.md`.

