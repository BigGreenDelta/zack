//! Projects: overview, roadmap, cycles, project page.
use super::adding;
use super::contacts;
use super::issues::{TIGHT, capsule, groups};
use super::time;
use super::widgets::*;
use super::{plan, timeline};
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::adding::Add;
use crate::state::plan::{Below, Do};
use crate::state::{Act, PTab, Screen, State};
use crate::table::Row as _;
use rune::{Cx, El, col, el, row};
use zack_i18n::worded;
use zack_proto::parts::Part;

pub fn view(s: &State, cx: &mut Cx<State>, room: super::Room) -> El {
    if let Some(p) = s.proj.as_ref().and_then(|p| s.db.project(p)) {
        return adding::target(s, page(s, p, cx, room), Some(&p.id));
    }
    let t = &s.t;
    let mut tabs = vec![
        (t!("projects.overview"), PTab::Overview),
        (t!("projects.roadmap"), PTab::Roadmap),
    ];
    if !s.off(Part::Cycles) {
        tabs.push((t!("projects.cycles"), PTab::Cycles));
    }
    let mut ptab = s.ptab;
    if !s.db.archived.is_empty() {
        tabs.push((t!("projects.archive"), PTab::Archive));
    } else if ptab == PTab::Archive {
        ptab = PTab::Overview;
    }
    if ptab == PTab::Cycles && s.off(Part::Cycles) {
        ptab = PTab::Overview;
    }
    let mut tabs: Vec<_> = tabs
        .into_iter()
        .map(|(l, v)| (l.to_string(), ptab == v, Act::ProjectTab(v)))
        .collect();
    let (name, key, act) = match ptab {
        PTab::Cycles => (
            t!("linear-edit.new_cycle"),
            "new-cycle",
            Do::NewCycle(String::new()).into(),
        ),
        _ => (t!("actions.new_project"), "new-project", Act::NewProject),
    };
    let new = button(t, Kind::Secondary, Some(&icons::PLUS), name, "", act).key(key);
    // Of the three only the cycle is a list that goes on beside an open issue.
    let covered = match s.ptab {
        PTab::Cycles => room.covered,
        _ => 0.0,
    };
    let tight = covered > 0.0 && room.list() < TIGHT;
    let new = (!tight).then_some(new);
    if tight {
        tabs.retain(|x: &(String, bool, Act)| x.1);
    }
    let head = header(t, t!("actions.projects"), tabs, new.into_iter().collect());
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(head.pr(10.0 + covered))
        .child(match ptab {
            PTab::Archive => archive(s),
            PTab::Overview => overview(s),
            PTab::Roadmap => timeline::roadmap(s, room.width),
            PTab::Cycles => cycles(s, cx, room),
        })
        .children((!s.sel.is_empty()).then(|| capsule(s)))
}

