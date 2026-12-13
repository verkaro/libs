//! Each client's bookkeeping, the same in every server (`RFC-serve-contract.md`, 2, 3 and 7;
//! written for the suite, 2026-12-01): where it came from, who it said it is, whether it
//! watches and why, what it's on, and whatever the tool keeps for it.
//!
//! It lives in the tool's own state, behind the tool's own lock, so the order of locks stays
//! the crate's: the tool's state first, then the clients.

use std::collections::BTreeMap;

use crate::who::{May, Versions, Watching, Who};
use crate::{Id, Joining};

struct Person<P> {
    from: String,
    who: Option<Who>,
    /// None: it may change.
    watching: Option<Watching>,
    on: Option<String>,
    own: P,
}

/// One client, as `presence` lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Present<'a> {
    pub client: Id,
    /// None until it has said who it is.
    pub who: Option<&'a Who>,
    pub from: &'a str,
    /// What it's on, in the tool's terms, or None.
    pub on: Option<&'a str>,
}

/// The clients a tool has admitted, by number, with what it keeps for each (`P`: a board open,
/// a database).
pub struct People<P> {
    may: May,
    versions: Versions,
    by_id: BTreeMap<Id, Person<P>>,
}

impl<P: Default> People<P> {
    pub fn new(may: May, versions: Versions) -> People<P> {
        People { may, versions, by_id: BTreeMap::new() }
    }

    /// A client being admitted, in [`crate::Tool::hello`]: known by its address, watching
    /// until it says who it is.
    pub fn join(&mut self, j: &Joining) {
        self.join_from(j.id(), j.from());
    }

    /// The same, from its number and address.
    pub fn join_from(&mut self, id: Id, from: &str) {
        let p = Person {
            from: from.to_string(),
            who: None,
            watching: Some(Watching::Unsaid),
            on: None,
            own: P::default(),
        };
        self.by_id.insert(id, p);
    }

    /// A client says who it is, once on its connection: `speaks` the protocol version it knows
    /// (None if it didn't say, which is refused), `watch` that it asks only to watch. The answer
    /// is `done`'s words: `you're ada@tablet`, or `you're zed@tablet, watching: zed isn't on the
    /// team (ada, bo)`. A client outside the server's versions is told it watches, not refused.
    pub fn who(&mut self, id: Id, who: Who, speaks: Option<u32>, watch: bool) -> Result<String, String> {
        let (may, versions) = (&self.may, self.versions);
        let p = self.by_id.get_mut(&id).ok_or("you've gone")?;
        if let Some(w) = &p.who {
            return Err(format!("you're {w} already: connect again to be someone else"));
        }
        let speaks = speaks.ok_or("say which version you speak: who, with speaks")?;
        let watching = if let Err(why) = versions.check(speaks) {
            Some(Watching::Version(why))
        } else if !may.allows(&who, &p.from) {
            Some(Watching::NotOnList)
        } else if watch {
            Some(Watching::Asked)
        } else {
            None
        };
        let text = match &watching {
            None => format!("you're {who}"),
            Some(w) => format!("you're {who}, watching: {}", w.told(may, &who, &p.from)),
        };
        p.who = Some(who);
        p.watching = watching;
        Ok(text)
    }

    /// Who a client is, if it may change things; otherwise why not, as its change is refused:
    /// `say who you are first: …`, `zed isn't on the team, so watches: ada, bo`.
    pub fn may_change(&self, id: Id) -> Result<&Who, String> {
        let p = self.by_id.get(&id).ok_or("you've gone")?;
        match (&p.watching, &p.who) {
            (None, Some(w)) => Ok(w),
            (w, who) => {
                Err(w.as_ref().unwrap_or(&Watching::Unsaid).refusal(&self.may, who.as_ref(), &p.from))
            }
        }
    }

    /// Whether a client may change things, for a first message that says so.
    pub fn may(&self, id: Id) -> bool {
        self.may_change(id).is_ok()
    }

    /// Who a client said it is.
    pub fn who_of(&self, id: Id) -> Option<&Who> {
        self.by_id.get(&id)?.who.as_ref()
    }

    /// The address it came from.
    pub fn from(&self, id: Id) -> Option<&str> {
        self.by_id.get(&id).map(|p| p.from.as_str())
    }

    /// The list that may change, and the versions served.
    pub fn may_list(&self) -> &May {
        &self.may
    }

    pub fn versions(&self) -> Versions {
        self.versions
    }

    /// Says what a client is on, or None that it's stopped. True when that changed, so
    /// `presence` is to be sent.
    pub fn on(&mut self, id: Id, on: Option<String>) -> bool {
        match self.by_id.get_mut(&id) {
            Some(p) if p.on != on => {
                p.on = on;
                true
            }
            _ => false,
        }
    }

