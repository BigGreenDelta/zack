//! The app driven like a person drives it: real key events through a headless Rune runtime.
use rune::{Env, Key, KeyEvent, Mods, PhysicalInput, PhysicalKeyCode, Runtime, WindowBackdrop};
use zack_app::model::*;
use zack_app::signin::Step;
use zack_app::state::lists::Group;
use zack_app::state::{Act, Overlay, Prop, Screen, State, ToastAct};
use zack_app::store::Pending;
use zack_app::theme::{Accent, Theme};
use zack_app::{keys, scenes, views};
use zack_proto::access::{End, What};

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
        let mut ui = Self(rt);
        ui.rest();
        ui
    }
    /// The question has been in sight for a moment. The first frame reports that it came into sight.
    fn rest(&mut self) {
        self.0.frame(0.0);
        self.0.frame(0.5);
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
    fn rect(&self, key: &str) -> [f32; 4] {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.unwrap_or_else(|| panic!("no {key}")).rect
    }
    fn focused(&self) -> String {
        let all = self.0.elements();
        let focus = all.iter().find(|e| e.focused);
        focus.and_then(|e| e.key.clone()).unwrap_or_default()
    }
    fn first_result(&self) -> String {
        self.label(&format!("pal-{}", self.s().result_ids()[0]))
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
    assert_eq!(ui.label("inbox-count"), "3 need you");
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

/// Which questions are still open.
fn open(ui: &Ui) -> Vec<&str> {
    ui.s().db.inbox.iter().map(|a| a.id.as_str()).collect()
}

#[test]
fn a_question_takes_no_answer_meant_for_the_one_before() {
    // Typed ahead: the second Enter arrives while the next question has barely appeared.
    let mut ui = Ui::new();
    ui.key(Key::Enter);
    ui.key(Key::Enter);
    ui.keys("1e");
    assert_eq!(open(&ui), ["i2", "i3", "i4"]);
    ui.rest();
    ui.key(Key::Enter);
    assert_eq!(open(&ui), ["i3", "i4"]);

    // The next one hands out three keys. A double click must not reach it.
    ui.click("option-1");
    assert_eq!(open(&ui), ["i3", "i4"]);
    assert!(!ui.s().db.leases.iter().any(|l| l.who == "hermes-fra"));
    ui.rest();
    ui.click("option-1");
    assert_eq!(open(&ui), ["i4"]);

    // Out of a dialog: Enter runs the command, the second Enter stays without effect.
    let mut ui = Ui::new();
    ui.rest();
    ui.press(
        Key::Command('k'),
        Mods {
            cmd: true,
            ..Mods::default()
        },
    );
    ui.keys("inbox");
    ui.key(Key::Enter);
    ui.key(Key::Enter);
    assert!(ui.s().ov.is_none());
    assert_eq!(open(&ui).len(), 4);

    // Whoever walks there has chosen the question and need not wait.
    let mut ui = Ui::new();
    ui.keys("j2");
    assert_eq!(open(&ui), ["i1", "i3", "i4"]);
}

#[test]
fn a_held_key_moves_but_never_acts() {
    let hold = |ui: &mut Ui, code: PhysicalKeyCode, key: Key| {
        for n in 0..90 {
            let mods = Mods::default();
            ui.0.physical_key_input(
                PhysicalInput::Key {
                    key: code,
                    mods,
                    pressed: true,
                    repeat: n > 0,
                    text: None,
                    consumed_mods: mods,
                },
                KeyEvent {
                    key: key.clone(),
                    mods,
                },
                None,
            );
            ui.0.frame(1.0 / 30.0);
        }
    };
    // Three seconds on Enter, then on E: one question each.
    let mut ui = Ui::new();
    hold(&mut ui, PhysicalKeyCode::Enter, Key::Enter);
    assert_eq!(open(&ui), ["i2", "i3", "i4"]);
    hold(&mut ui, PhysicalKeyCode::KeyE, Key::Text("e".into()));
    assert_eq!(open(&ui), ["i3", "i4"]);
    hold(&mut ui, PhysicalKeyCode::KeyJ, Key::Text("j".into()));
    assert_ne!(ui.s().item.as_deref(), Some("i3"), "J keeps walking");
}

#[test]
fn an_answer_is_final_in_the_sample_as_well() {
    let mut ui = Ui::new();
    ui.keys("j");
    ui.keys("2");
    assert_eq!((ui.st("Z-38"), ui.s().db.inbox.len()), (St::Working, 3));
    assert_eq!(ui.s().toast.as_ref().unwrap().act, ToastAct::None);
    ui.keys("z");
    assert_eq!((ui.st("Z-38"), ui.s().db.inbox.len()), (St::Working, 3));
    assert_eq!(ui.label("toast"), "This is final and has no undo.");
}

#[test]
fn a_free_answer_on_a_shared_issue_says_who_reads_it() {
    const LINE: &str = "Everyone who can see Z-38 can read this.";
    let shown = |ui: &Ui, line: &str| {
        let all = ui.0.elements();
        // What was just removed is still in the list while it fades.
        all.iter()
            .any(|e| !e.exiting && e.text.as_deref() == Some(line))
    };
    let mut ui = Ui::new();
    ui.keys("j");
    assert!(shown(&ui, LINE), "a choice becomes a comment as well");
    ui.keys("r");
    ui.0.frame(1.0 / 60.0);
    ui.keys("Later");
    ui.0.frame(1.0 / 60.0);
    assert!(shown(&ui, LINE));
    ui.0.update(|s, _| {
        s.db.issue_mut("Z-38").unwrap().private = true;
    });
    ui.0.frame(1.0 / 60.0);
    assert!(!shown(&ui, LINE), "a private issue has no other readers");

    // The answer to a handoff is no comment.
    let mut ui = Ui::new();
    ui.keys("r");
    ui.0.frame(1.0 / 60.0);
    ui.keys("Later");
    ui.0.frame(1.0 / 60.0);
    assert!(!shown(&ui, "Everyone who can see Z-42 can read this."));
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
    assert!(ui.first_result().starts_with("Z-42"));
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
fn a_look_is_chosen_pasted_and_sent_without_a_mouse() {
    let dir = std::env::temp_dir().join(format!("zack-app-{}", uuid::Uuid::new_v4()));
    let mut ui = Ui::of(State::mock().with_prefs(dir.join("theme")), 960.0, 600.0);
    let clip = rune::clipboard::memory();
    ui.0.use_clipboard(&clip);
    ui.keys("V");
    // Tab walks through the popover, and Enter presses what has the focus.
    for want in ["look-evening", "look-frost"] {
        for _ in 0..30 {
            if ui.focused() == want {
                break;
            }
            ui.key(Key::Tab);
        }
        assert_eq!(ui.focused(), want);
        ui.key(Key::Enter);
        assert_eq!(format!("look-{}", ui.s().t.file.as_ref().unwrap().id), want);
    }
    ui.key(Key::Right);
    ui.0.update(|s, tx| s.run(Act::CopyLook, tx));
    ui.0.frame(0.0);
    let sent = clip.text().unwrap().replace("Frost", "Fjord");
    assert!(sent.contains("glass = 80"), "{sent}");
    clip.set_text(&sent);
    ui.0.update(|s, tx| s.run(Act::PasteLook, tx));
    ui.0.frame(0.1);
    assert!(ui.has("look-my-fjord"));
    let saved = || std::fs::read_to_string(dir.join("theme")).unwrap();
    assert_eq!(saved().trim(), ui.s().t.text());
    assert_eq!(saved(), "my-fjord - -\n");
    // An edited file counts, now and after the next start, whatever was turned before.
    ui.key(Key::Right);
    assert_eq!(saved(), "my-fjord ember -\n");
    let edited = sent.replace("#6b84a8", "#3b6ff5").replace("80", "35");
    std::fs::write(dir.join("looks/fjord.toml"), edited).unwrap();
    ui.key(Key::Escape);
    ui.keys("V");
    let again = State::mock().with_prefs(dir.join("theme"));
    for s in [ui.s(), &again] {
        assert_eq!((s.t.accent_name, s.t.glass), (Accent::Cobalt, 35));
    }
    // The next start finds it. A file that broke meanwhile changes nothing.
    let again = State::mock().with_prefs(dir.join("theme"));
    assert_eq!(again.t.text(), saved().trim());
    std::fs::write(dir.join("looks/fjord.toml"), "name = ").unwrap();
    ui.key(Key::Escape);
    ui.keys("V");
    assert_eq!(ui.s().t.text(), saved().trim());
    assert_eq!(ui.s().t.shelf.broken.len(), 1);
    // All of it fits into the smallest window, with the slider too.
    for kind in [WindowBackdrop::Blur, WindowBackdrop::Acrylic] {
        ui.0.set_window_backdrop_supported(kind, true);
    }
    ui.0.frame(0.0);
    assert!(ui.has("glass"));
    let all = ui.0.elements();
    let popover = all
        .iter()
        .find(|e| e.key.as_deref() == Some("theme-popover"));
    assert!(
        popover.unwrap().rect[1] >= 0.0,
        "{:?}",
        popover.unwrap().rect
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn glass_moves_with_keys_and_pointer() {
    let mut ui = Ui::new();
    ui.keys("V4");
    assert!(!ui.has("glass"), "nothing to turn where the system cannot");
    for kind in [WindowBackdrop::Blur, WindowBackdrop::Acrylic] {
        ui.0.set_window_backdrop_supported(kind, true);
    }
    // Closed and opened again.
    ui.keys("VV2");
    ui.key(Key::Up);
    assert!(!ui.has("glass"), "Obsidian Dark has no glass to turn");
    assert_eq!(ui.s().t.glass, 0);
    ui.keys("4");
    assert_eq!(ui.s().t.glass, 60, "Subtle Glass is glass by itself");
    ui.key(Key::Up);
    assert_eq!(ui.s().t.glass, 70);
    // The middle of the slider is half.
    ui.click("glass");
    assert_eq!(ui.s().t.glass, 50);
    (0..6).for_each(|_| ui.key(Key::Down));
    assert_eq!(ui.s().t.glass, 0);
    assert!(
        ui.has("glass"),
        "what was turned off can be turned on again"
    );
}

/// Every hint names its key after the words, and what is pressed together is one pill.
#[test]
fn a_key_stands_after_its_words() {
    let ui = scene("peek-dark");
    let all = ui.0.elements();
    for (words, key) in [("Next", "J"), ("Previous", "K"), ("Close", "Space")] {
        let after = |w: &rune::ElementInfo, k: &rune::ElementInfo| {
            let ([x, y, wide, high], at) = (w.rect, k.rect);
            let same = at[1] < y + high && at[1] + at[3] > y;
            same && (0.0..24.0).contains(&(at[0] - x - wide))
        };
        let of = |text: &'static str| all.iter().filter(move |e| e.text.as_deref() == Some(text));
        let found = of(words).any(|w| of(key).any(|k| after(w, k)));
        assert!(found, "{words}, then {key}");
    }
    let mut ui = Ui::new();
    ui.run(Act::Go(Screen::Wiki));
    ui.keys("?");
    let all = ui.0.elements();
    let bold = all.iter().find(|e| e.text.as_deref() == Some("B")).unwrap();
    let pill = bold.path.rsplit_once('/').unwrap().0;
    let ctrl = |e: &rune::ElementInfo| {
        e.text.as_deref() == Some("Ctrl") && e.path.rsplit_once('/').is_some_and(|p| p.0 == pill)
    };
    assert!(cfg!(target_os = "macos") || all.iter().any(ctrl));
}

/// Finished work in every height: the fade over what the agent left begins between two lines, and the
/// field says how it sends the work back and who will read that.
#[test]
fn finished_work_is_read_in_whole_lines_and_sent_back_by_a_key() {
    for high in [500.0, 540.0, 580.0, 600.0, 700.0, 900.0] {
        let mut ui = show("card-finished", Ui::of(State::demo(), 960.0, high));
        for keys in ["r", "The test is missing"] {
            ui.keys(keys);
            ui.rest();
        }
        let all = ui.0.elements();
        let key = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key));
        let bottom = |e: &rune::ElementInfo| e.rect[1] + e.rect[3];
        if let Some(upper) = key(&ui.s().part()) {
            let edge = bottom(upper) - zack_app::state::FADE;
            let texts = all.iter().filter(|e| e.text.is_some());
            let cut = texts
                .filter(|e| e.path.starts_with(&upper.path))
                .find(|e| e.rect[1] < edge - 0.5 && bottom(e) > edge + 0.5);
            // Where all of it fits there is no fade.
            let fits = bottom(key("open-work-2").unwrap()) <= bottom(upper);
            assert!(fits || cut.is_none(), "{high}: {cut:?}");
        }
        let send = key("send-back").unwrap();
        let of = |text: &str| {
            let mut mine = all.iter().filter(|e| e.path.starts_with(&send.path));
            mine.find(|e| e.text.as_deref() == Some(text))
        };
        let words = of("Send back").unwrap().rect;
        // A Mac draws the key as a sign.
        assert!(
            of("Ctrl").map_or(cfg!(target_os = "macos"), |k| words[0] + words[2]
                <= k.rect[0])
        );
        let readers = ui.words("Everyone who can see Z-42 can read this.");
        assert!(
            readers[1] + readers[3] <= key("foot").unwrap().rect[1],
            "{high}"
        );
    }
}

/// What Enter opens in the still pictures is marked like in the window.
#[test]
fn the_palette_marks_what_enter_opens() {
    for name in ["palette-1", "palette-2", "palette-3"] {
        let ui = scene(name);
        let all = ui.0.elements();
        let rows = all
            .iter()
            .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("pal-")));
        assert_eq!(
            rows.filter(|e| e.fill == ui.s().t.selected).count(),
            1,
            "{name}"
        );
    }
}

#[test]
fn the_team_of_a_new_workspace_says_how_to_connect_an_agent() {
    let mut ui = Ui::new();
    ui.0.update(|s, tx| {
        s.db.agents.clear();
        s.run(Act::Team, tx);
    });
    ui.rest();
    assert_eq!(ui.label("team-connect"), "Connect an agent");
    ui.click("team-connect");
    ui.rest();
    assert!(!ui.s().team);
    assert_eq!(ui.s().screen, Screen::Agents);
}

#[test]
fn a_long_question_leaves_room_for_the_others_in_the_list() {
    let mut ui = Ui::new();
    let part = "**What I found**\n1. Friday costs orders.\n2. Monday is safe.\n\n";
    ui.0.update(|s, _| s.db.inbox[0].q = part.repeat(12));
    ui.rest();
    let all = ui.0.elements();
    let rows: Vec<[f32; 4]> = all
        .iter()
        .filter(|e| e.key.as_deref().is_some_and(|k| k.starts_with("item-")))
        .map(|e| e.rect)
        .collect();
    assert_eq!(rows.len(), ui.s().db.inbox.len());
    assert!(rows.iter().all(|r| r[3] < 120.0), "{rows:?}");
}

/// A row leaves out the signs of Markdown where they are nothing else. The card shows every letter
/// that somebody agrees to: "# " before a line can be what keeps a command from running.
#[test]
fn a_row_leaves_signs_out_and_a_card_never_does() {
    use zack_app::views::widgets::glance;
    let short = glance("## Costs\n**Friday:** none, (**really**)");
    assert_eq!(short, "Costs Friday: none, (really)");
    for same in [
        "2**10**2",
        "a ** b ** c",
        "#318 is red",
        "**open",
        "Delete src/**/*.rs and dist/**/*.js?",
        "Run `rm -rf ./**` and `rm -rf /tmp/**`?",
        "(a)**(b) + (c)**(d)",
        "Card ****-****",
        "Deploy this? # DRY_RUN=true",
    ] {
        assert_eq!(glance(same), same);
    }
    let mut ui = Ui::new();
    let raw = "Deploy with **this** file?\n# DRY_RUN=true\nrm -rf ./**";
    let a = &mut ui.0.state.db.inbox[0];
    (a.q, a.cx) = (raw.into(), raw.replace("Deploy", "Context"));
    let id = a.id.clone();
    ui.0.update(|s, tx| s.run(Act::Item(id), tx));
    ui.0.frame(0.5);
    let all = ui.0.elements();
    let drawn = |t: &str| all.iter().any(|e| e.text.as_deref() == Some(t));
    assert!(drawn(raw), "the question");
    assert!(drawn(&raw.replace("Deploy", "Context")), "the context");
}

/// An agent may ask about no issue. Then none is blocked when the question is closed.
#[test]
fn closing_a_question_names_only_an_issue_that_is_there() {
    for (about, said) in [
        ("Z-42", "Closed without an answer. Z-42 is blocked."),
        ("", "Closed without an answer."),
    ] {
        let mut state = State::mock();
        state.db.inbox[0].issue = about.into();
        let mut ui = Ui::of(state, 1440.0, 900.0);
        ui.keys("e");
        assert_eq!(ui.s().toast.as_ref().unwrap().text, said);
    }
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
    assert_eq!(cols[5][2], 58.0);
    ui.click("col-Done");
    assert!(!ui.s().fold.contains(&Group::Status(St::Done)));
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
    ui.press(Key::Enter, cmd(true));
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
fn one_press_ends_a_key_and_one_is_added_elsewhere() {
    // The keys are the last of the list.
    let mut ui = Ui::sized(1440.0, 1800.0);
    ui.keys("ge");
    let (id, n) = (ui.s().db.leases[0].id.clone(), ui.s().db.leases.len());
    let keys = |ui: &Ui| {
        let all = ui.s().things().iter();
        all.filter(|t| t.kind == What::Key).count()
    };
    assert_eq!(keys(&ui), n);
    ui.click(&format!("end-{}", zack_app::demo::key_id(&id)));
    assert_eq!((ui.s().db.leases.len(), keys(&ui)), (n - 1, n - 1));

    ui.click("services");
    assert!(ui.s().ov.is_none());
    assert_eq!(
        ui.s().toast.as_ref().unwrap().text,
        "Goes on in your browser"
    );

    // The app takes no key value. It says where the page is.
    ui.0.update(|s, tx| s.run(Act::OpenVault, tx));
    ui.0.frame(0.0);
    ui.click("add-key");
    assert!(ui.s().ov.is_none());
    assert_eq!(
        ui.s().toast.as_ref().unwrap().text,
        "Add it in your browser"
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
        // A key is drawn, the same on every screen.
        let spelled = |e: &&rune::ElementInfo| e.text.as_deref() == Some("Enter");
        assert_eq!(ui.0.elements().iter().filter(spelled).count(), 0, "{name}");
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
fn a_computer_is_removed_with_the_second_press_only() {
    let mut ui = scene("access-states");
    ui.words("Closing");
    ui.words("Being removed");
    // When that will be, nobody knows.
    let web = ui.s().things().iter().find(|t| t.name == "web-2").unwrap();
    let row = format!("access-{}", web.id);
    let no_end = |e: &rune::ElementInfo| e.text.as_deref() == Some("No end");
    let all = ui.0.elements();
    assert!(!all.iter().any(|e| e.path.contains(&row) && no_end(e)));
    let id = ui.s().things()[1].id;
    // Whoever may use it ends beside their name. The computer itself goes from its menu.
    ui.click(&format!("thing-{id}"));
    // The last line takes it away. One that is on can also be opened.
    let last = if ui.has("menu-1") { "menu-1" } else { "menu-0" };
    ui.click(last);
    assert_eq!(ui.s().sure, Some(format!("c:{id}")));
    ui.click("keep");
    assert_eq!(ui.s().sure, None);
}

/// What is rare has no button of its own, but a line in the menu of its place.
#[test]
fn the_menus_hold_the_other_order_and_the_microphone() {
    let mut ui = show("inbox-order", Ui::sized(1440.0, 900.0));
    let [x, _, w, _] = ui.rect("menu");
    let [left, _, wide, _] = ui.rect("inbox-list");
    assert!(x + w <= left + wide, "over the card beside it");
    ui.click("menu-0");
    assert!(ui.s().people && ui.has("people-first"));
    let ui = scene("wiki-menu");
    let all = ui.0.elements();
    let speaks = |text: &str| text.starts_with("Speak, ");
    let there = all.iter().any(|e| e.text.as_deref().is_some_and(speaks));
    assert_eq!(there, ui.s().speech.works());
}

/// The "+" stands at the end of a line, and its menu stays in the panel of the issue.
#[test]
fn the_properties_open_inside_the_panel() {
    for (w, h) in [(960.0, 600.0), (1440.0, 900.0)] {
        let ui = show("issue-properties", Ui::sized(w, h));
        let [title, ..] = ui.rect("issue-title");
        let [x, _, wide, _] = ui.rect("props-sheet");
        assert!(x >= title - 24.0 && x + wide <= w, "{x} {title}");
    }
}

/// Above every screen of the app, in the smallest window too, and nothing lies over anything else.
#[test]
fn an_agent_that_asks_for_a_screen_gets_an_answer() {
    for (w, h) in [(960.0, 600.0), (1440.0, 900.0)] {
        let ui = show("screen-asks", Ui::sized(w, h));
        ui.words("Claude Code on studio wants to use the screen of web-2");
        let keys = ["screen-look", "screen-act", "screen-no"].map(|key| {
            let all = ui.0.elements();
            let e = all.iter().find(|e| e.key.as_deref() == Some(key));
            e.unwrap_or_else(|| panic!("no {key} at {w}")).rect
        });
        for pair in keys.windows(2) {
            assert!(pair[0][0] + pair[0][2] <= pair[1][0], "{w}: {keys:?}");
        }
        assert!(keys.iter().all(|r| r[0] + r[2] <= w && r[1] + r[3] <= h));
        assert!(!ui.has("screen-stop"));
    }
    let ui = scene("screen-acts");
    assert!(ui.has("screen-stop") && !ui.has("screen-act"));
    // One that was asked to stop has no second button.
    let ui = scene("screen-two");
    assert!(!ui.has("screen-look"));
    assert!(!scene("screen-off").has("screen-stop"));
}

/// The yes keeps its id from the question to the end, and Stop has to be there all the time.
#[test]
fn after_the_yes_the_way_to_stop_it_is_there() {
    for state in ["looks", "acts"] {
        let mut ui = scene("screen-asks");
        let id = ui.s().turns()[0].turn.id;
        ui.0.update(|s, _| s.screens.answered.push(id));
        ui.0.frame(0.0);
        assert!(!ui.has("screen-look"), "the question is answered");
        ui.0.update(|s, _| {
            for c in s.computers.iter_mut().flatten() {
                if let Some(turn) = c.screen.turn.as_mut().filter(|turn| turn.id == id) {
                    turn.state = serde_json::from_value(serde_json::json!(state)).unwrap();
                }
            }
        });
        ui.0.frame(0.0);
        assert!(ui.has("screen-stop"), "{state}");
        assert_eq!(ui.s().turns()[0].turn.id, id);
    }
}

#[test]
fn one_press_ends_a_way_and_not_the_one_below_it() {
    let mut ui = Ui::new();
    ui.0.poll = Some(State::poll);
    ui.keys("ge");
    let ways = |ui: &Ui| ui.s().things().iter().map(|t| t.ways.len()).sum::<usize>();
    let service = ui.s().things().iter();
    let service = service.filter(|t| t.name == "Railway" || t.name == "GitHub");
    let ends: Vec<String> = service
        .flat_map(|t| t.ways.iter().map(|w| format!("end-{}", w.id)))
        .collect();
    let n = ways(&ui);
    ui.click(&ends[0]);
    assert_eq!(ways(&ui), n - 1);
    // The second half of a double click hits what moved up.
    ui.click(&ends[1]);
    assert_eq!(ways(&ui), n - 1);
    ui.0.frame(0.5);
    ui.0.frame(0.0);
    ui.click(&ends[1]);
    assert_eq!(ways(&ui), n - 2);
}

#[test]
fn a_row_says_that_its_end_is_on_the_way_or_did_not_work() {
    let mut ui = Ui::new();
    ui.keys("ge");
    let all = ui.s().things().iter();
    let ends = all.map(|t| End {
        kind: t.kind,
        thing: t.id,
        way: t.ways.first().map(|w| w.id),
    });
    for end in ends.collect::<Vec<_>>() {
        let button = format!("end-{}", end.way.unwrap());
        assert!(ui.has(&button));
        ui.0.state.ending = vec![end];
        ui.0.update(|_, _| ());
        ui.0.frame(0.0);
        ui.words("Ending…");
        // What goes fades out first.
        for _ in 0..60 {
            ui.0.frame(1.0 / 60.0);
        }
        assert!(!ui.has(&button), "one press is enough: {end:?}");
        ui.0.state.ending.clear();
        ui.0.state.still_open = vec![end];
        ui.0.update(|_, _| ());
        ui.0.frame(0.0);
        ui.words("That did not work. Still open");
        assert!(ui.has(&button), "it can be tried again");
        ui.0.state.still_open.clear();
        ui.0.state.unconfirmed_ends = vec![end];
        ui.0.update(|_, _| ());
        ui.0.frame(0.0);
        ui.words("Not confirmed yet");
        assert!(ui.has(&button), "it can be tried again");
        ui.0.state.unconfirmed_ends.clear();
    }
}

#[test]
fn a_key_row_names_the_computer_and_says_whether_the_key_is_seen() {
    let mut ui = Ui::new();
    ui.keys("ge");
    let set = |ui: &mut Ui, sealed: &[&str]| {
        let all = &mut ui.0.state.allowed.as_mut().unwrap().things;
        let key = all.iter_mut().find(|t| t.kind == What::Key).unwrap();
        key.name = "deploy/TOKEN, store/TOKEN".into();
        key.at = Some("studio-2".into());
        key.sealed = sealed.iter().map(|k| k.to_string()).collect();
        key.ways[0].ends = false;
        let button = format!("end-{}", key.ways[0].id);
        ui.0.update(|_, _| ());
        ui.0.frame(0.0);
        // Whoever only sees the collections cannot end it.
        assert!(!ui.has(&button));
    };
    set(&mut ui, &[]);
    ui.words("deploy/TOKEN, store/TOKEN");
    ui.words("May read it on studio-2");
    set(&mut ui, &["store/TOKEN"]);
    ui.words("May read them on studio-2, and use store/TOKEN without seeing it");
    set(&mut ui, &["deploy/TOKEN", "store/TOKEN"]);
    ui.words("May use it on studio-2 without seeing it");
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

impl Ui {
    /// The card and what is seen of it: every text has its last character in sight, once scrolled
    /// to, and nothing sticks out. Returns the texts.
    fn read_card(&mut self, what: &str) -> Vec<String> {
        for w in self.0.overflow_warnings() {
            let w = format!("{w:?}");
            assert!(!w.contains("decision"), "{what}: {w}");
        }
        let on_card = |ui: &Ui| {
            let all = ui.0.elements();
            let on = |e: &rune::ElementInfo| {
                e.path.contains("decision")
                    && e.key.as_ref().is_some_and(|k| k.starts_with("text-"))
            };
            all.into_iter().filter(on).collect::<Vec<_>>()
        };
        let texts = on_card(self);
        assert!(texts.len() > 3, "{what}: {} texts", texts.len());
        for (n, text) in texts.iter().enumerate() {
            let key = text.key.clone().unwrap();
            self.0.update(move |_, tx| tx.scroll_into_view(key));
            self.0.frame(0.0);
            self.0.frame(1.0);
            self.0.frame(1.0);
            let all = self.0.elements();
            let pane = all
                .iter()
                .find(|e| e.key.as_ref().is_some_and(|k| k.starts_with("card-")));
            let [left, _, w, _] = pane.unwrap().rect;
            let e = &on_card(self)[n];
            let text = e.text.as_deref().unwrap();
            let start = text.char_indices().last().unwrap().0;
            let [_, y, _, h] = e.rect;
            // Down the last line, from edge to edge: both halves of the last character are there.
            let (from, to) = (e.rect[0].max(left), (e.rect[0] + e.rect[2]).min(left + w));
            let hit = |x: usize| {
                let x = from + x as f32;
                let hit = self.0.text_at_in("decision", x, y + h - 6.0, false)?;
                (hit.path == e.path).then_some(hit.offset)
            };
            let seen: Vec<usize> = (0..=(to - from) as usize).filter_map(hit).collect();
            assert!(
                seen.contains(&start) && seen.contains(&text.len()),
                "{what}: the end of “{text}” is not in sight, {:?} of {left} to {}",
                e.rect,
                left + w
            );
        }
        texts.into_iter().filter_map(|e| e.text).collect()
    }
}

/// Every card in a window of this size, on a screen of this scale.
fn every_text_is_whole(w: f32, h: f32, scale: f32) {
    use serde_json::{Value, json};
    use zack_proto::card::{Base, suggestion};
    let word = "deliveriesinternationalcommunications".repeat(3);
    let suggest = |op: &str, now: Value, input: Value| {
        let card = suggestion(op, &input, Some(&now), Base::Same, &[]);
        let x = Suggested::new(card, "/approve/x".into());
        let mut s = State::mock();
        s.db.inbox.truncate(1);
        let a = &mut s.db.inbox[0];
        a.kind = AskKind::Proposal;
        a.opts = x.options();
        a.suggested = Some(x);
        s
    };
    let of = |name: &str| {
        let mut s = State::mock();
        scenes::SCENES.iter().find(|s| s.0 == name).unwrap().1(&mut s);
        s
    };
    let only = |n: usize, f: &dyn Fn(&mut Ask)| {
        let mut s = State::mock();
        s.db.inbox = vec![s.db.inbox.swap_remove(n)].into();
        f(&mut s.db.inbox[0]);
        s.item = Some(s.db.inbox[0].id.clone());
        s
    };
    let project = |end: u8| {
        let slug = format!("{word}{end}");
        let now = json!({"id": "x", "slug": slug, "name": "Widgets", "health": "unknown"});
        let input = json!({"id": "x", "expected": "1", "slug": slug, "name": "Widgets",
            "health": "at_risk"});
        (suggest("project.save", now, input), slug)
    };
    let a63 = "A".repeat(63);
    let (one, two) = (format!("{a63}1"), format!("{a63}2"));
    let show = |what: &str, s: State, expected: &[&str]| {
        let what = format!("{what} at {w}x{h}, {scale}");
        let mut rt = Runtime::new(s, views::view, (w, h), Env::new(true, scale));
        rt.frame(0.0);
        let mut ui = Ui(rt);
        ui.rest();
        let texts = ui.read_card(&what);
        for x in expected {
            assert!(
                texts.iter().any(|t| t.contains(x)),
                "{what}: no “{x}”: {texts:?}"
            );
        }
        // What wraps always fits. The way out through the browser is for windows without room.
        let a = &ui.s().db.inbox[0];
        assert!(!ui.s().cut(a), "{what}");
    };
    let (from, to) = ("Approve payment EUR 1000", "Approve payment EUR 1999");
    show("price", of("card-price"), &[from, to]);
    let now = json!({"id": "x", "number": 42, "title": "Old", "body": one});
    let input = json!({"id": "x", "expected": "1", "patch": {"body": two}});
    show(
        "long word",
        suggest("issue.update", now, input),
        &[&one, &two],
    );
    for end in [1, 2] {
        let (s, slug) = project(end);
        show("project", s, &[&slug]);
    }
    let names = ["DELIVERIES_1", "international deliveries"];
    show("handoff", of("card-handoff"), &names);
    show(
        "answers",
        of("card-answers"),
        &["example.com/0", "example.com/2"],
    );
    show(
        "finished",
        of("card-finished"),
        &["too old.", "All green", "Closes Z-42"],
    );
    let keys = only(2, &|a| {
        for k in &mut a.keys {
            k.right = format!("vault/{word}/{}", k.name);
        }
    });
    show("keys", keys, &["/NEON_BRANCH_KEY", "/SENTRY_AUTH_TOKEN"]);
    let single = only(1, &|a| {
        a.q = format!("Is it {word}1?");
        a.opts[0].label = format!("{word}1");
        a.opts[1].label = format!("{word}2");
    });
    let ends = [format!("{word}1"), format!("{word}2")];
    show("answer", single, &[&ends[0], &ends[1]]);
    for n in 0..4 {
        show("demo", only(n, &|_| {}), &[]);
    }
}
#[test]
fn a_small_window_shows_the_last_character_of_every_text() {
    every_text_is_whole(960.0, 600.0, 1.0);
}
#[test]
fn a_large_window_shows_the_last_character_of_every_text() {
    every_text_is_whole(1440.0, 900.0, 1.0);
}
#[test]
fn a_small_window_at_160_percent_shows_the_last_character_of_every_text() {
    every_text_is_whole(960.0, 600.0, 1.6);
}
#[test]
fn a_screen_of_1440_by_900_at_160_percent_shows_the_last_character_of_every_text() {
    every_text_is_whole(900.0, 562.5, 1.6);
}

#[test]
fn every_milestone_stands_on_its_date() {
    let ui = scene("projects-roadmap");
    let (all, d, span) = (ui.0.elements(), &ui.s().db, ui.s().span);
    let chart = all.iter().find(|e| e.key.as_deref() == Some("chart"));
    let [x, _, w, _] = chart.unwrap().rect;
    for m in d.projects.iter().flat_map(|p| &p.ms) {
        let name = format!("{}, {}", m.name, m.date);
        let mark = all.iter().find(|e| e.label.as_deref() == Some(&*name));
        let r = mark.unwrap().rect;
        let (at, date) = (
            r[0] + r[2] / 2.0,
            x + w * (m.day as f32 - span.from) / span.days,
        );
        assert!((at - date).abs() <= 0.5, "{name}: {at} instead of {date}");
    }
}

#[test]
fn a_project_shows_what_was_said_elsewhere() {
    let mut ui = scene("project-heard");
    let lines = |ui: &Ui| {
        let all = ui.0.elements();
        let keys = all.iter().filter_map(|e| e.key.clone());
        keys.filter(|k| k.starts_with("heard-")).count()
    };
    let reads = |ui: &Ui, words: &str| {
        let all = ui.0.elements();
        all.iter().any(|e| e.text.as_deref() == Some(words))
    };
    assert_eq!(lines(&ui), 5);
    let first = ui.label("heard-0");
    assert!(first.ends_with(", Mara, Slack, 4m"), "{first}");
    ui.0.update(|s, _| s.apply(Act::AllHeard(true)));
    ui.0.frame(0.0);
    ui.0.frame(0.0);
    assert_eq!(lines(&ui), 7);
    assert!(reads(&ui, "Show fewer") && !reads(&ui, "Show older"));
    // While older ones are missing, nothing says that these are all.
    ui.0.update(|s, _| s.heard = s.heard.take().map(|h| h.out_of(101)));
    ui.0.frame(0.0);
    assert!(reads(&ui, "Show older") && reads(&ui, "The newest 7 of 101"));
    ui.0.update(|s, _| s.apply(Act::AllHeard(false)));
    ui.0.frame(0.0);
    ui.0.frame(0.0);
    assert!(reads(&ui, "Show the newest 7 of 101") && !reads(&ui, "Show all 101"));
    // Another project has said nothing, and then nothing stands there.
    ui.0.update(|s, _| {
        let other = s.db.projects.iter().find(|p| p.id != "checkout");
        let other = other.unwrap().id.clone();
        s.apply(Act::OpenProject(other));
    });
    ui.0.frame(0.0);
    ui.0.frame(0.0);
    assert!(!ui.has("heard") && lines(&ui) == 0);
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

/// The keys of a request carry the logos they have in the vault.
#[test]
fn a_key_that_an_agent_asks_for_starts_with_the_logo_of_its_service() {
    let mut ui = Ui::new();
    ui.0.update(|s, _| {
        let ask = s.db.inbox.iter_mut().find(|a| a.id == "i3").unwrap();
        ask.keys[1].name = "deploy/LEDGER_SIGNING_KEY".into();
    });
    ui.run(Act::Item("i3".into()));
    ui.rest();
    let with = ui.words("deploy/CLOUDFLARE_API_TOKEN")[0];
    let without = ui.words("deploy/LEDGER_SIGNING_KEY")[0];
    assert!((with - without - 26.0).abs() <= 0.5, "{with} {without}");
}

#[test]
fn what_a_key_may_do_starts_under_the_last_use() {
    let ui = scene("vault-dark");
    let x = ui.words("Never used")[0];
    assert!((ui.words("Signs exports")[0] - x).abs() <= 0.5);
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

/// A dialog that holds something typed keeps everything else away, and never its own way on.
#[test]
fn every_dialog_takes_its_own_buttons_and_keys() {
    let page = Pending {
        key: "one".into(),
        op: "page.save".into(),
        input: serde_json::json!({"id": "x", "title": "Mine", "markdown": "My words"}),
        base_rev: "1".into(),
    };
    let issue = "Z-42".to_string();
    let mut search = State::mock();
    search.pick_first();
    let all = [
        search.ov.take().unwrap(),
        Overlay::Peek { id: issue.clone() },
        Overlay::Theme,
        Overlay::Conflict(Box::new(page.into())),
        Overlay::Evidence,
        Overlay::NewIssue,
        Overlay::NewProject,
        Overlay::Keys,
        Overlay::Adding,
        Overlay::Connect,
        Overlay::ViewForm,
        Overlay::Question { issue },
    ];
    let enter = || (Key::Enter, Mods::default());
    let send = || (Key::Enter, cmd(true));
    // A new dialog needs its keys here, and a place in the list above.
    let keys = |ov: &Overlay| match ov {
        Overlay::NewIssue | Overlay::NewProject => vec![enter(), send()],
        Overlay::Palette { .. } | Overlay::Peek { .. } | Overlay::Menu(_) | Overlay::Connect => {
            vec![enter()]
        }
        Overlay::ViewForm => vec![enter()],
        // These need an issue, a project or a file, and have their own tests.
        Overlay::Props(_)
        | Overlay::Plan(_)
        | Overlay::File(_)
        | Overlay::Import(_)
        | Overlay::Pad
        | Overlay::Crm(_) => vec![],
        Overlay::Evidence | Overlay::Question { .. } => vec![send()],
        Overlay::Theme | Overlay::Conflict(_) | Overlay::Keys | Overlay::Adding => vec![],
    };
    let open = |ov: &Overlay| {
        let mut ui = Ui::new();
        ui.0.update(|s, _| {
            for field in [
                &mut s.draft.title,
                &mut s.draft.desc,
                &mut s.question,
                &mut s.evidence,
                &mut s.lists.form.name,
            ] {
                field.text = "Something typed".into();
            }
            s.source_ref.text = "Z-1".into();
            // Refused before anybody is asked.
            s.server.text = "http://zack.example".into();
            s.ov = Some(ov.clone());
        });
        ui.rest();
        ui
    };
    let buttons = |ui: &Ui| -> Vec<(String, [f32; 4])> {
        let all = ui.0.elements();
        let Some(dialog) = all.iter().find(|e| e.role == "dialog") else {
            return vec![];
        };
        let inside =
            |e: &&rune::ElementInfo| e.role == "button" && e.path.starts_with(&dialog.path);
        let found = all.iter().filter(inside);
        found
            .map(|e| (e.accessible_name.clone().unwrap_or_default(), e.rect))
            .collect()
    };
    let took = |ui: &Ui, what: &str| {
        let said = ui.label("toast");
        assert!(!said.starts_with("Finish or close"), "{what}: {said}");
    };
    let (mut pressed, mut sent) = (vec![], 0);
    for ov in &all {
        let name = format!("{ov:?}");
        let name = name.split([' ', '(']).next().unwrap();
        for (label, [x, y, w, h]) in buttons(&open(ov)) {
            let what = format!("{name}, {label}");
            let mut ui = open(ov);
            ui.0.pointer_down(x + w / 2.0, y + h / 2.0);
            ui.0.pointer_up(x + w / 2.0, y + h / 2.0);
            ui.rest();
            took(&ui, &what);
            if matches!(ui.s().ov, Some(Overlay::Menu(_))) {
                ui.key(Key::Enter);
                took(&ui, &format!("{what}, its menu"));
            }
            pressed.push(what);
        }
        for (key, mods) in keys(ov) {
            let mut ui = open(ov);
            if matches!(ov, Overlay::Evidence) {
                // The source comes first, and the note sends as well.
                ui.click("proof-note");
            }
            ui.press(key, mods);
            took(&ui, &format!("{name}, a key"));
            let same = ui.s().ov.as_ref().map(std::mem::discriminant);
            let all = ui.0.elements();
            let focus = all.iter().find(|e| e.focused).and_then(|e| e.key.clone());
            assert_ne!(
                same,
                Some(std::mem::discriminant(ov)),
                "{name} did nothing, in {focus:?}: {}",
                ui.label("toast")
            );
            sent += 1;
        }
    }
    assert_eq!(sent, 10);
    // The main button of each dialog that holds something, so that none is overlooked.
    for main in [
        "Conflict, Copy draft",
        "Conflict, Close",
        "Evidence, Send",
        "NewIssue, Create",
        "NewProject, Create",
        "Connect, Sign in",
        "ViewForm, Save view",
        "Question, Ask",
    ] {
        let found = pressed.iter().any(|p| p.starts_with(main));
        assert!(found, "{main} in {pressed:?}");
    }
}

/// What Zack says is said once. All of it is on screen, also in the smallest window.
#[test]
fn a_message_is_never_cut() {
    let (w, h) = (960.0, 600.0);
    for (text, one_line) in [
        ("Link copied", true),
        (
            "Not saved. Check disk space and try again. The window stays open until it is saved.",
            false,
        ),
        (
            "Your new issue, new project and comment are not sent. Restart again to discard it.",
            false,
        ),
    ] {
        // It floats, except in the Inbox, where it has a place of its own.
        for (act, screen) in [
            (ToastAct::None, Screen::Issues),
            (ToastAct::Undo, Screen::Issues),
            (ToastAct::None, Screen::Inbox),
            (ToastAct::Undo, Screen::Inbox),
        ] {
            let mut ui = Ui::sized(w, h);
            ui.0.update(|s, tx| s.run(Act::Go(screen), tx));
            // The mark of a warning takes room that the words do not lose.
            ui.0.update(|s, _| match one_line {
                true => s.say(text, act.clone()),
                false => s.warn(text, act.clone()),
            });
            ui.rest();
            let all = ui.0.elements();
            let toast = all.iter().find(|e| e.key.as_deref() == Some("toast"));
            let words = all.iter().find(|e| e.text.as_deref() == Some(text));
            let (toast, words) = (toast.unwrap().rect, words.unwrap());
            assert!(!words.text_cut, "{text}");
            let [_, high] = words.text_size.unwrap();
            assert!(
                high <= words.rect[3] + 0.5,
                "{text}: {high}, {:?}",
                words.rect
            );
            assert!(
                words.rect[1] >= toast[1] && words.rect[1] + words.rect[3] <= toast[1] + toast[3]
            );
            assert!(
                toast[0] >= 0.0 && toast[1] + toast[3] <= h && toast[2] <= 520.5,
                "{toast:?}"
            );
            if screen == Screen::Inbox {
                let foot = all.iter().find(|e| e.key.as_deref() == Some("foot"));
                let foot = foot.unwrap().rect;
                assert!(toast[1] >= foot[1] && toast[1] + toast[3] <= foot[1] + foot[3]);
            } else {
                assert_eq!(toast[3] < 45.0, one_line, "{text}: {toast:?}");
            }
        }
    }
}

/// Every surface that floats takes what happens on it. No press, wheel turn or pointer reaches the
/// rows below.
#[test]
fn nothing_goes_through_what_floats() {
    const CONTROLS: [&str; 10] = [
        "button",
        "tab",
        "option",
        "menuitem",
        "menuitemradio",
        "textbox",
        "combobox",
        "radio",
        "checkbox",
        "link",
    ];
    type Open = fn(&mut State, &mut rune::Tx);
    let all: [(&str, Screen, &str, Open); 13] = [
        ("message", Screen::Issues, "toast", |s, _| {
            s.say("Link copied", ToastAct::Undo)
        }),
        ("message in the Inbox", Screen::Inbox, "toast", |s, _| {
            s.say("Link copied", ToastAct::Undo)
        }),
        ("message over a dialog", Screen::Inbox, "toast", |s, _| {
            s.ov = Some(Overlay::Keys);
            s.say("Link copied", ToastAct::Undo);
        }),
        ("selection", Screen::Issues, "capsule", |s, _| {
            s.sel = s.order().into_iter().take(2).collect();
        }),
        ("issue", Screen::Issues, "inspector", |s, _| {
            s.open = Some("Z-42".into());
        }),
        ("team", Screen::Issues, "team", |s, _| s.team = true),
        ("theme", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::Theme)
        }),
        ("palette", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::Palette {
                pick: String::new(),
            });
        }),
        ("peek", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::Peek { id: "Z-42".into() });
        }),
        ("keys", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::Keys)
        }),
        ("new issue", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::NewIssue)
        }),
        ("menu", Screen::Issues, "menu", |s, tx| {
            s.sel = s.order().into_iter().take(2).collect();
            let ids = s.sel.iter().cloned().collect();
            s.run(Act::PropMenu(Prop::Priority, ids), tx);
        }),
        ("proof", Screen::Issues, "dialog", |s, _| {
            s.ov = Some(Overlay::Evidence)
        }),
    ];
    let mut through = vec![];
    for (name, screen, surface, open) in all {
        let mut ui = Ui::sized(960.0, 600.0);
        ui.0.update(|s, tx| s.run(Act::Go(screen), tx));
        ui.rest();
        ui.0.update(open);
        ui.rest();
        ui.rest();
        let state = |ui: &Ui| {
            let s = ui.s();
            (
                (s.open.clone(), s.cur.clone(), s.sel.clone(), s.team),
                (s.item.clone(), s.screen, s.db.inbox.len()),
                s.ov.as_ref().map(std::mem::discriminant),
                s.toast.as_ref().map(|t| t.text.clone()),
                ui.0.scroll_offset_f64("issues"),
            )
        };
        let before = state(&ui);
        let mut tried = 0;
        for (nx, ny) in (0..12).flat_map(|x| (0..8).map(move |y| (x, y))) {
            // What is on it can scroll, so its own controls are looked up each time.
            let all = ui.0.elements();
            let on =
                |e: &&rune::ElementInfo| e.key.as_deref() == Some(surface) || e.role == surface;
            let on = all.iter().find(on).unwrap_or_else(|| panic!("no {name}"));
            // Not on the round corners.
            let [left, top, w, h] = on.rect;
            let x = left + 5.0 + (w - 10.0) * nx as f32 / 11.0;
            let y = top + 5.0 + (h - 10.0) * ny as f32 / 7.0;
            let own = |e: &rune::ElementInfo| {
                let [l, t, w, h] = e.rect;
                e.path != on.path
                    && e.path.starts_with(&on.path)
                    && (e.focusable || CONTROLS.contains(&e.role))
                    && (l - 1.0..=l + w + 1.0).contains(&x)
                    && (t - 1.0..=t + h + 1.0).contains(&y)
            };
            if all.iter().any(own) || !(0.0..600.0).contains(&y) {
                continue;
            }
            tried += 1;
            ui.0.pointer_move(x, y);
            ui.0.frame(0.0);
            ui.0.pointer_down(x, y);
            ui.0.pointer_up(x, y);
            ui.0.frame(1.0);
            for way in [80.0, -80.0] {
                ui.0.wheel(x, y, way);
                // It glides.
                ui.0.frame(1.0 / 60.0);
                ui.0.frame(1.0);
            }
            if state(&ui) != before {
                through.push(format!("{name} at {x}, {y}"));
                break;
            }
        }
        assert!(tried > 0 || !through.is_empty(), "{name}: {tried}");
    }
    assert!(through.is_empty(), "{through:#?}");
}
/// A build that knows no server asks for the address at once, and asks nobody before.
#[test]
fn without_a_known_server_the_first_screen_has_the_address_field() {
    let mut ui = Ui::of(State::welcome(None, None), 960.0, 600.0);
    ui.words("Welcome to Zack");
    assert!(ui.has("server") && ui.has("sign-in"));
    // It has the focus, so nobody has to find it first.
    ui.keys("zack.example");
    assert_eq!(ui.s().server.text, "zack.example");
    ui.0.update(|s, _| s.server.text.clear());
    // The whole field takes a click, also the part beside the text.
    let all = ui.0.elements();
    let input = all.iter().find(|e| e.key.as_deref() == Some("server"));
    let [x, y, w, h] = input.unwrap().rect;
    for (x, y) in [(x - 5.0, y + h / 2.0), (x + w + 4.0, y + h / 2.0)] {
        ui.0.update(|_, tx| tx.blur());
        ui.0.frame(1.0 / 60.0);
        assert!(!ui.s().server.focused);
        ui.0.pointer_down(x, y);
        ui.0.pointer_up(x, y);
        ui.0.frame(1.0 / 60.0);
        assert!(ui.s().server.focused);
    }
    ui.0.update(|s, tx| s.run(Act::SignIn, tx));
    ui.0.frame(0.0);
    let w = ui.s().welcome.as_ref().unwrap();
    assert!(w.origin.is_none() && w.ask);
    // The press did something: it says what is missing.
    ui.words("Type the address of your team's server first.");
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
    scene("welcome-agents").words("Agents connected");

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
/// Whoever sits here sees on every screen that an agent works on this computer, with a button that ends it.
#[test]
fn an_agent_from_another_computer_stays_in_sight() {
    let mut s = State::mock();
    s.agents_here = vec![zack_app::signin::Visitor {
        name: "web-1".into(),
        profile: "one".into(),
    }];
    let mut ui = Ui::of(s, 960.0, 600.0);
    for screen in [Screen::Issues, Screen::Agents, Screen::Inbox] {
        ui.0.update(|s, tx| s.run(Act::Go(screen), tx));
        ui.0.frame(0.0);
        let text = "An agent from web-1 works on this computer";
        assert_eq!(ui.label("agent-here-web-1"), text);
        ui.words("Stop");
    }
    ui.0.update(|s, _| s.agents_here.clear());
    ui.0.frame(0.0);
    assert!(!ui.has("agent-here-web-1"));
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

// ── Contacts ───────────────────────────────────────────────────────────────

impl Ui {
    fn contact(&self, name: &str) -> &Contact {
        let all = &self.s().db.contacts;
        all.iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("no contact {name}"))
    }
    /// What was said with somebody, the last first.
    fn notes(&self, name: &str) -> Vec<&zack_app::model::Note> {
        self.s().db.notes_of(&self.contact(name).id)
    }
    fn type_into(&mut self, key: &str, text: &str) {
        self.click(key);
        self.keys(text);
        self.press(Key::Enter, cmd(key == "contact-note"));
        self.0.frame(1.0 / 60.0);
    }
}

#[test]
fn the_empty_contact_list_keeps_both_layouts_in_a_narrow_window() {
    let mut ui = Ui::sized(390.0, 844.0);
    ui.0.update(|s, tx| s.run(Act::OpenProject("importer".into()), tx));
    ui.rest();
    let [x, y, w, h] = ui.words("Contacts");
    ui.0.pointer_down(x + w * 0.5, y + h * 0.5);
    ui.0.pointer_up(x + w * 0.5, y + h * 0.5);
    ui.rest();
    ui.words("No contacts yet");
    assert!(ui.words("Importer")[2] > 0.0);
    let elements = ui.0.elements();
    let board = elements
        .iter()
        .find(|e| e.label.as_deref() == Some("Board"))
        .unwrap();
    let [x, y, w, h] = board.rect;
    assert!(x + w <= 390.0, "Board is clipped");
    ui.0.pointer_down(x + w * 0.5, y + h * 0.5);
    ui.0.pointer_up(x + w * 0.5, y + h * 0.5);
    ui.rest();
    assert!(ui.s().contacts.board);
    assert!(ui.has("contact-add"));
}

#[test]
fn the_contacts_tab_leads_to_the_first_contact_in_an_empty_project() {
    let mut ui = Ui::new();
    // The sidebar has a line with the same word.
    ui.0.update(|s, _| s.crm.fold = true);
    ui.rest();
    ui.0.update(|s, tx| s.run(Act::OpenProject("importer".into()), tx));
    ui.0.frame(0.0);
    let tabs = |ui: &Ui| {
        let all = ui.0.elements();
        all.iter()
            .filter(|e| e.text.as_deref() == Some("Contacts"))
            .count()
    };
    assert_eq!(tabs(&ui), 1, "nobody looks for them in a menu");
    ui.0.update(|s, _| s.db.off = vec![zack_proto::parts::Part::Contacts]);
    ui.0.frame(0.0);
    assert_eq!(tabs(&ui), 0, "the team turned them off");
    ui.0.update(|s, _| s.db.off = vec![]);
    ui.0.frame(0.0);
    let [x, y, w, h] = ui.words("Contacts");
    ui.0.pointer_down(x + w * 0.5, y + h * 0.5);
    ui.0.pointer_up(x + w * 0.5, y + h * 0.5);
    ui.0.frame(1.0 / 60.0);
    ui.words("No contacts yet");
    ui.click("contact-add");
    ui.keys("Anna Berg, anna@example.com, Example GmbH");
    ui.key(Key::Enter);
    let anna = ui.contact("Anna Berg");
    assert_eq!(
        (&*anna.email, &*anna.company, &*anna.project, anna.stage),
        ("anna@example.com", "Example GmbH", "importer", Stage::Lead)
    );
    assert_eq!(anna.owner, ui.s().db.me);

    // The next one goes the same way. The same address is no second contact.
    ui.keys("Ben");
    ui.key(Key::Enter);
    ui.keys("Maximiliane von Hohenstein-Wittelsbach zu Oberammergau");
    ui.key(Key::Enter);
    assert!(ui.label("toast").ends_with("… added"));
    let count = ui.s().db.contacts.len();
    ui.keys("anna@example.com");
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.contacts.len(), count);
    assert_eq!(ui.label("toast"), "Anna Berg is already here");
    assert!(ui.has("contact"), "it opens instead");

    ui.0.update(|s, tx| {
        use zack_app::state::contacts::ContactAct;
        s.run(Act::Contact(ContactAct::Tab(false)), tx)
    });
    ui.0.frame(0.0);
    assert_eq!(tabs(&ui), 1);
    assert!(ui.has("project-menu"), "it can still be archived");
}

