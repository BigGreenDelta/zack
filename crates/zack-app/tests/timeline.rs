//! The roadmap from quarters down to days, driven with real pinches, wheels, keys and drags.
use rune::{Env, Key, KeyEvent, MagnifyEvent, Mods, Runtime, WheelEvent};
use zack_app::model::*;
use zack_app::state::{Act, Overlay, PTab, Screen, State};
use zack_app::{keys, views};

const SIZES: [(f32, f32); 3] = [(960.0, 600.0), (1280.0, 800.0), (1440.0, 900.0)];

struct Ui(Runtime<State>, f64);
impl Ui {
    fn new(size: (f32, f32)) -> Self {
        Self::with(size, |_| {})
    }
    fn with(size: (f32, f32), change: impl FnOnce(&mut State)) -> Self {
        let mut s = State::mock();
        s.apply(Act::Go(Screen::Projects));
        s.apply(Act::ProjectTab(PTab::Roadmap));
        change(&mut s);
        let mut rt = Runtime::new(s, views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt, 0.0);
        ui.frames();
        ui
    }
    fn frames(&mut self) {
        for _ in 0..3 {
            self.1 += 1.0 / 60.0;
            self.0.frame(self.1);
        }
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.frames();
    }
    fn keys(&mut self, text: &str) {
        text.chars().for_each(|c| self.key(Key::Text(c.into())));
    }
    fn rect(&self, key: &str) -> [f32; 4] {
        let all = self.0.elements();
        let e = all.iter().find(|e| e.key.as_deref() == Some(key));
        e.unwrap_or_else(|| panic!("no {key}")).rect
    }
    fn words(&self, text: &str) {
        let all = self.0.elements();
        assert!(
            all.iter().any(|e| e.text.as_deref() == Some(text)),
            "no {text}"
        );
    }
    fn labels(&self) -> Vec<String> {
        self.0
            .elements()
            .iter()
            .filter_map(|e| e.label.clone())
            .collect()
    }
    /// Where a day is in the window.
    fn at(&self, day: i32) -> f32 {
        let ([x, _, w, _], span) = (self.rect("chart"), self.0.state.span);
        x + w * (day as f32 - span.from) / span.days
    }
    /// The names on the scale and today, from left to right.
    fn scale(&self) -> Vec<(String, [f32; 4])> {
        let [x, y, w, _] = self.rect("chart");
        let all = self.0.elements();
        let on = |r: [f32; 4]| r[1] < y + 28.0 && r[1] >= y && r[0] >= x && r[0] < x + w;
        let named = all.iter().filter(|e| on(e.rect));
        let mut names: Vec<_> = named
            .filter_map(|e| Some((e.text.clone()?, e.rect)))
            .collect();
        names.sort_by(|a, b| a.1[0].total_cmp(&b.1[0]));
        names
    }
    fn target(&self) -> (Option<i32>, String) {
        let p = self.0.state.db.project("checkout").unwrap();
        (p.to, p.target.clone())
    }
    /// Takes the end of the bar of Checkout to another day and holds it there.
    fn pull(&mut self, day: i32) -> (f32, f32) {
        let [x, y, w, _] = self.rect("end-checkout");
        // Above the milestone that stands on the same day.
        let (from, y) = (x + w / 2.0, y + 3.0);
        let to = from + self.at(day) - self.at(self.target().0.unwrap());
        self.0.pointer_move(from, y);
        self.0.pointer_down(from, y);
        for n in 1..=4 {
            self.0.pointer_move(from + (to - from) * n as f32 / 4.0, y);
            self.frames();
        }
        (to, y)
    }
}

#[test]
fn a_pinch_keeps_the_day_under_the_pointer() {
    for size in SIZES {
        let mut ui = Ui::new(size);
        let (before, y) = (ui.at(74), ui.rect("chart")[1] + 60.0);
        for delta in [0.5, 0.5, 0.5, -0.3, 0.2] {
            ui.0.magnify_event(MagnifyEvent::new(delta).at(before, y));
            ui.frames();
            assert!((ui.at(74) - before).abs() < 0.5, "{size:?} {}", ui.at(74));
        }
        assert!(ui.0.state.span.days < 60.0);
    }
}

#[test]
fn plus_and_minus_go_from_quarters_to_days() {
    for size in SIZES {
        let mut ui = Ui::new(size);
        ui.keys("----------");
        assert_eq!(ui.0.state.span.days, 731.0);
        let names: Vec<String> = ui.scale().into_iter().map(|n| n.0).collect();
        assert!(
            names.iter().any(|n| n == "2027" || n == "2026"),
            "{names:?}"
        );
        assert!(names.iter().any(|n| n.starts_with('Q')), "{names:?}");
        ui.keys("++++++++++++++++");
        assert_eq!(ui.0.state.span.days, 7.0);
        assert!(ui.scale().len() >= 5, "{size:?}: {:?}", ui.scale());
    }
}

