//! Text to token numbers for this one model: byte-pair merges over words that begin with
//! `▁`, bytes for characters the vocabulary does not know. The general library gives the
//! same numbers (`tests/reference.rs`) and keeps 215 MB for them.
use serde::{Deserialize, Deserializer, de};
use std::{borrow::Cow, collections::HashMap, fmt};

const BEGIN: i32 = 2;
const END: i32 = 1;
const UNKNOWN: i32 = 3;
/// Passages are far shorter. Longer questions are cut, as the model's own files say.
const MOST: usize = 512;

pub struct Pieces {
    chars: HashMap<char, u32>,
    bytes: [Option<u32>; 256],
    /// Pair of tokens, its place in the order of merges, and what it becomes. Sorted.
    merges: Vec<(u64, u32, u32)>,
}
fn pair(left: u32, right: u32) -> u64 {
    u64::from(left) << 32 | u64::from(right)
}

impl Pieces {
    /// Reads `tokenizer.json` as a stream, so only the numbers stay.
    pub fn parse(json: &[u8]) -> Result<Self, serde_json::Error> {
        #[derive(Deserialize)]
        struct File<'a> {
            #[serde(borrow)]
            model: Bpe<'a>,
        }
        #[derive(Deserialize)]
        struct Bpe<'a> {
            #[serde(borrow, deserialize_with = "vocabulary")]
            vocab: HashMap<Cow<'a, str>, u32>,
            #[serde(borrow)]
            merges: Vec<(Text<'a>, Text<'a>)>,
        }
        let file: File = serde_json::from_slice(json)?;
        let vocab = file.model.vocab;
        let known = |text: &str| vocab.get(text).copied();
        let mut merges = Vec::with_capacity(file.model.merges.len());
        let mut whole = String::new();
        for (rank, (Text(left), Text(right))) in file.model.merges.iter().enumerate() {
            whole.clear();
            whole.push_str(left);
            whole.push_str(right);
            let found = known(left).zip(known(right)).zip(known(&whole));
            let Some(((left, right), whole)) = found else {
                return Err(de::Error::custom("a merge names an unknown piece"));
            };
            merges.push((pair(left, right), rank as u32, whole));
        }
        merges.sort_unstable();
        let mut bytes = [None; 256];
        for (n, slot) in bytes.iter_mut().enumerate() {
            *slot = known(&format!("<0x{n:02X}>"));
        }
        let single = |(text, id): (&Cow<str>, &u32)| {
            let mut chars = text.chars();
            chars
                .next()
                .filter(|_| chars.next().is_none())
                .map(|c| (c, *id))
        };
        Ok(Self {
            chars: vocab.iter().filter_map(single).collect(),
            bytes,
            merges,
        })
    }

    pub fn ids(&self, text: &str) -> Vec<i32> {
        let mut out = vec![BEGIN];
        // Runs of blanks mean nothing here, single line breaks do.
        let mut word = String::from("▁");
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            if word.len() > '▁'.len_utf8() {
                word.push('\n');
            }
            for (n, part) in line.split_whitespace().enumerate() {
                if n > 0 {
                    self.word(&word, &mut out);
                    word.clear();
                    word.push('▁');
                }
                word.push_str(part);
            }
        }
        if word.len() > '▁'.len_utf8() {
            self.word(&word, &mut out);
        }
        out.truncate(MOST - 1);
        out.push(END);
        out
    }

    /// Joins the pair that comes first in the order of merges until none is left.
    fn word(&self, word: &str, out: &mut Vec<i32>) {
        if out.len() >= MOST {
            return;
        }
        let mut parts: Vec<u32> = Vec::with_capacity(word.len());
        for c in word.chars() {
            if let Some(id) = self.chars.get(&c) {
                parts.push(*id);
                continue;
            }
            let mut buffer = [0; 4];
            let bytes = c.encode_utf8(&mut buffer).bytes();
            let bytes: Option<Vec<u32>> = bytes.map(|b| self.bytes[usize::from(b)]).collect();
            parts.extend(bytes.unwrap_or_else(|| vec![UNKNOWN as u32]));
        }
        let next = |parts: &[u32], n: usize| {
            let key = pair(*parts.get(n)?, *parts.get(n + 1)?);
            let at = self.merges.binary_search_by_key(&key, |m| m.0).ok()?;
            Some((self.merges[at].1, self.merges[at].2))
        };
        let mut joins: Vec<_> = (0..parts.len()).map(|n| next(&parts, n)).collect();
        while let Some((_, n, whole)) = joins
            .iter()
            .enumerate()
            .filter_map(|(n, j)| j.map(|(rank, whole)| (rank, n, whole)))
            .min()
        {
            parts[n] = whole;
            parts.remove(n + 1);
            joins.remove(n + 1);
            joins[n] = next(&parts, n);
            if n > 0 {
                joins[n - 1] = next(&parts, n - 1);
            }
        }
        out.extend(parts.into_iter().map(|id| id as i32));
    }
}

/// Borrows from the file where the text has no escapes.
#[derive(Deserialize)]
struct Text<'a>(#[serde(borrow)] Cow<'a, str>);

fn vocabulary<'de, D: Deserializer<'de>>(from: D) -> Result<HashMap<Cow<'de, str>, u32>, D::Error> {
    struct Entries;
    impl<'de> de::Visitor<'de> for Entries {
        type Value = HashMap<Cow<'de, str>, u32>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("pieces with their numbers")
        }
        fn visit_map<A: de::MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
            let mut out = HashMap::new();
            while let Some((Text(text), id)) = map.next_entry::<Text<'de>, u32>()? {
                out.insert(text, id);
            }
            Ok(out)
        }
    }
    from.deserialize_map(Entries)
}
