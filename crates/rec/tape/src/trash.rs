//! The TAKES tab's keepers and trash (`docs/utility.md`, "The trash"), as both backends answer
//! them. The deck lets go of a take before its directory moves, so nothing can load it on the
//! way; a take back from the trash is read afresh from the disk.

use std::path::Path;

use rec_deck::{Audio, Deck};
use rec_project as project;
use rec_protocol::{Mode, Refusal, TakeFile, TakeFiles, TakeOp};

use crate::Tape;

/// Carries out op on the project in dir, whose takes are tape's and deck's. busy is why the
/// project mustn't change now (an export or an import under way), if it mustn't. exported says of a
/// take whether it has been exported, as [`TakeFile::export`] has it: `never`, `changed` or `current`.
pub fn take_op<A: Audio>(
    deck: &Deck<A>,
    tape: &Tape,
    dir: &Path,
    busy: Option<Refusal>,
    op: TakeOp,
    exported: &dyn Fn(&project::Take) -> String,
) -> Result<TakeFiles, Refusal> {
    let changes = !matches!(op, TakeOp::TakeFiles | TakeOp::Keep { .. });
    if changes {
        if deck.mode() != Mode::Stop {
            return Err(Refusal::Rolling);
        }
        if let Some(r) = busy {
            return Err(r);
        }
    }
    let other = |e: project::Error| Refusal::Other(e.0);
    match op {
        TakeOp::TakeFiles => {}
        TakeOp::Keep { take, on } => {
            if !project::take_ids(dir).contains(&take) {
                return Err(Refusal::NoTake);
            }
            if project::keepers(dir).contains(&take) != on {
                project::keep(dir, take, on).map_err(other)?;
            }
        }
        TakeOp::Trash { takes } => trash(deck, tape, dir, &takes)?,
        TakeOp::Restore { takes } => {
            let in_trash = project::trashed(dir);
            if !takes.iter().all(|t| in_trash.contains(t)) {
                return Err(Refusal::NoTake);
            }
            for &id in &takes {
                project::restore_take(dir, id).map_err(other)?;
                let back = tape.reload(id).map_err(other)?;
                deck.add_takes(vec![back]);
            }
            if !takes.is_empty() {
                tape.log.warn(format!("{}: back from the trash", names(&takes)));
            }
        }
        TakeOp::EmptyTrash => {
            if project::trashed(dir).is_empty() {
                return Err(Refusal::TrashEmpty);
            }
            let gone = project::empty_trash(dir).map_err(other)?;
            deck.trash_emptied(&gone.takes);
            tape.log.warn(format!(
                "{}: deleted, emptying the trash ({} files, {})",
                names(&gone.takes),
                gone.files,
                size(gone.bytes)
            ));
        }
    }
    Ok(take_files(dir, tape.rate(), exported))
}

/// Moves takes into the trash: first out of the deck's list, which refuses the loaded take and
/// a rolling deck; if a move fails, what hasn't moved goes back.
fn trash<A: Audio>(deck: &Deck<A>, tape: &Tape, dir: &Path, takes: &[u32]) -> Result<(), Refusal> {
    if takes.is_empty() {
        return Ok(());
    }
    let on_disk = project::take_ids(dir);
    if !takes.iter().all(|t| on_disk.contains(t)) {
        return Err(Refusal::NoTake);
    }
    let keepers = project::keepers(dir);
    if takes.iter().any(|t| keepers.contains(t)) {
        return Err(Refusal::Keeper);
    }
    let bytes: u64 = takes.iter().map(|&t| project::usage(&dir.join(format!("take{t:02}"))).1).sum();
    let mut out = deck.drop_takes(takes)?;
    for &id in takes {
        tape.forget(id);
        if let Err(e) = project::trash_take(dir, id) {
            // Still where it was: it, and the rest not yet moved, go back into the list.
            for t in &out {
                if !project::trashed(dir).contains(&t.id)
                    && let Ok(back) = tape.reload(t.id)
                {
                    deck.add_takes(vec![back]);
                }
            }
            return Err(Refusal::Other(e.0));
        }
        out.retain(|t| t.id != id);
    }
    tape.log.warn(format!("{}: moved to the trash ({})", names(takes), size(bytes)));
    Ok(())
}

/// The takes on disk and in the trash, lengths at rate.
fn take_files(dir: &Path, rate: u32, exported: &dyn Fn(&project::Take) -> String) -> TakeFiles {
    let keepers = project::keepers(dir);
    let file = |tk: project::Take, path: &Path| {
        let (files, bytes) = project::usage(path);
        let r = tk.rate().max(1) as i64;
        TakeFile {
            id: tk.id,
            length: tk.length() * rate as i64 / r,
            files,
            bytes,
            export: exported(&tk),
            keeper: keepers.contains(&tk.id),
        }
    };
    let takes = (project::take_ids(dir).into_iter())
        .filter_map(|id| project::read_take(dir, id).ok())
        .map(|tk| {
            let path = tk.dir.clone();
            file(tk, &path)
        })
        .collect();
    let trash = (project::trashed(dir).into_iter())
        .filter_map(|id| project::read_trashed_take(dir, id).ok())
        .map(|tk| {
            let path = tk.dir.clone();
            file(tk, &path)
        })
        .collect();
    TakeFiles { takes, trash }
}

/// `take02, take04`.
fn names(ids: &[u32]) -> String {
    ids.iter().map(|id| format!("take{id:02}")).collect::<Vec<_>>().join(", ")
}

/// Bytes as people read them: `850 MB`, `1.2 GB`.
fn size(bytes: u64) -> String {
    let b = bytes as f64;
    if b >= 1e9 {
        format!("{:.1} GB", b / 1e9)
    } else if b >= 1e6 {
        format!("{:.0} MB", b / 1e6)
    } else {
        format!("{:.0} kB", (b / 1e3).ceil())
    }
}
