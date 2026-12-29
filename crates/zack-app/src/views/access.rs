//! Access: who may use what, until when, and one press that ends it. The things come from the server,
//! see `zack_proto::access`, the keys from the replica. The map shows the same as a picture.
use super::Room;
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{AccessTab, Act, State, left};
use crate::theme::Tokens;
use chrono::{DateTime, Utc};
use rune::{Cx, El, Icon, col, el, row};
use zack_proto::PassKind;
use zack_proto::access::{End, Receiver, Stands, Thing, Way};

/// The same columns under every title, so the eye goes down one line.
const WHAT_W: f32 = 0.31;
const WHO_W: f32 = 0.31;
const MAY_W: f32 = 0.24;
const ENDS_W: f32 = 0.14;
const ACTS_W: f32 = 200.0;
const HEADS: [(&str, f32); 5] = [
    ("What", WHAT_W),
    ("Who", WHO_W),
    ("What they may do", MAY_W),
    ("Ends in", ENDS_W),
    ("", ACTS_W),
];
/// What kinds of things there are. One without a sentence is only there with a thing of it.
struct Section {
    kind: PassKind,
    title: &'static str,
    /// What it is, for whoever sees it for the first time.
    about: &'static str,
    add: Option<(&'static Icon, &'static str, &'static str, fn() -> Act)>,
}
const SECTIONS: [Section; 5] = [
    Section {
        kind: PassKind::Machine,
        title: "Computers",
        about: "Your computers that reach each other. Adding one opens a terminal that shows how.",
        add: Some((&icons::PLUS, "Add a computer", "add-computer", || {
            Act::AddComputer
        })),
    },
    Section {
        kind: PassKind::Screen,
        title: "Screens",
        about: "",
        add: None,
    },
    Section {
        kind: PassKind::Service,
        title: "Services",
        about: "Services like Railway that agents use without seeing the sign-in.",
        add: Some((&icons::PLUG, "Connect a service", "services", || {
            Act::Services
        })),
    },
    Section {
        kind: PassKind::Shelf,
        title: "Folders",
        about: "",
        add: None,
    },
    Section {
        kind: PassKind::Visit,
        title: "Visitors",
        about: "Somebody outside shows you their screen while you help. They can stop it at any time.",
        add: Some((&icons::SCREEN, "Help a customer", "help", || {
            Act::Help(String::new())
        })),
    },
];

pub fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    let tab = |l: &str, v| (l.to_string(), s.access_tab == v, Act::AccessTab(v));
    let tabs = vec![tab("List", AccessTab::List), tab("Map", AccessTab::Map)];
    let (tools, body) = match s.access_tab {
        AccessTab::List => (vec![], list(s)),
        AccessTab::Map => (super::map::tools(s, room), super::map::view(s, cx, room)),
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(&s.t, "Access", tabs, tools))
        .child(body)
}

fn list(s: &State) -> El {
    let (outer, inner) = tables("access");
    let missing = s.access.is_none().then(|| {
        let words = match s.offline {
            true => "No connection. Computers, services and visitors show up when it is back.",
            false => "Computers, services and visitors are not here yet.",
        };
        para(words, BODY, s.t.ink3)
            .px(8.0)
            .py(12.0)
            .key("access-missing")
    });
    let there = SECTIONS.iter().filter(|_| s.access.is_some());
    let sections = there.enumerate().filter_map(|(n, x)| section(s, x, n == 0));
    outer.child(inner.children(missing).children(sections).child(keys(s)))
}
fn section(s: &State, x: &Section, first: bool) -> Option<El> {
    let t = &s.t;
    let now = s.db.now();
    let things: Vec<&Thing> = s.things().iter().filter(|a| a.kind == x.kind).collect();
    if things.is_empty() && x.about.is_empty() {
        return None;
    }
    let mut title = table_title(t, x.title)
        .min_h(44.0)
        .py(6.0)
        .child(para(x.about, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0));
    if let Some((icon, words, key, act)) = &x.add {
        title = title.child(button(t, Kind::Secondary, Some(icon), words, "", act()).key(*key));
    }
    let mut table = col().key(format!("access-{}", x.title)).child(title);
    if !first {
        table = table.mt(28.0);
    }
    if things.is_empty() {
        return Some(table);
    }
    let rows = things.into_iter().flat_map(|thing| rows(s, thing, now));
    Some(table.child(table_head(t, &HEADS)).children(rows))
}