fn overview(s: &State) -> El {
    let t = &s.t;
    let today = s.db.timeline.today;
    let heads = [
        (t!("actions.project"), 0.23),
        (t!("projects.health"), 0.16),
        (t!("projects.progress"), 0.18),
        (t!("projects.next_milestone"), 0.43),
        (t!("linear-edit.lead"), 130.0),
        (t!("projects.target_2"), 70.0),
    ];
    let rows = s.db.projects.iter().map(|p| {
        let (d, n) = s.db.progress(&p.id);
        let next = p.ms.iter().find(|m| m.day >= today).or(p.ms.last());
        let next = match next {
            Some(m) => row().child(cut(&m.name, BODY, t.ink)).child(txt(
                worded(&m.date),
                num(BODY),
                t.ink3,
            )),
            None => row().child(txt(t!("projects.none_yet"), BODY, t.ink3)),
        };
        let target = match (p.target.as_str(), p.health) {
            ("", _) => txt(t!("state.no_date"), BODY, t.ink3),
            (d, Health::Off) => txt(worded(d), num(BODY), t.needs.ink),
            (d, _) => txt(worded(d), num(BODY), t.ink2),
        };
        let e = table_row(t)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(cell(
                0.23,
                row()
                    .child(bead(t, p.bead))
                    .child(cut(&p.name, MEDIUM, t.ink)),
            ))
            .child(cell(
                0.16,
                row()
                    .child(health_dot(t, p.health))
                    .child(txt(p.health.name(), BODY, t.ink)),
            ))
            .child(cell(
                0.18,
                row().child(progress_ring(t, d, n)).child(txt(
                    t!("inspector.of", done = d, subs = n),
                    num(BODY),
                    t.ink,
                )),
            ))
            .child(cell(0.43, next))
            .child(cell(
                130.0,
                row()
                    .child(badge(s, &p.lead))
                    .child(cut(s.db.name(&p.lead), BODY, t.ink)),
            ))
            .child(cell(70.0, row().justify_end().child(target)).pr(0.0));
        focusable(
            actions::menu(e, On::Project(p.id.clone()))
                .key(format!("project-{}", p.id))
                .role("button")
                .label(&*p.name)
                .on_press(on(Act::OpenProject(p.id.clone()))),
            t,
        )
    });
    let (outer, inner) = tables("projects");
    outer.child(inner.child(table_head(t, &heads)).children(rows))
}

fn archive(s: &State) -> El {
    let t = &s.t;
    let rows = s.db.archived.iter().map(|a| {
        let sign = match (&a.project, a.issues.first()) {
            (Some(p), _) => Some(bead(t, p.bead)),
            (None, i) => i.map(|i| issue_ring(t, i)),
        };
        let back = Act::BringBack(a.id().into());
        let back = button(t, Kind::Quiet, None, t!("projects.bring_back"), "", back);
        // What was archived before its project waits for the project.
        let waits = a.project.is_none()
            && a.issues.iter().any(|i| {
                let mut projects = s.db.archived.iter().filter_map(|b| b.project.as_ref());
                projects.any(|p| p.id == i.project)
            });
        table_row(t)
            .gap(8.0)
            .child(row().w(16.0).justify_center().children(sign))
            .child(cut(a.name(), MEDIUM, t.ink).grow(1.0))
            .children((!waits).then(|| back.key(format!("back-{}", a.id()))))
    });
    let (outer, inner) = tables("archive");
    outer.child(inner.children(rows))
}

// ── Cycles ─────────────────────────────────────────────────────────────────

fn cycles(s: &State, cx: &mut Cx<State>, room: super::Room) -> El {
    let t = &s.t;
    let Some(c) = &s.db.cycle else {
        let none = empty(t, t!("projects.no_cycle_is_running"), "", None)
            .grow(0.0)
            .py(48.0);
        return scroll("cycles")
            .mr(room.covered)
            .pb(48.0)
            .child(none)
            .child(plan::other_cycles(s));
    };
    let pool: Vec<_> = s.db.issues.iter().filter(|i| s.shows(i)).collect();
    let n = |st: St| pool.iter().filter(|i| i.st == st).count() as f32;
    let (done, work) = (n(St::Done), n(St::Working));
    let rest = (pool.len() as f32 - done - work).max(0.0);
    let part = |share: f32, c| el().h(6.0).w(0.0).grow(share).fill(c);
    // Beside a panel in a small window how far it is matters more than its days.
    let tight = room.list() < TIGHT;
    let days = (!tight).then(|| {
        cut(
            format!(
                "{}, {}",
                c.dates,
                plan::days_left(c.to - s.db.timeline.today)
            ),
            num(BODY),
            t.ink3,
        )
    });
    let head = col()
        .px(if tight { 16.0 } else { 24.0 })
        .pt(24.0)
        .pb(16.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(plan::cycle_press(
                    s,
                    c,
                    row()
                        .px(6.0)
                        .mx(-6.0)
                        .radius(6.0)
                        .min_w(0.0)
                        .shrink()
                        .child(cut(&c.name, LEAD.lh(20.0), t.ink)),
                ))
                .children(days)
                .child(gap())
                .child(txt(
                    t!("projects.of_done", d = done as usize, n = pool.len()),
                    num(BODY),
                    t.ink2,
                )),
        )
        .child(
            row()
                .mt(12.0)
                .h(6.0)
                .gap(2.0)
                .radius(3.0)
                .clip_rounded(3.0)
                .children(
                    [(done, t.ink2), (work, t.idle), (rest, t.line2)]
                        .into_iter()
                        .filter(|x| x.0 > 0.0)
                        .map(|(v, c)| part(v, c)),
                ),
        );
    scroll("cycles")
        .mr(room.covered)
        .pb(48.0)
        .child(head)
        // The issues grow with what is in sight, so nothing may stand below them.
        .child(plan::other_cycles(s))
        .child(groups(s, cx, room.list()))
}

