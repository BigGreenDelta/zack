//! The app driven like a person drives it: real key events through a headless Rune runtime.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use zack_app::model::*;
use zack_app::signin::Step;
use zack_app::state::{Act, Overlay, Screen, State, ToastAct};
use zack_app::theme::{Accent, Theme};
use zack_app::{keys, scenes, views};

struct Ui(Runtime<State>);
impl Ui {
    fn new() -> Self {
        Self::sized(1440.0, 900.0)
    }
    fn sized(w: f32, h: f32) -> Self {
        Self::of(State::mock(), w, h)
    }
    fn of(s: State, w: f32, h: f32) -> Self {
        let mut rt = Runtime::new(s, views::view, (w, h), Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        rt.enable_key_warnings();
        rt.frame(0.0);
        rt.frame(0.0);
        Self(rt)
    }
    fn press(&mut self, key: Key, mods: Mods) {
        self.0.key(KeyEvent { key, mods });
        self.0.frame(1.0 / 60.0);
    }
    fn key(&mut self, key: Key) {
        self.press(key, Mods::default());
    }
    fn keys(&mut self, text: &str) {
        for c in text.chars() {
            self.press(
                Key::Text(c.to_string()),
                Mods {
                    shift: c.is_uppercase(),
                    ..Mods::default()
                },
            );
        }
    }
    fn click(&mut self, key: &str) {
        let (x, y) = self
            .0
            .find(key)
            .unwrap_or_else(|| panic!("{key} is not on screen"));
        self.0.pointer_down(x, y);
        self.0.pointer_up(x, y);
        self.0.frame(1.0 / 60.0);
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    fn label(&self, key: &str) -> String {
        let all = self.0.elements();
        all.iter()
            .find(|e| e.key.as_deref() == Some(key))
            .and_then(|e| e.label.clone())
            .unwrap_or_default()
    }
    fn st(&self, id: &str) -> St {
        self.0.state.db.issue(id).unwrap().st
    }
    fn s(&self) -> &State {
        &self.0.state
    }
}

#[test]
fn enter_releases_z42_in_the_next_frame() {
    let mut ui = Ui::new();
    assert_eq!((ui.st("Z-42"), ui.s().db.inbox.len()), (St::Needs, 4));
    let before = ui.s().db.leases.len();
    ui.key(Key::Enter);

    let s = ui.s();
    assert_eq!(ui.st("Z-42"), St::Working);
    assert_eq!(
        s.db.agent("codex-hetzner").unwrap().state,
        AgentState::Working
    );
    assert_eq!(s.db.leases.len(), before + 1);
    let lease =
        s.db.leases
            .iter()
            .find(|l| l.key == "STRIPE_RESTRICTED_KEY")
            .unwrap();
    assert_eq!((lease.who.as_str(), lease.min), ("codex-hetzner", 480));
    assert_eq!(
        s.item.as_deref(),
        Some(s.db.inbox[0].id.as_str()),
        "the next card is up"
    );
    assert_eq!(ui.label("inbox-count"), "3 waiting for you");
    assert_eq!(
        ui.label("toast"),
        "Z-42 · codex-hetzner started · key for 8 h"
    );
    assert_ne!(
        s.toast.as_ref().unwrap().act,
        ToastAct::Undo,
        "key releases have no undo"
    );

    // Z explains itself instead of taking the key back.
    ui.keys("z");
    assert_eq!(ui.st("Z-42"), St::Working);
    assert_eq!(ui.s().db.leases.len(), before + 1);
}

#[test]
fn a_plain_answer_can_be_undone() {
    let mut ui = Ui::new();
    ui.keys("j");
    ui.keys("2");
    assert_eq!((ui.st("Z-38"), ui.s().db.inbox.len()), (St::Working, 3));
    ui.keys("z");
    assert_eq!((ui.st("Z-38"), ui.s().db.inbox.len()), (St::Needs, 4));
}

#[test]
fn the_palette_searches_while_you_type() {
    let mut ui = Ui::new();
    ui.press(
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    assert!(matches!(ui.s().ov, Some(Overlay::Palette { .. })));
    ui.0.frame(1.0 / 60.0);
    // C, Z and V are shortcuts elsewhere. Here they are letters.
    ui.keys("stripe");
    assert_eq!(ui.s().query.text, "stripe");
    assert!(ui.label("pal-0").starts_with("Z-42"));
    ui.key(Key::Enter);
    assert_eq!(ui.s().open.as_deref(), Some("Z-42"));
    assert!(ui.has("inspector"));
}

#[test]
fn shift_v_changes_theme_and_accent_live() {
    let mut ui = Ui::new();
    ui.keys("V");
    assert!(ui.has("theme-popover"));
    for (n, t) in Theme::ALL.into_iter().enumerate() {
        ui.keys(&(n + 1).to_string());
        assert_eq!(ui.s().t.theme, t);
    }
    ui.key(Key::Right);
    assert_eq!(ui.s().t.accent_name, Accent::Ember);
    ui.key(Key::Left);
    ui.key(Key::Left);
    assert_eq!(ui.s().t.accent_name, Accent::Indigo);
    ui.key(Key::Escape);
    assert!(!ui.has("theme-popover"));
}

#[test]
fn space_peeks_and_v_toggles_the_board() {
    let mut ui = Ui::new();
    ui.keys("ga");
    assert_eq!(ui.s().screen, Screen::Issues);
    ui.keys(" ");
    assert!(matches!(&ui.s().ov, Some(Overlay::Peek { id }) if id == "Z-42"));
    ui.keys("j");
    assert!(matches!(&ui.s().ov, Some(Overlay::Peek { id }) if id == "Z-38"));
    ui.keys(" ");
    assert!(ui.s().ov.is_none());

    ui.keys("v");
    ui.0.frame(0.0);
    let all = ui.0.elements();
    let cols: Vec<[f32; 4]> = all
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("col-")))
        .map(|e| e.rect)
        .collect();
    assert_eq!(cols.len(), 6, "five columns and the Done rail");
    assert!(
        cols.iter().all(|r| r[0] >= 220.0 && r[0] + r[2] <= 1432.0),
        "nothing is cut off: {cols:?}"
    );
    assert_eq!(cols[5][2], 44.0);
    ui.click("col-Done");
    assert!(!ui.s().fold.contains(&St::Done));
    ui.keys("v");
    assert!(!ui.has("board"));
}

#[test]
fn typing_never_triggers_shortcuts() {
    let mut ui = Ui::new();
    ui.keys("r");
    ui.keys("czV1[?");
    assert_eq!(ui.s().reply["i1"].text, "czV1[?");
    assert!(ui.s().ov.is_none() && !ui.s().mini);
    assert_eq!(ui.s().db.inbox.len(), 4);
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.inbox.len(), 3);
}

