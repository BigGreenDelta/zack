//! The map: what stands on it, what a press opens, and that nothing moves without something having
//! happened.
use chrono::{TimeDelta, Utc};
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::map::{End, Gate, Kind, Plan, Row, World};
use zack_app::model::*;
use zack_app::scenes::map::{company, long};
use zack_app::state::map::{MapAct, Runs};
use zack_app::state::{Act, AgentTab, Overlay, Screen, State};
use zack_app::{keys, views};

const DT: f64 = 1.0 / 60.0;
const SIZES: [usize; 5] = [0, 3, 12, 60, 200];

struct Ui(Runtime<State>);
impl Ui {
    fn new(db: Db) -> Self {
        Self::sized(db, 1440.0, 900.0)
    }
    fn sized(db: Db, w: f32, h: f32) -> Self {
        let mut s = State::mock();
        s.freeze();
        s.replace_db(db);
        let mut rt = Runtime::new(s, views::view, (w, h), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.poll = Some(State::poll);
        rt.enable_key_warnings();
        // As in a window: what no input asked for shows at once, unless it says otherwise.
        rt.core_mut().enable_motion_needs_cause();
        let mut ui = Self(rt);
        ui.act(Act::Go(Screen::Agents));
        ui.act(Act::AgentTab(AgentTab::Map));
        ui.settle();
        ui
    }
    fn act(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.0.frame(DT);
    }
    fn settle(&mut self) {
        for _ in 0..240 {
            if !self.0.frame(DT) {
                return;
            }
        }
        panic!("something never stops moving");
    }
    /// News from the server, as the app hears them.
    fn news(&mut self, change: impl FnOnce(&mut Db)) {
        let mut db = self.0.state.db.clone();
        change(&mut db);
        self.0.state.replace_db(db);
        self.0.update(|s, tx| {
            let now = tx.clock();
            s.poll(now, tx);
        });
        self.0.frame(DT);
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.0.frame(DT);
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    fn click(&mut self, key: &str) {
        let at = self.0.find(key);
        let (x, y) = at.unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.0.frame(DT);
    }
    fn says(&self, words: &str) -> bool {
        let all = self.0.elements();
        all.iter().any(|e| e.text.as_deref() == Some(words))
    }
    fn focus(&self) -> Option<String> {
        let all = self.0.elements();
        all.iter().find(|e| e.focused)?.key.clone()
    }
    fn world(&self) -> World {
        World::of(&self.0.state.db)
    }
    /// Pieces of light in the picture.
    fn lights(&self) -> usize {
        let all = self.0.elements();
        let key =
            |e: &&rune::ElementInfo| e.key.as_deref().is_some_and(|k| k.starts_with("light-"));
        all.iter().filter(key).count()
    }
}
/// An agent that works says something.
fn speak(db: &mut Db, id: &str) {
    let now = db.now();
    db.agent_mut(id).unwrap().heard = Some(now);
}

#[test]
fn an_idle_map_draws_no_frame() {
    for points in SIZES {
        let mut ui = Ui::new(company(points));
        let before = ui.0.stats.commits;
        for n in 0..100 {
            assert!(
                !ui.0.frame(0.1),
                "{points} points still draw after {n} tenths"
            );
        }
        assert_eq!(ui.0.stats.commits, before, "{points} points");
        assert_eq!(ui.lights(), 0, "{points} points");
    }
}

#[test]
fn one_event_is_one_light_and_then_nothing_moves() {
    let mut ui = Ui::new(company(12));
    let who = ui.0.state.db.agents[1].id.clone();
    ui.news(|db| speak(db, &who));
    let road = ui.0.state.map.lights.iter().map(|l| l.road.clone());
    let road: Vec<String> = road.collect();
    assert_eq!(road.len(), 1, "{road:?}");
    assert!(road[0].contains(&who));
    assert_eq!(ui.lights(), 10);
    // More of the same while it runs only sets the time again.
    ui.news(|db| speak(db, &who));
    assert_eq!(ui.0.state.map.lights.len(), 1);
    // A round that brings nothing new.
    ui.news(|_| {});
    assert_eq!(ui.0.state.map.lights.len(), 1);
    ui.settle();
    ui.0.frame(2.0);
    ui.settle();
    assert_eq!((ui.0.state.map.lights.len(), ui.lights()), (0, 0));
    ui.news(|_| {});
    assert_eq!(ui.lights(), 0, "old news lit a road");
    ui.news(|db| speak(db, &who));
    assert_eq!(ui.lights(), 10, "the next event has a light of its own");
}

#[test]
fn what_happened_while_nobody_looked_is_no_news() {
    let mut ui = Ui::new(company(12));
    let who = ui.0.state.db.agents[1].id.clone();
    ui.act(Act::AgentTab(AgentTab::Agents));
    ui.news(|db| speak(db, &who));
    ui.act(Act::AgentTab(AgentTab::Map));
    assert_eq!(ui.lights(), 0);
    // The connection was gone, and now everything comes at once.
    ui.0.state.offline = true;
    ui.news(|_| {});
    ui.0.state.offline = false;
    ui.news(|db| speak(db, &who));
    assert_eq!(ui.lights(), 0);
    // Something from this morning that only now arrives.
    ui.news(|db| {
        let a = db.agents[2].id.clone();
        db.agent_mut(&a).unwrap().heard = Some(Utc::now() - TimeDelta::hours(3));
    });
    assert_eq!(ui.lights(), 0);
}

#[test]
fn with_less_motion_the_same_picture_has_no_light() {
    let mut ui = Ui::new(company(12));
    ui.0.set_system_reduced_motion(true);
    ui.settle();
    let who = ui.0.state.db.agents[1].id.clone();
    ui.news(|db| speak(db, &who));
    assert_eq!(ui.lights(), 0);
    assert!(!ui.0.frame(DT), "something moves");
}

#[test]
fn a_released_key_is_there_in_the_next_frame_and_gone_when_it_ends() {
    let mut ui = Ui::new(company(12));
    let (who, from) = (ui.0.state.db.agents[2].id.clone(), "Postgres".to_string());
    let road = format!("keys:{who}:{from}");
    assert!(!ui.has(&road));
    let lease = Lease {
        id: "new".into(),
        key: "POSTGRES_KEY".into(),
        who,
        from,
        min: 60,
        until: Some(Utc::now() + TimeDelta::seconds(3630)),
        given: Some(60),
        ..Lease::default()
    };
    ui.news(|db| db.leases.push(lease));
    assert!(ui.has(&road) && ui.has(&format!("gate-{road}")));
    assert!(ui.says("1 h"));
    let new = &ui.0.state.map.lights;
    assert!(matches!(new[0].runs, Runs::Opens), "nobody used it yet");
    assert_eq!(new.len(), 1);
    ui.settle();
    ui.news(|db| db.leases.retain(|l| l.id != "new"));
    assert!(!ui.has(&road) && !ui.has(&format!("gate-{road}")));
}

#[test]
fn everything_has_a_name_and_can_be_pressed() {
    for points in [3, 12, 60] {
        let ui = Ui::new(company(points));
        let w = ui.world();
        let all = ui.0.elements();
        let gates = w.roads.iter().filter(|r| r.gate != Gate::Free);
        let keys = w.spots.iter().map(|s| s.id.clone());
        let keys = keys.chain(w.roads.iter().map(|r| r.id.clone()));
        for key in keys.chain(gates.map(|r| format!("gate-{}", r.id))) {
            // A long column folds what is quiet.
            let Some(e) = all.iter().find(|e| e.key.as_ref() == Some(&key)) else {
                assert!(points == 60 && w.spot(&key).is_some(), "{key} is missing");
                continue;
            };
            assert!(e.focusable, "{key}");
            let name = e.accessible_name.clone().unwrap_or_default();
            assert!(name.len() > 3, "{key} is called “{name}”");
        }
        assert!(ui.0.duplicate_keys().is_empty());
    }
}

#[test]
fn leo_decides_opens_exactly_that_question_and_comes_back() {
    let mut db = company(12);
    // Another question lies on top of the list.
    let mut other = db.inbox[0].clone();
    (other.id, other.kind) = ("other".into(), AskKind::Notice);
    db.inbox.insert(0, other);
    for way in ["ask:map-ask", "gate-ask:map-ask", "map-waiting"] {
        let mut ui = Ui::new(db.clone());
        ui.click(way);
        let s = &ui.0.state;
        assert_eq!(
            (s.screen, s.item.as_deref()),
            (Screen::Inbox, Some("map-ask")),
            "{way}"
        );
        assert!(ui.has("decision"));
        ui.key(Key::Escape);
        assert!(ui.0.state.on_map(), "{way}: Escape goes back");
        ui.click(way);
        // An answer counts once the question was in sight for a moment.
        ui.settle();
        ui.0.frame(0.5);
        ui.act(Act::Dismiss("map-ask".into()));
        assert!(ui.0.state.on_map(), "{way}: answered, so back");
        assert!(!ui.has("ask:map-ask"));
    }
    // Whoever leafs on in the Inbox stays there.
    let mut ui = Ui::new(db);
    ui.act(Act::Map(MapAct::Decide("map-ask".into())));
    ui.act(Act::Item("other".into()));
    ui.act(Act::Dismiss("other".into()));
    assert_eq!(ui.0.state.screen, Screen::Inbox);
}

#[test]
fn a_way_opens_its_issue_and_a_ring_its_key() {
    let mut ui = Ui::new(company(12));
    let w = ui.world();
    let work = w.roads.iter().find(|r| r.id.starts_with("work:")).unwrap();
    ui.click(&work.id);
    let open = &ui.0.state.ov;
    assert!(matches!(open, Some(Overlay::Peek { id }) if *id == work.issue));
    ui.key(Key::Escape);
    assert!(ui.0.state.on_map());
    let key = w.roads.iter().find(|r| r.id.starts_with("keys:")).unwrap();
    ui.click(&format!("gate-{}", key.id));
    assert_eq!(ui.0.state.agent_tab, AgentTab::Vault);
}

#[test]
fn a_press_keeps_a_point_lit_until_the_next_one() {
    let mut ui = Ui::new(company(12));
    let id = Kind::Agents.of(&ui.0.state.db.agents[0].id);
    ui.click(&id);
    assert_eq!(ui.0.state.map.pin.as_ref(), Some(&id));
    ui.key(Key::Escape);
    assert_eq!(ui.0.state.map.pin, None);
    assert!(ui.0.state.on_map());
}

#[test]
fn the_arrows_walk_and_enter_presses() {
    let mut ui = Ui::new(company(12));
    let w = ui.world();
    ui.key(Key::Down);
    let first = ui.focus();
    assert_eq!(first.as_ref(), Some(&w.spots[0].id));
    ui.key(Key::Down);
    assert_eq!(ui.focus().as_ref(), Some(&w.spots[1].id));
    ui.key(Key::Right);
    let road = ui.focus().unwrap();
    assert!(w.road(&road).is_some(), "{road} is no way");
    ui.key(Key::Right);
    let right = ui.focus().unwrap();
    assert!(w.spot(&right).is_some_and(|s| !s.kind.left()), "{right}");
    ui.key(Key::Enter);
    assert_eq!(ui.0.state.map.pin, Some(right));
}

/// Every point is on the map: in its own line, or in the one that stands for the quiet ones.
#[test]
fn only_quiet_points_fold() {
    let w = World::of(&company(200));
    let plan = Plan::new(&w, [1210.0, 836.0], false);
    let lines: Vec<&Row> = plan.lines.iter().flatten().map(|l| &l.what).collect();
    let mut folded = 0;
    for line in &lines {
        if let Row::Folded(_, n) = line {
            folded += n;
        }
    }
    let own = |id: &str| lines.contains(&&Row::Spot(id.into()));
    let shown = w.spots.iter().filter(|s| own(&s.id)).count();
    assert!(folded > 0);
    assert_eq!(shown + folded, w.spots.len());
    for r in &w.roads {
        assert!(own(&r.from), "{} moves and is folded", r.from);
        assert!(
            r.end.spot().is_none_or(own),
            "{:?} moves and is folded",
            r.end
        );
    }
    let open = Plan::new(&w, [1210.0, 836.0], true);
    let any = open.lines.iter().flatten();
    assert!(!any.into_iter().any(|l| matches!(l.what, Row::Folded(..))));

    let mut ui = Ui::new(company(200));
    let line = zack_app::map::folded(Kind::Agents);
    ui.click(&line);
    assert!(ui.0.state.map.open && !ui.has(&line));
}

#[test]
fn no_line_of_words_lies_on_another() {
    for (points, w, h) in [
        (3, 1440.0, 900.0),
        (12, 1440.0, 900.0),
        (60, 1440.0, 900.0),
        (200, 1440.0, 900.0),
        (12, 1000.0, 700.0),
        (60, 1000.0, 700.0),
        (60, 1920.0, 1080.0),
    ] {
        for db in [company(points), long(points)] {
            let ui = Ui::sized(db, w, h);
            let all = ui.0.elements();
            let panel = all.iter().find(|e| e.key.as_deref() == Some("panel"));
            let [left, _, wide, _] = panel.unwrap().rect;
            let map = |path: &str| path.split('/').any(|p| p == "map");
            let words = all.iter().filter(|e| map(&e.path));
            let words = words.filter(|e| e.text.as_ref().is_some_and(|t| t.len() > 1));
            let words: Vec<_> = words.map(|e| (e.text.clone().unwrap(), e.rect)).collect();
            assert!(words.len() > points.min(12), "{points}: {words:?}");
            for (n, (a, [ax, ay, aw, ah])) in words.iter().enumerate() {
                let inside = *ax >= left && ax + aw <= left + wide + 0.5;
                assert!(inside, "{points} at {w}: “{a}” leaves the panel");
                for (b, [bx, by, bw, bh]) in &words[n + 1..] {
                    let x = (ax + aw).min(bx + bw) - ax.max(*bx);
                    // Boxes are higher than their letters by some points.
                    let y = (ay + ah).min(by + bh) - ay.max(*by);
                    assert!(x < 1.0 || y < 5.0, "{points} at {w}: “{a}” on “{b}”");
                }
            }
        }
    }
}

#[test]
fn a_narrow_window_has_the_ways_as_a_list() {
    let mut ui = Ui::sized(company(12), 700.0, 800.0);
    let w = ui.world();
    assert!(ui.has("map-list") && !ui.has(&w.spots[0].id));
    for r in &w.roads {
        assert!(ui.has(&r.id), "{}", r.id);
    }
    let who = ui.0.state.db.agents[1].id.clone();
    ui.news(|db| speak(db, &who));
    assert!(!ui.0.frame(DT), "a list has no light");
    ui.click("ask:map-ask");
    assert_eq!(ui.0.state.item.as_deref(), Some("map-ask"));
}

#[test]
fn an_empty_company_gets_a_sentence_and_the_press_that_changes_it() {
    let mut ui = Ui::new(company(0));
    assert!(ui.says("Nobody is on the map yet") && !ui.has("map"));
    ui.click("map-connect");
    assert_eq!(
        (ui.0.state.agent_tab, ui.0.state.conn),
        (AgentTab::Agents, 1)
    );
}

/// The server says less to some than to others. What it leaves out leaves no trace here.
#[test]
fn a_road_without_an_issue_you_may_see_is_not_drawn() {
    let mut db = company(12);
    let who = db.agents[0].id.clone();
    let roads = World::of(&db).roads.len();
    db.agent_mut(&who).unwrap().on = "Z-9999".into();
    let w = World::of(&db);
    assert_eq!(w.roads.len(), roads - 1);
    let hidden = |r: &zack_app::map::Road| r.id.starts_with("work:") && r.id.contains(&who);
    assert!(!w.roads.iter().any(hidden));
    // Neither is a way to somebody this person does not see.
    db.handed[0].to = "nobody-here".into();
    let back = |r: &zack_app::map::Road| matches!(r.end, End::Back(_));
    assert!(!World::of(&db).roads.iter().any(back));
}

#[test]
fn the_time_on_the_map_goes_on_by_itself() {
    let mut ui = Ui::new(company(12));
    assert!(ui.says("42 min"));
    ui.0.state.db.clock.0.as_mut().unwrap().0 += TimeDelta::seconds(61);
    ui.0.frame(61.0);
    assert!(ui.says("41 min"));
}

#[test]
fn a_key_that_is_open_twice_is_one_key() {
    let mut db = company(12);
    let title = |db: &Db| {
        let w = World::of(db);
        let road = w.roads.iter().find(|r| r.id.starts_with("keys:"));
        road.unwrap().title.clone()
    };
    let mut again = db.leases[0].clone();
    let one = again.key.clone();
    assert_eq!(title(&db), one);
    again.id = "again".into();
    db.leases.push(again.clone());
    assert_eq!(title(&db), one);
    (again.id, again.key) = ("other".into(), format!("{one}, OTHER_KEY"));
    db.leases.push(again);
    assert_eq!(title(&db), "2 keys");
}
