//! Who a client is, who may change things, which versions are served, and the words for each
//! (`RFC-serve-contract.md`, 2 to 4 and 9; written for the suite, 2026-12-01).
//!
//! No JSON here: a tool reads `who` from its own messages and hands the fields over.

use std::fmt;
use std::net::IpAddr;

use as_localtime::Local;

/// The longest a user's or a host's name may be.
const LONGEST: usize = 64;

/// Who a client says it is: a user on a machine. A claim, not proof: the LAN is trusted.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Who {
    pub user: String,
    pub host: String,
}

impl Who {
    /// A user and a host, each one word without `@`, refused in words otherwise:
    /// `user is one word without @, not "zed z"`.
    pub fn new(user: &str, host: &str) -> Result<Who, String> {
        Ok(Who { user: word("user", user)?, host: word("host", host)? })
    }

    /// This login on this machine, as a panel or a command line says it: `USER`, else
    /// `LOGNAME`, else `someone`, and [`hostname`].
    pub fn here() -> Who {
        let login = ["USER", "LOGNAME"]
            .iter()
            .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
            .unwrap_or_default();
        Who { user: as_word(&login, "someone"), host: hostname() }
    }
}

impl fmt::Display for Who {
    /// `ada@tablet`.
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}@{}", self.user, self.host)
    }
}

fn is_word(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= LONGEST
        && !s.contains('@')
        && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// This machine's name, from the kernel, as one word: for a server's `host` in its first
/// message, and a client's in `who`. `somewhere` when it can't be had.
pub fn hostname() -> String {
    let said = std::fs::read_to_string("/proc/sys/kernel/hostname").unwrap_or_default();
    as_word(said.trim(), "somewhere")
}

/// `s` made one word without `@`, as [`Who`] wants it: anything else in it is a `-`, and it's cut
/// at the longest. `or` when there's nothing.
fn as_word(s: &str, or: &str) -> String {
    let odd = |c: char| c == '@' || c.is_whitespace() || c.is_control();
    let mut out = String::new();
    for c in s.chars().map(|c| if odd(c) { '-' } else { c }) {
        if out.len() + c.len_utf8() > LONGEST {
            break;
        }
        out.push(c);
    }
    if out.is_empty() { or.to_string() } else { out }
}

fn word(key: &str, s: &str) -> Result<String, String> {
    if is_word(s) { Ok(s.to_string()) } else { Err(format!("{key} is one word without @, not {s:?}")) }
}

/// The address a client came from, as [`crate::Joining::from`] gives it, for comparing.
fn addr(s: &str) -> Option<IpAddr> {
    s.parse::<IpAddr>().ok().map(|a| a.to_canonical())
}

/// Who may change things: one list from the server's settings, of names and addresses. An entry
/// that reads as an IP address is an address, matched exactly; anything else is a name. Empty
/// means anyone who has said who they are.
#[derive(Clone, Debug, Default)]
pub struct May {
    /// As the settings gave it, for the words.
    list: Vec<String>,
    names: Vec<String>,
    addrs: Vec<IpAddr>,
}

impl May {
    /// From the settings' list. An entry that is neither a name nor an address is refused:
    /// `"zed z" on the team is neither a name nor an address`.
    pub fn new(list: &[String]) -> Result<May, String> {
        let mut may = May { list: list.to_vec(), ..May::default() };
        for e in list {
            if let Some(a) = addr(e) {
                may.addrs.push(a);
            } else if is_word(e) {
                may.names.push(e.clone());
            } else {
                return Err(format!("{e:?} on the team is neither a name nor an address"));
            }
        }
        Ok(may)
    }

    /// Anyone may change.
    pub fn anyone() -> May {
        May::default()
    }

    /// Whether the list is empty, so anyone may.
    pub fn is_anyone(&self) -> bool {
        self.list.is_empty()
    }

    /// Whether `who`, connected from `from`, may change things.
    pub fn allows(&self, who: &Who, from: &str) -> bool {
        self.is_anyone()
            || self.names.contains(&who.user)
            || addr(from).is_some_and(|a| self.addrs.contains(&a))
    }

    /// The list, as the settings gave it.
    pub fn list(&self) -> &[String] {
        &self.list
    }

    /// Why someone not on the list watches, as a change of theirs is refused:
    /// `zed isn't on the team, so watches: ada, bo`, or with the address when the list has any,
    /// `zed, at 192.168.1.30, isn't on the team, so watches: ada, 192.168.1.20`.
    fn refusal(&self, who: &Who, from: &str) -> String {
        format!("{} isn't on the team, so watches: {}", self.whom(who, from), self.list.join(", "))
    }

    /// The same, as the answer to `who` says it: `zed isn't on the team (ada, bo)`.
    fn told(&self, who: &Who, from: &str) -> String {
        format!("{} isn't on the team ({})", self.whom(who, from), self.list.join(", "))
    }

    fn whom(&self, who: &Who, from: &str) -> String {
        if self.addrs.is_empty() { who.user.clone() } else { format!("{}, at {from},", who.user) }
    }
}

/// The protocol versions a server serves fully: from `oldest` to `version`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Versions {
    pub version: u32,
    pub oldest: u32,
}

