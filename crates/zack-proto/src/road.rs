//! What the server and the computers of a person tell each other about the way between them, and the
//! exact bytes that are signed for it. See docs/ROAD.md.
use crate::Id;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize, de::Error};
use sha2::Sha256;
use std::{fmt, str::FromStr};

/// Below the address of the server, for the relay.
pub const RELAY: &str = "road/";
/// How long a line that adds a computer works.
pub const LINE_MINUTES: i64 = 15;

/// The public half of the key of a computer.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key(pub [u8; 32]);
impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.iter().try_for_each(|b| write!(f, "{b:02x}"))
    }
}
impl fmt::Debug for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self}")
    }
}
impl FromStr for Key {
    type Err = &'static str;
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        unhex(text).map(Self).ok_or("not a key")
    }
}
impl Serialize for Key {
    fn serialize<S: serde::Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.collect_str(self)
    }
}
impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: serde::Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        String::deserialize(from)?.parse().map_err(D::Error::custom)
    }
}
/// Exactly `N` bytes, in lowercase, so that one value has one spelling.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    let bytes = text.as_bytes();
    if bytes.len() != 2 * N {
        return None;
    }
    let mut out = [0; N];
    for (to, [high, low]) in out.iter_mut().zip(bytes.as_chunks().0) {
        *to = digit(*high)? << 4 | digit(*low)?;
    }
    Some(out)
}

/// How far somebody may go on a computer. Each one includes those before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Ask the agent there.
    Ask,
    /// Read what the person showed.
    Look,
    /// Run commands and open ports.
    Work,
}

/// The computers of one person, for one of them or for the person.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Computers {
    pub person: Id,
    /// The address of the relay.
    pub relay: String,
    /// The one that asks.
    pub me: Option<Id>,
    pub computers: Vec<Computer>,
}
/// A newer server may add fields. A computer that is one version behind still has to read this.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Computer {
    pub id: Id,
    pub key: Key,
    pub name: String,
    pub system: String,
    /// Whoever works there does it as the administrator.
    pub root: bool,
    /// It said that it lets nobody in.
    pub closed: bool,
    pub online: bool,
    pub removed: bool,
    pub stop: Stop,
    /// Names the moment in which it was last told to stop.
    pub asked: i64,
    /// It said that agents may work there.
    #[serde(default)]
    pub agents_allowed: bool,
    /// Names the moment in which it was told to let no agents in any more, or 0.
    #[serde(default)]
    pub agents_asked: i64,
    pub signed: Signed,
    /// What agents may do and do with its screen, as it says itself.
    #[serde(default)]
    pub screen: crate::screen::Screen,
}
/// Whether it still does something for others after it was told to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// Nobody told it to.
    No,
    Asked,
    /// It has looked since, and a computer that looks ends it at once.
    Done,
}
/// The word of a computer that this one belongs to them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub by: Key,
    /// Milliseconds since 1970.
    pub at: i64,
    /// It may go to the others. Without this they can only come to it.
    pub reaches: bool,
    /// Ed25519 over `belongs_text`, in hex.
    pub signature: String,
}
/// What a computer says about itself after somebody closed or opened it.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Said {
    pub closed: bool,
    /// The last word to stop that it has heard. A newer one still counts.
    pub asked: i64,
    #[serde(default)]
    pub agents_allowed: bool,
    /// The same as `asked`, for the word that is about agents.
    #[serde(default)]
    pub agents_asked: i64,
}

