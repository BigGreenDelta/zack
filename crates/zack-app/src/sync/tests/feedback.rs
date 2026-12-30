//! A word about Zack on its way out of the app, its answer on the way back, and what the person sees
//! of both.
use super::shown::Desk;
use super::*;
use crate::state::feedback::{Do, No, Told};
use crate::state::{Act, Overlay};
use zack_proto::{ErrorCode, FeedbackKind, FeedbackSendInput};

const TEXT: &str = "The board jumps. Ask mira@example.com";
const OUT: &str = "The board jumps. Ask [address]";

fn info() -> Value {
    json!({"to": "Lena", "you": false, "server": {"version": "1.1.0", "commit": "cc91b863b"},
        "recent": [{"op": "issue.update", "outcome": "stale_revision", "at": "2026-12-30T12:03:11Z"}]})
}
fn write(ui: &mut Window, text: &str) {
    ui.update(|s, tx| {
        s.run(Do::Open.into(), tx);
        s.feedback.text = rune::TextEdit::new(text);
    });
}
fn sends(f: &Mutex<Fake>) -> Vec<(String, Value)> {
    let f = f.lock().unwrap();
    let all = f
        .seen
        .iter()
        .filter(|s| s.line.ends_with("/op/feedback.send"));
    all.map(|s| (s.head["idempotency-key"].clone(), s.body.clone()))
        .collect()
}

/// What arrives is what was on screen: the text without the address, and the same lines.
#[test]
fn a_report_arrives_as_it_was_shown() {
    let (url, fake) = serve();
    fake.lock().unwrap().feedback = Some(info());
    let device = Device::new(&url);
    let mut ui = window(&device);
    wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
    write(&mut ui, TEXT);
    wait(&mut ui, "who gets it", |s| s.feedback.info.is_some());
    let shown = words(&mut ui);
    let has = |text: &str| shown.iter().any(|w| w.contains(text));
    assert!(has(OUT) && has("Goes to Lena"), "{shown:?}");
    assert!(has("2026-12-30 12:03:11 UTC  issue.update  stale_revision"));
    let details = ui.state.feedback.details().unwrap();
    assert!(details.lines().all(has), "{details}");
    ui.update(|s, tx| s.run(Do::Send.into(), tx));
    wait(&mut ui, "it is sent", |s| s.ov.is_none());
    assert!(ui.state.feedback.text.text.is_empty());
    let sent = sends(&fake);
    assert_eq!(sent.len(), 1);
    let input: FeedbackSendInput = serde_json::from_value(sent[0].1.clone()).unwrap();
    assert!((&*input.text, input.agreed) == (OUT, true));
    let server = ui_server();
    let arrives = zack_proto::feedback::details(input.about.as_ref(), &server, vec![]);
    assert_eq!(arrives, details);
}
fn ui_server() -> zack_proto::FeedbackServer {
    serde_json::from_value(info()["server"].clone()).unwrap()
}

/// The answer to a report got lost. The next try has the same key and the same ID, so the server has
/// one report. Other words are another one.
#[test]
fn a_second_try_is_the_same_report() {
    let (url, fake) = serve();
    fake.lock().unwrap().feedback = Some(info());
    let device = Device::new(&url);
    let mut ui = window(&device);
    wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
    let code = ErrorCode::InvalidInput;
    let why = serde_json::to_value(code).unwrap();
    let refused = |f: &Mutex<Fake>, on: bool| {
        let code: &'static str = String::leak(why.as_str().unwrap().into());
        let one = ("old-token".into(), "/op/feedback.send", 400, code);
        f.lock().unwrap().denied = if on { vec![one] } else { vec![] };
    };
    write(&mut ui, "One");
    wait(&mut ui, "who gets it", |s| s.feedback.info.is_some());
    let press = |ui: &mut Window| ui.update(|s, tx| s.run(Do::Send.into(), tx));
    refused(&fake, true);
    press(&mut ui);
    wait(&mut ui, "a refusal", |s| s.feedback.failed.is_some());
    assert!(matches!(ui.state.ov, Some(Overlay::Feedback)));
    assert_eq!(ui.state.feedback.text.text, "One");
    press(&mut ui);
    wait(&mut ui, "a refusal", |s| s.feedback.failed.is_some());
    ui.state.feedback.text = rune::TextEdit::new("Two");
    refused(&fake, false);
    press(&mut ui);
    wait(&mut ui, "it is sent", |s| s.ov.is_none());
    let sent = sends(&fake);
    assert_eq!(sent.len(), 3);
    assert_eq!(sent[0], sent[1]);
    assert!(sent[1].0 != sent[2].0 && sent[1].1["id"] != sent[2].1["id"]);
}