#[test]
fn the_contact_keeps_the_follow_up_without_creating_an_issue() {
    let mut ui = scene("contacts-list");
    ui.click("contact-sofia");
    let issues = ui.s().db.issues.len();
    ui.type_into("contact-role", "Buyer");
    ui.type_into("contact-website", "shop.example");
    ui.type_into("contact-step", "Call on Friday");
    ui.rest();
    let contact = ui.contact("Sofia Marin");
    assert_eq!(contact.role, "Buyer");
    assert_eq!(contact.website, "shop.example");
    assert_eq!(contact.next_step, "Call");
    assert_eq!(contact.next_on.unwrap().to_string(), "2027-01-01");
    assert!(contact.next.is_empty());
    assert_eq!(ui.s().db.issues.len(), issues);
    ui.key(Key::Escape);
    ui.rest();
    assert_eq!(
        ui.s().stage_lists()[Stage::Lead as usize]
            .first()
            .unwrap()
            .name,
        "Sofia Marin"
    );
    ui.click("contact-sofia");
    ui.rest();
    ui.click("contact-edit-step");
    ui.rest();
    assert_eq!(ui.s().contacts.step.text, "Call 2027-01-01");
    ui.0.update(|s, _| s.contacts.step = rune::TextEdit::new("Send quote"));
    ui.rest();
    ui.click("contact-save-step");
    ui.rest();
    let contact = ui.contact("Sofia Marin");
    assert_eq!(contact.next_step, "Send quote");
    assert!(contact.next_on.is_none());
    ui.click("contact-clear-step");
    ui.rest();
    assert!(ui.contact("Sofia Marin").next_step.is_empty());
    assert!(ui.has("contact-step"));
    assert_eq!(ui.s().db.issues.len(), issues);
}

