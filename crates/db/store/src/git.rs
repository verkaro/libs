//! Git, the command: the machine's own keys and config, so a person can do by hand whatever
//! debi did (`docs/plan.md`, "Git").

use std::path::Path;
use std::process::Command;

use db_core::Person;

/// `git -C root args`, its output, or what it said when it failed.
pub fn run(root: &Path, args: &[&str]) -> Result<String, String> {
    run_as(root, args, None)
}

/// As [`run`], the author and committer `who` when given.
pub fn run_as(root: &Path, args: &[&str], who: Option<&Person>) -> Result<String, String> {
    let mut c = Command::new("git");
    c.arg("-C").arg(root).args(args).env("GIT_TERMINAL_PROMPT", "0");
    if let Some(p) = who {
        for (k, v) in [
            ("GIT_AUTHOR_NAME", &p.name),
            ("GIT_AUTHOR_EMAIL", &p.email),
            ("GIT_COMMITTER_NAME", &p.name),
            ("GIT_COMMITTER_EMAIL", &p.email),
        ] {
            c.env(k, v);
        }
    }
    let out = c.output().map_err(|e| format!("git: {e}; debi needs git installed"))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let said = if err.is_empty() { String::from_utf8_lossy(&out.stdout).trim().to_string() } else { err };
        Err(format!("git {}: {said}", args.first().copied().unwrap_or("")))
    }
}

/// Whether git knows who's committing, so a commit with no person given still has an author.
pub fn has_identity(root: &Path) -> bool {
    run(root, &["config", "user.email"]).map(|s| !s.trim().is_empty()).unwrap_or(false)
}

/// Commits `paths` as they are on disk with `message`; nothing when none of them changed.
/// Returns whether it committed.
pub fn commit(root: &Path, paths: &[String], message: &str, who: Option<&Person>) -> Result<bool, String> {
    let mut add = vec!["add", "--all", "--"];
    add.extend(paths.iter().map(String::as_str));
    run(root, &add)?;
    let mut diff = vec!["diff", "--cached", "--quiet", "--"];
    diff.extend(paths.iter().map(String::as_str));
    if run(root, &diff).is_ok() {
        return Ok(false);
    }
    let fallback;
    let who = match who {
        Some(p) => Some(p),
        None if has_identity(root) => None,
        None => {
            // No one named and git knows nobody: debi itself, at this machine.
            fallback = Person { name: "debi".into(), email: format!("debi@{}", crate::host()) };
            Some(&fallback)
        }
    };
    let mut c = vec!["commit", "--quiet", "--no-verify", "-m", message, "--"];
    c.extend(paths.iter().map(String::as_str));
    run_as(root, &c, who)?;
    Ok(true)
}