#[test]
fn drafts_get_the_next_number_and_selection_works_by_keyboard() {
    let mut ui = Ui::new();
    ui.keys("ga");
    let draft = ui
        .s()
        .db
        .issues
        .iter()
        .find(|i| i.draft)
        .unwrap()
        .id
        .clone();
    ui.click(&format!("approve-{draft}"));
    assert!(ui.s().db.issue("Z-63").is_some_and(|i| !i.draft));

    let first = ui.s().order()[0].clone();
    ui.0.state.cur = first;
    ui.keys("x");
    ui.press(
        Key::Down,
        Mods {
            shift: true,
            ..Mods::default()
        },
    );
    assert_eq!(ui.s().sel.len(), 2);
    assert!(ui.has("capsule"));
    ui.key(Key::Escape);
    assert!(ui.s().sel.is_empty() && !ui.has("capsule"));
}

#[test]
fn a_new_issue_is_typed_and_created() {
    let mut ui = Ui::new();
    ui.keys("c");
    ui.0.frame(0.0);
    ui.keys("Ship it");
    ui.key(Key::Enter);
    let s = ui.s();
    assert!(s.ov.is_none());
    assert_eq!(s.db.issue("Z-63").unwrap().title, "Ship it");
    ui.keys("z");
    assert!(ui.s().db.issue("Z-63").is_none());
}

