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

#[test]
fn numbers_agree_with_the_reference_library() {
    let Some(dir) = dir() else { return };
    let file = dir.join("tokenizer.json");
    let ours = Pieces::parse(&std::fs::read(&file).unwrap()).unwrap();
    let theirs = tokenizers::from_file(&file).unwrap();
    let pages = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../zack-server/tests/search/pages"
    );
    let mut texts: Vec<String> = [
        "Wie viel Vorlauf braucht der Urlaubsantrag in Bremen?",
        "Bremen Urlaubsantrag\nBremen — Urlaubsanträge brauchen 8 Tage Vorlauf.",
        "Donaudampfschifffahrtsgesellschaftskapitän",
        "naïve café, 日本語のテキスト, Ünïcödé, 🦀🇩🇪 👩‍👩‍👧, \u{1F9FF}\u{10FFFF}",
        "SELECT * FROM pages WHERE id='x'; // 0x1F && a||b",
        "a",
        "",
        "https://example.test/a/b?c=d#e 1.500,00 € — „Zitat“",
    ]
    .map(String::from)
    .into();
    texts.push("ab".repeat(700));
    for page in std::fs::read_dir(pages).unwrap() {
        let text = std::fs::read_to_string(page.unwrap().path()).unwrap();
        texts.extend(text.lines().map(str::trim).map(String::from));
    }
    assert!(texts.len() > 200);
    for text in texts {
        let options = tokenizers::EncodeOptions::default();
        let wanted = theirs.encode(text.as_str(), &options).wait().unwrap();
        let wanted: Vec<i32> = wanted[0].ids().iter().map(|n| *n as i32).collect();
        assert_eq!(ours.ids(&text), wanted, "{text:?}");
    }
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