// ── Project page ───────────────────────────────────────────────────────────

fn page(s: &State, p: &Project, cx: &mut Cx<State>, room: super::Room) -> El {
    let t = &s.t;
    let (d, n) = s.db.progress(&p.id);
    let health = Health::SET
        .map(|h| {
            (
                if p.health == h {
                    Some(health_dot(t, h))
                } else {
                    None
                },
                h.name().to_string(),
                p.health == h,
                Act::Health(h),
            )
        })
        .to_vec();
    // The panel of an issue covers the header as well, that of a contact begins below it.
    let covered = if s.open.is_some() { room.covered } else { 0.0 };
    let width = room.width - covered;
    let back = Act::Go(Screen::Projects);
    let projects = t!("actions.projects");
    let top = if width < TIGHT {
        // Leave room for both tabs and the List/Board switch.
        head(t)
            .pl(4.0)
            .gap(2.0)
            .child(icon_button(t, &icons::CHEVL, projects, back))
    } else {
        head(t)
            .child(link(t, projects, t.ink2, back))
            .child(txt("/", BODY, t.ink3))
            .child(bead(t, p.bead))
    };
    let top = top.child(cut(&p.name, BOLD, t.ink));
    let top = contacts::header_end(s, top, width).pr(10.0 + covered);
    if s.contacts.on {
        return col()
            .grow(1.0)
            .min_h(0.0)
            .child(top)
            .child(contacts::view(s, cx, room));
    }
    let facts = row()
        .flex_wrap()
        .gap(20.0)
        .mt(20.0)
        .items_center()
        .child(segments(t, t!("projects.health"), health))
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(progress_ring(t, d, n))
                .child(txt(t!("projects.of_done", d = d, n = n), num(BODY), t.ink)),
        )
        .children(plan::facts(s, p));
    let mut inner = col()
        .w_full()
        .max_w(824.0)
        .px(if room.list() < TIGHT { 16.0 } else { 32.0 })
        .pt(28.0)
        .pb(20.0)
        .child(plan::title(s, p))
        .child(facts)
        .children(below(s, p))
        .children(plan::milestones(s, p))
        .children(plan::own_cycles(s, p));
    if p.product {
        let part = |x: Side, l: &str| (None, l.to_string(), s.side == x, Act::Side(x));
        inner = inner.child(row().mt(28.0).child(segment(
            t,
            t!("overlays.side"),
            vec![
                part(Side::Sales, t!("projects.sales")),
                part(Side::Product, t!("model.product")),
            ],
        )));
    }
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(top)
        .child(
            scroll(&format!("project-{}", p.id))
                .mr(room.covered)
                .items_center()
                .child(inner)
                .child(col().w_full().max_w(824.0).px(16.0).pb(64.0).child(groups(
                    s,
                    cx,
                    room.list().min(824.0) - 32.0,
                ))),
        )
        .children((!s.sel.is_empty()).then(|| capsule(s)))
}

