use super::*;

fn words(text: &str) -> Vec<Word> {
    let one = |(n, w): (usize, &str)| Word {
        from: n as i64 * 1000,
        to: n as i64 * 1000 + 800,
        text: w.into(),
    };
    text.split(' ').enumerate().map(one).collect()
}
fn by(id: i32, from: i64, to: i64) -> SpeakerSegment {
    SpeakerSegment {
        t0_ms: from,
        t1_ms: to,
        speaker_id: id,
        p: 1.0,
    }
}
fn said(turns: &[Turn]) -> Vec<(Option<u32>, u32, &str)> {
    turns.iter().map(|t| (t.who, t.at, &*t.words)).collect()
}

#[test]
fn words_go_to_whoever_speaks_while_they_are_said() {
    let who = [by(3, 0, 1900), by(0, 2100, 3700), by(3, 4000, 9000)];
    let got = turns(&words("Good morning. Hello there. Let us start"), &who);
    let want = [
        (Some(1), 0, "Good morning."),
        (Some(2), 2, "Hello there."),
        (Some(1), 4, "Let us start"),
    ];
    assert_eq!(said(&got), want);
}
#[test]
fn a_word_at_the_edge_does_not_break_a_sentence() {
    let who = [
        by(0, 0, 1900),
        by(1, 1900, 2900),
        by(0, 2900, 9000),
        by(1, 9000, 9900),
    ];
    let got = turns(&words("We take the blue one then. So be it. Yes."), &who);
    let want = [
        (Some(1), 0, "We take the blue one then. So be it."),
        (Some(2), 9, "Yes."),
    ];
    assert_eq!(said(&got), want);
}
#[test]
fn a_gap_belongs_to_the_nearest_and_one_voice_has_no_name() {
    let got = turns(&words("One two three"), &[by(0, 0, 500)]);
    assert_eq!(said(&got), [(None, 0, "One two three")]);
    let got = turns(&words("One two three"), &[]);
    assert_eq!(said(&got), [(None, 0, "One two three")]);
    assert!(turns(&[], &[by(0, 0, 500)]).is_empty());
}
#[test]
fn a_long_talk_gets_a_new_time_after_a_sentence() {
    let long = format!("{}end. Next", "word ".repeat(70));
    let got = turns(&words(&long), &[]);
    assert_eq!(got.len(), 2);
    assert_eq!((got[1].at, &*got[1].words), (71, "Next"));
}
#[test]
fn a_recording_is_cut_where_it_is_quiet() {
    let mut wave = vec![9_000; RATE * 130];
    wave[RATE * 47..RATE * 48].fill(0);
    let got = cuts(&wave);
    assert_eq!(got.first().map(|r| r.start), Some(0));
    assert!((RATE * 47..RATE * 48).contains(&got[0].end), "{got:?}");
    assert!(got.windows(2).all(|w| w[0].end == w[1].start));
    assert_eq!(got.last().map(|r| r.end), Some(wave.len()));
    assert!(got.iter().all(|r| r.len() <= RATE * 61));
    assert!(cuts(&[]).is_empty());
    assert!(silent(&[3; 5000]) && !silent(&wave));
}
/// Needs the models: `ZACK_SPEECH_DIR=… ZACK_SPEECH_FILE=… cargo test -p zack-speech -- --ignored --nocapture`
#[test]
#[ignore = "needs 640 MB of models"]
fn a_real_recording() {
    let of = |k: &str| std::path::PathBuf::from(std::env::var_os(k).unwrap());
    let (dir, file) = (of("ZACK_SPEECH_DIR"), of("ZACK_SPEECH_FILE"));
    let start = std::time::Instant::now();
    let wave = crate::audio::read(&file, &Stop::new(), &|_| {}).unwrap();
    println!(
        "{} s of sound, read in {:?}",
        wave.len() / RATE,
        start.elapsed()
    );
    let start = std::time::Instant::now();
    let mut e = Engine::open(&dir).unwrap();
    println!("loaded in {:?}", start.elapsed());
    let start = std::time::Instant::now();
    let turns = e
        .write_down(&wave, &dir, &Stop::new(), &|x| print!("{x:.2} "))
        .unwrap();
    println!("\nwritten in {:?}", start.elapsed());
    for t in turns {
        println!("{:?} {} {}", t.who, t.at, t.words);
    }
    let start = std::time::Instant::now();
    let part = &wave[..wave.len().min(RATE * 12)];
    println!("{:?} in {:?}", e.words(part, &Stop::new()), start.elapsed());
}