#[test]
fn revoking_asks_once_and_the_secret_never_stays() {
    let mut ui = Ui::new();
    ui.keys("gk");
    ui.0.update(|s, tx| s.run(Act::VaultTab(true), tx));
    ui.0.frame(0.0);
    let (id, n) = (ui.s().db.leases[0].id.clone(), ui.s().db.leases.len());
    ui.click(&format!("revoke-l:{id}"));
    assert_eq!(ui.s().db.leases.len(), n, "the first click only asks");
    ui.click("revoke-now");
    assert_eq!(ui.s().db.leases.len(), n - 1);

    ui.click("add-key");
    ui.0.frame(0.0);
    ui.keys("mail key");
    ui.key(Key::Enter);
    ui.0.frame(0.0);
    ui.keys("hunter2");
    assert!(!ui.s().key_value.is_empty());
    assert!(!ui.0.accessibility_json().to_string().contains("hunter2"));
    ui.key(Key::Escape);
    assert!(
        ui.s().key_value.is_empty(),
        "closing the sheet forgets the value"
    );
}

#[test]
fn every_scene_renders_named_and_without_warnings() {
    let names: std::collections::BTreeSet<_> = scenes::SCENES.iter().map(|s| s.0).collect();
    assert!(!names.is_empty());
    assert_eq!(names.len(), scenes::SCENES.len(), "two scenes share a name");
    for (name, scene) in scenes::SCENES {
        let mut ui = Ui::new();
        ui.0.update(|s, _| scene(s));
        ui.0.frame(0.0);
        ui.0.frame(0.0);
        assert_eq!(
            ui.0.key_warnings().unwrap_or_default(),
            &[] as &[String],
            "{name}"
        );
        assert!(ui.0.duplicate_keys().is_empty(), "{name}");
        for e in ui.0.elements().iter().filter(|e| e.focusable) {
            assert!(
                e.accessible_name.as_ref().is_some_and(|n| !n.is_empty()),
                "{name}: {} has no name",
                e.path
            );
        }
    }
}

fn scene(name: &str) -> Ui {
    show(name, Ui::new())
}
fn show(name: &str, mut ui: Ui) -> Ui {
    let f = scenes::SCENES.iter().find(|s| s.0 == name).unwrap().1;
    ui.0.update(|s, tx| {
        f(s);
        s.poll(0.0, tx);
    });
    ui.0.frame(0.0);
    ui.0.frame(0.0);
    ui
}
impl Ui {
    /// Where these exact words stand: x, y, width, height.
    fn words(&self, text: &str) -> [f32; 4] {
        let all = self.0.elements();
        all.iter()
            .find(|e| e.text.as_deref() == Some(text))
            .unwrap_or_else(|| panic!("no “{text}”"))
            .rect
    }
}

#[test]
fn the_handoff_says_what_enter_will_do() {
    let mut ui = scene("inbox-dark");
    ui.words("Live · webhooks and charges · read only");
    ui.words("Release with key for 8 h");
    ui.0.update(|s, tx| s.run(Act::Access("i1".into(), 60), tx));
    ui.0.frame(0.0);
    ui.words("Release with key for 1 h");
}

#[test]
fn a_narrow_window_keeps_the_answer_whole() {
    let wide = scene("inbox-dark").words("Release with key for 8 h");
    let ui = show("inbox-dark", Ui::sized(1024.0, 700.0));
    // Side by side it is exactly as wide as its words, so anything less would be a cut label.
    assert!(ui.words("Release with key for 8 h")[2] >= wide[2]);
    let all = ui.0.elements();
    let card = all.iter().find(|e| e.key.as_deref() == Some("decision"));
    let [x, _, w, _] = card.unwrap().rect;
    for words in [
        "Live · webhooks and charges · read only",
        "then it ends by itself",
        "codex-hetzner starts now",
    ] {
        let r = ui.words(words);
        assert!(r[0] >= x && r[0] + r[2] <= x + w - 24.0, "{words}: {r:?}");
    }
}

#[test]
fn every_milestone_stands_on_its_date() {
    let ui = scene("projects-roadmap");
    let (all, d) = (ui.0.elements(), &ui.s().db);
    let chart = all.iter().find(|e| e.key.as_deref() == Some("chart"));
    let [x, _, w, _] = chart.unwrap().rect;
    for m in d.projects.iter().flat_map(|p| &p.ms) {
        let name = format!("{}, {}", m.name, m.date);
        let mark = all.iter().find(|e| e.label.as_deref() == Some(&*name));
        let r = mark.unwrap().rect;
        let (at, date) = (
            r[0] + r[2] / 2.0,
            x + w * m.day as f32 / d.timeline.span as f32,
        );
        assert!((at - date).abs() <= 0.5, "{name}: {at} instead of {date}");
    }
}

