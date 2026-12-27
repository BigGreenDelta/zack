use crate::text_limits::SLUG;
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// Keep the editable part in step with agent-name.ts, including numbered collisions.
pub(super) fn suggested(name: &str, person: &str, taken: impl Fn(&str) -> bool) -> String {
    let text = if name.trim().is_empty() { "Claude" } else { name };
    let text = text.to_lowercase().nfc().collect::<String>()
        .replace('ä', "ae").replace('ö', "oe").replace('ü', "ue").replace('ß', "ss");
    let mut base = String::new();
    for c in text.nfd().filter(|c| !is_combining_mark(*c)) {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            base.push(c);
        } else if !base.is_empty() && !base.ends_with('-') {
            base.push('-');
        }
    }
    let base = base.trim_end_matches('-');
    let base = if base.is_empty() { "user" } else { &base[..base.len().min(68)] };
    for n in 1.. {
        let number = if n == 1 { String::new() } else { format!("-{n}") };
        let room = SLUG.saturating_sub(person.len() + number.len() + 1);
        if room == 0 {
            break;
        }
        let front = if base.len() > room { base[..room].trim_end_matches('-') } else { base };
        let candidate = format!("{front}{number}");
        if !taken(&format!("{candidate}-{person}")) {
            return candidate;
        }
    }
    String::new()
}

#[test]
fn keeps_the_owner_ending() {
    assert_eq!(suggested("Ärger Café", "anna", |h| h == "aerger-cafe-anna"), "aerger-cafe-2");
    assert_eq!(suggested("Helper", &"a".repeat(76), |_| false), "hel");
    assert_eq!(suggested("Helper", &"a".repeat(79), |_| false), "");
}
