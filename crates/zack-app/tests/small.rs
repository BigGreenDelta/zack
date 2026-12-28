//! What a person reads at 960×600, 1280×800 and 1440×900: nothing is cut in the middle of a letter by
//! what lies over it, and no two things touch.
use rune::{Env, Runtime};
use zack_app::model::*;
use zack_app::state::contacts::ContactAct;
use zack_app::state::{Act, PTab, Screen, State};
use zack_app::views;

const SIZES: [(f32, f32); 3] = [(960.0, 600.0), (1280.0, 800.0), (1440.0, 900.0)];
const MEDIUM: rune::TextStyle = rune::TextStyle::new(13.0, 500.0).lh(20.0).tracking(-0.08);
const LONG: &str = "Forward the reminders of the billing team to the shared inbox and answer everybody who wrote before the end of the week";

fn ui((w, h): (f32, f32), change: impl FnOnce(&mut State)) -> Runtime<State> {
    let mut s = State::mock();
    change(&mut s);
    s.pointer = false;
    s.freeze();
    let mut rt = Runtime::new(s, views::view, (w, h), Env::new(true, 1.0));
    for _ in 0..3 {
        rt.frame(0.0);
    }
    rt
}
fn go(acts: impl IntoIterator<Item = Act>) -> impl FnOnce(&mut State) {
    move |s| acts.into_iter().for_each(|a| s.apply(a))
}
fn by_key(rt: &Runtime<State>, key: &str) -> [f32; 4] {
    let all = rt.elements();
    let e = all.iter().find(|e| e.key.as_deref() == Some(key));
    e.unwrap_or_else(|| panic!("no {key}")).rect
}
fn words(rt: &Runtime<State>, text: &str) -> [f32; 4] {
    let all = rt.elements();
    let e = all.iter().find(|e| e.text.as_deref() == Some(text));
    e.unwrap_or_else(|| panic!("no “{text}”")).rect
}
fn end(r: [f32; 4]) -> f32 {
    r[0] + r[2]
}
fn apart(a: [f32; 4], b: [f32; 4]) -> bool {
    end(a) <= b[0] || end(b) <= a[0] || a[1] + a[3] <= b[1] || b[1] + b[3] <= a[1]
}

fn contacts(acts: impl IntoIterator<Item = ContactAct>) -> Vec<Act> {
    let tab = [ContactAct::Tab(true)].into_iter().chain(acts);
    let project = Act::OpenProject("checkout".into());
    std::iter::once(project)
        .chain(tab.map(Act::Contact))
        .collect()
}

/// The panel lies over the right side. Whatever is a list below it ends there and keeps its names.
#[test]
fn a_list_ends_where_the_panel_over_it_begins() {
    let issue = || Act::Open("Z-42".into());
    let lena = || ContactAct::Open("lena".into());
    let all = || Act::Go(Screen::Issues);
    let project = || Act::OpenProject("checkout".into());
    let cycle = [
        Act::Go(Screen::Projects),
        Act::ProjectTab(PTab::Cycles),
        issue(),
    ];
    // What is open, the panel over it, and what scrolls below.
    let screens = [
        ("contacts", contacts([lena()]), "contact", "contacts"),
        (
            "contact board",
            contacts([ContactAct::Board(true), lena()]),
            "contact",
            "contact-board",
        ),
        ("all issues", vec![all(), issue()], "inspector", "issues"),
        (
            "my issues",
            vec![Act::Go(Screen::My), issue()],
            "inspector",
            "issues",
        ),
        (
            "board",
            vec![all(), Act::Board(true), issue()],
            "inspector",
            "board",
        ),
        (
            "project",
            vec![project(), issue()],
            "inspector",
            "project-checkout",
        ),
        ("cycle", cycle.into(), "inspector", "cycles"),
    ];
    for size in SIZES {
        for (what, acts, panel, list) in &screens {
            let rt = ui(size, |s| {
                for i in &mut s.db.issues {
                    i.title = LONG.into();
                }
                for c in &mut s.db.contacts {
                    (c.name, c.company) = (LONG.into(), LONG.into());
                }
                for p in &mut s.db.projects {
                    p.name = LONG.into();
                    p.ms.iter_mut().for_each(|m| m.name = LONG.into());
                }
                s.db.who.iter_mut().for_each(|w| w.name = LONG.into());
                go(acts.clone())(s);
            });
            let what = format!("{what} at {size:?}");
            let left = by_key(&rt, panel)[0];
            let area = by_key(&rt, list);
            assert!((end(area) - left).abs() <= 1.5, "{what}: {area:?}, {left}");
            for t in rt.elements().iter().filter(|e| e.role == "tab") {
                let strip = by_key(&rt, "tabs");
                assert!(end(t.rect) <= end(strip) + 0.5, "{what}: {:?}", t.label);
            }
            if list.ends_with("board") {
                // Its columns go on sideways.
                continue;
            }
            let all = rt.elements();
            let ([start, ..], [_, top, ..]) = (by_key(&rt, "panel"), by_key(&rt, panel));
            let beside = |r: [f32; 4]| r[0] >= start && r[0] < left && r[1] >= top;
            for t in all.iter().filter(|e| e.text.is_some() && beside(e.rect)) {
                assert!(end(t.rect) <= left, "{what}: “{:?}” is cut", t.text);
            }
            let rows = all.iter().filter(|e| {
                e.role == "option" && e.key.as_deref().is_some_and(|k| k.contains('-'))
            });
            let rows: Vec<_> = rows.filter(|e| e.rect[0] < left).collect();
            assert!(rows.len() > 1, "{what}: {} rows", rows.len());
            for row in rows {
                let inside = |r: [f32; 4]| r[1] >= row.rect[1] && r[1] < row.rect[1] + row.rect[3];
                let texts = all.iter().filter(|e| e.text.is_some() && e.rect[0] < left);
                let mut texts: Vec<_> = texts.filter(|e| inside(e.rect)).collect();
                texts.sort_by(|a, b| a.rect[0].total_cmp(&b.rect[0]));
                assert!(end(row.rect) <= left, "{what}: a row runs under the panel");
                for two in texts.windows(2) {
                    assert!(apart(two[0].rect, two[1].rect), "{what}: {:?}", two[1].text);
                }
                let name = texts.iter().find(|t| t.text.as_deref() == Some(LONG));
                let wide = name.unwrap_or_else(|| panic!("{what}: no name")).rect[2];
                assert!(wide >= 80.0, "{what}: {wide} for a name");
            }
        }
    }
}