/// One line for each who may use it. The first one names the thing.
fn rows(s: &State, thing: &Thing, now: DateTime<Utc>) -> Vec<El> {
    let t = &s.t;
    let open = |w: &&Way| w.until.is_none_or(|at| at > now);
    let ways: Vec<&Way> = thing.ways.iter().filter(open).collect();
    let line = |n: usize, cells: [El; 3], end: Option<El>| {
        let id = ways.get(n).map_or(thing.id, |w| w.id);
        let mut acts = row().w(ACTS_W).gap(8.0).items_center().justify_end();
        let sure = format!("c:{}", thing.id);
        let asks = s.sure.as_ref() == Some(&sure);
        let whole = n == 0 && thing.removable;
        if whole && asks {
            let end = End {
                kind: thing.kind,
                thing: thing.id,
                way: None,
            };
            acts = acts
                .child(edged(t, "Remove now", t.needs.ink, Act::End(end)).key("remove-now"))
                .child(edged(t, "Keep", t.ink2, Act::Sure(None)).key("keep"));
        } else {
            let here = thing.kind == PassKind::Machine && thing.state == Stands::On;
            acts = acts.children((n == 0 && here).then(|| {
                ghost(t, "Open", t.ink2, Act::VisitComputer(thing.name.clone()))
                    .label(format!("Open a terminal on {}", thing.name))
                    .key(format!("open-{}", thing.id))
            }));
            acts = acts.children(whole.then(|| {
                ghost(t, "Remove", t.ink3, Act::Sure(Some(sure)))
                    .label(format!("Remove {}", thing.title()))
                    .key(format!("remove-{}", thing.id))
            }));
            acts = acts.children(end);
        }
        table_row(t)
            .key(format!("access-{}-{id}", thing.id))
            .child(match n {
                0 => cell(WHAT_W, what(s, thing)),
                _ => cell(WHAT_W, row()),
            })
            .children(
                cells
                    .into_iter()
                    .zip([WHO_W, MAY_W, ENDS_W])
                    .map(|(e, w)| cell(w, e)),
            )
            .child(acts)
    };
    if ways.is_empty() {
        let words = match thing.state {
            Stands::On | Stands::Off => "Nobody may use it",
            _ => thing.says(),
        };
        let words = row().child(cut(words, BODY, t.ink3).help_when_truncated(words));
        return vec![line(0, [words, row(), row()], None)];
    }
    let each = ways.iter().enumerate().map(|(n, way)| {
        let end = way.ends.then(|| {
            let end = End {
                kind: thing.kind,
                thing: thing.id,
                way: Some(way.id),
            };
            edged(t, "End", t.ink2, Act::End(end))
                .label(format!("End: {}, {}", thing.title(), way.to.words()))
                .key(format!("end-{}", way.id))
        });
        // What the server has to pass on first is not over yet.
        let closing = thing.state == Stands::Closing && way.id == thing.id;
        let may = match (&way.part, closing) {
            (_, true) => thing.says().to_owned(),
            (Some(part), _) => format!("{}, only {part}", thing.may(way.level)),
            _ => thing.may(way.level).to_owned(),
        };
        let cells = [
            who(s, &way.to),
            row().child(cut(&*may, BODY, t.ink2).help_when_truncated(&*may)),
            row().child(ends(t, way, now)),
        ];
        line(n, cells, end)
    });
    each.collect()
}
/// Its picture, whether it is there right now, and its name, which leads to where more is decided.
fn what(s: &State, thing: &Thing) -> El {
    let t = &s.t;
    let icon = match thing.kind {
        PassKind::Machine | PassKind::Screen => ic(&icons::MONITOR, 14.0, t.ink2),
        PassKind::Shelf => ic(&icons::FOLDER, 14.0, t.ink2),
        PassKind::Visit => ic(&icons::SCREEN, 14.0, t.ink2),
        PassKind::Service => match zack_proto::mark::of(&thing.name) {
            Some(_) => crate::marks::one(&[&thing.name], 14.0, t.ink2),
            None => ic(&icons::PLUG, 14.0, t.ink2),
        },
    };
    let light = match thing.state {
        Stands::On => dot(8.0, t.working.glyph),
        Stands::SignIn => dot(8.0, t.needs.glyph),
        _ => el().size(8.0, 8.0).radius(4.0).border(1.5, t.idle),
    };
    let name = match &thing.page {
        Some(page) => focusable(
            row()
                .radius(4.0)
                .hover_fill(t.hover)
                .child(cut(thing.title(), MEDIUM, t.ink))
                .role("button")
                .label(format!("Open {}", thing.title()))
                .on_press(on(Act::Thing(page.clone()))),
            t,
        ),
        None => row().child(cut(thing.title(), MEDIUM, t.ink)),
    };
    // A state that is not what one would expect says so. The rest is what the thing is.
    let about = match thing.state {
        Stands::SignIn => (thing.says(), t.needs.ink),
        _ if thing.kind == PassKind::Visit => (thing.says(), t.ink3),
        _ => (&*thing.about, t.ink3),
    };
    row()
        .label(format!("{}, {}", thing.title(), thing.says()))
        .child(light)
        .child(icon)
        .child(name.shrink().min_w(0.0))
        .child(
            cut(about.0, BODY, about.1)
                .grow(1.0)
                .w(0.0)
                .help_when_truncated(about.0),
        )
}
fn who(s: &State, to: &Receiver) -> El {
    let t = &s.t;
    let words = to.words();
    let face = match to {
        Receiver::Person { me: true, .. } => Some(s.db.me.clone()),
        Receiver::Person { name, .. } | Receiver::Agent { name, .. } => {
            let known = s.db.who.iter().find(|w| w.name == *name);
            known.map(|w| w.id.clone())
        }
        _ => None,
    };
    let face = match face {
        Some(id) => badge(s, &id),
        None => ic(&icons::USERS, 14.0, t.ink2),
    };
    row()
        .child(face)
        .child(cut(&*words, BODY, t.ink).help_when_truncated(&*words))
}
fn ends(t: &Tokens, way: &Way, now: DateTime<Utc>) -> El {
    let Some(until) = way.until else {
        let words = match way.issue {
            Some(n) => format!("When Z-{n} closes"),
            None => "No end".into(),
        };
        return cut(words, BODY, t.ink3);
    };
    let min = (until - now).num_minutes().max(0);
    let words = match min / (24 * 60) {
        0 => left(min),
        1 => "1 day".into(),
        days => format!("{days} days"),
    };
    txt(words, num(BODY), if min < 10 { t.needs.ink } else { t.ink })
}