    /// Everyone, by number, for `presence`. A tool picks those with its thing open.
    pub fn present(&self) -> impl Iterator<Item = Present<'_>> {
        self.by_id.iter().map(|(id, p)| Present {
            client: *id,
            who: p.who.as_ref(),
            from: &p.from,
            on: p.on.as_deref(),
        })
    }

    /// What the tool keeps for a client.
    pub fn get(&self, id: Id) -> Option<&P> {
        self.by_id.get(&id).map(|p| &p.own)
    }

    pub fn get_mut(&mut self, id: Id) -> Option<&mut P> {
        self.by_id.get_mut(&id).map(|p| &mut p.own)
    }

    /// Every client's number and what the tool keeps for it, in order.
    pub fn iter(&self) -> impl Iterator<Item = (Id, &P)> {
        self.by_id.iter().map(|(id, p)| (*id, &p.own))
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// A client has gone, in [`crate::Tool::left`]: forgotten, with what it was on. True when
    /// it was here, so `presence` is to be sent.
    pub fn left(&mut self, id: Id) -> bool {
        self.by_id.remove(&id).is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn people(list: &[&str]) -> People<Option<String>> {
        let list: Vec<String> = list.iter().map(|s| s.to_string()).collect();
        People::new(May::new(&list).unwrap(), Versions { version: 4, oldest: 3 })
    }

    fn who(user: &str) -> Who {
        Who::new(user, "tablet").unwrap()
    }

    #[test]
    fn a_client_watches_until_it_says_who_and_is_on_the_list() {
        let mut p = people(&["ada", "192.168.1.20"]);
        p.join_from(1, "10.0.0.5");
        assert_eq!(p.may_change(1).unwrap_err(), "say who you are first: who, with a user and a host");
        assert_eq!(p.who(1, who("ada"), Some(4), false).unwrap(), "you're ada@tablet");
        assert_eq!(p.may_change(1).unwrap(), &who("ada"));
        assert!(p.may(1));
        assert_eq!(
            p.who(1, who("bo"), Some(4), false).unwrap_err(),
            "you're ada@tablet already: connect again to be someone else"
        );
        assert_eq!(p.who_of(1), Some(&who("ada")), "the first stands");

        p.join_from(2, "10.0.0.6");
        assert_eq!(
            p.who(2, who("zed"), Some(4), false).unwrap(),
            "you're zed@tablet, watching: zed, at 10.0.0.6, isn't on the team (ada, 192.168.1.20)"
        );
        assert_eq!(
            p.may_change(2).unwrap_err(),
            "zed, at 10.0.0.6, isn't on the team, so watches: ada, 192.168.1.20"
        );

        p.join_from(3, "192.168.1.20");
        assert_eq!(p.who(3, who("zed"), Some(3), false).unwrap(), "you're zed@tablet", "by its address");
    }

    #[test]
    fn a_client_may_ask_to_watch_and_is_held_to_its_version() {
        let mut p = people(&[]);
        p.join_from(1, "127.0.0.1");
        assert_eq!(p.who(1, who("ada"), Some(4), true).unwrap(), "you're ada@tablet, watching: you asked to");
        assert_eq!(p.may_change(1).unwrap_err(), "you asked to watch: connect again to change things");

        p.join_from(2, "127.0.0.1");
        assert_eq!(
            p.who(2, who("bo"), Some(2), false).unwrap(),
            "you're bo@tablet, watching: the server is version 4, back to 3, and this client 2"
        );
        assert_eq!(
            p.may_change(2).unwrap_err(),
            "the server is version 4, back to 3, and this client 2: watching only"
        );

        p.join_from(3, "127.0.0.1");
        assert_eq!(
            p.who(3, who("cy"), None, false).unwrap_err(),
            "say which version you speak: who, with speaks"
        );
        assert_eq!(p.who_of(3), None, "refused: still unsaid");
        assert_eq!(p.may_change(9).unwrap_err(), "you've gone");
    }

    #[test]
    fn presence_comes_and_goes() {
        let mut p = people(&[]);
        p.join_from(1, "127.0.0.1");
        p.join_from(2, "10.0.0.6");
        p.who(1, who("ada"), Some(4), false).unwrap();
        assert!(p.on(1, Some("people 3hw9".into())));
        assert!(!p.on(1, Some("people 3hw9".into())), "the same again changes nothing");
        assert!(!p.on(9, Some("x".into())), "nobody");
        *p.get_mut(2).unwrap() = Some("contacts".into());
        let ada = who("ada");
        assert_eq!(
            p.present().collect::<Vec<_>>(),
            vec![
                Present { client: 1, who: Some(&ada), from: "127.0.0.1", on: Some("people 3hw9") },
                Present { client: 2, who: None, from: "10.0.0.6", on: None },
            ]
        );
        assert_eq!(p.get(2), Some(&Some("contacts".into())));
        assert_eq!(p.iter().map(|(id, _)| id).collect::<Vec<_>>(), vec![1, 2]);
        assert!(p.left(1));
        assert!(!p.left(1), "once");
        assert_eq!(p.len(), 1);
        assert_eq!(p.from(2), Some("10.0.0.6"));
    }
}
