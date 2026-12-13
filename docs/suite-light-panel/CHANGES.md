# Changes

What changed in an interface or a behaviour, newest first: a line for each, naming the crate and
what a tool has to do about it. Read it before moving a pin. Begun 2026-11-07; for before that,
the git log.

## 2026-12-12

- `lp-panel`: **`?` fits a narrow box** (made in Quoin's session, for a panel in half a Sway
  screen). `keys_over` has two columns, or one, where three would be under 160 wide each, and what
  a key does goes on to the next line where it was cut before, when all of it still fits. A box
  under about 300 wide no longer panics. **A tool:** nothing to compile; look at your `?` if its
  descriptions were long, as they now wrap. `../family.sh` wasn't on the machine this was made on,
  so the panels patched to this folder haven't been run against it.

## 2026-12-03

- `lp-paint`: **a third skin, `Skin::BLUES2`** (Warren, 2026-12-03, asked in muntin's session):
  Dexter's page's blues2, its colours alone, with dark keys. `Skin::ALL` has three, and
  `next()` goes dark, 70s, blues2. A test holds it to Dexter's page when that's beside the suite.
  **A tool:** nothing to compile, unless it counts `Skin::ALL`. On an older pin, a panel muntin
  tells `blues2` doesn't know the name and draws dark. On this one, `from_frame()` takes it:
  look at the panel's own colours in it, and run its skin tests.

## 2026-12-02

- `lp-paint`: **prose has quotes and rules** (grr's lessons take a little Markdown; made in grr's
  session). `ProseBlock::quote(paragraphs)` sets them in from a bar (`dim`) on a `panel` ground;
  `ProseBlock::rule()` is a `faint` line across the middle third. `ProseBody` has the two new
  variants. **A tool:** nothing, unless it matches on every `ProseBody`.

- `lp-paint`, new: **prose**, the first screen of it being grr's (asked in `../grr/SuiteLightPanel.md`;
  made in grr's session). `Prose::set(fonts, scale, blocks, w, look)` wraps `ProseBlock`s (a
  paragraph, a heading, an item under a hanging indent, terms with their meanings beside, code with
  its spaces) of `ProseSpan`s (plain, code on a `well`, a key drawn as a key; any strong) in the
  console's fonts for a width and a screen's scale. What's set can be measured (`height`,
  `shown`), scrolled by line and screenful (`clamp`, `last_top`, `page_down`, `page_up`,
  `more_below`, `reveal`), the offset the caller's, and drawn (`draw`, whole lines, with a long
  list's position mark; a block with an `id` can be clicked). A line is never shrunk or cut as
  `Pen::text` would. `List`'s position mark is now the same code, and draws the same pixels. The
  parts example draws prose and is now 1400 × 2190. None of it has been on a real screen.
  **A tool:** nothing.

## 2026-12-01