/// Which agent can read a key right now. The keys themselves are in the Vault.
fn keys(s: &State) -> El {
    let t = &s.t;
    let about = "Agents that can read a key right now. You open one when an agent asks for it.";
    let title = table_title(t, "Keys")
        .min_h(44.0)
        .py(6.0)
        .child(para(about, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0));
    let rows = s.db.leases.iter().map(|l| {
        let place = match l.all {
            true => format!("May use it on {}, all agents", l.machine),
            false => format!("May use it on {}", l.machine),
        };
        let ends = if l.min < 10 { t.needs.ink } else { t.ink };
        let end = edged(t, "End", t.ink2, Act::Revoke(l.id.clone()))
            .label(format!("End: {}, {}", l.key, l.who))
            .key(format!("end-l:{}", l.id));
        table_row(t)
            .key(format!("lease-{}", l.id))
            .child(cell(
                WHAT_W,
                row()
                    .child(ic(&icons::KEY, 14.0, t.ink2))
                    .child(cut(&l.key, MONO, t.ink).help_when_truncated(&*l.key)),
            ))
            .child(cell(
                WHO_W,
                row()
                    .child(badge(s, &l.who))
                    .child(cut(s.db.name(&l.who), BODY, t.ink)),
            ))
            .child(cell(
                MAY_W,
                row().child(cut(&*place, BODY, t.ink2).help_when_truncated(&*place)),
            ))
            .child(cell(ENDS_W, row().child(txt(left(l.min), num(BODY), ends))))
            .child(row().w(ACTS_W).items_center().justify_end().child(end))
    });
    let mut table = col().mt(28.0).key("access-Keys").child(title);
    if s.vault_unavailable || s.db.leases.is_empty() {
        let words = match s.vault_unavailable {
            true => "Key access is unavailable. Open this page again to retry.",
            false => "No agent can read a key right now.",
        };
        table = table.child(txt(words, BODY, t.ink3).px(8.0).py(8.0));
    }
    if !s.db.leases.is_empty() {
        table = table.child(table_head(t, &HEADS)).children(rows);
    }
    table
}
