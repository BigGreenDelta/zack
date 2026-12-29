//! The page Access: what it asks the server for, and what a press there does.
use super::*;
use crate::state::AccessTab;

fn asked(fake: &Mutex<Fake>, line: &str) -> usize {
    let f = fake.lock().unwrap();
    f.seen.iter().filter(|s| s.line == line).count()
}
const LIST: &str = "GET /api/v1/access";
const END: &str = "POST /api/v1/access/end";

#[test]
fn a_press_ends_a_way_on_the_server_and_a_refusal_brings_it_back() {
    let (origin, fake) = serve();
    {
        let mut f = fake.lock().unwrap();
        f.who.insert(
            "old-token".into(),
            [1, U1.parse::<Id>().unwrap().as_u128(), 3],
        );
        f.access = Some(crate::demo::access());
    }
    let device = Device::new(&origin);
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
    assert_eq!(ways(&ui.state), before[1..], "gone at once");
    wait(&mut ui, "the end", |_| asked(&fake, END) == 1);
    let sent = |n: usize| {
        let f = fake.lock().unwrap();
        let mut ends = f.seen.iter().filter(|s| s.line == END);
        ends.nth(n).unwrap().body.clone()
    };
    assert_eq!(sent(0), json!(before[0]));

    // The guard against a double click, which counts in the time of the window.
    ui.update(|s, tx| drop(s.poll(1.0, tx)));
    let denied = ("old-token".into(), "/access/end", 503, "unavailable");
    fake.lock().unwrap().denied.push(denied);
    run(&mut ui, Act::End(before[1]));
    assert!(ways(&ui.state).is_empty());
    wait(&mut ui, "it is there again", |s| ways(s) == before[1..]);
    let said = &ui.state.toast.as_ref().unwrap().text;
    assert!(said.contains("still open"), "{said}");
}