#[test]
fn a_next_step_can_still_be_an_ordinary_issue() {
    let mut ui = scene("contacts-list");
    ui.click("contact-sofia");
    let issues = ui.s().db.issues.len();
    ui.click("contact-step");
    ui.keys("Send the offer on Friday");
    ui.click("contact-create-issue");
    let s = ui.s();
    assert_eq!(s.db.issues.len(), issues + 1);
    let step = s.db.issue(&ui.contact("Sofia Marin").next).unwrap();
    assert_eq!(step.title, "Sofia Marin: Send the offer");
    assert_eq!(step.due.as_ref().unwrap().label, "Jan 1");
    assert_eq!((step.side, &*step.project), (Side::Sales, "checkout"));
    assert!(ui.has("contact-next") && !ui.has("contact-step"));

    // Done, and the line is free for what follows.
    let id = step.id.clone();
    ui.0.update(|s, _| s.db.issue_mut(&id).unwrap().st = St::Done);
    ui.0.frame(0.0);
    assert!(ui.has("contact-step"));
}

#[test]
fn only_a_product_tells_sales_from_product_work() {
    let mut ui = scene("contacts-open");
    ui.0.update(|s, _| {
        let all = s.db.projects.iter_mut();
        all.for_each(|p| p.product = false);
        s.db.contact_mut("lena").unwrap().next.clear();
    });
    ui.0.frame(0.0);
    ui.click("contact-step");
    ui.keys("Call back");
    ui.click("contact-create-issue");
    let step = ui.s().db.issue(&ui.contact("Lena Vogt").next).unwrap();
    assert_eq!(step.side, Side::Product);
}

