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
    json!({"to": U1, "name": "Lena", "you": false, "server": {"version": "1.1.0", "commit": "cc91b863b"},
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
    assert_eq!(json!(input.to), json!(U1));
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

/// An answer that never came, and then the dialog is closed and opened again. The server has seen more
/// operations since, and somebody else may even look after it. The same words are still the same report,
/// shown as it went.
#[test]
fn an_uncertain_report_goes_again_as_it_was() {
    let (url, fake) = serve();
    fake.lock().unwrap().feedback = Some(info());
    let device = Device::new(&url);
    let mut ui = window(&device);
    wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
    write(&mut ui, TEXT);
    wait(&mut ui, "who gets it", |s| s.feedback.info.is_some());
    let details = ui.state.feedback.details().unwrap();
    fake.lock().unwrap().no_report = Some((503, "unavailable", "Later"));
    let press = |ui: &mut Window| ui.update(|s, tx| s.run(Do::Send.into(), tx));
    press(&mut ui);
    wait(&mut ui, "no answer", |s| s.feedback.failed.is_some());

    let mut later = info();
    later["name"] = json!("Olga");
    later["recent"][0]["at"] = json!("2026-12-30T13:00:00Z");
    fake.lock().unwrap().feedback = Some(later);
    ui.update(|s, tx| s.run(Act::CloseOverlay, tx));
    assert!(ui.state.ov.is_none());
    ui.update(|s, tx| s.run(Do::Open.into(), tx));
    let olga = |s: &State| s.feedback.info.as_ref().is_some_and(|i| i.name == "Olga");
    wait(&mut ui, "the news of the server", olga);
    assert_eq!(ui.state.feedback.details().unwrap(), details);
    assert!(words(&mut ui).iter().any(|w| w.contains("Goes to Lena")));

    // Other words are another report, with what is true now. The old ones are the old one again.
    let retype = |ui: &mut Window, text: &str| {
        ui.update(|s, _| s.feedback.text = rune::TextEdit::new(text));
    };
    retype(&mut ui, "Another one");
    assert!(ui.state.feedback.details().unwrap().contains("13:00:00"));
    assert!(words(&mut ui).iter().any(|w| w.contains("Goes to Olga")));
    retype(&mut ui, TEXT);
    fake.lock().unwrap().no_report = None;
    press(&mut ui);
    wait(&mut ui, "it is sent", |s| s.ov.is_none());
    let sent = sends(&fake);
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0], sent[1]);
}

/// The server took nothing and says why, each time in words that say what to do.
#[test]
fn a_refusal_is_said_in_the_words_of_the_server() {
    for (locale, status, code, why, said) in [
        (
            0,
            429,
            "rate_limited",
            "One person and their agents can send 20 reports a day. Try again in 5 h.",
            "One person and their agents can send 20 reports a day. Try again in 5 h.",
        ),
        (
            1,
            429,
            "rate_limited",
            "One person and their agents can send 20 reports a day. Try again in 5 h.",
            "Eine Person und ihre Agenten können 20 Meldungen am Tag senden. Versuch es in 5 Std. nochmal.",
        ),
        (
            1,
            400,
            "invalid_input",
            "The text has the name \"Dr. Mia Moe\" in it. Leave it out and send again.",
            "Im Text steht der Name „Dr. Mia Moe“. Lass ihn weg und sende nochmal.",
        ),
        (
            1,
            400,
            "invalid_input",
            zack_proto::feedback::TOO_LONG,
            "Der Text ist zu lang. 2.000 Zeichen passen hinein.",
        ),
    ] {
        speak(locale);
        let (url, fake) = serve();
        fake.lock().unwrap().feedback = Some(info());
        fake.lock().unwrap().no_report = Some((status, code, why));
        let device = Device::new(&url);
        let mut ui = window(&device);
        wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
        write(&mut ui, TEXT);
        wait(&mut ui, "who gets it", |s| s.feedback.info.is_some());
        ui.update(|s, tx| s.run(Do::Send.into(), tx));
        wait(&mut ui, "a refusal", |s| s.feedback.failed.is_some());
        let shown = words(&mut ui);
        assert!(shown.iter().any(|w| w == said), "{shown:?}");
        assert_eq!(ui.state.feedback.text.text, TEXT);
    }
}

