//! `debi.toml`: the database itself, its home and its team (`docs/files.md`, "debi.toml").

use serde::Deserialize;

use crate::text::quote;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Push {
    /// On `debi push`, or `:push`. The default, since a push sends the team's records off the
    /// machine.
    Asked,
    /// After every change.
    Auto,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    pub name: String,
    pub email: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub name: String,
    /// The machine that's this database's home, by its host name: the only one that writes it.
    pub home: String,
    pub push: Push,
    pub team: Vec<Person>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Raw {
    name: String,
    home: String,
    #[serde(default)]
    push: Option<String>,
    #[serde(default)]
    team: Vec<RawPerson>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPerson {
    name: String,
    email: String,
}

impl Config {
    pub fn parse(text: &str) -> Result<Config, String> {
        let r: Raw = toml::from_str(text).map_err(|e| e.message().to_string())?;
        let push = match r.push.as_deref() {
            None | Some("asked") => Push::Asked,
            Some("auto") => Push::Auto,
            Some(o) => return Err(format!("push is asked or auto, not {o:?}")),
        };
        if r.home.trim().is_empty() {
            return Err("home is the host name of the machine that keeps it".into());
        }
        let team: Vec<Person> = r.team.into_iter().map(|p| Person { name: p.name, email: p.email }).collect();
        for (i, p) in team.iter().enumerate() {
            if p.name.trim().is_empty() || p.name.contains(['<', '>', '\n']) {
                return Err(format!("the team's name {:?} can't be an author's", p.name));
            }
            if !p.email.contains('@') || p.email.contains(['<', '>', '\n', ' ']) {
                return Err(format!("{}'s email {:?} isn't one", p.name, p.email));
            }
            if team[..i].iter().any(|q| q.name.to_lowercase() == p.name.to_lowercase()) {
                return Err(format!("{} is on the team twice", p.name));
            }
        }
        Ok(Config { name: r.name, home: r.home, push, team })
    }

    pub fn write(&self) -> String {
        let mut o = format!("name = {}\nhome = {}\n", quote(&self.name), quote(&self.home));
        o.push_str(match self.push {
            Push::Asked => "push = \"asked\"\n",
            Push::Auto => "push = \"auto\"\n",
        });
        for p in &self.team {
            o.push_str(&format!("\n[[team]]\nname = {}\nemail = {}\n", quote(&p.name), quote(&p.email)));
        }
        o
    }

    /// Who `who` is on the team: their whole name, or the first word of it when only one person
    /// has that first word. Any case. A name of several words may be given with dots for its
    /// spaces (`ada.byron`), since a user's name to a server is one word.
    pub fn person(&self, who: &str) -> Result<&Person, String> {
        match self.matching(who).as_slice() {
            [p] => Ok(p),
            [] if self.team.is_empty() => {
                Err(format!("{who:?} isn't on the team: this database has no team yet"))
            }
            [] => Err(format!("{who:?} isn't on the team: {}", self.names())),
            _ => Err(format!("more than one {who} on the team: say the whole name")),
        }
    }

    /// Everyone `who` could be: the one with that whole name, or all with that first word.
    pub fn matching(&self, who: &str) -> Vec<&Person> {
        let w = who.trim().to_lowercase();
        let words = |p: &Person| p.name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(".");
        if let Some(p) = self.team.iter().find(|p| p.name.to_lowercase() == w || words(p) == w) {
            return vec![p];
        }
        self.team
            .iter()
            .filter(|p| p.name.split_whitespace().next().map(str::to_lowercase).as_deref() == Some(&w))
            .collect()
    }

    /// The team's names, as a refusal lists them.
    pub fn names(&self) -> String {
        self.team.iter().map(|p| p.name.as_str()).collect::<Vec<_>>().join(", ")
    }
}