#[test]
fn a_name_in_the_palette_finds_the_person_first() {
    let mut ui = scene("contacts-open");
    let cmd = Mods {
        cmd: true,
        ..Mods::default()
    };
    ui.key(Key::Escape);
    ui.0.update(|s, _| {
        Arc::make_mut(&mut s.db.issues[0]).title = "Sofia Marin: Send the offer".into()
    });
    for (typed, first) in [
        ("sofia", "Sofia Marin, Marin Books"),
        ("send the offer", "Z-"),
    ] {
        ui.press(Key::Command('k'), cmd);
        ui.0.frame(1.0 / 60.0);
        ui.keys(typed);
        assert!(ui.first_result().starts_with(first), "{typed}");
        ui.key(Key::Escape);
    }
}

/// The field for a note grows with its words. A message stands above it, also at twice the text size,
/// where the window has half the room.
#[test]
fn a_message_never_lies_on_a_long_note() {
    for size in [(1440.0, 900.0), (720.0, 450.0), (960.0, 600.0)] {
        for lines in [1, 6, 20] {
            let mut ui = scene("contacts-open");
            ui.0.set_viewport(size, 1.0);
            let note = vec!["Wants a call."; lines].join("\n");
            ui.0.update(|s, _| s.contacts.note = rune::TextEdit::new(note));
            ui.0.update(|s, _| s.say("Moved to Offer", ToastAct::Undo));
            ui.rest();
            let all = ui.0.elements();
            let at = |key: &str| {
                all.iter()
                    .find(|e| e.key.as_deref() == Some(key))
                    .unwrap()
                    .rect
            };
            let (toast, field) = (at("toast"), at("contact-note"));
            assert!(
                toast[1] >= 0.0 && toast[1] + toast[3] <= field[1],
                "{size:?} {lines}: {toast:?} {field:?}"
            );
        }
    }
}

