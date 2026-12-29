use super::*;
use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, PhysicalKeyCode, Runtime};
use std::cell::RefCell;

thread_local! {
    /// The ear of this test: what it would hear, and what it was told at the end.
    static EAR: RefCell<Option<(Tell, mpsc::Receiver<bool>)>> = const { RefCell::new(None) };
}
fn ear(_: PathBuf, end: mpsc::Receiver<bool>, tell: Tell) {
    EAR.set(Some((tell, end)));
}
fn says(h: Heard) {
    EAR.with_borrow(|e| e.as_ref().unwrap().0.send(h).unwrap());
}
/// How the microphone was closed. True: write it.
fn ended() -> Option<bool> {
    EAR.with_borrow(|e| e.as_ref().unwrap().1.try_recv().ok())
}

/// A folder that looks as if both models were in it.
struct Models(PathBuf);
impl Models {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("zack-voice-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        for m in [&model::WORDS, &model::PEOPLE] {
            let f = std::fs::File::create(m.path(&dir)).unwrap();
            f.set_len(m.size).unwrap();
        }
        Self(dir)
    }
}
impl Drop for Models {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn state(models: &Models, acts: impl IntoIterator<Item = Act>) -> State {
    let mut s = State::mock();
    s.speech.dir = Some(models.0.clone());
    s.speech.ear = ear;
    acts.into_iter().for_each(|a| s.apply(a));
    s
}
fn hear(s: &mut State) {
    s.hear_voice(&mut Tx::default());
}
fn press(place: Place) -> Act {
    Act::Voice(Voice::Press(place))
}
fn speak(s: &mut State, place: Place, words: &str) {
    s.apply(press(place));
    assert_eq!(s.speech.at(), Some(place));
    s.apply(press(place));
    assert_eq!(ended(), Some(true));
    says(Heard::Words(Ok(words.into())));
    hear(s);
    assert_eq!(s.speech.at(), None);
}
fn undo(s: &mut State) {
    let said = s.toast.as_ref();
    assert!(said.is_some_and(|t| t.act == ToastAct::Undo));
    s.apply(Act::Undo { sure: false });
}

#[test]
fn words_stand_where_the_caret_is() {
    for (text, at, want) in [
        ("", 0..0, "Two words."),
        ("One.", 4..4, "One. Two words."),
        ("One. ", 5..5, "One. Two words."),
        ("One.\n", 5..5, "One.\nTwo words."),
        ("(", 1..1, "(Two words."),
        ("Beforeafter", 6..6, "Before Two words. after"),
        ("Keep this out", 5..9, "Keep Two words. out"),
        ("End", 0..0, "Two words. End"),
        ("Grün.", 6..6, "Grün. Two words."),
    ] {
        let mut e = TextEdit::new(text);
        (e.anchor, e.focus) = (at.start, at.end);
        put_words(&mut e, "Two words.");
        assert_eq!(e.text, want);
        // The next letter goes on behind them.
        assert!(
            e.text[..e.focus].trim_end().ends_with("Two words."),
            "{text}"
        );
        assert_eq!(e.anchor, e.focus);
    }
}

/// Every place that has a microphone takes the words and gives them back.
#[test]
fn every_field_takes_words_and_z_takes_them_out() {
    let models = Models::new();
    let ask = State::mock().db.inbox[0].id.clone();
    let issue = State::mock().db.issues[0].id.clone();
    let person = State::mock().db.contacts[0].id.clone();
    let places = [
        (Place::Draft, vec![Act::New(String::new())]),
        (Place::Comment, vec![Act::Open(issue)]),
        (
            Place::Reply,
            vec![Act::Go(Screen::Inbox), Act::Item(ask.clone())],
        ),
        (
            Place::Note,
            vec![Act::Crm(crm::CrmAct::Open(RecordId::new(
                CrmKind::Contact,
                person,
            )))],
        ),
        (Place::Page, vec![Act::OpenPage("payments".into())]),
    ];
    for (place, acts) in places {
        let mut s = state(&models, acts);
        let text = |s: &State| match place {
            Place::Draft => s.draft.desc.text.clone(),
            Place::Comment => s.comment.text.clone(),
            Place::Reply => s.reply.get(&ask).map_or(String::new(), |e| e.text.clone()),
            Place::Note => s.crm.record.note.text.clone(),
            // The empty paragraph that was made for them may stay.
            Place::Page => s.wiki_text().md.trim_end().to_owned(),
        };
        let before = text(&s);
        speak(&mut s, place, "Spoken words");
        assert!(text(&s).contains("Spoken words"), "{place:?}: {}", text(&s));
        undo(&mut s);
        assert_eq!(text(&s), before, "{place:?}");
    }
}
#[test]
fn what_somebody_wrote_on_stays() {
    let models = Models::new();
    let mut s = state(&models, [Act::New(String::new())]);
    speak(&mut s, Place::Draft, "Spoken");
    s.draft.desc.insert(" and typed");
    undo(&mut s);
    assert_eq!(s.draft.desc.text, "Spoken and typed");
}
#[test]
fn a_field_that_is_gone_ends_it_and_nothing_is_lost() {
    let models = Models::new();
    let mut s = state(&models, [Act::New(String::new())]);
    s.apply(press(Place::Draft));
    s.apply(Act::CloseOverlay);
    hear(&mut s);
    assert_eq!(ended(), Some(true));
    says(Heard::Words(Ok("Spoken".into())));
    hear(&mut s);
    assert_eq!(s.draft.desc.text, "");
}
/// Words that come too late wait as a draft for one person, and take nobody's clipboard.
#[test]
fn late_words_wait_as_a_draft() {
    let models = Models::new();
    let issue = State::mock().db.issues[0].id.clone();
    let mut s = state(&models, [Act::Open(issue)]);
    s.apply(press(Place::Comment));
    s.apply(press(Place::Comment));
    s.apply(Act::Go(Screen::Projects));
    says(Heard::Words(Ok("Spoken words".into())));
    let mut tx = Tx::default();
    s.hear_voice(&mut tx);
    let copies = |tx: &Tx| tx.cold().is_some_and(|c| c.copy.is_some());
    assert!(!copies(&tx), "it took the clipboard");
    let copy = ToastAct::Copy("Spoken words".into());
    assert_eq!(s.toast.as_ref().unwrap().act, copy);
    s.run(Act::Voice(Voice::Copy("Spoken words".into())), &mut tx);
    assert!(copies(&tx));
    s.apply(Act::Resume(0));
    assert!(matches!(s.ov, Some(Overlay::NewIssue)));
    assert_eq!(s.draft.desc.text, "Spoken words");
    assert!(s.draft.private);
}

/// Whatever takes the Stop off the screen closes the microphone in the same moment.
#[test]
fn it_ends_when_the_stop_is_out_of_sight() {
    let models = Models::new();
    type Hide = fn(&mut Runtime<State>);
    let ways: [(&str, Hide); 6] = [
        ("the history", |ui| {
            ui.update(|s, tx| s.run(Act::Wiki(wiki::Do::History), tx));
        }),
        ("another screen", |ui| {
            ui.update(|s, tx| s.run(Act::Go(Screen::Inbox), tx));
        }),
        ("a dialog", |ui| {
            ui.update(|s, tx| {
                s.run(Act::Palette, tx);
                s.hear_voice(tx);
            });
        }),
        ("a minimised window", |ui| {
            ui.update(|s, _| s.voice_hidden());
        }),
        ("a hidden window", |ui| {
            ui.update(|s, tx| {
                s.window(false);
                s.hear_voice(tx);
            });
        }),
        ("the red button", |ui| {
            ui.update(|s, tx| {
                crate::platform::leave::hide(s, tx);
            });
        }),
    ];
    for (what, hide) in ways {
        let s = state(&models, [Act::OpenPage("payments".into())]);
        let mut ui = Runtime::new(s, crate::views::view, (1440.0, 900.0), Env::new(true, 1.0));
        ui.frame(0.0);
        ui.update(|s, tx| s.run(press(Place::Page), tx));
        ui.frame(0.1);
        // The page makes its fields anew when something comes from the server.
        ui.update(|s, tx| {
            s.wiki.ed.fields.clear();
            s.hear_voice(tx);
        });
        assert!(listens(&ui), "{what}");
        assert_eq!(ended(), None, "{what}: too early");
        hide(&mut ui);
        ui.frame(0.0);
        ui.frame(0.0);
        assert_eq!(ended(), Some(true), "{what}");
        assert!(!listens(&ui), "{what}");
    }
}
/// The button alone went away, and nothing else says so.
#[test]
fn a_button_that_scrolls_away_ends_it() {
    let models = Models::new();
    let mut s = state(&models, [Act::New(String::new())]);
    s.apply(press(Place::Draft));
    s.voice_seen(Place::Comment, false);
    assert_eq!(ended(), None);
    s.voice_seen(Place::Draft, false);
    assert_eq!(ended(), Some(true));
}

/// Nothing is fetched and nothing listens before somebody has read the size and said yes.
#[test]
fn the_model_comes_after_a_yes_to_its_size() {
    let mut s = State::mock();
    s.speech.dir = Some(std::env::temp_dir().join("zack-voice-none"));
    s.speech.ear = ear;
    s.apply(Act::New(String::new()));
    s.apply(press(Place::Draft));
    let Some(Overlay::Menu(m)) = &s.ov else {
        panic!("no question");
    };
    assert_eq!(m.anchor, Place::Draft.key());
    assert_eq!(m.items[0].text, "Download 528 MB once");
    assert!(matches!(m.items[0].act, Act::Voice(Voice::Fetch(false))));
    assert!(s.speech.fetching.is_none() && s.speech.at().is_none());
    // Not now: back to the issue somebody was writing.
    s.apply(Act::MenuRun(1));
    assert!(matches!(s.ov, Some(Overlay::NewIssue)));
    assert!(s.speech.fetching.is_none());
    assert_eq!(Speech::size(&s.speech.missing(true)), "636 MB");
}

fn window(models: &Models) -> Runtime<State> {
    let s = state(models, [Act::New(String::new())]);
    let mut ui = Runtime::new(s, crate::views::view, (1440.0, 900.0), Env::new(true, 1.0));
    ui.hooks.on_key_capture = Some(crate::keys::capture);
    ui.hooks.on_key_up_capture = Some(|s, _, tx| s.voice_key_up(tx));
    ui.frame(0.0);
    ui.frame(0.5);
    ui.state.draft.title.focused = false;
    ui.state.draft.desc.focused = true;
    ui
}
fn space(ui: &mut Runtime<State>, down: bool, repeat: bool) {
    let mut mods = Mods::default();
    match cfg!(target_os = "macos") {
        true => mods.alt = true,
        false => mods.ctrl = true,
    }
    let key = KeyEvent {
        key: Key::Text(" ".into()),
        mods,
    };
    if down {
        let event = PhysicalInput::Key {
            key: PhysicalKeyCode::Space,
            mods,
            pressed: true,
            repeat,
            text: None,
            consumed_mods: Mods::default(),
        };
        ui.physical_key_input(event, key, None);
    } else {
        ui.key_up(key);
    }
    ui.frame(0.0);
}
fn listens(ui: &Runtime<State>) -> bool {
    matches!(ui.state.speech.now, Now::Listening { .. })
}

#[test]
fn a_held_key_listens_until_it_comes_up() {
    let models = Models::new();
    let mut ui = window(&models);
    space(&mut ui, true, false);
    assert!(listens(&ui));
    ui.frame(1.0);
    space(&mut ui, true, true);
    assert!(listens(&ui), "a key that repeats is still the same press");
    space(&mut ui, false, false);
    assert!(!listens(&ui));
    assert_eq!(ended(), Some(true));
    assert_eq!(ui.state.draft.desc.text, "", "no space was typed");
}
#[test]
fn a_tapped_key_is_a_switch_and_esc_forgets() {
    let models = Models::new();
    let mut ui = window(&models);
    space(&mut ui, true, false);
    ui.frame(0.1);
    space(&mut ui, false, false);
    assert!(listens(&ui));
    space(&mut ui, true, false);
    assert_eq!(ended(), Some(true));
    says(Heard::Words(Ok("Spoken".into())));
    ui.update(|s, tx| {
        s.hear_voice(tx);
    });
    assert_eq!(ui.state.draft.desc.text, "Spoken");

    space(&mut ui, true, false);
    ui.key(KeyEvent {
        key: Key::Escape,
        mods: Mods::default(),
    });
    ui.frame(0.0);
    assert_eq!(ended(), Some(false));
    assert!(ui.state.speech.at().is_none());
    assert!(
        matches!(ui.state.ov, Some(Overlay::NewIssue)),
        "only the microphone closed"
    );
}
#[test]
fn a_microphone_that_may_not_listen_says_so() {
    let models = Models::new();
    for (why, word) in [
        (NoMic::Forbidden, "Allow it"),
        (NoMic::Missing, "No microphone"),
    ] {
        let mut s = state(&models, [Act::New(String::new())]);
        s.apply(press(Place::Draft));
        says(Heard::NoMic(why));
        hear(&mut s);
        assert!(s.toast.as_ref().unwrap().text.contains(word));
        assert!(s.speech.at().is_none());
    }
}