/// Every part with its length before it, so that no two lists of parts give the same bytes.
fn parts(kind: &str, parts: &[&[u8]]) -> Vec<u8> {
    let mut out = vec![];
    for part in [kind.as_bytes()].iter().chain(parts) {
        out.extend((part.len() as u32).to_be_bytes());
        out.extend(*part);
    }
    out
}
/// What a computer signs about another one, version 1. A later version gets a text of its own, and
/// this one stays readable.
pub struct Belongs<'a> {
    pub person: Id,
    pub key: &'a Key,
    pub name: &'a str,
    pub system: &'a str,
    pub reaches: bool,
    pub at: i64,
    pub by: &'a Key,
}
impl Belongs<'_> {
    pub fn text(&self) -> Vec<u8> {
        let list: [&[u8]; 7] = [
            self.person.as_bytes(),
            &self.key.0,
            self.name.as_bytes(),
            self.system.as_bytes(),
            &[u8::from(self.reaches)],
            &self.at.to_be_bytes(),
            &self.by.0,
        ];
        parts("zack computer belongs 1", &list)
    }
}
impl Computer {
    pub fn belongs(&self, person: Id) -> Belongs<'_> {
        Belongs {
            person,
            key: &self.key,
            name: &self.name,
            system: &self.system,
            reaches: self.signed.reaches,
            at: self.signed.at,
            by: &self.signed.by,
        }
    }
}

/// Who speaks while a computer is added.
#[derive(Clone, Copy)]
pub enum Side {
    New,
    /// The one that made the line.
    Known,
}
/// Proves that this side has the key of the line. Both keys are in it, so nobody in the middle can
/// use it for another computer. `said` is what this side adds to it.
pub fn line_proof(line: &str, side: Side, new: &Key, known: &Key, said: &[u8]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(line.as_bytes()).expect("any length");
    let side: &[u8] = match side {
        Side::New => b"new",
        Side::Known => b"known",
    };
    mac.update(&parts(
        "zack computer line 1",
        &[side, &new.0, &known.0, said],
    ));
    mac.finalize().into_bytes().into()
}
/// The same, without telling by its time how much of it is right.
pub fn is_line_proof(
    proof: &str,
    line: &str,
    side: Side,
    new: &Key,
    known: &Key,
    said: &[u8],
) -> bool {
    let ours = line_proof(line, side, new, known, said);
    unhex::<32>(proof)
        .is_some_and(|theirs| ours.iter().zip(theirs).fold(0, |all, (a, b)| all | (a ^ b)) == 0)
}

/// The number that both screens show. Each side adds a random part, and the new one is bound to its
/// part before it sees the other, so nobody in the middle can try until both numbers are the same.
pub fn number(line: &str, new: &Key, known: &Key, random: [&[u8]; 2]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(line.as_bytes()).expect("any length");
    let list = [&new.0[..], &known.0, random[0], random[1]];
    mac.update(&parts("zack computer number 1", &list));
    let bytes: [u8; 32] = mac.finalize().into_bytes().into();
    let n = u64::from_be_bytes(bytes[..8].try_into().expect("eight")) % 1_000_000;
    format!("{:03} {:03}", n / 1000, n % 1000)
}