#[test]
fn no_two_names_on_the_scale_touch() {
    for size in SIZES {
        let mut ui = Ui::new(size);
        ui.keys("----------");
        for step in 0..60 {
            let names = ui.scale();
            assert!(names.len() > 1, "{size:?} step {step}: {names:?}");
            let [x, _, w, _] = ui.rect("panel");
            let last = names.last().unwrap();
            let ends = last.1[0] + last.1[2];
            assert!(ends <= x + w, "{size:?} step {step}: {last:?} is cut");
            for pair in names.windows(2) {
                let (a, b) = (&pair[0], &pair[1]);
                assert!(
                    a.1[0] + a.1[2] <= b.1[0],
                    "{size:?} step {step}: {a:?} {b:?}"
                );
            }
            // Around today, where its own name is in the way.
            let (x, y) = (ui.at(56), ui.rect("chart")[1] + 60.0);
            ui.0.magnify_event(MagnifyEvent::new(0.08).at(x, y));
            ui.frames();
        }
    }
}

#[test]
fn a_wheel_to_the_side_and_the_arrows_move_the_days() {
    let mut ui = Ui::new(SIZES[1]);
    let [x, y, w, _] = ui.rect("chart");
    let (at, x, y) = (ui.at(74), x + w / 2.0, y + 60.0);
    ui.0.wheel_event(WheelEvent::new(-40.0, 0.0).at(x, y));
    ui.frames();
    assert!((ui.at(74) - at + 40.0).abs() < 1.0, "{}", ui.at(74));
    // Up and down belong to the page.
    let span = ui.0.state.span;
    ui.0.wheel_event(WheelEvent::new(0.0, -40.0).at(x, y));
    ui.frames();
    assert_eq!(ui.0.state.span, span);
    ui.key(Key::Left);
    assert!(ui.0.state.span.from < span.from);
    // Nobody gets lost in years without anything.
    (0..60).for_each(|_| ui.key(Key::Right));
    let span = ui.0.state.span;
    assert!(span.from + span.days / 2.0 <= 151.5, "{span:?}");
}

#[test]
fn the_end_of_a_bar_sets_the_date_and_undo_brings_it_back() {
    for size in SIZES {
        let mut ui = Ui::new(size);
        let before = ui.target();
        let (x, y) = ui.pull(100);
        assert_eq!(ui.target(), before, "nothing is saved while it is held");
        let all = ui.0.elements();
        assert!(all.iter().any(|e| e.text.as_deref() == Some("Feb 9")));
        ui.0.pointer_up(x, y);
        ui.frames();
        assert_eq!(ui.target(), (Some(100), "Feb 9 2027".into()));
        assert!(ui.0.state.proj.is_none(), "it opens nothing");
        ui.keys("z");
        assert_eq!(ui.target(), before);
    }
}

#[test]
fn escape_leaves_the_date_alone() {
    let mut ui = Ui::new(SIZES[1]);
    let before = ui.target();
    let (x, y) = ui.pull(100);
    ui.key(Key::Escape);
    ui.0.pointer_up(x, y);
    ui.frames();
    assert_eq!((ui.target(), &ui.0.state.drag), (before, &None));
}

/// Two issues on Dec 30 and one on Dec 31.
fn crowded(s: &mut State) {
    let mut todo =
        s.db.issues
            .iter()
            .filter(|i| i.st == St::Todo && !i.draft && i.id != "Z-58");
    let more = [59, 60].map(|day| (todo.next().unwrap().id.clone(), day));
    for (id, day) in more {
        let i = s.db.issue_mut(&id).unwrap();
        i.project = "checkout".into();
        i.due = Some(Due {
            label: "".into(),
            day,
        });
    }
}

#[test]
fn crowded_due_issues_share_a_dot_that_lets_you_choose() {
    for size in SIZES {
        let mut ui = Ui::with(size, crowded);
        let dots = |ui: &Ui| {
            let of = |l: &String| l.contains(", Dec 3") && !l.starts_with("Webhooks");
            ui.labels().into_iter().filter(of).collect::<Vec<_>>()
        };
        assert_eq!(dots(&ui), ["3 issues, Dec 30 to Dec 31"], "{size:?}");
        let key = ui.0.elements().iter().find_map(|e| {
            let key = e.key.clone()?;
            key.starts_with("due-").then_some(key)
        });
        let [x, y, w, h] = ui.rect(&key.unwrap());
        ui.0.pointer_down(x + w / 2.0, y + h / 2.0);
        ui.0.pointer_up(x + w / 2.0, y + h / 2.0);
        ui.frames();
        let Some(Overlay::Menu(m)) = &ui.0.state.ov else {
            panic!("no choice")
        };
        let Act::Open(second) = m.items[1].act.clone() else {
            panic!("{:?}", m.items[1])
        };
        assert_eq!(m.items.len(), 3);
        (0..30).for_each(|_| ui.frames());
        ui.keys("2");
        assert_eq!(ui.0.state.open, Some(second), "{size:?}");
        // Day by day only those of one day still share a dot.
        ui.0.update(|s, tx| {
            tx.instant();
            s.apply(Act::Close);
            s.show_span(Span {
                from: 57.0,
                days: 7.0,
            });
        });
        ui.frames();
        let seen = dots(&ui);
        assert!(seen.len() == 2 && seen[0] == "2 issues, Dec 30", "{seen:?}");
    }
}

