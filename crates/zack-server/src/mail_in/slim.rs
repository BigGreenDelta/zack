//! The answer of a mail provider while it arrives. A mail can hold more than anybody wants in
//! memory, nearly always as one endless page behind a short text. So what is too long is cut inside
//! its own string, and all the rest stays readable.

/// The longest string that is kept whole, in bytes as they arrive.
const LONGEST: usize = 8 * 1024 * 1024;
/// Once there is so much of it, no string gets more than [`SHORT`].
const MUCH: usize = 16 * 1024 * 1024;
const SHORT: usize = 64 * 1024;
/// More than that is no mail.
const MOST: usize = 24 * 1024 * 1024;

/// A JSON text of which every string has an end.
#[derive(Default)]
pub(super) struct Slim {
    pub kept: Vec<u8>,
    /// Whether anything is missing.
    pub cut: bool,
    /// How much of the string is kept that it is in, if it is in one.
    string: Option<usize>,
    /// The rest of this string goes.
    drops: bool,
    escape: Escape,
    /// The first half of a character came as an escape, and the other half comes next.
    half: bool,
}
/// Where in an escape like `\n` or `\u00e4` it is.
#[derive(Clone, Copy, Default)]
enum Escape {
    #[default]
    None,
    Begun,
    /// How many digits are still to come, and what they say so far.
    Digits(u8, u16),
}
impl Slim {
    /// Takes the next bytes. False when there are too many outside of strings.
    pub fn push(&mut self, bytes: &[u8]) -> bool {
        for &byte in bytes {
            self.one(byte);
        }
        self.kept.len() <= MOST
    }
    fn one(&mut self, byte: u8) {
        let Some(long) = self.string else {
            self.string = (byte == b'"').then_some(0);
            self.kept.push(byte);
            return;
        };
        if !matches!(self.escape, Escape::None) {
            self.escaped(byte);
        } else if byte == b'"' {
            self.string = None;
            (self.drops, self.half) = (false, false);
            self.kept.push(byte);
            return;
        } else {
            // A cut between two characters, and never in one.
            let most = if self.kept.len() < MUCH {
                LONGEST
            } else {
                SHORT
            };
            if long >= most && !self.half && byte & 0xC0 != 0x80 {
                (self.drops, self.cut) = (true, true);
            }
            if byte == b'\\' {
                self.escape = Escape::Begun;
            } else {
                self.half = false;
            }
        }
        if !self.drops {
            self.kept.push(byte);
            self.string = Some(long + 1);
        }
    }
    fn escaped(&mut self, byte: u8) {
        self.half = false;
        self.escape = match self.escape {
            Escape::Begun if byte == b'u' => Escape::Digits(4, 0),
            Escape::Digits(left, said) => {
                let digit = (byte as char).to_digit(16).unwrap_or_default();
                let said = said << 4 | digit as u16;
                match left {
                    1 => {
                        self.half = (0xD800..0xDC00).contains(&said);
                        Escape::None
                    }
                    left => Escape::Digits(left - 1, said),
                }
            }
            _ => Escape::None,
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    /// What is left of this text, in pieces of so many bytes.
    fn slim(text: &str, piece: usize) -> (Value, bool) {
        let mut slim = Slim::default();
        assert!(text.as_bytes().chunks(piece).all(|bytes| slim.push(bytes)));
        (serde_json::from_slice(&slim.kept).unwrap(), slim.cut)
    }

    #[test]
    fn what_fits_stays_as_it_is() {
        let given = json!({"a\"b\\":["ä\n😀", 1.5, null, {"c":"\\"}], "d":""});
        for piece in [1, 7, 4096] {
            assert_eq!(slim(&given.to_string(), piece), (given.clone(), false));
        }
    }

    #[test]
    fn a_long_string_is_cut_between_two_characters() {
        // Of each kind of character, and begun at each place, so that the end falls into all of them.
        for unit in [
            "a",
            "ä",
            "😀",
            "\\n",
            "\\\\",
            "\\\"",
            "\\u00e4",
            "\\ud83d\\ude00",
        ] {
            for before in 0..unit.len().min(4) {
                let text = "x".repeat(before) + &unit.repeat(LONGEST / unit.len() + 9);
                let whole = format!(r#"{{"html":"{text}","text":"We accept.","to":["a","b"]}}"#);
                let (left, cut) = slim(&whole, 65_536);
                assert!(cut, "{unit}");
                assert_eq!(
                    (&left["text"], &left["to"][1]),
                    (&json!("We accept."), &json!("b"))
                );
                let html: String = serde_json::from_str(&format!("\"{text}\"")).unwrap();
                let left = left["html"].as_str().unwrap();
                assert!(left.len() > 1_000_000 && html.starts_with(left), "{unit}");
            }
        }
    }

    #[test]
    fn many_long_strings_do_not_fill_the_memory() {
        let long = "a".repeat(LONGEST);
        let all = json!({"a":long,"b":long,"c":long,"d":long,"e":"We accept."});
        let (left, cut) = slim(&all.to_string(), 65_536);
        assert!(cut && left["c"].as_str().unwrap().len() == SHORT);
        assert_eq!(left["e"], "We accept.");
        let mut slim = Slim::default();
        let numbers = "1,".repeat(1024 * 1024);
        assert!(!(0..20).all(|_| slim.push(numbers.as_bytes())));
    }
}