/// The person hears it before they press anything, in both languages, and nothing is sent.
#[test]
fn an_older_server_is_named_and_gets_nothing() {
    for (locale, said) in [
        (0, "This server is older than the app"),
        (1, "Dieser Server ist älter"),
    ] {
        speak(locale);
        let (url, fake) = serve();
        let device = Device::new(&url);
        let mut ui = window(&device);
        wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
        write(&mut ui, TEXT);
        wait(&mut ui, "an answer", |s| {
            s.feedback.failed == Some(No::Older)
        });
        let shown = words(&mut ui);
        assert!(shown.iter().any(|w| w.starts_with(said)), "{shown:?}");
        assert!(ui.find("send").is_none());
        ui.update(|s, tx| s.run(Do::Send.into(), tx));
        round_now(&mut ui);
        std::thread::sleep(Wait::from_millis(100));
        assert_eq!(sends(&fake), []);
    }
}

fn card(kind: &str, question: &str, detail: &str) -> Ask {
    let mut r = rows().into_iter().find(|r| r.id == Q1).unwrap();
    r.data["body"] = json!({"type": "ask", "question": question, "detail": detail, "notice": true,
        "feedback": kind});
    r.data["issue"] = Value::Null;
    asks(r).remove(0)
}

#[test]
fn a_report_and_its_answer_are_cards_of_their_own() {
    for (locale, wrote) in [
        (0, "You wrote:\nIt jumps."),
        (1, "Du hast geschrieben:\nIt jumps."),
    ] {
        speak(locale);
        let a = card("bug", "It jumps.\nEach time.", "App 1.1.0");
        assert_eq!(a.kind, AskKind::Report(FeedbackKind::Bug));
        assert_eq!((&*a.q, &*a.cx), ("It jumps.", "Each time.\n\nApp 1.1.0"));
        assert!(a.kind.tells() && !a.kind.mute() && !a.blocks());
        let a = card("answer", "Fixed.", "It jumps.");
        assert_eq!((a.kind, &*a.cx), (AskKind::Reported, wrote));
        assert!(a.kind.tells() && a.kind.mute() && !a.blocks());
    }
    // A kind that this app does not know yet.
    let a = card("praise", "Good.", "");
    assert_eq!(a.kind, AskKind::Report(FeedbackKind::Other));
}

/// A card says who else waits behind it. Whoever sent a report waits for nothing.
#[test]
fn nobody_waits_behind_a_report() {
    const OTHER: &str = "00000000-0000-4000-8000-000000000077";
    speak(0);
    let behind = |notice: bool| {
        let question = rows().into_iter().find(|r| r.id == Q1).unwrap();
        let mut more = question.clone();
        more.id = OTHER.into();
        more.data["id"] = json!(OTHER);
        more.data["from"] = json!(U1);
        more.data["to"] = json!(A1);
        more.data["body"] = json!({"type": "ask", "question": "It jumps.", "notice": notice});
        let all = asks_among(vec![question, more]);
        all.iter().find(|a| a.id == Q1).unwrap().cx.clone()
    };
    assert!(behind(false).contains("leo waits for codex-hetzner."));
    assert!(!behind(true).contains("waits for"), "{}", behind(true));
}