/// Somebody else looks after the server since the dialog opened. It shows them, and only then it goes.
#[test]
fn a_report_for_somebody_else_by_now_is_shown_once_more() {
    let (url, fake) = serve();
    fake.lock().unwrap().feedback = Some(info());
    let device = Device::new(&url);
    let mut ui = window(&device);
    wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
    write(&mut ui, TEXT);
    wait(&mut ui, "who gets it", |s| s.feedback.info.is_some());
    let mut new = info();
    (new["to"], new["name"]) = (json!(A1), json!("Olga"));
    {
        let mut f = fake.lock().unwrap();
        f.feedback = Some(new);
        let why = "Reports go to Olga now. Look at it again and send it.";
        f.no_report = Some((409, "target_mismatch", why));
    }
    let press = |ui: &mut Window| ui.update(|s, tx| s.run(Do::Send.into(), tx));
    press(&mut ui);
    let olga = |s: &State| s.feedback.info.as_ref().is_some_and(|i| i.name == "Olga");
    wait(&mut ui, "the new one", olga);
    let toast = ui.state.toast.as_ref().map(|t| t.text.clone());
    assert!(toast.unwrap().starts_with("Reports go to Olga now."));
    assert!(words(&mut ui).iter().any(|w| w.contains("Goes to Olga")));
    assert!(matches!(ui.state.ov, Some(Overlay::Feedback)));
    fake.lock().unwrap().no_report = None;
    press(&mut ui);
    wait(&mut ui, "it is sent", |s| s.ov.is_none());
    let sent = sends(&fake);
    assert_eq!(sent.len(), 2);
    assert_eq!(
        (&sent[0].1["to"], &sent[1].1["to"]),
        (&json!(U1), &json!(A1))
    );
    assert_ne!(sent[0].0, sent[1].0);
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
        let id = reports(d).remove(0);
        d.tell(News::Feedback(Told::Sent(id, Ok(()))));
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

/// The IDs of the reports that left since the last look.
fn reports(d: &mut Desk) -> Vec<Id> {
    let all = std::iter::from_fn(|| d.cmds.try_recv().ok());
    let sent = all.filter_map(|c| match c {
        Cmd::Feedback(Some(tried)) => Some(tried.input.id),
        _ => None,
    });
    sent.collect()
}
/// The dialog closes while a report is on its way, and its success comes late. Exactly that report goes
/// from the drafts. What was written since then stays, in the dialog and closed.
#[test]
fn a_late_success_takes_only_its_own_report() {
    let shown = |d: &Desk| d.ui.state.feedback.text.text.clone();
    let act = |d: &mut Desk, act: Act| d.ui.update(|s, tx| s.run(act, tx));
    let look = |d: &mut Desk| {
        let info = serde_json::from_value(info()).unwrap();
        d.ui.state.feedback_told(Told::Info(Ok(Box::new(info))));
    };
    let retype = |d: &mut Desk, text: &str| {
        d.ui.state.feedback.text = rune::TextEdit::new(text);
    };
    let sent = |d: &mut Desk, text: &str| {
        act(d, Do::Open.into());
        look(d);
        retype(d, text);
        act(d, Do::Send.into());
        reports(d).remove(0)
    };
    // Closed and unchanged: it is gone, and the dialog opens empty.
    let mut d = Desk::new("i2");
    let id = sent(&mut d, "One");
    d.ui.state.apply(Act::CloseOverlay);
    d.ui.state.feedback_told(Told::Sent(id, Ok(())));
    act(&mut d, Do::Open.into());
    assert_eq!(shown(&d), "");

    // Opened again and changed, with the dialog open or closed.
    for closed in [false, true] {
        let mut d = Desk::new("i2");
        let id = sent(&mut d, "One");
        d.ui.state.apply(Act::CloseOverlay);
        act(&mut d, Do::Open.into());
        look(&mut d);
        assert_eq!(shown(&d), "One");
        retype(&mut d, "One and a new thought");
        if closed {
            d.ui.state.apply(Act::CloseOverlay);
        }
        d.ui.state.feedback_told(Told::Sent(id, Ok(())));
        assert_eq!(d.ui.state.ov.is_none(), closed);
        if closed {
            act(&mut d, Do::Open.into());
            look(&mut d);
        }
        assert_eq!(shown(&d), "One and a new thought");
        // It is a report of its own.
        act(&mut d, Do::Send.into());
        assert_ne!(reports(&mut d), [id]);
    }

    // Another address goes out as the same words. It is an edit all the same, and pressing Send once
    // more is still the same report.
    for closed in [false, true] {
        let mut d = Desk::new("i2");
        let id = sent(&mut d, "Ask mira@example.com");
        let new = "Ask noor@example.com";
        retype(&mut d, new);
        if closed {
            d.ui.state.apply(Act::CloseOverlay);
        }
        d.ui.state.feedback_told(Told::Sent(id, Ok(())));
        assert_eq!(d.ui.state.ov.is_none(), closed);
        if closed {
            act(&mut d, Do::Open.into());
            look(&mut d);
        }
        assert_eq!(shown(&d), new);
        act(&mut d, Do::Send.into());
        assert_eq!(reports(&mut d), [id]);
        d.ui.state.feedback_told(Told::Sent(id, Ok(())));
        assert!(d.ui.state.ov.is_none());
        act(&mut d, Do::Open.into());
        assert_eq!(shown(&d), "");
    }

    // Another report is in the dialog by then, on its way or not.
    let mut d = Desk::new("i2");
    let one = sent(&mut d, "One");
    retype(&mut d, "Two");
    d.ui.state
        .feedback_told(Told::Sent(one, Err(No::Said("No.".into()))));
    act(&mut d, Do::Send.into());
    let two = reports(&mut d).remove(0);
    d.ui.state.feedback_told(Told::Sent(one, Ok(())));
    assert_eq!(shown(&d), "Two");
    assert!(d.ui.state.feedback.sending);
    d.ui.state.feedback_told(Told::Sent(two, Ok(())));
    assert!(d.ui.state.ov.is_none());
}
/// Nothing is cut without a word, and nothing goes that does not fit.
#[test]
fn a_text_that_is_too_long_is_not_sent() {
    let mut d = Desk::new("i2");
    d.ui.update(|s, tx| s.run(Do::Open.into(), tx));
    let info = serde_json::from_value(info()).unwrap();
    d.ui.state.feedback_told(Told::Info(Ok(Box::new(info))));
    let link = format!("https://{}", "a".repeat(2000));
    for text in [
        "ä".repeat(2001),
        "a@b ".repeat(400),
        "a".repeat(100_000),
        link,
    ] {
        d.ui.state.toast = None;
        d.ui.state.feedback.text = rune::TextEdit::new(&text);
        d.ui.update(|s, tx| s.run(Do::Send.into(), tx));
        assert_eq!(d.toast(), zack_proto::feedback::TOO_LONG);
        assert!(reports(&mut d).is_empty());
        assert_eq!(d.ui.state.feedback.text.text, text);
    }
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
