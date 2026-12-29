//! Whom this computer lets in. It decides that itself: the server passes on who signed what, and all
//! it can do on its own is take away.
use crate::{
    dir::Dir,
    door::own,
    error::{Error, Result},
};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use rand::rngs::OsRng;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use zack_proto::{
    Id,
    road::{Belongs, Computer, Computers, Key, Level, Signed, unhex},
};
use zeroize::Zeroizing;

/// In the folder of a profile. It holds the key of this computer.
pub const FILE: &str = "road.json";

/// A computer of this person, by a signature that led to it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Known {
    pub name: String,
    /// It may go to the others. One that may not cannot give this to a further one.
    pub reaches: bool,
}
#[derive(Clone, Serialize, Deserialize)]
pub struct Own {
    /// The private key, in hex.
    secret: Zeroizing<String>,
    pub person: Id,
    pub relay: String,
    /// Once here, always here. What is `removed` counts more.
    pub known: BTreeMap<Key, Known>,
    /// Those that may come in here although they may not go to the others.
    pub allowed: BTreeSet<Key>,
    /// Kept for good, so an old copy of the server's data brings none of them back.
    pub removed: BTreeSet<Key>,
    /// Nobody comes in. Only somebody at this computer opens it again.
    pub closed: bool,
    /// The last word to stop that this computer carried out.
    pub heard: i64,
    /// Somebody at this computer opened it, and the server does not know yet.
    #[serde(default)]
    pub opened: bool,
    /// Agents may work here. Only a person at this computer switches it on.
    #[serde(default)]
    pub agents_allowed: bool,
    /// Somebody at this computer said so, and the server does not know yet.
    #[serde(default)]
    pub agents_opened: bool,
    /// The last word to let no agents in that this computer carried out.
    #[serde(default)]
    pub agents_heard: i64,
    /// The shared folders of this computer end, and that is not done yet. Until then none is handed out.
    #[serde(default)]
    pub shares_end: bool,
    /// Zack has the system start the listener without a sign-in. `zack disconnect` takes that back.
    #[serde(default)]
    pub lingers: bool,
}

pub fn new_secret() -> SigningKey {
    SigningKey::generate(&mut OsRng)
}
pub fn public(secret: &SigningKey) -> Key {
    Key(secret.verifying_key().to_bytes())
}
/// What this computer says about another one, or the first one about itself.
pub fn sign(secret: &SigningKey, word: Belongs<'_>) -> Signed {
    let by = public(secret);
    let word = Belongs { by: &by, ..word };
    Signed {
        at: word.at,
        reaches: word.reaches,
        signature: hex::encode(secret.sign(&word.text()).to_bytes()),
        by,
    }
}
/// Whether the signature of this computer is really from `signed.by`, for exactly this name.
pub fn is_signed(computer: &Computer, person: Id) -> bool {
    let word = computer.belongs(person).text();
    let key = VerifyingKey::from_bytes(&computer.signed.by.0);
    let signature = unhex::<64>(&computer.signed.signature);
    key.ok().zip(signature).is_some_and(|(key, signature)| {
        key.verify_strict(&word, &Signature::from_bytes(&signature))
            .is_ok()
    })
}

impl Own {
    pub fn new(secret: &SigningKey, person: Id, relay: String) -> Self {
        Self {
            secret: Zeroizing::new(hex::encode(secret.to_bytes())),
            person,
            relay,
            known: BTreeMap::new(),
            allowed: BTreeSet::new(),
            removed: BTreeSet::new(),
            closed: false,
            heard: 0,
            opened: false,
            agents_allowed: false,
            agents_opened: false,
            agents_heard: 0,
            shares_end: false,
            lingers: false,
        }
    }
    pub fn load(dir: &Dir) -> Result<Option<Self>> {
        let bytes = match dir.read_private(FILE) {
            Err(e) if e.is_not_found() => return Ok(None),
            bytes => bytes?,
        };
        let own = serde_json::from_slice::<Self>(&bytes).ok();
        // Without it nobody comes in, and nobody is asked to start again without a word.
        own.filter(|own| own.key().is_some())
            .map(Some)
            .ok_or_else(|| {
                Error::invalid(format!("{} is damaged.", dir.path().join(FILE).display()))
            })
    }
    pub fn save(&self, dir: &Dir) -> Result<()> {
        let bytes = serde_json::to_vec(self).map_err(|_| Error::invalid(FILE))?;
        own::write(dir, FILE, &Zeroizing::new(bytes))
    }
    fn key(&self) -> Option<SigningKey> {
        Some(SigningKey::from_bytes(&unhex(&self.secret)?))
    }
    pub fn secret(&self) -> SigningKey {
        self.key().expect("checked when it was read")
    }
    pub fn me(&self) -> Key {
        public(&self.secret())
    }

