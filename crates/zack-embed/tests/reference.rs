//! Runs with the real files when `ZACK_SEARCH_MODEL_DIR` names them, as in CI.
use std::path::PathBuf;
use zack_embed::{Embedder, Pieces};
use zack_memory::meaning::Model;

fn dir() -> Option<PathBuf> {
    let dir = std::env::var_os("ZACK_SEARCH_MODEL_DIR").map(PathBuf::from);
    if dir.is_none() {
        // CI sets it, so a check can never be skipped there unnoticed.
        assert!(
            std::env::var_os("ZACK_SEARCH_MODEL_REQUIRED").is_none(),
            "the model files are missing"
        );
        eprintln!("skipped, ZACK_SEARCH_MODEL_DIR is not set");
    }
    dir
}

/// Made with the library the model was published for (tokenizers 0.23.3): German,
/// English, other scripts, emoji, code, a word of 1400 letters and every line of the pages
/// the search is tested on.
const REFERENCE: &str = include_str!("reference.json");

#[test]
fn numbers_agree_with_the_reference_library() {
    let Some(dir) = dir() else { return };
    let ours = Pieces::parse(&std::fs::read(dir.join("tokenizer.json")).unwrap()).unwrap();
    let reference: Vec<(String, Vec<i32>)> = serde_json::from_str(REFERENCE).unwrap();
    assert!(reference.len() > 140);
    for (text, wanted) in reference {
        assert_eq!(ours.ids(&text), wanted, "{text:?}");
    }
    // Blanks carry no meaning, wherever they come from.
    assert_eq!(ours.ids(" a\u{a0}  b \n\n c"), ours.ids("a b\nc"));
}

#[test]
fn meaning_beats_wording_across_languages() {
    let Some(dir) = dir() else { return };
    let model = Embedder::load(&dir, 1).unwrap_or_else(|e| panic!("{e}"));
    let unit = |text: &str| {
        let v = model.embed(text).unwrap();
        let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
        v.into_iter().map(|x| x / norm).collect::<Vec<_>>()
    };
    let close = |a: &str, b: &str| -> f32 { unit(a).iter().zip(unit(b)).map(|(a, b)| a * b).sum() };
    let question = "How many days can staff work remotely per month?";
    let right = close(question, "Homeoffice ist an 8 Tagen pro Monat möglich.");
    let wrong = close(question, "Die Datensicherung startet um 18 Uhr.");
    assert!(right > wrong + 0.2, "{right} {wrong}");
    // The same text gives the same vector, on any threads.
    assert_eq!(unit(question), unit(question));
    let beside = model.beside(2).embed(question).unwrap();
    let one = model.embed(question).unwrap();
    assert!(beside.iter().zip(&one).all(|(a, b)| (a - b).abs() < 1e-3));
}
