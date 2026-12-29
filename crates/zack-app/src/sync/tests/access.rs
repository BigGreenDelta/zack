//! The page Access: what it asks the server for, and what a press there does.
use super::*;
use crate::state::AccessTab;

fn asked(fake: &Mutex<Fake>, line: &str) -> usize {
    let f = fake.lock().unwrap();
    f.seen.iter().filter(|s| s.line == line).count()
}
const LIST: &str = "GET /api/v1/access";
const END: &str = "POST /api/v1/access/end";

/// A press is over when the server says so. Until then the way stays, and a refusal stands in its row.
#[test]
fn a_way_stays_until_the_server_has_ended_it() {
    let (origin, fake) = serve();
    let me = U1.parse::<Id>().unwrap().as_u128();
    {
        let mut f = fake.lock().unwrap();
        f.who.insert("old-token".into(), [1, me, 3]);
        f.access = Some(crate::demo::access());
    }
    let device = Device::new(&origin);
    device.sign_in_as(&origin, "old-token", [1, me, 3]);
    let mut ui = window(&device);
    wait(&mut ui, "the workspace", |s| !s.db.issues.is_empty());
    assert_eq!(asked(&fake, LIST), 0, "nobody looks at it");
    let run = |ui: &mut Window, act: Act| ui.update(|s, tx| s.run(act, tx));
    run(&mut ui, Act::AccessTab(AccessTab::List));
    wait(&mut ui, "the list", |s| !s.things().is_empty());
    assert!(words(&mut ui).iter().any(|w| w == "Railway"));

    let ways = |s: &State| {
        let service = s.things().iter().find(|t| t.name == "Railway").unwrap();
        let ends = service.ways.iter().map(|way| End {
            kind: service.kind,
            thing: service.id,
            way: Some(way.id),
        });
        ends.collect::<Vec<End>>()
    };
    let before = ways(&ui.state);
    run(&mut ui, Act::End(before[0]));
    assert_eq!(ways(&ui.state), before, "nobody said yet that it is over");
    assert_eq!(ui.state.ending, before[..1]);
    wait(&mut ui, "the end", |s| s.ending.is_empty());
    assert_eq!(ways(&ui.state), before[1..]);
    let sent = |n: usize| {
        let f = fake.lock().unwrap();
        let mut ends = f.seen.iter().filter(|s| s.line == END);
        ends.nth(n).unwrap().body.clone()
    };
    assert_eq!(sent(0), json!(before[0]));

    // The guard against a double click, which counts in the time of the window.
    ui.update(|s, tx| {
        s.poll(1.0, tx);
    });
    let denied = ("old-token".into(), "/access/end", 409, "conflict");
    fake.lock().unwrap().denied.push(denied);
    run(&mut ui, Act::End(before[1]));
    wait(&mut ui, "the refusal", |s| s.still_open == before[1..]);
    assert_eq!(ways(&ui.state), before[1..]);
    let shown = words(&mut ui);
    assert!(shown.iter().any(|w| w == "That did not work. Still open"));

    // Without an answer the list is old, and says so. It is not empty.
    let away = || ("old-token".into(), LIST, 503, "unavailable");
    fake.lock().unwrap().denied = vec![away()];
    ui.update(|s, _| s.live.as_mut().unwrap().access(true));
    wait(&mut ui, "a list that failed", |s| s.access_old);
    assert_eq!(ways(&ui.state), before[1..]);
    let shown = words(&mut ui);
    assert!(
        shown
            .iter()
            .any(|w| w.contains("could not be loaded again"))
    );
    fake.lock().unwrap().denied.clear();
    ui.update(|s, _| s.live.as_mut().unwrap().access(true));
    wait(&mut ui, "the list again", |s| !s.access_old);

    // It is over, but neither the answer nor the list arrives. The row says neither the one nor the other.
    let says = |ui: &mut Window, text: &str| words(ui).iter().any(|w| w == text);
    let (unsure, open) = ("Not confirmed yet", "That did not work. Still open");
    let mut at = 1.0;
    let mut end = |ui: &mut Window, end: End| {
        at += 1.0;
        ui.update(|s, tx| {
            s.poll(at, tx);
            s.run(Act::End(end), tx);
        });
    };
    {
        let mut f = fake.lock().unwrap();
        (f.ended_unheard, f.denied) = (true, vec![away()]);
    }
    end(&mut ui, before[1]);
    wait(&mut ui, "no answer", |s| {
        s.access_old && s.unconfirmed_ends == before[1..]
    });
    assert!(ui.state.ending.is_empty() && ui.state.still_open.is_empty());
    assert_eq!(ways(&ui.state), before[1..]);
    assert!(says(&mut ui, unsure) && !says(&mut ui, open));
    fake.lock().unwrap().denied.clear();
    ui.update(|s, _| s.live.as_mut().unwrap().access(true));
    wait(&mut ui, "the truth", |s| s.unconfirmed_ends.is_empty());
    assert!(ways(&ui.state).is_empty() && ui.state.still_open.is_empty());
    assert!(!says(&mut ui, unsure) && !says(&mut ui, open));

    // One that never got there is still open, as the next list says.
    let github = ui.state.things().iter().find(|t| t.name == "GitHub");
    let github = github.map(|t| End {
        kind: t.kind,
        thing: t.id,
        way: Some(t.ways[0].id),
    });
    let github = github.unwrap();
    {
        let mut f = fake.lock().unwrap();
        f.ended_unheard = false;
        let gate = ("old-token".into(), "/access/end", 503, "unavailable");
        f.denied = vec![gate];
    }
    end(&mut ui, github);
    wait(&mut ui, "the list that knows it", |s| {
        s.still_open == [github]
    });
    assert!(says(&mut ui, open) && !says(&mut ui, unsure));
}
