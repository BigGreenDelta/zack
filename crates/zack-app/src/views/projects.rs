//! Projects: overview, roadmap, cycles, project page. Also the list of saved views.
use super::adding;
use super::contacts;
use super::issues::{TIGHT, capsule, groups};
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::adding::Add;
use crate::state::{Act, PTab, Screen, State};
use crate::table::Row as _;
use chrono::{Datelike, NaiveDate, Weekday};
use rune::{Cx, El, Phase, col, el, row};
use zack_i18n::worded;

pub fn view(s: &State, cx: &mut Cx<State>, room: super::Room) -> El {
    if let Some(p) = s.proj.as_ref().and_then(|p| s.db.project(p)) {
        return adding::target(s, page(s, p, cx, room), Some(&p.id));
    }
    let t = &s.t;
    let mut tabs = vec![
        (t!("projects.overview"), PTab::Overview),
        (t!("projects.roadmap"), PTab::Roadmap),
    ];
    if s.db.cycle.is_some() {
        tabs.push((t!("projects.cycles"), PTab::Cycles));
    }
    let mut ptab = s.ptab;
    if !s.db.archived.is_empty() {
        tabs.push((t!("projects.archive"), PTab::Archive));
    } else if ptab == PTab::Archive {
        ptab = PTab::Overview;
    }
    let mut tabs: Vec<_> = tabs
        .into_iter()
        .map(|(l, v)| (l.to_string(), ptab == v, Act::ProjectTab(v)))
        .collect();
    let new = button(
        t,
        Kind::Secondary,
        Some(&icons::PLUS),
        t!("actions.new_project"),
        "",
        Act::NewProject,
    );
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
            PTab::Roadmap => roadmap(s, room.width),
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
        (t!("model.lead"), 130.0),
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

// ── Roadmap ────────────────────────────────────────────────────────────────

const ROW_H: f32 = 52.0;
const BAR_H: f32 = 24.0;
const MARK: f32 = 12.0;
const PROJECT_W: f32 = 136.0;
const HEALTH_W: f32 = 84.0;
const NEXT_W: f32 = 156.0;
const CHART_W: f32 = 380.0;
/// Day and month, of today or on the scale.
const DATE_W: f32 = 44.0;
/// Days ahead without a milestone, a due issue or the end before they count as a gap.
const GAP: i32 = 21;
/// What the dot of a due issue takes to be hit.
const DOT_W: f32 = 14.0;

/// What the scale says at this day, if anything: days, Mondays, months or quarters, as many as fit.
/// The first of a year carries its number once the months are gone.
fn mark(d: NaiveDate, day_w: f32) -> Option<String> {
    let (here, name) = match day_w {
        w if w >= DATE_W + 8.0 => (true, "%b %-d"),
        w if w * 7.0 >= DATE_W + 20.0 => (d.weekday() == Weekday::Mon, "%b %-d"),
        w if w * 30.0 >= 40.0 => (d.day() == 1, "%b"),
        _ if d.month() == 1 => (d.day() == 1, "%Y"),
        _ => (d.day() == 1 && d.month0().is_multiple_of(3), "Q%q"),
    };
    here.then(|| worded(&d.format(name).to_string()).into())
}

/// Stretches of a project from today on in which nothing is due.
fn gaps(p: &Project, end: i32, dues: &[(i32, &Issue)], today: i32) -> Vec<(i32, i32)> {
    let start = p.from.max(today);
    let marks = p.ms.iter().map(|m| m.day);
    let dues = dues.iter().map(|d| d.0);
    let mut days: Vec<i32> = marks.chain(dues).chain([start, end]).collect();
    days.retain(|d| (start..=end).contains(d));
    days.sort();
    let pairs = days.windows(2).map(|w| (w[0], w[1]));
    pairs.filter(|(a, b)| b - a > GAP).collect()
}

/// Name above date, always in the same column, so the axis carries marks and nothing else.
fn next_milestone(s: &State, p: &Project, next: Option<&Milestone>) -> El {
    let t = &s.t;
    let e = col().w(NEXT_W).pr(12.0);
    let Some(m) = next else {
        let words = match p.target.as_str() {
            "" => t!("projects.no_target_date").to_string(),
            d => t!("projects.target", d = worded(d)),
        };
        return e.child(cut(words, BODY, t.ink3));
    };
    let mut date = row()
        .gap(6.0)
        .child(txt(worded(&m.date), num(META), t.ink3));
    let late = s.db.timeline.today - m.day;
    if late > 0 {
        date = date.child(txt(tn!("projects.late", late), num(META_M), t.needs.ink));
    }
    e.child(cut(&m.name, BODY, t.ink)).child(date)
}

fn share(done: usize, all: usize) -> String {
    t!("projects.of_done", d = done, n = all)
}
fn roadmap(s: &State, width: f32) -> El {
    let t = &s.t;
    let tl = &s.db.timeline;
    let span = s.span;
    let x = move |d: i32| (d as f32 - span.from) / span.days;
    let short = |d: i32| worded(&tl.date(d).format("%b %-d").to_string()).into_owned();
    let hit = |p: &Project, m: &Milestone| m.day < tl.today && p.health != Health::Off;

    let title = |w: f32, l: &str| txt(l, META, t.ink3).w(w);
    let names = col()
        .child(
            row()
                .h(32.0)
                .pt(6.0)
                .items_start()
                .child(title(PROJECT_W, t!("actions.project")))
                .child(title(HEALTH_W, t!("projects.health")))
                .child(title(NEXT_W, t!("projects.next_milestone"))),
        )
        .children(s.db.projects.iter().map(|p| {
            let (d, n) = s.db.progress(&p.id);
            let share = (n > 0).then(|| txt(share(d, n), num(META), t.ink3));
            let e = row()
                .h(ROW_H)
                .items_center()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .hover_fill(t.hover)
                .held(t.pressed)
                .child(
                    row()
                        .w(PROJECT_W)
                        .pr(12.0)
                        .gap(8.0)
                        .items_center()
                        .child(bead(t, p.bead))
                        .child(
                            col()
                                .min_w(0.0)
                                .shrink()
                                .child(cut(&p.name, MEDIUM, t.ink))
                                .children(share),
                        ),
                )
                .child(
                    row()
                        .w(HEALTH_W)
                        .gap(8.0)
                        .items_center()
                        .child(health_dot(t, p.health))
                        .child(txt(p.health.name(), BODY, t.ink)),
                )
                .child(next_milestone(s, p, p.ms.iter().find(|m| !hit(p, m))));
            focusable(
                e.role("button")
                    .label(format!("{}, {}", p.name, p.health.name()))
                    .on_press(on(Act::OpenProject(p.id.clone()))),
                t,
            )
        }));

    // The border of the panel is drawn over its content and takes no room from it. In a small window
    // the chart goes on behind the edge, where no name may stand.
    let edge = width + 2.0 - 16.0 - PROJECT_W - HEALTH_W - NEXT_W;
    let wide = (edge - 16.0).max(CHART_W);
    let edge = edge.min(wide);
    let day_w = wide / span.days;
    let mut chart = el()
        .key("chart")
        .grow(1.0)
        .min_w(CHART_W)
        .h(32.0 + ROW_H * s.db.projects.len() as f32)
        .clip_x()
        .on_magnify(move |s: &mut State, e, tx| {
            s.show_span(s.span.zoom(1.0 + e.delta, e.x / wide));
            tx.instant();
            true
        })
        .on_wheel(move |s: &mut State, e, tx| {
            if e.dx.abs() <= e.dy.abs() {
                return false;
            }
            s.show_span(s.span.pan(-e.dx / day_w));
            tx.instant();
            true
        });
    let first = span.from.floor() as i32;
    let scale = first..=first + span.days.ceil() as i32;
    let scale = scale.filter_map(|d| Some((d, mark(tl.date(d), day_w)?)));
    let scale: Vec<(i32, String)> = scale.collect();
    // Today stands left of its line, or right of it when a stretch of the scale has just begun, so it
    // covers as little of the scale as it can. A name it would touch gives way.
    let now = x(tl.today) * wide;
    let since = scale.iter().map(|m| m.0).filter(|d| *d <= tl.today).max();
    let since = now - since.map_or(0.0, |d| x(d) * wide);
    let left = now >= DATE_W + 4.0 && since >= DATE_W - 8.0 || now + DATE_W + 4.0 > edge;
    let label = if left { now - 4.0 - DATE_W } else { now + 4.0 };
    for (d, name) in &scale {
        let at = x(*d) * wide + 8.0;
        let end = at
            + if day_w * 7.0 >= DATE_W + 20.0 {
                DATE_W
            } else {
                28.0
            };
        if end <= edge && (end <= label || at >= label + DATE_W) {
            chart = chart.child(
                txt(name, num(META), t.ink3)
                    .key(format!("day-{d}"))
                    .pin(None, Some(6.0), None, None)
                    .left_frac(x(*d))
                    .ml(8.0),
            );
        }
        chart = chart.child(
            el().key(format!("line-{d}"))
                .pin(None, Some(32.0), None, Some(0.0))
                .left_frac(x(*d))
                .w(1.0)
                .fill(t.line),
        );
    }
    let back = t.ground.map_or(t.panel, |g| g[0]);
    let seen = |d: i32| (0.0..=1.0).contains(&x(d));
    for (n, p) in s.db.projects.iter().enumerate() {
        let top = 32.0 + ROW_H * n as f32;
        chart = chart.child(
            el().pin(Some(0.0), Some(top + ROW_H - 1.0), Some(0.0), None)
                .h(1.0)
                .fill(t.line),
        );
        let (d, total) = s.db.progress(&p.id);
        let open = |i: &Issue| i.project == p.id && !i.draft && i.st != St::Done;
        let dues = s.db.issues.iter().filter(|i| open(i)).filter_map(|i| {
            let i: &Issue = i;
            Some((i.due.as_ref()?.day, i))
        });
        let mut dues: Vec<(i32, &Issue)> = dues.collect();
        dues.sort_by_key(|d| d.0);
        let drag = s.drag.as_ref().filter(|d| d.0 == p.id).map(|d| d.1);
        let end = drag.or(p.to).filter(|to| drag.is_some() || x(*to) >= 0.0);
        if let Some(to) = end.filter(|to| x(p.from.min(*to)) <= 1.0) {
            // Without a start, or on its last day, a project is still long enough to take hold of.
            let long = ((to - p.from) as f32 * day_w).max(BAR_H);
            let inside = move |d: i32| (d - p.from) as f32 / (to - p.from) as f32;
            let bar = el()
                .key(format!("bar-{}", p.id))
                .pin(None, Some(top + 14.0), None, None)
                .left_frac(x(to))
                .ml(-long)
                .w(long)
                .h(BAR_H)
                .radius(6.0)
                .fill(t.plate)
                .border(1.0, t.line2)
                .clip_rounded(6.0);
            // A gap is a hole in the bar, with the outline of the bar all round. It says so in words where
            // they fit whole into what is in sight of it, and once until something is due: a milestone
            // in between ends no empty stretch.
            let holes = gaps(p, to, &dues, tl.today);
            let sight = move |(a, b): (i32, i32)| {
                let from = (x(a) * wide).max(0.0);
                (from, (x(b) * wide).min(edge) - from)
            };
            let empty = |a: &(i32, i32), b: &(i32, i32)| {
                let due = |d: &(i32, &Issue)| (a.1..=b.0).contains(&d.0);
                !dues.iter().any(due)
            };
            let widest = holes.chunk_by(empty).filter_map(|one| {
                let wide = |h: &&(i32, i32)| sight(**h).1;
                one.iter().max_by(|a, b| wide(a).total_cmp(&wide(b)))
            });
            let widest: Vec<(i32, i32)> = widest.copied().collect();
            let holes = holes.into_iter().map(|(a, b)| {
                let words = t!("projects.nothing_due_to", a = short(a), b = short(b));
                let (from, room) = sight((a, b));
                let need =
                    rune::text::measure(t!("projects.nothing_due"), &[], META, None).0 + 2.0 * MARK;
                let says = (need <= room && widest.contains(&(a, b))).then(|| {
                    let e = row().pin(Some(from - x(a) * wide), Some(0.0), None, Some(0.0));
                    let e = e.w(room).items_center().justify_center();
                    e.child(txt(t!("projects.nothing_due"), META, t.ink3))
                });
                el().key(format!("gap-{a}"))
                    .pin(None, Some(1.0), None, Some(1.0))
                    .left_frac(inside(a))
                    .w_frac((b - a) as f32 / (to - p.from) as f32)
                    .fill(back)
                    .border_sides([0.0, 1.0, 0.0, 1.0], t.line2)
                    .children(says)
                    .role("image")
                    .label(&*words)
                    .help(words)
            });
            let bar = bar.children(holes).role("button").label(format!(
                "{}, {}",
                p.name,
                share(d, total)
            ));
            chart = chart.child(focusable(
                bar.on_press(on(Act::OpenProject(p.id.clone()))),
                t,
            ));
            let (id, end) = (p.id.clone(), p.to.unwrap_or(to));
            let from = p.from.min(end);
            let grip = el()
                .key(format!("end-{id}"))
                .pin(None, Some(top + 14.0), None, None)
                .left_frac(x(to))
                .ml(-6.0)
                .size(12.0, BAR_H)
                .cursor(rune::Cursor::ResizeEw);
            chart = chart.child(grip.on_drag(move |s: &mut State, d, tx| {
                let day = (end + (d.dx / day_w).round() as i32).max(from);
                tx.instant();
                s.drag = (d.phase != Phase::Up).then(|| (id.clone(), day));
                if d.phase == Phase::Up && !d.cancelled && !d.escaped && day != end {
                    s.run(Act::Target(id.clone(), day), tx);
                }
            }));
        }
        // Overdue is one calm line from the missed date to today. The words stand in the column.
        if let Some(to) = drag.or(p.to)
            && p.health == Health::Off
            && to < tl.today
        {
            chart = chart.child(
                row()
                    .pin(None, Some(top + ROW_H / 2.0 - 1.0), None, None)
                    .left_frac(x(to))
                    .w_frac((tl.today - to) as f32 / span.days)
                    .pl(MARK / 2.0 + 3.0)
                    .pr(4.0)
                    .child(el().h(2.0).grow(1.0).radius(1.0).fill(t.needs.glyph))
                    .inert(),
            );
        }
        // The middle of every mark is its date, also at the end of a bar.
        for (n, m) in p.ms.iter().enumerate().filter(|m| seen(m.1.day)) {
            let e = diamond(t, hit(p, m), MARK)
                .key(format!("milestone-{}-{n}", p.id))
                .pin(None, Some(top + (ROW_H - MARK) / 2.0), None, None)
                .left_frac(x(m.day))
                .ml(-MARK / 2.0);
            let name = format!("{}, {}", m.name, worded(&m.date));
            chart = chart.child(e.role("image").label(&*name).help(name));
        }
        // Issues whose dots would touch share one, which asks for one of them.
        let (first, last) = (
            |d: &(i32, &Issue)| x(d.0) < 0.0,
            |d: &(i32, &Issue)| x(d.0) <= 1.0,
        );
        let mut left = &dues[dues.partition_point(first)..dues.partition_point(last)];
        while let [(d, one), ..] = *left {
            let near = |o: &(i32, &Issue)| (o.0 - d) as f32 * day_w < DOT_W;
            let (group, rest) = left.split_at(left.partition_point(near));
            left = rest;
            let key = format!("due-{}", one.id);
            let end = group.last().map_or(d, |o| o.0);
            let mut name = short(d);
            if end > d {
                name = t!("sync.to", at = name, at2 = short(end));
            }
            let (w, act) = if group.len() == 1 {
                name = format!("{}, {}, {name}", one.number(), one.title);
                (6.0, Act::Open(one.id.clone()))
            } else {
                let ids = group.iter().map(|o| o.1.lasting().into()).collect();
                name = t!("projects.issues", group = group.len(), name = name);
                (12.0, Act::DueMenu(name.clone(), key.clone(), ids))
            };
            let late = d < tl.today;
            let dot = el().size(w, 6.0).radius(3.0);
            let e = row()
                .key(key)
                .pin(None, Some(top + 39.0), None, None)
                .left_frac(x(d))
                .ml(-DOT_W / 2.0)
                .size(DOT_W, 10.0)
                .items_center()
                .justify_center()
                .child(dot.fill(if late { t.needs.glyph } else { t.ink2 }))
                .role("button")
                .label(&*name)
                .help(name)
                .on_press(on(act));
            chart = chart.child(focusable(e, t));
        }
        if let Some(d) = drag {
            let left = x(d) * wide + 12.0 + DATE_W > edge;
            chart = chart.child(
                row()
                    .key("drag")
                    .pin(None, Some(top + 17.0), None, None)
                    .left_frac(x(d))
                    .ml(if left { -12.0 - DATE_W } else { 12.0 })
                    .size(DATE_W, 18.0)
                    .items_center()
                    .justify_center()
                    .fill(back)
                    .child(txt(short(d), num(META_M), t.ink))
                    .inert(),
            );
        }
    }
    chart = chart
        .child(
            el().pin(None, Some(8.0), None, Some(0.0))
                .left_frac(x(tl.today))
                .ml(-0.75)
                .w(1.5)
                .fill(t.ink)
                .inert(),
        )
        .child(
            row()
                .pin(None, Some(5.0), None, None)
                .left_frac(x(tl.today))
                .ml(if left { -4.0 - DATE_W } else { 4.0 })
                .w(DATE_W)
                .h(20.0)
                .items_center()
                .child(gap().grow(if left { 1.0 } else { 0.0 }))
                .child(txt(short(tl.today), num(META_M), t.ink)),
        );
    let key = |g: El, l: &str| {
        row()
            .gap(6.0)
            .items_center()
            .child(g)
            .child(txt(l, META, t.ink3))
    };
    scroll("roadmap")
        .child(row().px(16.0).pt(12.0).pb(12.0).child(names).child(chart))
        .child(
            row()
                .px(16.0)
                .pb(24.0)
                .gap(16.0)
                .child(key(
                    diamond(t, true, 10.0),
                    t!("projects.milestone_reached"),
                ))
                .child(key(diamond(t, false, 10.0), t!("projects.open_milestone")))
                .child(key(
                    el().size(6.0, 6.0).radius(3.0).fill(t.ink2),
                    t!("projects.issue_due"),
                )),
        )
}

// ── Cycles ─────────────────────────────────────────────────────────────────

fn cycles(s: &State, cx: &mut Cx<State>, room: super::Room) -> El {
    let t = &s.t;
    let Some(c) = &s.db.cycle else {
        return empty(t, t!("projects.no_cycle_is_running"), "", None);
    };
    let pool: Vec<_> = s.db.issues.iter().filter(|i| s.shows(i)).collect();
    let n = |st: St| pool.iter().filter(|i| i.st == st).count() as f32;
    let (done, work) = (n(St::Done), n(St::Working));
    let rest = (pool.len() as f32 - done - work).max(0.0);
    let part = |share: f32, c| el().h(6.0).w(0.0).grow(share).fill(c);
    // Beside a panel in a small window how far it is matters more than its days.
    let tight = room.list() < TIGHT;
    let days = (!tight).then(|| cut(format!("{}, {}", c.dates, c.note), num(BODY), t.ink3));
    let head = col()
        .px(if tight { 16.0 } else { 24.0 })
        .pt(24.0)
        .pb(16.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(cut(&c.name, LEAD.lh(20.0), t.ink))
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
    let mut e = scroll("cycles")
        .mr(room.covered)
        .pb(48.0)
        .child(head)
        .child(groups(s, cx, room.list()));
    if !s.db.earlier.is_empty() {
        e = e.child(row().h(32.0).mt(12.0).px(16.0).items_center().child(txt(
            t!("projects.earlier"),
            MEDIUM,
            t.ink2,
        )));
    }
    e.children(s.db.earlier.iter().map(|c| {
        row()
            .h(36.0)
            .px(16.0)
            .gap(10.0)
            .items_center()
            .child(cut(&c.name, MEDIUM, t.ink))
            .children((!tight).then(|| cut(&c.dates, num(BODY), t.ink3)))
            .child(gap())
            .child(txt(&c.note, num(BODY), t.ink3))
    }))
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
    let top = head(t)
        .child(link(
            t,
            t!("actions.projects"),
            t.ink2,
            Act::Go(Screen::Projects),
        ))
        .child(txt("/", BODY, t.ink3))
        .child(bead(t, p.bead))
        .child(cut(&p.name, BOLD, t.ink));
    // The panel of an issue covers the header as well, that of a contact begins below it.
    let covered = if s.open.is_some() { room.covered } else { 0.0 };
    let top = contacts::header_end(s, p, top, room.width - covered).pr(10.0 + covered);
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
        .child(
            row()
                .gap(8.0)
                .max_w_full()
                .items_center()
                .child(badge(s, &p.lead))
                .child(cut(s.db.name(&p.lead), BODY, t.ink)),
        )
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(ic(&icons::CALENDAR, 14.0, t.ink2))
                .child(txt(
                    match &*p.target {
                        "" => t!("state.no_date").into(),
                        date => worded(date),
                    },
                    num(BODY),
                    t.ink2,
                )),
        );
    let mut inner = col()
        .w_full()
        .max_w(824.0)
        .px(if room.list() < TIGHT { 16.0 } else { 32.0 })
        .pt(28.0)
        .pb(20.0)
        .child(para(&p.name, TITLE, t.ink).role("heading"))
        .child(para(&p.goal, CONTEXT, t.ink2).mt(4.0))
        .child(facts);
    if !p.ms.is_empty() {
        let today = s.db.timeline.today;
        inner = inner.child(
            col()
                .mt(24.0)
                .child(txt(t!("projects.milestones"), BOLD, t.ink).mb(8.0))
                .children(p.ms.iter().map(|m| {
                    let past = m.day < today;
                    let late = past && p.health == Health::Off;
                    let date = if late {
                        t!(
                            "projects.days_late",
                            date = worded(&m.date),
                            day = today - m.day
                        )
                    } else {
                        worded(&m.date).into()
                    };
                    row()
                        .h(32.0)
                        .gap(8.0)
                        .items_center()
                        .child(diamond(t, past && !late, 12.0))
                        .child(cut(
                            &m.name,
                            BODY,
                            if past && !late { t.ink3 } else { t.ink },
                        ))
                        .child(gap())
                        .child(txt(
                            date,
                            num(BODY),
                            if late { t.needs.ink } else { t.ink3 },
                        ))
                })),
        );
    }
    inner = inner.children(documents(s, p));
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

/// The wiki pages of a project. A project without any has no empty list to look at.
fn documents(s: &State, p: &Project) -> Option<El> {
    let t = &s.t;
    // The parts of a long document stand below its first page.
    let own = |q: &&std::sync::Arc<Page>| q.project.as_ref() == Some(&p.id) && q.parent.is_none();
    let rows: Vec<_> = s.db.pages.iter().filter(own).collect();
    if rows.is_empty() {
        return None;
    }
    let add = icon_button(
        t,
        &icons::PLUS,
        "Add documents",
        Act::Adding(Add::Open(Some(p.id.clone()))),
    );
    let head = row()
        .h(28.0)
        .items_center()
        .child(txt("Pages", BOLD, t.ink).role("heading"))
        .child(gap())
        .child(add);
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
    Some(col().mt(24.0).child(head).children(rows))
}

pub fn saved_views(s: &State) -> El {
    let t = &s.t;
    let rows = s.db.views.iter().map(|v| {
        let n =
            s.db.issues
                .iter()
                .filter(|i| s.db.matches(i, &v.filter))
                .count();
        let e = table_row(t)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(cell(240.0, row().child(cut(&v.name, MEDIUM, t.ink))))
            .child(cell(0.0, row().child(cut(&v.caption, BODY, t.ink2))))
            .child(
                cell(
                    60.0,
                    row()
                        .justify_end()
                        .child(txt(n.to_string(), num(BODY), t.ink)),
                )
                .pr(0.0),
            );
        focusable(
            e.role("button")
                .label(&*v.name)
                .on_press(on(Act::View(v.name.clone()))),
            t,
        )
    });
    let (outer, inner) = tables("views");
    let head = table_head(
        t,
        &[
            (t!("menu.view"), 240.0),
            (t!("projects.shows"), 0.0),
            (t!("state.issues"), 60.0),
        ],
    );
    let hint = txt(t!("projects.filter_any_issue_list_then"), META, t.ink3)
        .px(8.0)
        .mt(14.0);
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, t!("actions.views"), vec![], vec![]))
        .child(outer.child(inner.child(head).children(rows).child(hint)))
}