#[test]
fn the_facts_scene_shows_superseded_facts() {
    let ui = scene("wiki-facts");
    let page = ui.s().db.page("payments").unwrap();
    assert_eq!(
        page.facts.iter().filter(|f| f.superseded.is_some()).count(),
        2
    );
    for f in &page.facts {
        let [_, y, _, h] = ui.words(&f.text);
        assert!(y > 52.0 && y + h < 892.0, "{} is at {y}", f.text);
    }
}

#[test]
fn what_a_key_may_do_starts_under_where() {
    let ui = scene("vault-dark");
    let x = ui.words("Where")[0];
    for words in ["Mac Studio", "Test mode", "Never used"] {
        assert!((ui.words(words)[0] - x).abs() <= 0.5, "{words}");
    }
}

#[test]
fn board_titles_in_the_demo_read_in_full() {
    let ui = scene("board-dark");
    ui.words(&ui.s().db.issue("Z-62").unwrap().title);
}

#[test]
fn the_sidebar_names_slipping_projects_only() {
    let ui = scene("inbox-dark");
    let right = |x: [f32; 4]| x[0] + x[2];
    let (risk, off) = (ui.words("At risk"), ui.words("Off track"));
    assert!((right(risk) - right(off)).abs() <= 0.5, "one right edge");
    let all = ui.0.elements();
    assert!(!all.iter().any(|e| e.text.as_deref() == Some("On track")));
}

#[test]
fn a_long_board_title_ends_on_a_whole_word() {
    let mut ui = scene("board-dark");
    let title = "Keep the original file name, upload time and uploader on every import so support can trace a wrong row back to its source";
    ui.0.update(|s, _| s.db.issue_mut("Z-62").unwrap().title = title.into());
    ui.0.frame(0.0);
    let all = ui.0.elements();
    let shown = all
        .iter()
        .filter_map(|e| e.text.as_deref())
        .find(|x| x.starts_with("Keep the original") && x.ends_with('…'))
        .unwrap()
        .trim_end_matches('…');
    assert!(
        title[shown.len()..].starts_with([' ', ',']),
        "cut at “{shown}”"
    );
}

/// Views speak in tokens. A raw color there would not follow the theme.
#[test]
fn views_hold_no_raw_colors() {
    for f in std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/src/views")).unwrap() {
        let path = f.unwrap().path();
        let text = std::fs::read_to_string(&path).unwrap();
        for bad in ["0x", "Color::srgb", "Color::WHITE", "Color::BLACK", "rgba("] {
            assert!(!text.contains(bad), "{} contains {bad}", path.display());
        }
    }
}

#[test]
fn the_first_screen_has_one_button_and_no_invented_data() {
    let server = || Some("https://zack.example".to_string());
    let mut ui = Ui::of(State::welcome(server(), None), 1440.0, 900.0);
    ui.words("Welcome to Zack");
    assert!(!ui.has("server"));
    assert!(ui.has("sign-in") && !ui.has("sidebar") && !ui.has("demo"));
    // Shortcuts of the workspace do nothing yet.
    ui.keys("c");
    assert!(ui.s().ov.is_none());
    ui.0.update(|s, tx| s.run(Act::Connect, tx));
    ui.0.frame(0.0);
    ui.words("Use another server");
    ui.key(Key::Escape);
    assert!(ui.s().ov.is_none() && ui.s().welcome.is_some());

    // Looking around is a choice, and every sample screen says what it is.
    ui.0.update(|s, tx| s.run(Act::Sample, tx));
    ui.0.frame(0.0);
    ui.words("Sample data · Sign in");
    ui.0.update(|s, tx| s.run(Act::ResetDemo, tx));
    ui.0.frame(0.0);
    assert!(ui.has("demo"), "fresh sample data is still sample data");
    assert!(!Ui::new().has("demo"), "--mock looks as before");
}