/// Without a panel a list has all of the width.
#[test]
fn a_list_alone_keeps_its_columns() {
    let rt = ui(SIZES[0], go([Act::Go(Screen::Issues)]));
    let (list, panel) = (by_key(&rt, "issues"), by_key(&rt, "panel"));
    assert!((end(list) - end(panel)).abs() <= 1.5);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.key.as_deref() == Some("filter"))
    );
    let project = rt.state.db.projects[0].name.clone();
    let all = rt.elements();
    let mut names = all.iter().filter(|e| e.text.as_deref() == Some(&*project));
    assert!(
        names.any(|e| e.rect[0] > 420.0),
        "the column of the project"
    );
}

#[test]
fn the_columns_of_the_agents_never_touch() {
    for size in SIZES {
        for id in ["Z-42", "Z-104217"] {
            let rt = ui(size, |s| {
                for a in &mut s.db.agents {
                    (a.state, a.on) = (AgentState::HandingOff, id.into());
                    a.machine = "MacBook Pro in the office".into();
                }
                s.apply(Act::Go(Screen::Agents));
            });
            let on = words(&rt, id);
            let machine = words(&rt, "MacBook Pro in the office");
            assert!(end(on) + 8.0 <= machine[0], "{size:?}: {on:?} {machine:?}");
            assert!(end(words(&rt, "Handing off")) <= on[0], "{size:?}");
        }
    }
}

/// The first thing a new person reads there.
#[test]
fn how_to_connect_an_agent_is_never_cut() {
    for size in SIZES {
        let rt = ui(size, go([Act::Go(Screen::Agents)]));
        let all = rt.elements();
        let line = all.iter().find(|e| {
            let text = e.text.as_deref();
            text.is_some_and(|t| t.starts_with("Paste one prompt"))
        });
        let line = line.unwrap();
        assert!(!line.truncate, "{size:?}: ends with an ellipsis");
        let style = rune::TextStyle::new(13.0, 400.0).lh(20.0).tracking(-0.08);
        let text = line.text.as_deref();
        let high = rune::text::measure(text.unwrap(), &[], style, Some(line.rect[2])).1;
        assert!(line.rect[3] >= high - 1.0, "{size:?}: {:?}", line.rect);
        let row = by_key(&rt, "connect");
        assert!(line.rect[1] >= row[1] && line.rect[1] + line.rect[3] <= row[1] + row[3]);
        assert!(apart(line.rect, by_key(&rt, "copy-prompt")), "{size:?}");
    }
}