#[test]
fn a_contact_moves_and_keeps_notes_by_keyboard_and_undo_takes_each_back() {
    let mut ui = scene("contacts-list");
    // The first one of the list is Sofia, a lead.
    ui.keys("s");
    ui.keys("3");
    assert_eq!(ui.contact("Sofia Marin").stage, Stage::Offer);
    ui.keys("z");
    assert_eq!(ui.contact("Sofia Marin").stage, Stage::Lead);

    ui.key(Key::Enter);
    assert!(ui.has("contact"));
    ui.type_into("contact-note", "Wants a call in January.");
    let note = ui.notes("Sofia Marin")[0];
    assert_eq!(
        (&*note.text, note.kind),
        ("Wants a call in January.", NoteKind::Note)
    );

    // A meeting asks who was there and knows the likely answer.
    ui.0.update(|s, tx| {
        use zack_app::state::contacts::ContactAct;
        s.run(Act::Contact(ContactAct::Meeting(true)), tx)
    });
    ui.0.frame(0.0);
    ui.0.frame(0.0);
    ui.click("contact-day");
    ui.keys("2");
    ui.type_into("contact-note", "Two shops, starts in March.");
    // It was yesterday, so it stands below the note of today.
    let note = ui.notes("Sofia Marin")[1];
    assert_eq!(note.kind, NoteKind::Meeting);
    assert_eq!(
        (&*ui.s().day_of(note.at), note.with[0].as_str()),
        ("Dec 26", "Sofia Marin")
    );
    assert_eq!(note.with.len(), 2);

    // Esc leaves the field first, then the contact, and Z takes back one note at a time.
    ui.key(Key::Escape);
    assert!(ui.has("contact"));
    ui.key(Key::Escape);
    assert!(!ui.has("contact"));
    let had = ui.notes("Sofia Marin").len();
    ui.keys("z");
    assert_eq!(ui.notes("Sofia Marin").len(), had - 1);
    ui.keys("z");
    assert_eq!(ui.notes("Sofia Marin").len(), had - 2);
}