- `lp-panel`: **`Bar::choose_or(options, id)`** (Warren, 2026-12-01, folio's `:A1`). As `choose`,
  but Enter on typed words that match no option closes the bar and gives the tool
  `Act::Typed { id, value }` with them, where `choose` says `no … here`. For a command that takes
  what's typed as it is. **A tool:** nothing; `choose` is as it was.

- `lp-panel`: **the bar's ghost completion starts at the caret** (Warren, 2026-12-01, found in
  folio's `:`). It began 3 logical pixels after it, so a typed letter landed that far left of the
  ghost letter it matched, which read as a space between what was typed and where it landed.
  **A tool:** nothing; a bar's look changes by that much, so a snapshot or a golden picture of an
  open `:` with a ghost needs blessing again.

## 2026-11-25

- `lp-panel`: **`run` switches the VT on Ctrl+Alt+F*n* itself** (Warren, 2026-11-25), whether
  the panel asked or not, as `STYLE.md` has it ("a panel always lets it through"). The panel
  still gets the key first, to let go of what's held (BRR does). Found when sway-try's toy, which
  never asked, couldn't be switched away from. **A tool:** nothing; a panel's own
  `vt_key`/`switch_vt` still works and now does nothing more, and may go at its next session.
  Warren tried it with the toy, which no longer asks: it switches away, both ways.
- `lp-wayland`, new: **a panel in a Wayland window**, for sway (Warren, 2026-11-25; the terms in
  `../NOTES.md`, "The plan holds"). `Window::open`, `poll` (the window and the fds given, up to
  a timeout), `size`, `cursor`, `ready`, `present`. Moved from `../sway-try`, where it was
  tried. `lp-panel`: a `wayland` feature, off by default; with it, `run` opens a window instead
  of the screen when `WAYLAND_DISPLAY` is set and it isn't under muntin, and calls the panel the
  same way. Typing hides the cursor there as on the console. `lp-keys`: `Held`, which keys are
  down and the `Key` each event makes (its mods and character), now `Keyboards`' and the
  window's alike, and `is_modifier`. Keys made from evdev are as they were. **A tool:** nothing.
  To be a window under sway, take `lp-panel` with `features = ["wayland"]`; nothing in the
  panel changes. Warren tried it in sway through the suite: it works.
- `lp-paint`: **a waveform to place a mark by** (`../suite-audio-libs/RFC-waveform.md`, w2).
  `Window` (`open`, `follow`): the span shown while a mark is placed, `WINDOW_STEPS` (40) of its
  nudge steps across, the mark centred when it opens, then scrolled as little as keeps it
  `EDGE_STEPS` (2) inside either edge; a new step changes the width with the mark where it was
  across; never held to the sound. `Whole`: the whole sound's picture and where it starts and
  ends (`split`, `time_at`). `Pen::wave_with_whole(r, &wave, &whole)`: the window, empty past
  the sound's ends (no silence line, no ground), over a strip of the whole, faint, the window's
  place in the sound's colour with a mark over and under it. `Wave` and `Pen::wave` are as they
  were, and draw the same pixels. `as-page-kit`'s `kitWave` is its page half, both held to
  `as-page-kit`'s `testdata/wave-view.txt` when the audio suite is beside this one. The parts
  example draws four windows and is now 1400 × 1760. None of it has been on a real screen.
  **A tool:** nothing, until it takes it (irma first, w3). It asks its server for `from` to
  `to` of the window, and keeps the whole's picture it was sent.

## 2026-11-13

- `lp-paint`: `contrast(a, b)`, WCAG 2's ratio, and `Skin::ground()`: where words that warn are
  drawn, the skin's `panel` where red reads on it (dark) and its walnut `column` where it doesn't
  (70s, where red on olive is 2.0). `lp-panel`'s sheet draws its STAGED box on it, so the staged
  amber and its `!` are 5.4 on walnut in 70s, not 3.2 on olive; dark draws as before. Asked in
  `../HANDOFFS.md` (`muntin/Skins.md`'s line), made in jackbay's skin session. **A tool:**
  nothing. One with a `ground()` or `contrast` of its own (focusrite-ctrl, muntin) may take
  these at its own pace.
- `lp-paint`: skins on the console (P9). `Skin`, every solid colour the page names by its name
  (`btn_edge`), the meters' bands and the key colours: `Skin::DARK` (`dark`'s, unchanged) and
  `Skin::SEVENTIES`, held to `page-kit.js` by a test. `Skin::named`, `next`, `on_key` (the page's
  `onKey`), `leds(n)`. `skin()` is the skin this thread draws in, dark until `set_skin`; nothing
  reads the environment by itself. `Skin::from_frame()` is the skin muntin's console is in, from
  `MUNTIN_SKIN` (`dark` or `seventies`), dark otherwise. `grid::Colours::skin(&Skin)`;
  `LedColors` compares. Every part in `lp-paint` and `lp-panel` (the key, the field, the list,
  the dial, the waveform, `rule`, the bar, `?`'s keys, the sheet) now draws in `skin()`, what's on
  a key or a chosen row in its key colours. **A tool:** nothing, while it doesn't call
  `set_skin`: everything stays dark. To take skins, at start: `set_skin(Skin::from_frame())`,
  its own `dark::X` as `skin().x`, and what it draws on `btn` or `btnHi` through `on_key`
  (`muntin/Skins.md`).
- `lp-panel`'s example `term`: the shell is given `NCURSES_GPM_TERMS` empty. On a terminal named
  `linux`, ncurses asks gpm for the mouse, which serves only a real console; from a
  pseudo-terminal, `htop` started from the shell waited on a key and never redrew (found at
  transom's step 4 gate). A tool that runs a program on `lp-term` with `TERM=linux` does the
  same.
- `lp-term`: `Term::scrolled()`, every row that has gone into the scrollback, counted from the
  start, so a row keeps its number as old ones drop off or are cleared: transom's panel asks for
  scrollback rows by it. Nothing for a tool to do.
- `lp-term`: `Pty::hangup` sends SIGHUP, then SIGCONT, to every process still in the program's
  session, not only its group: an interactive shell puts each job in a group of its own, and
  transom's stop says "its shell and the jobs in it end". One run with `nohup` ignores it; one
  run with `setsid` has left the session. Nothing for a tool to do.
- `lp-term`: the PTY and the keys, for transom's step 2. `Pty::spawn(program, args, env, dir,
  cols, rows)`: the program in a session of its own on a pseudo-terminal, with the environment
  given and nothing inherited, nor any fd of the caller's past the three; `read` and `write`
  without waiting, `resize`, `try_wait`,
  `hangup` (SIGHUP to its group, so its jobs end too). `key_bytes(key, modes)`: what a key
  sends, as terminfo's `linux` has it (F1 `ESC [[A`, Home `ESC [1~`, Backspace DEL), Ctrl and
  a letter its control byte, Alt as ESC first. It now needs `libc` and `lp-keys`. Nothing for a
  tool to do.
- `lp-paint`: `grid`, a terminal's rows drawn at the screen's own pixels in Terminus
  (`draw_row`), in `Colours::dark()`, the one place a terminal's sixteen colours are named,
  from the dark skin. A character Terminus hasn't got is a box; bold is Terminus Bold, and bright
  in the first eight colours, as the console draws it; the cursor an amber block.
  `Fonts::for_grid` (the largest Terminus that gives 80 × 24) and `Fonts::sized`. `lp-paint`
  now depends on `lp-term`, which needs only `libc` and `lp-keys`. Nothing for a tool to do.
- `lp-keys`: `us_char(code, shift)`, the US layout's character for a key whatever else is held
  (a terminal wants the letter under Ctrl), and `code::F3` to `F9` and the keypad's. Nothing
  for a tool to do.
- `lp-panel`: `examples/term.rs`, a terminal standing alone on a screen: the shell in the
  panel, no server. Ctrl+Alt+Esc leaves; Alt+Tab never reaches the shell; Shift+PgUp and
  Shift+PgDn scroll back. `--snapshot` runs it headless. Not yet on a real screen.

- `lp-term`, new: a terminal's emulator, for transom (`../Transom.md`, step 1), written fresh
  (Warren, 2026-11-13). `Term::new(cols, rows, scrollback)`, `feed(bytes)`, `resize`; the grid
  read by `row(i)` (`Row`, `Cell`, `Color`, `Attrs`, `Width`), `scrollback(i)`, `cursor()`,
  `modes()`, `title()`, `palette()`; and what's taken once: `take_dirty()` (the rows changed),
  `take_replies()` (to write to the shell), `take_bells()`. What `TERM=linux` claims, the
  alternate screen and bracketed paste. `width(c)` counts cells as glibc does (Unicode
  16.0.0, `UNICODE`). Nothing for a tool to do.

## 2026-11-12

- `lp-keys`, `lp-panel`: the frame's second key, **Alt+Tab** (Warren, 2026-11-12): under muntin,
  straight to the panel opened before this one, as on a desktop. `SWITCH_KEY`, `is_switch_key`,
  and `ask_switch`, which writes a byte into the pipe muntin names in `MUNTIN_SWITCH_FD`.
  `lp_panel::run` takes the key itself, as it does Ctrl+Alt+Esc, with `Options::frame_key`, its
  repeats and release too: on the press it asks, then quits with exit 0. Under a muntin from before the key it's swallowed and nothing
  quits. Standing alone, a panel sees Alt+Tab as before. **What a tool has to do:** move its pin
  here, and say the key in `?` beside Ctrl+Alt+Esc where it says that one. A panel with a loop
  of its own (dexter-kms) calls `is_switch_key` and `ask_switch` itself.
- `lp-keys`: `Keyboards::open` reads which keys are already held (`EVIOCGKEY`), as
  `set_grab(true)` does, so a key down when a panel starts carries its modifiers: Alt still held
  from Alt+Tab, a repeating Tab isn't Tab alone in the next panel. Nothing to do.
- `lp-panel`: `keys::keys_over`'s key column is as wide as the widest key it shows, 44 at the
  least (as before) and half a column at most, so "Alt+Tab" isn't cut short. Nothing to do; a
  list of short keys draws as it did.

- `lp-panel`: `sheet`, the FROM, verb, TO sheet (`Picker`, `Lists`, `Word`, `Line`, `Did`),
  moved in from focusrite-ctrl at `052c497` for jackbay (jackbay's `docs/dev/SPEC.md`, 8.2).
  Nothing for a tool to do. focusrite-ctrl may move its PATCH onto it at its own pace, its knobs'
  column staying its own: the picker's `[` at FROM gives the key back for that. The `parts`
  example draws it, on a taller canvas (1400 × 1340).

## 2026-11-11

- `lp-keys`: the common keys gain tier 3's letters (Warren, 2026-11-11, `../STYLE.md`, "Keys"):
  `m` "mark here", `-` "mute", `=` "solo", `o` "the loop on or off", as `as-page-kit` has them. **What
  a tool has to do** when its pin moves here: a `keys.json` that uses one of the four for
  something else fails the keys test until it moves the key or says why in `differs`. BRR (mark
  on `t`, mute and solo on `m` and `M`), foley (loop on `l`) and irma (LOOP with no key) have
  moves listed in `../STYLE.md`, "Not yet the same", item 17. irma's `m` already reads "mark here". irma's `o` (the outs) and focusrite-ctrl's `o` (the scenes) move
  off it (Warren, 2026-11-11). Patched to this folder, BRR, irma and focusrite-ctrl fail their keys
  test at once, not only when their pins move; each deals with it in its next session.

## 2026-11-10

- `lp-paint`: `Dial::inner`, a second ring inside the first: the signal after the knob's gain,
  the outer ring then what comes in (focusrite-ctrl, Warren's ask). None draws one ring, as
  before. A `Dial { … }` written out in full needs `inner: None`.
- `lp-paint`: `Dial`, drawn with `Pen::dial`, written here for focusrite-ctrl, the second panel
  to want a dial (dexter-kms has its own). It has a sweep of three quarters of a turn, a mark (0
  dB), a pointer, its label over it and its value under it, and a ring outside it lit by the
  signal: a `Disc`, in the disc's own colours (`disc_led` and the ring now share them), with a
  second ring while a clip is latched, and no ring where nothing's metered. `held` dims it and
  says `KNOB` (a line on the interface's knob), `cursor` lights the sweep amber, `typing` shows
  what's typed in a readout. It's listed in the bar by its label; `dial_part` says whether a
  click fell on the knob or the ring. `knob_pos` and `knob_db` are the law: off at 0, −40 dB a
  quarter of the way, then even in dB to the top. Nothing to do; dexter-kms may move its own
  dial onto it (`../HANDOFFS.md`).

Brought by dexter-irma, the third panel, ahead of Tape (Warren, 2026-11-09): the panel's half of
the keys and the bar (`../suite-audio-libs/PLAN.md`, item 5), and the parts `../STYLE.md` didn't
have for a panel yet. Drawn in the dark skin by its names. None has been on a real screen.

- `lp-keys`: `common`, the family's common keys by value (`KEYS`, `means`), compared with
  `page-kit.js`'s `KEYS` by a test, as the dark skin is. `Declared` is one entry of a tool's
  `keys.json`, and `check` holds a tool's list to the table: a common key that does something
  else needs its `differs`. `Key::name` names a key as a page does (`"j"`, `" "`, `"Escape"`,
  `"ArrowLeft"`), so one `keys.json` serves a page and a panel. `shown` is how `?` shows a key.
  `code_of` is the key that types a character, and `every` is every key with a name, for a
  panel's test that no key does something it doesn't list. A panel reads its `keys.json` itself:
  nothing here reads JSON. Nothing to do, until a panel takes up the table.
- `lp-panel`: `bar::Bar`, the command bar along a panel's footer, acting as `kitBar` does on a
  page: a question answered with `y`, an offer the next key decides, a line typed, a choice
  narrowed by typing, with levels. It gives back an `Act` naming the tool's own id where the
  page's bar calls a function. `Bar::screen` makes the levels from the keys drawn. A panel
  hands it every key first.
- `lp-panel`: `line::Line`, a line being typed with a caret in it, for the bar and for a form's
  field.
- `lp-panel`: `keys::keys_over`, `?`: a tool's keys over the screen, by screen, from its list.
- `lp-panel`: `snapshot::keys_of` types every character a US keyboard has, with Shift where it
  needs it (`:` and `]` weren't keys before), and names `{home}`, `{end}` and `{delete}`.
  `key_code` finds a shifted character's key too. A test that counted on `]` being refused
  wants another character.
- `lp-paint`: `Hits`, where a click can land, by id, the last drawn on top, as the page kit's
  `HITS`. A key in it carries the bar's name for it and its section. `bar_name` makes that name
  from a label.
- `lp-paint`: `Pen::key` and `KeyLook`, the family's key: plain, lit, or not for now.
- `lp-paint`: `Pen::field`, `Field` and `FieldState`, a form's field: a label and a value in a
  box, plain, under the cursor, being typed in with a caret, or waiting in amber.
- `lp-paint`: `List`, `Column`, `Cell` and `ListLook`, a list: rows in columns under their
  heads, the chosen row lit, scrolled as little as keeps it in view, a mark for where a long
  list is, each row somewhere to click.
- `lp-paint`: `Pen::wave`, `Wave`, `Scale` and `Marker`, a waveform: the lowest and highest
  sample a column, straight or in dB down to a floor, with the times along the bottom, places
  marked, and a curve over the dB picture. `Wave::time_at` takes a click back to a time. For
  looking: nothing plays from it. Tape draws one of its own, and could move to this.
- `lp-paint`: `Pen::run` and `Pen::width`, a line of text built a piece at a time.
- `lp-panel`: an example, `parts`, draws every part to a PNG.

## 2026-11-07

- `lp-panel`: `snapshot::keys_of` names four more keys, `{tab}`, `{backspace}`, `{pgup}` and
  `{pgdn}`, for Tape's panel (its focus and its typing). Nothing to do.
- `lp-panel`: `snapshot`, the harness that tests a panel without a screen, from dexter-kms:
  `Script::parse` (`--size`, `--click`, `--drag`, `--keys`), `keys_of`, and `snapshot`, which
  plays the script through the panel's own `Panel` methods and writes a PNG. A panel is
  `Headless` by saying how long to wait for its server (`settle`). Nothing to do.
- `lp-panel`, a new crate, from dexter-kms's screen loop: `run` drives a `Panel` (`take`,
  `key`, `point`, `plugged`, `tick`, `draw`) on the screen, with the console, the VT switched
  by signal, the keys and pointers (plugged in later too), and a `Wake` pipe for the panel's
  own threads. `quit()` ends it, as SIGTERM does. `vt_key` for Ctrl+Alt+F*n*. With
  `Options::frame_key`, the frame's key quits under muntin before the panel sees it. A new
  panel runs on it rather than writing its own.
- `lp-paint`: `Pen` and `Align`, from dexter-kms: rectangles and text placed on a logical
  canvas through a `View` (text set smaller, then cut with …, to fit its box; text up the
  screen; a symbol the font has; a section's rule in the dark skin). Nothing to do.
- `lp-paint`: `dark`, the family's dark skin as `page-kit.js` has it (`dark::TEXT`,
  `dark::BTN_EDGE`, …, and `dark::ALL` by the page's names), from dexter-kms. Nothing to do;
  a panel uses it in place of colours of its own.
- `lp-keys`: `FRAME_KEY` (Ctrl+Alt+Esc), `is_frame_key` and `under_frame()`, the key every panel
  shares to leave for muntin. A panel acts on it only under muntin, quitting with status 0
  (`../muntin/DexterKms.md` for dexter-kms).
- `lp-keys`: `Keyboards::set_grab(true)` reads which keys are held from each keyboard
  (`EVIOCGKEY`), so the modifiers aren't left wrong after another program had the keys.
  Nothing to do.
- `lp-kms`: `Console` puts back the VT mode it found when dropped, not always text: text
  standing alone, as before; graphics under muntin, unless muntin has gone. Nothing to do,
  but keep the `Screen` dropped before the `Console`.
- `lp-kms`: `Console::reclaim()` (graphics and switching by signal again, typed input dropped)
  and `Console::is_foreground()`, for a frame taking the console back from a panel.
- No crate changed. muntin's asks of `lp-kms` and `lp-keys` (the shared key, the VT's mode put
  back, the keys read when the grab is taken back) are listed in `CLAUDE.md`, "How it grows",
  from `../muntin/docs/rfc.md`. Their lines come here when they're made.
- No crate changed. `CLAUDE.md` and this file added.