/// A long name of a view ends with an ellipsis. With many views the others are reached sideways.
#[test]
fn a_view_is_never_cut_inside_its_name() {
    for (size, open) in [(SIZES[0], false), (SIZES[1], true), (SIZES[2], true)] {
        let mut acts = vec![Act::Go(Screen::Issues)];
        acts.extend(open.then(|| Act::Open("Z-42".into())));
        let rt = ui(size, go(acts));
        let strip = by_key(&rt, "tabs");
        let all = rt.elements();
        let tabs: Vec<_> = all.iter().filter(|e| e.role == "tab").collect();
        assert_eq!(tabs.len(), 2 + rt.state.db.views.len());
        for t in tabs {
            assert!(end(t.rect) <= end(strip) + 0.5, "{size:?}: {:?}", t.label);
        }
        for short in ["All", "Active"] {
            let is = rune::text::measure(short, &[], MEDIUM, None).0;
            assert!(words(&rt, short)[2] >= is - 0.5, "{size:?}: {short} is cut");
        }
    }
    let rt = ui(SIZES[0], |s| {
        for n in 0..12 {
            let mut v = s.db.views[0].clone();
            v.name = format!("Customer view number {n}");
            s.db.views.push(v);
        }
        s.apply(Act::Go(Screen::Issues));
    });
    let all = rt.elements();
    let strip = all.iter().find(|e| e.key.as_deref() == Some("tabs"));
    assert!(strip.unwrap().scroll_axes[0], "it scrolls");
    let last = words(&rt, "Customer view number 11");
    assert!(last[2] >= 50.0, "{last:?}: nothing of the name is left");
}

/// Today never covers the name of another month, and its own month is always named by one of both.
#[test]
fn every_month_of_the_roadmap_can_be_read() {
    for size in SIZES {
        for day in [30, 33, 41, 44, 45, 52, 56, 60] {
            let today = format!("Dec {}", day - 29);
            let rt = ui(size, |s| {
                (s.db.timeline.today, s.db.timeline.today_label) = (day, today.clone());
                s.apply(Act::Go(Screen::Projects));
                s.apply(Act::ProjectTab(PTab::Roadmap));
            });
            let now = words(&rt, &today);
            let all = rt.elements();
            for m in ["Nov", "Dec", "Jan", "Feb", "Mar"] {
                let name = all.iter().find(|e| e.text.as_deref() == Some(m));
                match name {
                    Some(e) => assert!(apart(e.rect, now), "{size:?} {today} covers {m}"),
                    None => assert_eq!(m, "Dec", "{size:?} {today}"),
                }
            }
        }
    }
}

/// Data of a real company is long.
#[test]
fn long_words_stay_in_their_column() {
    for size in SIZES {
        let rt = ui(size, |s| {
            for p in &mut s.db.pages {
                for f in &mut p.facts {
                    (f.text, f.source) =
                        (LONG.into(), "Customer onboarding and billing 2027".into());
                }
            }
            s.apply(Act::OpenPage("payments".into()));
        });
        let all = rt.elements();
        let of = |text: &str| -> Vec<[f32; 4]> {
            let found = all.iter().filter(|e| e.text.as_deref() == Some(text));
            found.map(|e| e.rect).collect()
        };
        let (facts, sources) = (of(LONG), of("Customer onboarding and billing 2027"));
        assert!(!facts.is_empty() && facts.len() == sources.len());
        for (f, source) in facts.iter().zip(&sources) {
            assert!(
                apart(*f, *source) && f[2] > 120.0,
                "{size:?} {f:?} {source:?}"
            );
        }

        let rt = ui(size, |s| {
            for i in &mut s.db.issues {
                i.title = LONG.into();
            }
            go(contacts([]))(s);
        });
        let all = rt.elements();
        let steps = all.iter().filter(|e| e.text.as_deref() == Some(LONG));
        let steps: Vec<_> = steps.map(|e| e.rect).collect();
        assert!(!steps.is_empty());
        for step in steps {
            let row = all.iter().filter(|e| e.rect[0] > step[0] + 1.0);
            let row = row.filter(|e| e.text.is_some() && (e.rect[1] - step[1]).abs() < 12.0);
            for x in row {
                assert!(apart(step, x.rect), "{size:?}: {:?}", x.text);
            }
        }

        let rt = ui(size, |s| {
            for c in &mut s.db.vault {
                (c.name, c.last) = (LONG.into(), LONG.into());
            }
            s.apply(Act::OpenVault);
        });
        let panel = by_key(&rt, "panel");
        let (name, used) = (
            words(&rt, LONG),
            words(&rt, &format!("Last used by {LONG}")),
        );
        assert!(end(name) <= used[0] && end(used) <= end(panel), "{size:?}");
        let keys = format!("{} keys", rt.state.db.vault[0].keys.len());
        assert!(apart(words(&rt, &keys), used), "{size:?}");
    }
}