#[test]
fn a_target_that_is_due_or_over_can_still_be_moved() {
    // Without a start sync counts from today.
    for (from, to) in [(56, 56), (56, 55), (56, 40), (20, 20)] {
        let mut ui = Ui::with(SIZES[1], |s| {
            let all = s.db.projects.iter_mut();
            all.filter(|p| p.id == "checkout").for_each(|p| {
                (p.from, p.to) = (from, Some(to));
                p.ms.clear();
            });
        });
        let [x, _, w, _] = ui.rect("bar-checkout");
        assert!(w >= 20.0 && (x + w - ui.at(to)).abs() < 1.0, "{from} {to}");
        let (x, y) = ui.pull(80);
        ui.0.pointer_up(x, y);
        ui.frames();
        assert_eq!(ui.target().0, Some(80), "{from} {to}");
    }
}

#[test]
fn a_gap_ends_where_something_is_due() {
    let gap = "Nothing due, Jan 23 to Feb 20";
    let mut ui = Ui::new(SIZES[1]);
    assert!(ui.labels().iter().any(|l| l == gap), "{:?}", ui.labels());
    ui.0.update(|s, tx| {
        tx.instant();
        let i = s.db.issue_mut("Z-58").unwrap();
        i.project = "mobile".into();
        i.due.as_mut().unwrap().day = 97;
    });
    ui.frames();
    assert!(!ui.labels().iter().any(|l| l == gap));
}

/// How much is done stands in words as on Overview, a gap says that it is one, and the legend names the marks.
#[test]
fn the_roadmap_says_what_its_marks_are() {
    for size in SIZES {
        let ui = Ui::new(size);
        let all = ui.0.elements();
        for p in &ui.0.state.db.projects {
            let (done, n) = ui.0.state.db.progress(&p.id);
            let words = format!("{done} of {n} done");
            let shown = all.iter().any(|e| e.text.as_deref() == Some(&*words));
            assert_eq!(shown, n > 0, "{size:?}: {words}");
        }
        for l in ["Milestone reached", "Open milestone", "Issue due"] {
            ui.words(l);
        }
        // What a gap says is never cut, and a hole too small for it only has its help.
        let mut said = 0;
        for w in all
            .iter()
            .filter(|e| e.text.as_deref() == Some("Nothing due"))
        {
            let [x, y, width, _] = w.rect;
            let hole = all.iter().any(|e| {
                let [l, t, r, h] = e.rect;
                e.key.as_deref().is_some_and(|k| k.starts_with("gap-"))
                    && l <= x
                    && x + width <= l + r
                    && t <= y
                    && y <= t + h
            });
            assert!(hole, "{size:?}: {:?}", w.rect);
            said += 1;
        }
        assert!(said > 0 || size.0 < 1280.0, "{size:?}");
    }
}

/// An empty stretch says so once, however many milestones lie in it. Only something due ends it.
#[test]
fn one_empty_stretch_says_it_once() {
    for (due, times) in [(None, 1), (Some(83), 2)] {
        let ui = Ui::with(SIZES[2], |s| {
            for i in &mut s.db.issues {
                if i.project == "mobile" {
                    std::sync::Arc::make_mut(i).due = None;
                }
            }
            let i = s.db.issue_mut("Z-58").unwrap();
            i.project = if due.is_some() { "mobile" } else { "importer" }.into();
            i.due.as_mut().unwrap().day = due.unwrap_or(60);
        });
        let all = ui.0.elements();
        let [_, y, _, h] = ui.rect("bar-mobile");
        let inside = |r: [f32; 4]| y <= r[1] && r[1] + r[3] <= y + h;
        let gaps = all.iter().filter(|e| {
            let key = e.key.as_deref().unwrap_or_default();
            key.starts_with("gap-") && inside(e.rect)
        });
        assert!(gaps.count() >= 2);
        let said = all
            .iter()
            .filter(|e| e.text.as_deref() == Some("Nothing due"));
        assert_eq!(said.filter(|e| inside(e.rect)).count(), times, "{due:?}");
    }
}