impl Versions {
    /// Only `version`.
    pub fn only(version: u32) -> Versions {
        Versions { version, oldest: version }
    }

    /// Whether a client speaking `speaks` is served fully. Otherwise it watches only, and the
    /// words say why: `the server is version 4, back to 3, and this client 2: watching only`.
    /// A panel checks the first message with it too.
    pub fn check(&self, speaks: u32) -> Result<(), String> {
        if (self.oldest..=self.version).contains(&speaks) {
            return Ok(());
        }
        let back =
            if self.oldest < self.version { format!(", back to {},", self.oldest) } else { ",".into() };
        Err(format!("the server is version {}{back} and this client {speaks}: watching only", self.version))
    }
}

/// Who changed a thing, for a stale refusal's words.
#[derive(Clone, Copy, Debug)]
pub enum By<'a> {
    /// A client, by its `who`.
    Client(&'a Who),
    /// The files, changed under the server: a `git pull`, the command line, a hand.
    Disk,
}

/// When a thing changed, as a refusal says it: `10:02` on `now`'s day, `2026-11-30 10:02`
/// before.
pub fn when(at: Local, now: Local) -> String {
    let time = format!("{:02}:{:02}", at.hour, at.min);
    if (at.year, at.month, at.day) == (now.year, now.month, now.day) {
        time
    } else {
        format!("{:04}-{:02}-{:02} {time}", at.year, at.month, at.day)
    }
}

/// A change refused because what it began from has changed since, in the family's one shape:
/// `5msp changed since you began, by bo@deckbox at 10:02: look at it again, then edit`, or
/// `… changed since you began, on disk at 10:02: …`. `when` is [`when`]'s words.
pub fn stale(what: &str, by: By, when: &str, verb: &str) -> String {
    let by = match by {
        By::Client(who) => format!("by {who} at {when}"),
        By::Disk => format!("on disk at {when}"),
    };
    format!("{what} changed since you began, {by}: look at it again, then {verb}")
}

/// Why a client watches.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Watching {
    /// It hasn't said who it is.
    Unsaid,
    /// It isn't on the list.
    NotOnList,
    /// It asked to.
    Asked,
    /// Its version is outside the server's: [`Versions::check`]'s words.
    Version(String),
}

impl Watching {
    /// As a change of its is refused.
    pub(crate) fn refusal(&self, may: &May, who: Option<&Who>, from: &str) -> String {
        match (self, who) {
            (Watching::NotOnList, Some(w)) => may.refusal(w, from),
            (Watching::Asked, _) => "you asked to watch: connect again to change things".into(),
            (Watching::Version(why), _) => why.clone(),
            _ => "say who you are first: who, with a user and a host".into(),
        }
    }

