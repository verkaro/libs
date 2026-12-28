# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

The libraries the Dexter family shares (`file-wav`, `web-ws`, `jack-play`, `ui-panel`, …): audio
engineering, the plumbing each tool used to write for itself, the front panel on a screen, and
audio over a network, and, from 2026-12-14, a database engine (debi's). Until 2026-12-13 this was `suite-audio-libs`, with `suite-light-panel` and
`suite-aes67` beside it; both were merged in, and their own docs are under `docs/`. The README
describes every crate, its naming scheme, and what each used to be called. `PLAN.md` is the
plan: which tool is on which crate, which tools still keep their own
copies, and how a tool moves in. `Dexter.md` is Dexter's path onto the suite. `CHANGES.md` lists
what changed, for tools moving their pins. `VENDORED.md` records where each crate came from.
The family's rules are `../dexter-family/CLAUDE.md`. They were loaded here on their own while
this folder sat inside the family's, so they're imported:

@../dexter-family/CLAUDE.md

This folder is beside the two families that use it (2026-12-13): the audio family,
`../dexter-family/`, and the office family, `../office-family/`. Older text here and in the other
documents that says `../CLAUDE.md`, `../STYLE.md`, `../family.sh`, or a `../` note or tool of the
audio family (`../Brr.md`, `../dexter`) means the files in `../dexter-family/`.

Tools depend on this repository by git address, pinned to a commit. While working, each tool
has a `.cargo/config.toml`, kept out of git, that patches that address to this folder. A change
made here therefore shows up at once in every tool beside it that uses the crate.

## Commands

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
FAMILY_SLOW=1 cargo test                                  # also the slow tests, before a session's last push
cargo test -p file-wav NAME                                 # one test in one crate
BLESS=1 cargo test -p file-wav reference_files              # rewrites testdata/: on purpose only
BLESS=1 cargo test -p db-serve --test server                # its golden files: with a protocol change only
SUITE_JACK_TEST=1 cargo test -p jack-play --test dummy   # also jack-transport, jack-record, jack-server, analyze-bench; jack-bay's is --test live
python3 -I tools/cdp.py                                   # drives a page in Falkon offscreen (ui-page, tools' page tests)
SUITE_PAGE_TEST=1 cargo test -p ui-page   # the page's waveform and command bar, in Falkon offscreen
```

Building needs JACK2's dev package (`libjack-jackd2-dev`) and a C compiler (`db-core`'s SQLite);
`db-store` and `db-serve` need `git`; `ui-paint`'s tests need the Terminus
fonts (`console-setup-linux`; `xfonts-terminus` too for the PCF ones).

## Rules

- **No GitHub workflows** (Warren, 2026-12-25). This repository has no `.github/workflows/`
  folder and uses no GitHub Actions, and no session adds one: no workflow file, no Actions, no
  Dependabot, no other GitHub-hosted check. Checks run here, on the machine: the commands above
  before a push (`./family.sh check libs` from the family folder), and `FAMILY_SLOW=1 cargo test`
  at the end of a session that changed code, before its last push, since nothing on GitHub runs
  the slow tests any more. A pull request is merged once that check passes here. An older note
  that asks for CI is out of date on this point: skip that step and say so. The family's
  `CLAUDE.md` (dexter-family) has the whole rule.

- **What gets in** (Warren, 2026-12-13): a crate is here when two tools use it, or when it is a
  file format or a protocol the family uses. A crate one tool uses stays here rather than going
  back into the tool. A deck, a player or a set format belongs to its tool.
- **Names:** a crate lives in `crates/GROUP/NAME` and is called `GROUP-NAME`. A crate depends only
  on its own group, `core`, or a group earlier in the README's order. A new crate goes in the group
  it fits; a new group is Warren's call. `db`, after `web`, is his of 2026-12-14.
- **A new crate, or one moved in, comes with:**
  - a header comment giving its purpose, where it came from, and the date
  - an entry in the README
  - an entry in `VENDORED.md` ("Written here, not moved" if it is new)
  - a line in `[workspace.dependencies]`
  - tests
- **Errors** (2026-12-13, when the library became `libs`): one rule for every crate.
  - What fails because of the system (a file, a device, a socket, the kernel, the JACK server,
    the compositor) returns `std::io::Result`. Keep the system's own error where there is one,
    with words added by `io::Error::new(e.kind(), …)`; otherwise `io::Error::other(…)`.
  - What's refused because of what someone wrote or sent (a settings file, a patch line, a
    client's command, a control list checked) returns its words for a person, as
    `Result<_, String>`, or a type of its own when a caller needs to know where (bay's
    `CompileError`, `core_settings::Error`). A type of its own implements `Display` and
    `std::error::Error`.
  - Never `unwrap` a failure a person could cause, and never a `String` for the system's.
- **Third-party dependencies:** check `[workspace.dependencies]` first and reuse what is
  there. Otherwise vendor it and record it in `VENDORED.md`.
- **Fixes:** a fix that a tool needs is made here, never in a tool's copy.
- **One of each thing** (Warren, 2026-11-11): within the suite there is one copy of anything. A
  second found is fixed in the session that finds it, with a `CHANGES.md` line, never invited to
  move "when it wants". A crate's tests use the suite's own harness (`jack_server::Dummy` for JACK).
- **A session here ends with `../dexter-family/family.sh check libs`** (Warren, 2026-11-11): the
  audio family's tools patched to this folder are run before it's pushed. The check rewrites
  their `Cargo.lock`s: put back those that were clean before it. `discvault` runs only its unit
  tests there (Warren, 2026-12-16): after a change to how `core-keep` or `file-flac` behaves,
  `../dexter-family/family.sh check discvault` runs the rest.
- **Moving a tool in:** first bring anything the tool's copy has that the suite lacks into the
  suite, with a test. The tool's reference files must still match byte for byte (see
  `PLAN.md`, "Moving a tool in"). Update `PLAN.md`'s "Where each tool stands" when a tool moves (its numbers are `../dexter-family/family.sh pins` and `copies`).
- **`CHANGES.md`:** a change to an interface or a behaviour gets a line there in the same
  commit, newest first, naming the crate and what a tool has to do about it.
- **Pushing:** to GitHub only (soft-serve retired, 2026-11-07), before any tool whose pin moves
  to it, so a fresh clone of the tool builds. Cargo fetches the pinned commit before applying
  the local patch.
- **Watch for breakage:** changing a public interface breaks every tool patched to this folder.
  Run the affected tools' tests too, or note the change for their next pin bump. Each family's
  `family.sh` does it: `../dexter-family/family.sh check libs` runs libs and every audio tool on
  it, and `../office-family/family.sh check libs` runs every office tool on it (their lists are
  each script's `pins`). **Run both**: the audio one doesn't list the office tools (2026-12-15).
  `debi` and `till` are to use the `db` group (`PLAN.md`, "Where each tool stands").