/// What a project has besides its issues: a word each, and below them the one that is open.
fn below(s: &State, p: &Project) -> Option<El> {
    let t = &s.t;
    let open = |x: Below| {
        let now = s.plan.below.as_ref();
        now.is_some_and(|(id, now)| *now == x && s.db.project(id).is_some_and(|q| q.id == p.id))
    };
    let pages = pages(s, p);
    let said = super::heard::section(s, p);
    let w = s.db.worth(&p.id);
    let hours = time::facts(s, p);
    // Without hours and a rate the menu of the project has it.
    let set = hours.is_some() || w.billable || w.budget.is_some() || open(Below::Worth);
    let worth = time::terms(s, p).filter(|_| set);
    let words = |name: &str, on_: bool| txt(name, BODY, if on_ { t.ink } else { t.ink2 });
    let count = s.heard.as_ref().filter(|h| h.of(p));
    let count = count.and_then(|h| h.lines.as_ref()).map(|x| x.1 as usize);
    let mut heads = row().flex_wrap().gap(20.0).mt(12.0).items_center();
    // Whoever sees no rates still sees the hours.
    let (hours, alone) = match worth {
        Some(_) => (hours, None),
        None => (None, hours),
    };
    let hours_alone = alone.is_some();
    heads = heads.children(alone);
    let all = [
        (Below::Worth, t!("calm.rate_and_budget"), None, worth),
        (
            Below::Pages,
            t!("state.pages"),
            Some(pages.len()),
            (!pages.is_empty()).then(|| documents(s, p, pages)),
        ),
        (Below::Said, t!("slack.elsewhere"), count, said),
    ];
    let mut hours = hours;
    let (mut any, mut body) = (hours_alone, None);
    for (x, name, n, e) in all {
        let Some(e) = e else { continue };
        any = true;
        let on_ = open(x);
        let mark = if on_ { &icons::DOWN } else { &icons::CHEV };
        let hours = if x == Below::Worth {
            hours.take()
        } else {
            None
        };
        let says = hours.unwrap_or_else(|| words(name, on_));
        let head = row()
            .key(format!("below-{x:?}"))
            // The hours need a second line in a small window.
            .min_h(28.0)
            .max_w_full()
            .min_w(0.0)
            .gap(6.0)
            .px(6.0)
            .mx(-6.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(ic(mark, 12.0, t.ink3))
            .child(says.min_w(0.0).shrink())
            .children(n.map(|n| txt(n.to_string(), num(BODY), t.ink3)))
            .role("button")
            .label(name)
            .expanded(on_)
            .on_press(on(Do::Below(p.id.clone(), x).into()));
        heads = heads.child(focusable(head, t));
        if on_ {
            body = Some(e);
        }
    }
    any.then(|| col().child(heads).children(body))
}
/// The wiki pages of a project. The parts of a long document stand below its first page.
fn pages<'a>(s: &'a State, p: &Project) -> Vec<&'a Page> {
    let all = s.db.pages.iter().map(|q| &**q);
    all.filter(|q| q.project.as_ref() == Some(&p.id) && q.parent.is_none())
        .collect()
}
fn documents(s: &State, p: &Project, rows: Vec<&Page>) -> El {
    let t = &s.t;
    let add = link(
        t,
        t!("voice.add_documents"),
        t.ink2,
        Act::Adding(Add::Open(Some(p.id.clone()))),
    );
    let rows = rows.into_iter().map(|q| {
        let e = row()
            .key(format!("project-page-{}", q.id))
            .h(32.0)
            .mx(-8.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(ic(&icons::PAGE, 14.0, t.ink3))
            .child(cut(&q.name, BODY, t.ink))
            .children(lock(t, q.private))
            .child(gap())
            .child(cut(&q.editor, BODY, t.ink3))
            .role("button")
            .label(&*q.name)
            .on_press(on(Act::OpenPage(q.id.clone())));
        focusable(actions::menu(e, On::Page(q.id.clone())), t)
    });
    let add = row().h(32.0).items_center().child(add);
    col().mt(4.0).children(rows).child(add)
}
