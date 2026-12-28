//! Every word in a view comes from the catalog, so neither language can miss it. A table of texts
//! may hold the English ones, which `worded` translates where they are drawn.
use std::path::Path;

const CATALOG: &str = include_str!("../../zack-i18n/locales/all/en.json");
/// Keys on the keyboard, and what only the program reads.
const NAMES: &[&str] = &[
    "cmd ret",
    "Shift V",
    "Shift ↑ ↓",
    "Alt ↑ ↓",
    "Cmd ",
    "Ctrl ",
    "Enter",
    "Esc",
    "Tab",
    "Zack ",
    "CARGO_PKG_VERSION",
    "'tnum' 1",
];

/// The texts between quotes with their lines. Comments and tests are left out.
fn literals(source: &str) -> Vec<(usize, String)> {
    let mut found = vec![];
    for (n, line) in source.lines().enumerate() {
        if line.starts_with("#[cfg(test)]") {
            break;
        }
        let line = line.trim_start();
        if line.starts_with("//") {
            continue;
        }
        let texts = line.split('"').skip(1).step_by(2);
        found.extend(texts.map(|t| (n + 1, t.to_owned())));
    }
    found
}
/// A sentence or a title. Element names, roles and catalog keys have no space and no capital.
fn written(text: &str) -> bool {
    let mut plain = String::new();
    let mut depth = 0;
    for c in text.chars() {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            c if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    let words = plain.split(|c: char| !c.is_alphabetic());
    let words: Vec<&str> = words.filter(|w| w.chars().count() > 1).collect();
    let title = plain.trim_start().starts_with(char::is_uppercase);
    let spoken = plain.trim().contains(' ') || title;
    let known = NAMES.contains(&text) || CATALOG.contains(&format!("\": \"{text}\""));
    !words.is_empty() && spoken && !known
}

#[test]
fn views_take_their_words_from_the_catalog() {
    let views = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/views");
    let mut found = vec![];
    for file in std::fs::read_dir(views).unwrap() {
        let path = file.unwrap().path();
        if path.extension().is_none_or(|e| e != "rs") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap();
        let name = path.file_name().unwrap().display().to_string();
        let texts = literals(&source).into_iter().filter(|(_, t)| written(t));
        found.extend(texts.map(|(line, t)| format!("{name}:{line} {t:?}")));
    }
    assert!(
        found.is_empty(),
        "Move these into crates/zack-i18n/locales:\n{}",
        found.join("\n")
    );
}

#[test]
fn a_word_written_by_hand_is_seen() {
    for text in ["Written by hand.", "{n} written by hand", "Handwritten"] {
        assert!(written(text), "{text}");
    }
    for text in [
        "inbox.all_answered",
        "item-{id}",
        "option",
        "{a} {b}",
        "Next, previous",
    ] {
        assert!(!written(text), "{text}");
    }
}