/// Whether `ssh NAME.zack` can find a computer of this name.
pub fn is_name(name: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    (1..=32).contains(&name.len())
        && name.bytes().all(|b| plain(b) || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}
/// The name for a computer that calls itself `host`, not one of `taken`.
pub fn free_name(host: &str, taken: &[&str]) -> String {
    let host = host.split('.').next().unwrap_or_default();
    let mut name = String::new();
    for c in host.chars().map(|c| c.to_ascii_lowercase()) {
        match c {
            'a'..='z' | '0'..='9' => name.push(c),
            _ if name.is_empty() || name.ends_with('-') => {}
            _ => name.push('-'),
        }
    }
    name.truncate(26);
    let name = match name.trim_end_matches('-') {
        "" => "computer",
        name => name,
    };
    let mut names = std::iter::once(name.to_owned()).chain((2..).map(|n| format!("{name}-{n}")));
    names.find(|n| !taken.contains(&&**n)).expect("endless")
}

/// Letters and digits that nobody mistakes for one another. The code and the key of a line.
const LETTERS: &[u8; 32] = b"abcdefghijkmnpqrstuvwxyz23456789";
pub fn letters(random: &[u8]) -> String {
    random
        .iter()
        .map(|b| char::from(LETTERS[usize::from(b & 31)]))
        .collect()
}
pub const CODE: usize = 20;
pub const LINE_KEY: usize = 26;
/// Whether a path of the server can be the code of a line.
pub fn is_code(text: &str) -> bool {
    text.len() == CODE && text.bytes().all(|b| LETTERS.contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_free_and_fit() {
        for (host, taken, name) in [
            ("Web-2.example.com", &[][..], "web-2"),
            ("Ada's MacBook Pro", &[], "ada-s-macbook-pro"),
            ("web", &["web", "web-2"], "web-3"),
            ("---", &[], "computer"),
            ("", &["computer"], "computer-2"),
            (
                "a-very-long-name-for-one-computer",
                &["a-very-long-name-for-one-c"],
                "a-very-long-name-for-one-c-2",
            ),
        ] {
            assert_eq!(free_name(host, taken), name);
            assert!(is_name(name));
        }
        for bad in ["", "-a", "a-", "A", "a.b", "a b", &"a".repeat(33)] {
            assert!(!is_name(bad), "{bad}");
        }
    }
    #[test]
    fn a_proof_counts_for_one_side_one_pair_and_one_line() {
        let (a, b, c) = (Key([1; 32]), Key([2; 32]), Key([3; 32]));
        let hex = |bytes: [u8; 32]| Key(bytes).to_string();
        let proof = hex(line_proof("line", Side::New, &a, &b, b"x"));
        assert!(is_line_proof(&proof, "line", Side::New, &a, &b, b"x"));
        for (line, side, new, known, said) in [
            ("lime", Side::New, a, b, "x"),
            ("line", Side::Known, a, b, "x"),
            ("line", Side::New, a, c, "x"),
            ("line", Side::New, c, b, "x"),
            ("line", Side::New, a, b, "y"),
        ] {
            assert!(!is_line_proof(
                &proof,
                line,
                side,
                &new,
                &known,
                said.as_bytes()
            ));
        }
        assert!(!is_line_proof("", "line", Side::New, &a, &b, b"x"));
    }
    #[test]
    fn version_one_of_the_signed_text_never_changes() {
        let text = Belongs {
            person: Id::from_u128(7),
            key: &Key([1; 32]),
            name: "web-2",
            system: "Linux",
            reaches: true,
            at: 1_700_000_000_000,
            by: &Key([2; 32]),
        }
        .text();
        let long = |b: &str| b.repeat(32);
        let hex: String = text.iter().map(|b| format!("{b:02x}")).collect();
        let kind = "000000177a61636b20636f6d70757465722062656c6f6e67732031";
        assert_eq!(
            hex,
            format!(
                "{kind}0000001000000000000000000000000000000007\
                 00000020{}000000057765622d3200000005\
                 4c696e75780000000101000000080000018bcfe5680000000020{}",
                long("01"),
                long("02")
            )
        );
    }
    #[test]
    fn a_list_of_a_newer_server_still_reads() {
        let zero = Key([0; 32]);
        let text = format!(
            r#"{{"person":"{0}","relay":"r","me":null,"new":1,"computers":[{{"id":"{0}","key":"{zero}",
              "name":"a","system":"Linux","root":false,"closed":false,"online":true,"removed":false,"stop":"no",
              "asked":0,"new":{{}},"signed":{{"by":"{zero}","at":1,"reaches":false,"signature":"","new":2}}}}]}}"#,
            Id::nil()
        );
        let list: Computers = serde_json::from_str(&text).unwrap();
        assert_eq!(list.computers[0].name, "a");
    }
    #[test]
    fn keys_have_one_spelling() {
        let key = Key(std::array::from_fn(|n| n as u8 * 7));
        assert_eq!(key.to_string().parse(), Ok(key));
        assert!(key.to_string().to_uppercase().parse::<Key>().is_err());
        assert!("00".parse::<Key>().is_err());
    }
}