#[test]
fn fields_of_a_contact_are_saved_when_left() {
    let mut ui = scene("contacts-open");
    ui.type_into("contact-phone", "1");
    assert!(ui.contact("Lena Vogt").phone.contains('1'));
    // An empty company is allowed, an empty name is not.
    ui.0.update(|s, _| {
        s.contacts.company.clear();
        s.contacts.name.clear();
        s.commit_inspector();
    });
    let lena = ui.contact("Lena Vogt");
    assert!(lena.company.is_empty());
    // The fields show what was kept, so the next save brings nothing else back.
    ui.0.update(|s, _| {
        assert_eq!(s.contacts.name.text, "Lena Vogt");
        s.contacts.phone.text = "1".repeat(70);
        s.commit_inspector();
        assert_eq!(s.contacts.phone.text, "1".repeat(60));
    });
    assert_eq!(ui.contact("Lena Vogt").phone, "1".repeat(60));
    // Mara looks after Lena. Whoever added a contact makes it private once it is theirs.
    ui.0.update(|s, _| s.db.contact_mut("lena").unwrap().owner = "leo".into());
    ui.click("contact-more");
    ui.keys("1");
    assert!(ui.contact("Lena Vogt").private);
    ui.click("contact-more");
    ui.keys("2");
    assert!(ui.s().db.contact("lena").is_none());
    assert!(!ui.has("contact"));
    ui.keys("z");
    assert!(ui.s().db.contact("lena").is_some());
}

#[test]
fn typing_in_one_field_leaves_the_others_to_a_colleague() {
    let mut ui = scene("contacts-open");
    ui.0.update(|s, _| {
        s.contacts.phone.text = "+49 30 999888".into();
        let mut db = s.db.clone();
        let theirs = db.contact_mut("lena").unwrap();
        (theirs.company, theirs.phone) = ("Vogt & Sons".into(), "0".into());
        s.replace_db(db);
        assert_eq!(s.contacts.company.text, "Vogt & Sons", "the news shows");
        assert_eq!(s.contacts.phone.text, "+49 30 999888", "the typing stays");
        s.commit_inspector();
    });
    let lena = ui.contact("Lena Vogt");
    assert_eq!(
        (&*lena.company, &*lena.phone),
        ("Vogt & Sons", "+49 30 999888")
    );
    // What was saved is no longer typing: undo shows in the field as well.
    ui.key(Key::Escape);
    ui.keys("z");
    ui.0.update(|s, tx| {
        use zack_app::state::contacts::ContactAct;
        s.run(Act::Contact(ContactAct::Open("lena".into())), tx)
    });
    assert_eq!(ui.s().contacts.phone.text, "0");
}

#[test]
fn several_pasted_lines_are_several_contacts_and_one_undo() {
    let mut ui = scene("contacts-list");
    let had = ui.s().db.contacts.len();
    ui.click("contact-add");
    ui.0.paste("Anna, anna@example.com, met at a fair\nBen\nLena, Lena@Example.com\n");
    ui.0.frame(1.0 / 60.0);
    ui.key(Key::Enter);
    assert_eq!(ui.s().db.contacts.len(), had + 2);
    assert_eq!(
        ui.label("toast"),
        "2 contacts added, Lena Vogt is already here"
    );
    assert_eq!(ui.notes("Anna")[0].text, "met at a fair");
    ui.key(Key::Escape);
    ui.keys("z");
    assert_eq!(ui.s().db.contacts.len(), had);
    // A whole document in the clipboard is a mistake.
    ui.0.update(|s, _| {
        s.contacts.add.text = "x\n".repeat(101);
        s.apply(Act::Contact(zack_app::state::contacts::ContactAct::Add));
    });
    assert_eq!(ui.s().db.contacts.len(), had);
    assert!(!ui.s().contacts.add.text.is_empty(), "nothing gets lost");
}

#[test]
fn c_creates_an_issue_and_n_a_contact() {
    let mut ui = scene("contacts-list");
    ui.keys("c");
    assert!(matches!(ui.s().ov, Some(Overlay::NewIssue)));
    ui.key(Key::Escape);
    ui.keys("n");
    ui.0.frame(1.0 / 60.0);
    ui.keys("Anna");
    ui.key(Key::Enter);
    assert_eq!(ui.contact("Anna").stage, Stage::Lead);
    // The shortcut sheet says so.
    ui.key(Key::Escape);
    ui.keys("?");
    ui.0.frame(1.0 / 60.0);
    let all = ui.0.elements();
    let said = |x: &str| all.iter().any(|e| e.text.as_deref() == Some(x));
    assert!(said("Add contact") && said("New issue"));
}

#[test]
fn a_note_is_changed_by_its_author_and_removed_by_the_keeper_too() {
    use zack_app::state::contacts::ContactAct;
    let items = |ui: &mut Ui, id: &str| {
        ui.click(&format!("note-more-{id}"));
        let Some(Overlay::Menu(m)) = &ui.s().ov else {
            panic!("no menu")
        };
        let l: Vec<String> = m.items.iter().map(|i| i.text.clone()).collect();
        l
    };
    let said = |ui: &Ui| {
        let all = ui.notes("Lena Vogt");
        let one = all.iter().find(|n| n.id == "mara Dec 9");
        one.unwrap().text.clone()
    };
    // Lena is looked after by Mara. Leo wrote none of her notes.
    // High enough that every note is in sight.
    let mut ui = show("contacts-open", Ui::sized(1440.0, 1400.0));
    assert!(!ui.has("note-more-mara Dec 9"));
    ui.0.update(|s, _| s.db.me = "mara".into());
    ui.0.frame(0.0);
    // Her agent speaks for her.
    assert_eq!(items(&mut ui, "claude-mara Dec 22"), ["Edit", "Remove"]);
    ui.key(Key::Escape);
    assert_eq!(items(&mut ui, "mara Dec 9"), ["Edit", "Remove"]);
    ui.keys("1");
    ui.0.frame(1.0 / 60.0);
    ui.keys(" In May.");
    ui.key(Key::Enter);
    let text = "Found us through the trade fair. Two shops, one online store. In May.";
    assert_eq!(said(&ui), text);
    ui.0.frame(1.0 / 60.0);
    assert!(!ui.has("contact-fix"));
    ui.keys("z");
    assert_ne!(said(&ui), text);

    // An emptied note keeps its words: removing is its own act.
    ui.0.update(|s, _| {
        s.apply(Act::Contact(ContactAct::FixNote("mara Dec 9".into())));
        s.contacts.words.clear();
        s.commit_inspector();
    });
    assert!(!said(&ui).is_empty());

    // Whoever looks after the contact removes the note of a colleague, but does not rewrite it.
    ui.0.update(|s, _| {
        s.db.me = "leo".into();
        s.db.contact_mut("lena").unwrap().owner.clear();
    });
    ui.0.frame(0.0);
    assert_eq!(items(&mut ui, "mara Dec 9"), ["Remove"]);
    let had = ui.notes("Lena Vogt").len();
    ui.keys("1");
    assert_eq!(ui.notes("Lena Vogt").len(), had - 1);
    ui.keys("z");
    assert_eq!(ui.notes("Lena Vogt").len(), had);
}

#[test]
fn a_private_contact_is_offered_to_nobody_else() {
    use zack_app::state::contacts::ContactAct::*;
    let mut s = State::mock();
    s.apply(Act::OpenProject("checkout".into()));
    let texts = |s: &mut State, a| {
        s.apply(Act::Contact(a));
        let Some(Overlay::Menu(m)) = s.ov.take() else {
            panic!("no menu")
        };
        m.items.into_iter().map(|i| i.text).collect::<Vec<_>>()
    };
    // Mara looks after Lena, so nobody makes Lena private.
    assert_eq!(
        texts(&mut s, MoreMenu("lena".into())),
        ["Remove from project"]
    );
    assert!(texts(&mut s, OwnerMenu("sofia".into())).len() > 1);
    let more = texts(&mut s, MoreMenu("sofia".into()));
    assert_eq!(more, ["Make private", "Remove from project"]);
    s.apply(Act::Contact(Private("sofia".into(), true)));
    assert_eq!(texts(&mut s, OwnerMenu("sofia".into())), ["Leo"]);
    let more = texts(&mut s, MoreMenu("sofia".into()));
    assert_eq!(more[0], "Share with everyone");
}

#[test]
fn the_contact_board_works_by_keyboard() {
    let mut ui = scene("contacts-board");
    ui.key(Key::Right);
    ui.key(Key::Right);
    assert_eq!(ui.s().contacts.cur, "tom");
    ui.key(Key::Left);
    assert_eq!(ui.s().contacts.cur, "lena");
    ui.keys("v");
    assert!(!ui.s().contacts.board);
}

#[test]
fn long_and_missing_contact_fields_stay_inside_the_window() {
    let long = "Maximiliane-Alexandra von Hohenstein-Wittelsbach ".repeat(3);
    for (w, h) in [(960.0, 600.0), (1440.0, 900.0)] {
        for (board, open) in [(false, false), (true, false), (false, true)] {
            let mut s = State::mock();
            for c in s.db.contacts.iter_mut().map(Arc::make_mut) {
                if c.id == "lena" {
                    (c.name, c.company) = (long.trim().into(), long.trim().into());
                } else {
                    (c.company, c.email, c.owner, c.next) = Default::default();
                }
            }
            s.apply(Act::OpenProject("checkout".into()));
            use zack_app::state::contacts::ContactAct::*;
            s.apply(Act::Contact(Tab(true)));
            s.apply(Act::Contact(Board(board)));
            if open {
                s.apply(Act::Contact(Open("lena".into())));
            }
            let mut ui = Ui::of(s, w, h);
            ui.0.frame(0.0);
            if open {
                let all = ui.0.elements();
                let of = |key: &str| all.iter().find(|e| e.key.as_deref() == Some(key));
                let [company, email] =
                    ["contact-company", "contact-email"].map(|k| of(k).unwrap().rect);
                assert!(
                    company[1] + company[3] <= email[1],
                    "the company runs into the address"
                );
            }
            for e in ui.0.elements() {
                let key = e.key.as_deref().unwrap_or_default();
                if key == "contact-lena" || key == "contact-name" || key == "contact-next" {
                    assert!(e.rect[0] + e.rect[2] <= w, "{key} leaves a {w} window");
                }
            }
        }
    }
}

/// Not a test of right or wrong: prints what one whole frame costs, in CPU time, because a busy
/// machine would only measure itself. Linux only. Run it with `--release`.
#[test]
#[ignore = "a measurement"]
fn how_long_a_frame_takes_with_two_thousand_contacts() {
    let mut s = State::mock();
    let one = s.db.contact("lena").unwrap().clone();
    s.db.contacts = (0..2000)
        .map(|n| Contact {
            id: format!("c{n}"),
            name: format!("Contact number {n}"),
            stage: Stage::ALL[n % 5],
            ..one.clone()
        })
        .map(Arc::new)
        .collect();
    let issue = s.db.issues[0].clone();
    s.db.issues.extend((0..5000).map(|n| {
        let id = format!("Z-{}", 1000 + n);
        Arc::new(Issue {
            id,
            ..(*issue).clone()
        })
    }));
    s.apply(Act::OpenProject("checkout".into()));
    use zack_app::state::contacts::ContactAct::*;
    s.apply(Act::Contact(Tab(true)));
    let mut ui = Ui::of(s, 1440.0, 900.0);
    let cpu = || {
        let all = std::fs::read_to_string("/proc/thread-self/schedstat").unwrap();
        let ns = all.split(' ').next().unwrap().parse::<f64>().unwrap();
        ns / 1e6
    };
    let time = |what: &str, ui: &mut Ui, f: &dyn Fn(&mut Ui, usize)| {
        let mut all: Vec<f64> = (0..60)
            .map(|n| {
                let t = cpu();
                f(ui, n);
                cpu() - t
            })
            .collect();
        all.sort_by(f64::total_cmp);
        println!("{what}: median {:.1} ms, p95 {:.1} ms", all[30], all[57]);
    };
    time("list, next row", &mut ui, &|ui, _| ui.key(Key::Down));
    time("list, open and close", &mut ui, &|ui, n| {
        ui.key(if n % 2 == 0 { Key::Enter } else { Key::Escape })
    });
    time("list, typing a contact", &mut ui, &|ui, n| {
        if n == 0 {
            ui.click("contact-add");
        }
        ui.keys("a");
    });
    ui.key(Key::Escape);
    ui.keys("v");
    time("board, next card", &mut ui, &|ui, _| ui.key(Key::Down));
    ui.0.update(|s, tx| s.run(Act::Go(Screen::Issues), tx));
    ui.0.frame(0.0);
    time(
        "for comparison, 5,000 issues, next row",
        &mut ui,
        &|ui, _| ui.key(Key::Down),
    );
}