    /// The one question. Everything that lets somebody in or keeps them in asks it.
    ///
    /// `agent`: no person is in front of it. The other computer says so, and it belongs to them.
    pub fn may_go(&self, who: &Key, agent: bool) -> Option<Level> {
        let known = self.known.get(who)?;
        let me = self.me();
        // A copy of the files of this computer is no other one.
        if self.closed || *who == me || self.removed.contains(who) || self.removed.contains(&me) {
            return None;
        }
        if agent && !self.agents_allowed {
            return None;
        }
        (known.reaches || self.allowed.contains(who)).then_some(Level::Work)
    }
    /// What the server has about this computer. None if it was removed, and also if the sign-in
    /// belongs to another computer than the key.
    pub fn place<'a>(&self, list: &'a Computers) -> Option<&'a Computer> {
        let me = list.computers.iter().find(|c| Some(c.id) == list.me)?;
        (!me.removed && me.key == self.me()).then_some(me)
    }
    /// Takes over what the server says. Returns whether that changed anything.
    ///
    /// First whoever was signed for, then who was removed. So one that was signed for by a computer
    /// which is removed by now still counts, unless this computer knew of the removal before.
    pub fn hear(&mut self, list: &Computers) -> bool {
        if list.person != self.person {
            return false;
        }
        let mut changed = false;
        loop {
            let new: Vec<_> = list
                .computers
                .iter()
                .filter_map(|c| self.believe(c))
                .collect();
            if new.is_empty() {
                break;
            }
            changed = true;
            self.known.extend(new);
        }
        for gone in list.computers.iter().filter(|c| c.removed) {
            self.allowed.remove(&gone.key);
            changed |= self.removed.insert(gone.key);
        }
        let before = (self.closed, self.heard, self.opened);
        let agents = (self.agents_allowed, self.agents_heard, self.agents_opened);
        if let Some(me) = self.place(list) {
            // An older copy of this file does not open it again.
            self.closed |= me.closed && !self.opened;
            self.opened &= me.closed;
            if me.asked != 0 && me.asked != self.heard {
                (self.closed, self.heard, self.opened) = (true, me.asked, false);
            }
            self.agents_allowed &= me.agents_allowed || self.agents_opened;
            self.agents_opened &= !me.agents_allowed;
            if me.agents_asked != 0 && me.agents_asked != self.agents_heard {
                (self.agents_allowed, self.agents_opened) = (false, false);
                self.agents_heard = me.agents_asked;
            }
        }
        // Every word to stop takes the shared folders along.
        self.shares_end |= self.closed && !before.0
            || self.heard != before.1
            || agents.0 && !self.agents_allowed
            || self.agents_heard != agents.1;
        changed
            || before != (self.closed, self.heard, self.opened)
            || agents != (self.agents_allowed, self.agents_heard, self.agents_opened)
    }
    fn believe(&self, new: &Computer) -> Option<(Key, Known)> {
        if self.known.contains_key(&new.key)
            || self.removed.contains(&new.key)
            || self.removed.contains(&new.signed.by)
        {
            return None;
        }
        let by = self.known.get(&new.signed.by)?;
        is_signed(new, self.person).then(|| {
            let known = Known {
                name: new.name.clone(),
                reaches: new.signed.reaches && by.reaches,
            };
            (new.key, known)
        })
    }
    /// The computer of this name.
    pub fn named(&self, name: &str) -> Option<Key> {
        let mut found = self.known.iter().filter(|(key, known)| {
            known.name == name && !self.removed.contains(key) && **key != self.me()
        });
        // Two that have one name are none.
        found
            .next()
            .filter(|_| found.next().is_none())
            .map(|(key, _)| *key)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zack_proto::road::Stop;

    const PERSON: Id = Id::from_u128(1);
    struct All(Vec<(SigningKey, Computer)>);
    impl All {
        fn new() -> Self {
            Self(vec![])
        }
        /// `by` signs for a new one. The first one signs for itself.
        fn add(&mut self, name: &str, by: Option<usize>, reaches: bool) -> usize {
            let secret = new_secret();
            let signer = by.map_or(&secret, |by| &self.0[by].0);
            let key = public(&secret);
            let signed = sign(
                signer,
                Belongs {
                    person: PERSON,
                    key: &key,
                    name,
                    system: "Linux",
                    reaches,
                    at: 5,
                    by: &key,
                },
            );
            let computer = Computer {
                id: Id::from_u128(100 + self.0.len() as u128),
                key,
                name: name.into(),
                system: "Linux".into(),
                root: false,
                closed: false,
                online: true,
                removed: false,
                stop: Stop::No,
                asked: 0,
                agents_allowed: false,
                agents_asked: 0,
                signed,
                screen: Default::default(),
            };
            self.0.push((secret, computer));
            self.0.len() - 1
        }
        fn list(&self, me: usize) -> Computers {
            Computers {
                person: PERSON,
                relay: String::new(),
                me: Some(self.0[me].1.id),
                // The order in which the server names them says nothing.
                computers: self.0.iter().rev().map(|c| c.1.clone()).collect(),
            }
        }
        /// How computer `me` starts: it knows itself and whoever let it in.
        fn own(&self, me: usize, by: Option<usize>) -> Own {
            let mut own = Own::new(&self.0[me].0, PERSON, String::new());
            for n in [Some(me), by].into_iter().flatten() {
                let c = &self.0[n].1;
                let known = Known {
                    name: c.name.clone(),
                    reaches: c.signed.reaches,
                };
                own.known.insert(c.key, known);
            }
            own.allowed.extend(by.map(|by| self.0[by].1.key));
            own
        }
        fn key(&self, n: usize) -> &Key {
            &self.0[n].1.key
        }
    }

    #[test]
    fn a_key_without_a_signature_of_a_known_one_opens_nothing() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), false);
        let mut own = all.own(web, Some(first));
        // The server makes up a computer that signs for itself, and one with a foreign signature.
        let false_one = all.add("false", None, true);
        let other = all.add("other", Some(false_one), true);
        let stolen = all.add("stolen", Some(first), true);
        all.0[stolen].1.key = Key([9; 32]);
        own.hear(&all.list(web));
        for n in [false_one, other, stolen] {
            assert_eq!(own.may_go(all.key(n), false), None, "{n}");
        }
        assert_eq!(own.may_go(all.key(first), false), Some(Level::Work));
    }
    #[test]
    fn the_server_cannot_give_another_name_or_more_rights() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), false);
        let mine = all.own(first, None);
        for change in [
            (|c: &mut Computer| c.name = "db".into()) as fn(&mut Computer),
            |c| c.signed.reaches = true,
            |c| c.system = "macOS".into(),
            |c| c.signed.at += 1,
        ] {
            let mut list = all.list(first);
            let one = list.computers.iter_mut().find(|c| c.key == *all.key(web));
            change(one.unwrap());
            let mut own = mine.clone();
            own.hear(&list);
            assert!(!own.known.contains_key(all.key(web)));
        }
    }
    #[test]
    fn one_that_only_gets_visits_reaches_nobody_and_cannot_change_that() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), false);
        // The web server signs for a further one, and claims that it reaches everything.
        let further = all.add("further", Some(web), true);
        let both = all.add("both", Some(first), true);
        let mut own = all.own(first, None);
        own.hear(&all.list(first));
        assert_eq!(own.may_go(all.key(web), false), None);
        assert_eq!(own.may_go(all.key(further), false), None);
        assert_eq!(own.may_go(all.key(both), false), Some(Level::Work));
        // The switch on the computer that is to be reached.
        own.allowed.insert(*all.key(web));
        assert_eq!(own.may_go(all.key(web), false), Some(Level::Work));
        // The other way was open from the start.
        let mut there = all.own(further, Some(web));
        there.hear(&all.list(further));
        assert_eq!(there.may_go(all.key(web), false), Some(Level::Work));
        assert_eq!(there.may_go(all.key(both), false), None);
    }
    #[test]
    fn a_removed_one_never_comes_back_and_signs_nothing_more() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let old = all.add("old", Some(first), true);
        let before = all.add("before", Some(old), true);
        let mut own = all.own(first, None);
        let backup = all.list(first);
        all.0[old].1.removed = true;
        // Signed while the old one was still theirs, and both arrive together.
        assert!(own.hear(&all.list(first)));
        assert_eq!(own.may_go(all.key(old), false), None);
        assert_eq!(own.may_go(all.key(before), false), Some(Level::Work));
        // A thief has the old one and the server.
        let thief = all.add("thief", Some(old), true);
        all.0[old].1.removed = false;
        own.hear(&all.list(first));
        own.hear(&backup);
        assert_eq!(own.may_go(all.key(old), false), None);
        assert_eq!(own.may_go(all.key(thief), false), None);
        assert_eq!(own.named("old"), None);
        // The name is free again.
        let new = all.add("old", Some(first), true);
        own.hear(&all.list(first));
        assert_eq!(own.named("old"), Some(*all.key(new)));
    }
    #[test]
    fn a_word_to_stop_closes_and_the_server_cannot_open() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), false);
        let mut own = all.own(web, Some(first));
        all.0[web].1.asked = 7;
        assert!(own.hear(&all.list(web)));
        assert_eq!(own.may_go(all.key(first), false), None);
        all.0[web].1.asked = 0;
        all.0[web].1.closed = false;
        own.hear(&all.list(web));
        assert_eq!(own.may_go(all.key(first), false), None);
        // Somebody there opened it. The same word does not count twice.
        own.closed = false;
        all.0[web].1.asked = 7;
        own.hear(&all.list(web));
        assert_eq!(own.may_go(all.key(first), false), Some(Level::Work));
    }
    #[test]
    fn agents_come_only_after_a_person_here_said_so() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), false);
        let mut own = all.own(web, Some(first));
        assert_eq!(own.may_go(all.key(first), true), None);
        assert_eq!(own.may_go(all.key(first), false), Some(Level::Work));
        // The server says that they may.
        all.0[web].1.agents_allowed = true;
        own.hear(&all.list(web));
        assert_eq!(own.may_go(all.key(first), true), None);
        own.agents_allowed = true;
        assert_eq!(own.may_go(all.key(first), true), Some(Level::Work));
        // Only a stop ends the shared folders.
        own.hear(&all.list(web));
        assert!(!own.shares_end);
        // It can only take that away, and the same word does not count twice.
        all.0[web].1.agents_asked = 9;
        assert!(own.hear(&all.list(web)));
        assert_eq!(own.may_go(all.key(first), true), None);
        assert!(std::mem::take(&mut own.shares_end));
        own.agents_allowed = true;
        own.hear(&all.list(web));
        assert!(!own.shares_end);
        assert_eq!(own.may_go(all.key(first), true), Some(Level::Work));
        // An older file, from before somebody here switched it off.
        all.0[web].1.agents_allowed = false;
        all.0[web].1.agents_asked = 0;
        assert!(own.hear(&all.list(web)));
        assert!(std::mem::take(&mut own.shares_end));
        assert_eq!(own.may_go(all.key(first), true), None);
        // Somebody here switches it on, and the server hears of that later.
        (own.agents_allowed, own.agents_opened) = (true, true);
        own.hear(&all.list(web));
        assert_eq!(own.may_go(all.key(first), true), Some(Level::Work));
        all.0[web].1.agents_allowed = true;
        own.hear(&all.list(web));
        assert!(own.agents_allowed && !own.agents_opened);
    }
    #[test]
    fn a_copied_file_neither_opens_nor_enters_anything() {
        let mut all = All::new();
        let first = all.add("laptop", None, true);
        let web = all.add("web", Some(first), true);
        // The file of `web` beside the sign-in of the first one.
        let mut own = all.own(web, Some(first));
        assert!(own.place(&all.list(first)).is_none());
        assert!(own.place(&all.list(web)).is_some());
        assert_eq!(own.may_go(all.key(web), false), None);
        // An older file, from before somebody closed this computer.
        all.0[web].1.closed = true;
        assert!(own.hear(&all.list(web)));
        assert!(std::mem::take(&mut own.shares_end));
        assert_eq!(own.may_go(all.key(first), false), None);
        // Somebody here opens it, and the server hears of that later.
        (own.closed, own.opened) = (false, true);
        own.hear(&all.list(web));
        assert_eq!(own.may_go(all.key(first), false), Some(Level::Work));
        all.0[web].1.closed = false;
        own.hear(&all.list(web));
        assert!(!own.opened && !own.closed && !own.shares_end);
        // Its own removal counts here as well.
        own.removed.insert(*all.key(web));
        assert_eq!(own.may_go(all.key(first), false), None);
        all.0[web].1.removed = true;
        assert!(own.place(&all.list(web)).is_none());
    }
}