/// R and the keyboard answer a report. Its sender hears of it, and the card goes.
#[test]
fn a_report_is_answered_from_the_keyboard() {
    let mut d = Desk::new("i2");
    d.sync(|d| {
        let a = &mut d.inbox[0];
        a.kind = AskKind::Report(FeedbackKind::Idea);
        (a.q, a.issue) = ("Show the week.".into(), String::new());
        a.opts.clear();
    });
    d.wait(1.0);
    // There is nothing to choose.
    d.keys("1");
    d.enter();
    assert_eq!(d.sent(), []);
    d.keys("rnext week");
    d.enter();
    let answered = d.answered("i2");
    assert_eq!(
        answered["reply"],
        json!({"type": "answer", "text": "next week"})
    );
    assert!(d.toast().starts_with("Answered."), "said “{}”", d.toast());
}

/// Whoever sent it is done writing. The next key counts again, and what they wrote after that stays.
#[test]
fn the_next_key_counts_after_sending() {
    let open = |text: &str| {
        let mut d = Desk::new("i2");
        d.ui.update(|s, tx| s.run(Do::Open.into(), tx));
        let info = serde_json::from_value(info()).unwrap();
        d.tell(News::Feedback(Told::Info(Ok(Box::new(info)))));
        d.ui.update(|s, tx| {
            s.poll(tx.clock(), tx);
        });
        d.wait(0.5);
        d.keys(text);
        d.enter();
        assert!(d.ui.state.feedback.sending);
        d
    };
    let arrived = |d: &mut Desk| {
        d.tell(News::Feedback(Told::Sent(Ok(()))));
        d.ui.update(|s, tx| {
            s.poll(tx.clock(), tx);
        });
        d.next(1.0 / 60.0);
        assert_eq!(d.toast(), "Sent. The answer comes to your Inbox.");
    };
    let mut d = open("It jumps");
    arrived(&mut d);
    assert!(d.ui.state.ov.is_none());
    d.keys("c");
    let new = matches!(d.ui.state.ov, Some(Overlay::NewIssue));
    assert!(new, "said “{}”", d.toast());

    let mut d = open("It jumps");
    d.keys(" and more");
    arrived(&mut d);
    assert!(matches!(d.ui.state.ov, Some(Overlay::Feedback)));
    let sheet = &d.ui.state.feedback;
    assert_eq!(
        (&*sheet.text.text, sheet.sending),
        ("It jumps and more", false)
    );
}

/// The answer is read and put away, for good and without a word to anybody.
#[test]
fn an_answer_is_put_away_once() {
    let mut d = Desk::new("i2");
    d.sync(|d| {
        let a = &mut d.inbox[0];
        (a.kind, a.q) = (AskKind::Reported, "Fixed.".into());
        a.issue.clear();
        a.opts.clear();
    });
    d.wait(1.0);
    d.keys("1r");
    assert_eq!(d.sent(), []);
    d.keys("e");
    let sent = d.sent();
    assert_eq!(sent.len(), 1, "said “{}”", d.toast());
    assert_eq!(sent[0].0, "request.stop");
    assert!(d.ui.state.ask("i2").is_none());
}

/// The dialog closes without losing a word, and what the server says later does not open it again.
#[test]
fn a_closed_report_waits_with_its_words() {
    let mut d = Desk::new("i2");
    d.ui.update(|s, tx| {
        s.run(Do::Open.into(), tx);
        s.feedback.text = rune::TextEdit::new("Half a tho");
        s.run(Do::Kind(FeedbackKind::Idea).into(), tx);
        s.run(Do::Send.into(), tx);
    });
    // Nothing leaves before the person could read what goes along.
    assert!(d.toast().contains("not on screen yet"), "{}", d.toast());
    d.ui.state.apply(Act::CloseOverlay);
    d.ui.state
        .feedback_told(Told::Info(Err(No::Said("No.".into()))));
    assert!(d.ui.state.ov.is_none());
    d.ui.state.apply(Do::Open.into());
    let f = &d.ui.state.feedback;
    assert_eq!((&*f.text.text, f.kind), ("Half a tho", FeedbackKind::Idea));
}