#[test]
fn an_answer_cannot_land_on_the_next_question() {
    let mut ui = Ui::new();
    let question = |key: &str, rev: &str| {
        Overlay::Conflict(Box::new(Pending {
        key:key.into(), op:"project.save".into(), base_rev:rev.into(),
        input:serde_json::json!({"id":"missing","expected":rev,"name":"Shop","goal":"Keep these words"}),
    }.into()))
    };
    ui.0.update(|s, _| s.ov = Some(question("first", "1")));
    ui.rest();
    ui.words("It is not there any more.");
    ui.words("Copy draft");
    assert!(!ui.has("retry-first"));
    let (x, y) = ui.0.find("keep-first").unwrap();
    ui.0.pointer_down(x, y);
    ui.0.update(|s, _| s.ov = Some(question("second", "1")));
    ui.rest();
    ui.0.pointer_up(x, y);
    ui.rest();
    assert!(ui.has("keep-second"));
    ui.0.update(|s, _| s.ov = Some(question("third", "0")));
    ui.rest();
    ui.words("Could not create it. Copy your draft to try again.");
    assert!(!ui.has("retry-third"));
}

// ── What the first day stumbled over ───────────────────────────────────────

impl Ui {
    fn run(&mut self, act: Act) {
        self.0.update(|s, tx| s.run(act, tx));
        self.0.frame(0.0);
    }
    fn said(&self) -> &str {
        self.s().toast.as_ref().map_or("", |t| &t.text)
    }
}

#[test]
fn the_value_a_thing_already_has_is_no_change() {
    use zack_app::state::contacts::ContactAct;
    let mut ui = Ui::new();
    let i = ui.s().db.issue("Z-40").unwrap().clone();
    let (st, id) = (i.stored.plain(), vec![i.id.clone()]);
    let p = ui.s().db.project("checkout").unwrap().clone();
    let c = (*ui.s().db.contacts[0]).clone();
    let page = (*ui.s().db.pages[0]).clone();
    ui.run(Act::OpenProject(p.id.clone()));
    ui.run(Act::Block("Z-40".into(), "Z-38".into()));
    let prio = |ui: &Ui| ui.s().db.issue("Z-38").unwrap().prio;
    let was = prio(&ui);
    ui.run(Act::Priority(vec!["Z-38".into()], 0));
    for act in [
        Act::Priority(id.clone(), i.prio),
        Act::Status(id.clone(), st),
        Act::Assign(id.clone(), i.who),
        Act::Move(id.clone(), i.project),
        Act::Block("Z-40".into(), "Z-38".into()),
        Act::Health(p.health),
        Act::Contact(ContactAct::ToStage(c.id.clone(), c.stage)),
        Act::Contact(ContactAct::ToOwner(c.id.clone(), c.owner)),
        Act::Contact(ContactAct::Private(c.id, c.private)),
        Act::Wiki(zack_app::state::wiki::Do::Move(page.id, page.parent)),
    ] {
        ui.0.update(|s, _| s.toast = None);
        let what = format!("{act:?}");
        ui.run(act);
        // One that is blocked says so. It offers no undo either.
        let toast = ui.s().toast.as_ref();
        assert!(toast.is_none_or(|t| t.act == ToastAct::None), "{what}");
        ui.run(Act::Undo { sure: false });
        assert!(was != 0 && prio(&ui) == was, "{what}");
        ui.run(Act::Priority(vec!["Z-38".into()], 0));
    }
    // Of several, only those that change are counted.
    let other = ui.s().db.issues.iter().find(|x| x.prio != 4 && !x.draft);
    let other = other.unwrap().id.clone();
    ui.run(Act::Priority(id.clone(), 4));
    ui.run(Act::Priority(vec![id[0].clone(), other.clone()], 4));
    assert_eq!(ui.said(), format!("{other} set to Urgent"));
}

#[test]
fn the_button_shows_the_key_that_works_where_you_type() {
    // The button is the only place in a dialog that names a key. macOS draws it as an icon.
    let ctrl = |ui: &Ui| {
        let all = ui.0.elements();
        let dialog = all.iter().find(|e| e.role == "dialog").unwrap();
        all.iter()
            .any(|e| e.text.as_deref() == Some("Ctrl") && e.path.starts_with(&dialog.path))
    };
    let mac = cfg!(target_os = "macos");
    for (open, title) in [
        (Act::New(String::new()), "new-title"),
        (Act::NewProject, "newp-title"),
    ] {
        let mut ui = Ui::new();
        ui.run(open);
        ui.click(title);
        ui.keys("Ship it");
        assert!(!ctrl(&ui), "{title}");
        ui.click("new-details");
        ui.0.frame(0.0);
        assert!(ctrl(&ui) || mac, "{title}");
        // And it is the truth: Enter alone goes on writing.
        ui.key(Key::Enter);
        assert!(ui.s().ov.is_some());
        ui.press(Key::Enter, cmd(true));
        assert!(ui.s().ov.is_none(), "{title}");
    }
}

#[test]
fn search_finds_contacts_by_name() {
    let mut ui = Ui::new();
    ui.run(Act::Palette);
    ui.keys("sofia");
    assert!(ui.first_result().starts_with("Sofia Marin"));
    ui.key(Key::Enter);
    assert!(ui.has("contact"));
}

/// The way on when no browser opened: the address, to read and to copy.
#[test]
fn a_sign_in_page_that_did_not_open_gives_its_address() {
    let link = "https://zack.example/connect/BCDF-1234";
    let mut s = State::welcome(Some("https://zack.example".into()), None);
    s.welcome.as_mut().unwrap().step = Step::Approve {
        link: link.into(),
        code: "BCDF-1234".into(),
    };
    let mut ui = Ui::of(s, 960.0, 600.0);
    let clip = rune::clipboard::memory();
    ui.0.use_clipboard(&clip);
    // The system does not always notice, so the way is there from the start.
    let [x, y, w, h] = ui.words("Copy the address");
    ui.0.pointer_down(x + w / 2.0, y + h / 2.0);
    ui.0.pointer_up(x + w / 2.0, y + h / 2.0);
    ui.0.frame(0.0);
    assert_eq!(clip.text().as_deref().map(String::as_str), Some(link));
    assert_eq!(ui.said(), "Address copied");

    ui.0.update(|s, _| s.not_opened(link));
    ui.0.frame(0.0);
    ui.words("Open this page yourself");
    ui.words(link);
    ui.words("BCDF-1234");
    ui.words("Copy the address");
    // Any other page has a message.
    ui.0.update(|s, _| s.not_opened("https://zack.example/keys"));
    assert!(ui.said().ends_with("Go to https://zack.example/keys"));
}

/// What did not happen never looks like what did.
#[test]
fn a_refusal_is_a_warning_and_a_confirmation_is_none() {
    let warned = |ui: &Ui| ui.s().toast.as_ref().map(|t| t.warning);
    let mut ui = Ui::new();
    ui.run(Act::Dismiss("i1".into()));
    assert_eq!(warned(&ui), Some(false), "{}", ui.said());
    // The next question has only just appeared.
    ui.key(Key::Enter);
    assert!(ui.said().starts_with("Not counted."), "{}", ui.said());
    assert_eq!(warned(&ui), Some(true));

    ui.run(Act::Go(Screen::Issues));
    let issue = ui.s().db.issues[0].id.clone();
    ui.run(Act::CopyLink(issue));
    assert_eq!(warned(&ui), Some(false), "{}", ui.said());
    // One message after another: the warning does not stay with the next one.
    ui.0.update(|s, _| {
        s.warn("Not saved", ToastAct::None);
        s.say("Saved", ToastAct::None);
    });
    assert_eq!(warned(&ui), Some(false));
}

/// A dialog says where the next letter goes, however it was opened.
#[test]
fn a_new_dialog_has_the_cursor_and_tab_moves_it() {
    let focus = |ui: &Ui| {
        let all = ui.0.elements();
        all.iter().find(|e| e.focused).and_then(|e| e.key.clone())
    };
    for (act, words, first) in [
        (Act::New(String::new()), "new issue", "new-title"),
        (Act::NewProject, "new project", "newp-title"),
    ] {
        for palette in [false, true] {
            let mut ui = Ui::new();
            ui.run(Act::Go(Screen::Issues));
            if palette {
                ui.run(Act::Palette);
                ui.keys(words);
                ui.key(Key::Enter);
            } else {
                ui.run(act.clone());
            }
            assert_eq!(focus(&ui).as_deref(), Some(first), "{words} {palette}");
            assert!(ui.s().draft.title.focused, "{words} {palette}");
            ui.key(Key::Tab);
            assert_eq!(focus(&ui).as_deref(), Some("new-details"));
        }
    }
}

/// What opens from the sidebar stands beside it, so no line of it is cut and search stays free.
#[test]
fn popovers_of_the_sidebar_leave_the_sidebar_alone() {
    for (w, h) in [(960.0, 600.0), (960.0, 500.0), (1440.0, 900.0)] {
        for mini in [false, true] {
            for (act, key) in [(Act::ThemePicker, "theme-popover"), (Act::Team, "team")] {
                let mut ui = Ui::sized(w, h);
                ui.0.update(|s, _| s.mini = mini);
                ui.rest();
                ui.run(act);
                ui.rest();
                let all = ui.0.elements();
                let rect = |k: &str| {
                    let e = all.iter().find(|e| e.key.as_deref() == Some(k));
                    e.unwrap_or_else(|| panic!("no {k}")).rect
                };
                let (side, pop) = (rect("sidebar"), rect(key));
                let what = format!("{key} at {w}x{h}, mini {mini}: {pop:?}, {side:?}");
                assert!(pop[0] >= side[0] + side[2], "{what}");
                assert!(pop[1] >= 0.0 && pop[1] + pop[3] <= h, "{what}");
                assert!(pop[0] + pop[2] <= w, "{what}");
            }
        }
    }
}

#[test]
fn filter_opens_below_filter() {
    let mut ui = Ui::new();
    ui.run(Act::Go(Screen::Issues));
    ui.click("filter");
    ui.rest();
    let all = ui.0.elements();
    let rect = |k: &str| {
        all.iter()
            .find(|e| e.key.as_deref() == Some(k))
            .unwrap()
            .rect
    };
    let (button, menu) = (rect("filter"), rect("menu"));
    assert!((menu[0] + menu[2] - button[0] - button[2]).abs() < 1.0);
    assert!(menu[1] >= button[1] + button[3]);
}

/// The line at the foot of the sidebar counts what the Inbox can answer.
#[test]
fn nobody_waits_for_a_person_with_an_empty_inbox() {
    let mut ui = Ui::new();
    assert!(ui.label("presence").contains("3 need you"));
    for id in ["i1", "i2", "i3", "i4"] {
        ui.run(Act::Item(id.into()));
        ui.rest();
        ui.rest();
        ui.run(Act::Dismiss(id.into()));
        let left = ui.s().db.inbox.iter().any(|a| a.id == id);
        assert!(!left, "{id}: {}", ui.said());
    }
    assert!(ui.label("presence").contains(" 0 need you"));
    ui.words("1 working · 1 of others");
}

fn cmd(cmd: bool) -> Mods {
    Mods {
        cmd,
        ..Mods::default()
    }
}

/// One rule for every text of several lines.
#[test]
fn enter_is_a_new_line_and_ctrl_enter_sends() {
    type Text = fn(&State) -> &str;
    let issue = Ui::new().s().db.issues[0].id.clone();
    let all: [(&str, Vec<Act>, Text); 4] = [
        ("reply", vec![], |s| {
            s.reply.get("i1").map_or("", |e| &e.text)
        }),
        ("comment", vec![Act::Open(issue.clone())], |s| {
            &s.comment.text
        }),
        (
            "question-input",
            vec![Act::Status(vec![issue], St::Needs)],
            |s| &s.question.text,
        ),
        ("new-details", vec![Act::New("Ship it".into())], |s| {
            &s.draft.desc.text
        }),
    ];
    for (field, open, text) in all {
        let mut ui = Ui::new();
        for act in open {
            ui.run(act);
        }
        ui.0.frame(1.0);
        ui.click(field);
        ui.keys("one");
        ui.key(Key::Enter);
        ui.keys("two");
        assert_eq!(text(ui.s()), "one\ntwo", "{field}");
        let inbox = ui.s().db.inbox.len();
        ui.press(Key::Enter, cmd(true));
        ui.0.frame(1.0);
        let gone = text(ui.s()).is_empty() || ui.s().ov.is_none() && field != "reply";
        assert!(gone || ui.s().db.inbox.len() < inbox, "{field}");
    }
}