/// A build that knows no server asks for the address at once, and asks nobody before.
#[test]
fn without_a_known_server_the_first_screen_has_the_address_field() {
    let mut ui = Ui::of(State::welcome(None, None), 960.0, 600.0);
    ui.words("Welcome to Zack");
    assert!(ui.has("server") && ui.has("sign-in"));
    ui.0.update(|s, tx| s.run(Act::SignIn, tx));
    ui.0.frame(0.0);
    let w = ui.s().welcome.as_ref().unwrap();
    assert!(w.step == Step::Ready && w.origin.is_none() && w.ask);
    // An address that cannot be one is explained next to the field, before any request.
    ui.0.update(|s, tx| {
        s.server.text = "http://zack.example".into();
        s.run(Act::SignIn, tx);
    });
    ui.0.frame(0.0);
    ui.words("Not signed in yet");
    ui.words("Cannot use http://zack.example as the Zack URL. Use https outside this machine.");
    assert!(ui.has("server"));
    assert_eq!(ui.s().server.text, "http://zack.example");
}

#[test]
fn every_step_of_the_sign_in_names_the_way_on() {
    let show = |step: Step, problem: Option<&str>| {
        let server = Some("https://zack.example".to_string());
        let mut s = State::welcome(server, problem.map(String::from));
        s.welcome.as_mut().unwrap().step = step;
        Ui::of(s, 960.0, 600.0)
    };
    let link = "https://zack.example/connect/BCDF-1234".to_string();
    let code = "BCDF-1234".to_string();
    let mut ui = show(Step::Approve { link, code }, None);
    ui.words("Approve in your browser");
    ui.words("BCDF-1234");
    ui.words("Open the page again");
    ui.key(Key::Escape);
    assert_eq!(ui.s().welcome.as_ref().unwrap().step, Step::Ready);
    ui.words("Sign in");

    let ui = show(
        Step::Failed("The code expired before it was approved.".into()),
        None,
    );
    ui.words("The code expired before it was approved.");
    ui.words("Try again");
    ui.words("Use another server");

    // Agents that acted for somebody else change hands in sight.
    let note = "Your agents act for you now, no longer for Mara.";
    let ui = show(Step::Agents(vec![], Some(note.into())), None);
    ui.words("Connecting your agents");
    ui.words(note);

    // Somebody who had a workspace here gets no sample.
    let ui = show(Step::Ready, Some("profile.json: broken"));
    ui.words("Sign in again");
    ui.words("profile.json: broken");
    let all = ui.0.elements();
    let sample = |t: &str| t.contains("sample");
    assert!(!all.iter().any(|e| e.text.as_deref().is_some_and(sample)));
}

/// Nobody can say for whom the agents act, so the app says that, and does not stop saying it.
#[test]
fn what_is_open_about_the_agents_stays_in_sight() {
    let text = "The agents on this computer may still belong to somebody else.";
    let mut s = State::mock();
    s.agents_open = Some(text.into());
    let mut ui = Ui::of(s, 960.0, 600.0);
    ui.words(text);
    ui.words("Try again");
    // Another message comes and goes. This one stays, on every screen.
    ui.0.update(|s, _| s.say("Saved", zack_app::state::ToastAct::None));
    for _ in 0..20 {
        ui.0.frame(1.0);
    }
    for screen in [Screen::Issues, Screen::Agents, Screen::Inbox] {
        ui.0.update(|s, tx| s.run(Act::Go(screen), tx));
        ui.0.frame(0.0);
        assert_eq!(ui.label("agents-open"), text);
    }
    assert!(!Ui::new().has("agents-open"));
}
#[test]
fn an_older_cache_with_unsent_edits_stays_in_sight_until_hidden() {
    let mut s = State::mock();
    let name = "https---zack-example-work.sqlite3";
    s.legacy = [2, 1]
        .map(|n| zack_app::store::Legacy {
            path: std::path::Path::new("/data/zack-app").join(name),
            unsent: Some(n),
        })
        .into();
    let mut ui = Ui::of(s, 960.0, 600.0);
    let text =
        |n: &str| format!("{n} found in legacy cache {name} — export or inspect before discarding");
    assert_eq!(ui.label("legacy-0"), text("2 unsent offline edits"));
    assert_eq!(ui.label("legacy-1"), text("1 unsent offline edit"));
    ui.words(&text("2 unsent offline edits"));
    ui.0.update(|s, tx| s.run(Act::HideLegacy(0), tx));
    ui.0.frame(0.0);
    assert_eq!(ui.label("legacy-0"), text("1 unsent offline edit"));
    assert!(!ui.has("legacy-1"));
}