    /// As the answer to `who` says it, after `you're ada@tablet, watching: `.
    pub(crate) fn told(&self, may: &May, who: &Who, from: &str) -> String {
        match self {
            Watching::NotOnList => may.told(who, from),
            Watching::Asked => "you asked to".into(),
            Watching::Version(why) => why.trim_end_matches(": watching only").to_string(),
            Watching::Unsaid => "you haven't said who you are".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(l: &[&str]) -> Vec<String> {
        l.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn who_is_two_words_without_at() {
        let w = Who::new("ada", "tablet").unwrap();
        assert_eq!(w.to_string(), "ada@tablet");
        assert_eq!(Who::new("zed z", "tablet").unwrap_err(), r#"user is one word without @, not "zed z""#);
        assert_eq!(Who::new("zed", "a@b").unwrap_err(), r#"host is one word without @, not "a@b""#);
        assert!(Who::new("", "tablet").is_err());
        assert!(Who::new("zed", &"x".repeat(65)).is_err());
        assert!(Who::new("zed", "tab\u{7}").is_err());
    }

    #[test]
    fn here_is_always_a_who() {
        let w = Who::here();
        assert_eq!(Who::new(&w.user, &w.host).unwrap(), w);
        assert_eq!(as_word("ada lovelace@home", "x"), "ada-lovelace-home");
        assert_eq!(as_word("", "someone"), "someone");
        assert_eq!(as_word(&"é".repeat(40), "x"), "é".repeat(32), "cut at a character");
    }

    #[test]
    fn the_list_holds_names_and_addresses() {
        let ada = Who::new("ada", "tablet").unwrap();
        let zed = Who::new("zed", "tablet").unwrap();
        let may = May::new(&list(&["ada", "192.168.1.20", "::1"])).unwrap();
        assert!(may.allows(&ada, "10.0.0.9"), "a name, from anywhere");
        assert!(may.allows(&zed, "192.168.1.20"), "an address, whoever");
        assert!(may.allows(&zed, "::ffff:192.168.1.20"), "the same address, mapped");
        assert!(may.allows(&zed, "::1"));
        assert!(!may.allows(&zed, "192.168.1.21"), "exactly, no ranges");
        assert!(!may.allows(&zed, "somewhere"));
        assert_eq!(
            may.refusal(&zed, "192.168.1.30"),
            "zed, at 192.168.1.30, isn't on the team, so watches: ada, 192.168.1.20, ::1"
        );
        let names = May::new(&list(&["ada", "bo"])).unwrap();
        assert_eq!(names.refusal(&zed, "192.168.1.30"), "zed isn't on the team, so watches: ada, bo");
        assert_eq!(names.told(&zed, "192.168.1.30"), "zed isn't on the team (ada, bo)");
        assert_eq!(
            May::new(&list(&["ada", "zed z"])).unwrap_err(),
            r#""zed z" on the team is neither a name nor an address"#
        );
        assert!(May::anyone().allows(&zed, "somewhere"));
        assert!(May::new(&[]).unwrap().is_anyone());
    }

    #[test]
    fn versions_at_each_edge() {
        let v = Versions { version: 4, oldest: 3 };
        assert!(v.check(3).is_ok() && v.check(4).is_ok());
        assert_eq!(
            v.check(2).unwrap_err(),
            "the server is version 4, back to 3, and this client 2: watching only"
        );
        assert_eq!(
            v.check(5).unwrap_err(),
            "the server is version 4, back to 3, and this client 5: watching only"
        );
        assert_eq!(
            Versions::only(2).check(1).unwrap_err(),
            "the server is version 2, and this client 1: watching only"
        );
    }

    #[test]
    fn stale_in_one_shape() {
        let at = |day, hour, min| Local { year: 2026, month: 12, day, hour, min, sec: 59 };
        assert_eq!(when(at(1, 10, 2), at(1, 23, 0)), "10:02");
        assert_eq!(when(at(30, 9, 5), at(1, 10, 0)), "2026-12-30 09:05", "another day");
        let bo = Who::new("bo", "deckbox").unwrap();
        assert_eq!(
            stale("5msp", By::Client(&bo), "10:02", "edit"),
            "5msp changed since you began, by bo@deckbox at 10:02: look at it again, then edit"
        );
        assert_eq!(
            stale("rows", By::Disk, "10:02", "set"),
            "rows changed since you began, on disk at 10:02: look at it again, then set"
        );
    }
}