#[test]
fn a_new_issue_can_be_private_and_a_new_project_has_a_kind() {
    let mut ui = Ui::new();
    ui.run(Act::New("Ask the bank".into()));
    let other = ui.s().db.who.iter().find(|w| !ui.s().db.is_mine(&w.id));
    let other = other.unwrap().id.clone();
    ui.run(Act::DraftSet(Prop::Who, other));
    ui.words("Team");
    ui.click("private");
    ui.words("Private");
    assert!(ui.s().draft.private && ui.s().draft.who == ui.s().db.me);
    // An agent may not be allowed to read it, and only the server knows.
    let only_me = |ui: &Ui| {
        let Some(Overlay::Menu(m)) = &ui.s().ov else {
            panic!("no menu")
        };
        m.items.len() == 1 && m.items[0].text == ui.s().db.name(&ui.s().db.me)
    };
    ui.run(Act::DraftMenu(Prop::Who));
    assert!(only_me(&ui));
    ui.run(Act::CloseOverlay);
    ui.run(Act::Create);
    let issue = ui.s().db.issues.iter().find(|i| i.private);
    let id = issue.unwrap().id.clone();
    ui.run(Act::Open(id));
    ui.keys("a");
    assert!(only_me(&ui));
    ui.run(Act::CloseOverlay);
    assert!(
        ui.0.elements()
            .iter()
            .any(|e| { e.role == "image" && e.accessible_name.as_deref() == Some("Private") })
    );

    ui.run(Act::Close);
    ui.run(Act::NewProject);
    ui.keys("Shop for Lena");
    ui.words("Company");
    ui.click("new-Kind");
    ui.keys("2");
    ui.words("Product");
    ui.run(Act::CreateProject);
    assert!(ui.s().db.projects.last().unwrap().product);
}

/// The key that works in every program. The system hands it to the app, not to the window.
fn from_anywhere(ui: &mut Ui) {
    ui.0.update(zack_app::platform::anywhere::pressed);
    ui.rest();
}
#[test]
fn the_key_from_any_program_opens_the_form_for_a_new_issue() {
    type Before = fn(&mut Ui);
    let ways: [(&str, Before); 6] = [
        ("inbox", |_| {}),
        ("an issue", |ui| ui.run(Act::Open("Z-42".into()))),
        ("search", |ui| ui.run(Act::Palette)),
        ("a menu", |ui| {
            ui.run(Act::PropMenu(Prop::Priority, vec!["Z-42".into()]))
        }),
        ("shortcuts", |ui| ui.run(Act::Shortcuts)),
        ("a comment", |ui| {
            ui.run(Act::Open("Z-42".into()));
            ui.click("comment");
            ui.keys("half");
        }),
    ];
    for (at, before) in ways {
        let mut ui = Ui::new();
        before(&mut ui);
        from_anywhere(&mut ui);
        assert!(matches!(ui.s().ov, Some(Overlay::NewIssue)), "{at}");
        ui.keys("Call the bank");
        assert_eq!(ui.s().draft.title.text, "Call the bank", "{at}");
        let kept = if at == "a comment" { "half" } else { "" };
        assert_eq!(ui.s().comment.text, kept, "{at}");
        let had = ui.s().db.issues.len();
        ui.key(Key::Enter);
        assert_eq!(ui.s().db.issues.len(), had + 1, "{at}");
    }
}
#[test]
fn the_key_from_any_program_keeps_an_open_form() {
    let mut ui = Ui::new();
    from_anywhere(&mut ui);
    ui.keys("Call the bank");
    ui.click("new-more");
    ui.click("new-details");
    ui.keys("Before noon");
    from_anywhere(&mut ui);
    // The caret stays where it was as well.
    ui.keys(", twice");
    let draft = &ui.s().draft;
    assert_eq!(draft.title.text, "Call the bank");
    assert_eq!(draft.desc.text, "Before noon, twice");
    // A menu of the form is part of it.
    ui.run(Act::DraftMenu(Prop::Priority));
    from_anywhere(&mut ui);
    assert!(matches!(ui.s().ov, Some(Overlay::Menu(_))));
    assert_eq!(ui.s().draft.title.text, "Call the bank");
}
#[test]
fn the_key_from_any_program_opens_nothing_over_another_dialog() {
    let page = Pending {
        key: "one".into(),
        op: "page.save".into(),
        input: serde_json::json!({"id": "x", "title": "Mine", "markdown": "My words"}),
        base_rev: "1".into(),
    };
    let issue = "Z-42".to_string();
    for ov in [
        Overlay::NewProject,
        Overlay::Connect,
        Overlay::Evidence,
        Overlay::Question { issue },
        Overlay::Conflict(Box::new(page.into())),
    ] {
        let mut ui = Ui::new();
        ui.0.update(|s, _| s.ov = Some(ov));
        ui.rest();
        let before = format!("{:?}", ui.s().ov);
        from_anywhere(&mut ui);
        assert_eq!(format!("{:?}", ui.s().ov), before);
        assert_eq!(ui.said(), "", "{before}");
    }
    let mut ui = Ui::of(State::welcome(None, None), 1440.0, 900.0);
    from_anywhere(&mut ui);
    assert!(ui.s().welcome.is_some() && ui.s().ov.is_none() && ui.said().is_empty());
}
#[test]
fn the_key_from_any_program_is_written_where_people_look() {
    use zack_app::platform::anywhere::keys;
    for look in [Act::Palette, Act::Shortcuts] {
        let mut ui = Ui::new();
        let shown = |ui: &Ui| {
            let all = ui.0.elements();
            all.iter()
                .filter(|e| e.text.as_deref() == Some(keys()))
                .count()
        };
        let palette = matches!(look, Act::Palette);
        ui.run(look);
        if palette {
            ui.keys("new issue");
        }
        // Where the system gave Zack no key, none is promised.
        assert_eq!(shown(&ui), 0);
        ui.0.update(|s, _| s.shell.anywhere = true);
        ui.rest();
        assert_eq!(shown(&ui), 1);
    }
}

/// Nobody has to take an issue out of a project they never chose.
#[test]
fn a_new_issue_has_a_project_only_inside_one() {
    let mut ui = Ui::new();
    ui.run(Act::Go(Screen::Issues));
    ui.run(Act::New("Ship it".into()));
    assert_eq!(ui.label("new-Project"), "Project: none");
    let all = ui.0.elements();
    let chip = all.iter().find(|e| e.key.as_deref() == Some("new-Project"));
    let mut inside = all
        .iter()
        .filter(|e| e.path.starts_with(&chip.unwrap().path));
    let word = inside.find(|e| e.text.as_deref() == Some("Project"));
    assert_eq!(word.unwrap().text_color, Some(ui.s().t.ink3));
    ui.run(Act::Create);
    let made = |ui: &Ui| {
        let all = &ui.s().db.issues;
        all.iter().find(|i| i.title == "Ship it").unwrap().clone()
    };
    assert_eq!(made(&ui).project, "");

    let mut ui = Ui::new();
    ui.run(Act::OpenProject("checkout".into()));
    ui.run(Act::New("Ship it".into()));
    assert_eq!(ui.label("new-Project"), "Project: Checkout");
    ui.run(Act::Create);
    assert_eq!(made(&ui).project, "checkout");
}

/// The ticks say that the agents are connected. The names stand in the middle under the title.
#[test]
fn connected_agents_are_ticks_and_names_in_the_middle() {
    let ui = scene("welcome-agents");
    let all = ui.0.elements();
    let says = |e: &rune::ElementInfo| {
        e.text
            .as_deref()
            .is_some_and(|t| ["connected", "already connected"].contains(&t))
    };
    assert!(!all.iter().any(says));
    let names = ["Claude Code", "Codex", "Cursor", "OpenCode"].map(|n| ui.words(n));
    // The tick and the logo stand before each name.
    let left = names[0][0] - 50.0;
    let right = names.iter().map(|r| r[0] + r[2]).fold(0.0, f32::max);
    let title = ui.words("Agents connected");
    let middle = |a: f32, b: f32| (a + b) / 2.0;
    let off = middle(left, right) - middle(title[0], title[0] + title[2]);
    assert!(off.abs() <= 1.0, "{off} beside the middle");
}

/// Taking access away is a button like "Approve", with an edge and in the grey of a quiet word.
#[test]
fn ending_is_a_quiet_button_with_an_edge() {
    let all = [
        ("access-dark", "end-", "End"),
        ("agents-connect", "disconnect-", "Disconnect"),
    ];
    for (name, keys, says) in all {
        let ui = scene(name);
        let (all, t) = (ui.0.elements(), &ui.s().t);
        let buttons = all.iter().filter(|e| {
            let key = e.key.as_deref().unwrap_or_default();
            key.starts_with(keys)
        });
        let buttons: Vec<_> = buttons.collect();
        assert!(!buttons.is_empty(), "{name}");
        for b in buttons {
            assert_eq!(
                (b.border_color, b.fill),
                (Some(t.line2), t.control),
                "{name}"
            );
            let word = all
                .iter()
                .find(|e| e.path.starts_with(&b.path) && e.text.as_deref() == Some(says));
            assert_eq!(word.unwrap().text_color, Some(t.ink2), "{name}");
        }
    }
}

/// Only who may end an agent has a button for it, and an agent of somebody else says whose it is.
#[test]
fn an_agent_is_disconnected_by_its_person_or_an_admin() {
    let mut ui = Ui::new();
    ui.run(Act::Go(Screen::Agents));
    let has = |ui: &Ui, key: &str| {
        let all = ui.0.elements();
        all.iter().any(|e| e.key.as_deref() == Some(key))
    };
    // Leo runs this workspace.
    for id in ["codex-mini", "claude-mara"] {
        assert!(has(&ui, &format!("disconnect-a:{id}")), "{id}");
    }
    assert!(has(&ui, "of-claude-mara") && !has(&ui, "of-codex-mini"));
    ui.words("of Mara");
    ui.0.update(|s, _| {
        for w in s.db.who.iter_mut() {
            w.admin = false;
        }
    });
    ui.rest();
    assert!(has(&ui, "disconnect-a:codex-mini"));
    assert!(!has(&ui, "disconnect-a:claude-mara"));
    let menu = |ui: &Ui, id: &str| {
        let rows = zack_app::actions::rows(ui.s(), &zack_app::actions::On::Agent(id.into()));
        rows.iter().any(|r| r.name == "Disconnect…")
    };
    assert!(menu(&ui, "codex-mini") && !menu(&ui, "claude-mara"));

    ui.click("disconnect-a:codex-mini");
    assert!(ui.s().db.agent("codex-mini").is_some(), "it asks once");
    ui.click("disconnect-now");
    assert!(ui.s().db.agent("codex-mini").is_none());
    assert!(ui.s().db.leases.iter().all(|l| l.who != "codex-mini"));
    let said = "codex-mini is disconnected: signed out, its keys ended, what it had open closed";
    assert_eq!(ui.said(), said);
}

/// How many facts there are stands once, above them.
#[test]
fn a_wiki_page_counts_its_facts_in_one_place() {
    let mut ui = scene("wiki-payments");
    ui.words("Timeline and facts");
    let says = |ui: &Ui, part: &str| {
        let all = ui.0.elements();
        all.iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains(part)))
    };
    assert!(!says(&ui, "Linked to timeline"));
    ui.0.update(|s, _| {
        for p in &mut s.db.pages {
            std::sync::Arc::make_mut(p).facts.clear();
        }
    });
    ui.0.frame(0.0);
    assert!(!says(&ui, "facts"), "no block, no words about it");
}

/// The chosen part has the edge that chosen things have. Its fill alone is hard to see.
#[test]
fn the_chosen_part_of_a_switch_has_an_edge() {
    for name in ["inbox-dark", "theme-light"] {
        let ui = scene(name);
        let all = ui.0.elements();
        let time = all
            .iter()
            .find(|e| e.label.as_deref() == Some("Access time"));
        let time = &time.unwrap().path;
        let parts = all
            .iter()
            .filter(|e| e.role == "radio" && e.path.starts_with(time));
        let edged: Vec<_> = parts.filter(|e| e.border_color.is_some()).collect();
        assert_eq!(edged.len(), 1, "{name}");
        assert_eq!(edged[0].label.as_deref(), Some("8 h"));
        assert_eq!(edged[0].border_color, Some(ui.s().t.accent.mark), "{name}");
    }
}
