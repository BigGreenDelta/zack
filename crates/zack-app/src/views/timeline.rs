//! The timeline of all projects, from ten years down to single days. A project opens to its issues, and
//! whatever stands on it can be dragged to other days.
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::model::*;
use crate::state::plan::{Bar, Do, Drag, Scale};
use crate::state::{Act, State};
use chrono::{Datelike, NaiveDate, Weekday};
use rune::{El, Phase, col, el, row};

const ROW_H: f32 = 52.0;
const BAR_H: f32 = 24.0;
/// The row and the bar of an issue below its project.
const ISSUE_H: f32 = 32.0;
const ISSUE_BAR: f32 = 16.0;
/// A project shows as many issues at most. The page of the project has them all.
const ISSUES: usize = 60;
const MARK: f32 = 12.0;
const PROJECT_W: f32 = 156.0;
const HEALTH_W: f32 = 84.0;
const NEXT_W: f32 = 156.0;
const CHART_W: f32 = 380.0;
/// Day and month, of today or on the scale.
const DATE_W: f32 = 44.0;
/// Days ahead without a milestone, a due issue or the end before they count as a gap.
const GAP: i32 = 21;
/// What the dot of a due issue takes to be hit.
const DOT_W: f32 = 14.0;

/// A day with its weekday on the scale.
const LONG_W: f32 = 76.0;
/// From this width of a day on, weekends are shaded.
const SHADE: f32 = 12.0;

/// What the scale says at this day, if anything: days, Mondays, months, quarters or years, as many as
/// fit. The first of a year carries its number once the months are gone.
fn mark(d: NaiveDate, day_w: f32) -> Option<String> {
    let (here, name) = match day_w {
        w if w >= LONG_W + 8.0 => (true, "%a, %b %-d"),
        w if w >= DATE_W + 8.0 => (true, "%b %-d"),
        w if w * 7.0 >= DATE_W + 20.0 => (d.weekday() == Weekday::Mon, "%b %-d"),
        w if w * 30.0 >= 40.0 => (d.day() == 1, "%b"),
        _ if d.month() == 1 => (d.day() == 1, "%Y"),
        w if w * 90.0 >= 40.0 => (d.day() == 1 && d.month0().is_multiple_of(3), "Q%q"),
        _ => (false, ""),
    };
    here.then(|| d.format(name).to_string())
}

/// Stretches of a project from today on in which nothing is due.
fn gaps(
    p: &Project,
    (from, end): (i32, i32),
    dues: &[(i32, &Issue)],
    today: i32,
) -> Vec<(i32, i32)> {
    let start = from.max(today);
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
            "" => "No target date".to_string(),
            d => format!("Target {d}"),
        };
        return e.child(cut(words, BODY, t.ink3));
    };
    let mut date = row().gap(6.0).child(txt(&m.date, num(META), t.ink3));
    let late = s.db.timeline.today - m.day;
    if late > 0 {
        let days = if late == 1 { "day" } else { "days" };
        date = date.child(txt(format!("{late} {days} late"), num(META_M), t.needs.ink));
    }
    e.child(cut(&m.name, BODY, t.ink)).child(date)
}

fn share(done: usize, all: usize) -> String {
    format!("{done} of {all} done")
}
/// One row of the timeline.
enum Line<'a> {
    Project(&'a Project),
    Issue(&'a Issue),
    /// Issues that did not fit any more.
    More(&'a Project, usize),
}
impl Line<'_> {
    fn high(&self) -> f32 {
        match self {
            Line::Project(_) => ROW_H,
            _ => ISSUE_H,
        }
    }
}
/// Every project, and below an open one its issues that are not done: what has a day first.
fn lines(s: &State) -> Vec<Line<'_>> {
    let mut all = vec![];
    for p in &s.db.projects {
        all.push(Line::Project(p));
        if !s.plan.open.contains(&s.db.lasting_project(&p.id)) {
            continue;
        }
        let open = |i: &&Issue| i.project == p.id && !i.draft && i.st != St::Done;
        let mut mine: Vec<&Issue> = s.db.issues.iter().map(|i| &**i).filter(open).collect();
        mine.sort_by_key(|i| {
            let day = i.planned.as_ref().or(i.due.as_ref()).map(|d| d.day);
            (day.is_none(), day, std::cmp::Reverse(i.prio))
        });
        let more = mine.len().saturating_sub(ISSUES);
        all.extend(mine.into_iter().take(ISSUES).map(Line::Issue));
        if more > 0 {
            all.push(Line::More(p, more));
        }
    }
    all
}

/// How far to the side makes a drag out of a click.
const PULL: f32 = 4.0;
/// `e` can be dragged. `to` says what that makes of the days it has moved.
fn grab(e: El, day_w: f32, to: impl Fn(i32) -> Drag + 'static) -> El {
    e.on_drag(move |s: &mut State, d, tx| {
        let by = if d.dx.abs() < PULL { 0.0 } else { d.dx / day_w };
        let by = by.round() as i32;
        tx.instant();
        s.drag = (d.phase != Phase::Up && by != 0).then(|| to(by));
        if d.phase == Phase::Up && !d.cancelled && !d.escaped && by != 0 {
            s.pointer = true;
            s.run(Do::Put(to(by)).into(), tx);
        }
    })
}
/// The end of a bar that takes the pointer.
fn grip(key: String, x: f32, top: f32, high: f32) -> El {
    el().key(key)
        .pin(None, Some(top), None, None)
        .left_frac(x)
        .ml(-6.0)
        .size(12.0, high)
        .cursor(rune::Cursor::ResizeEw)
}
/// The days that something has while it is dragged.
fn dragged<'a>(s: &'a State, bar: &Bar) -> Option<&'a Drag> {
    s.drag.as_ref().filter(|d| d.of == *bar)
}

/// How much of the calendar is in view, and the way back to today.
fn tools(s: &State) -> El {
    let t = &s.t;
    let now = Scale::of(s.span);
    let part = |x: Scale| (None, x.name().to_string(), now == x, Do::Scale(x).into());
    let today = button(t, Kind::Quiet, None, "Today", "T", Do::Today.into());
    row()
        .h(44.0)
        .px(16.0)
        .gap(8.0)
        .items_center()
        .child(segment(t, "Time shown", Scale::ALL.map(part).to_vec()))
        .child(today.key("timeline-today"))
        .child(gap())
        .child(cut("Drag a bar or its ends to move the days", META, t.ink3))
}

pub fn roadmap(s: &State, width: f32) -> El {
    let t = &s.t;
    let tl = &s.db.timeline;
    let span = s.span;
    let x = move |d: i32| (d as f32 - span.from) / span.days;
    let short = |d: i32| tl.date(d).format("%b %-d").to_string();
    let hit = |p: &Project, m: &Milestone| m.day < tl.today && p.health != Health::Off;
    let lines = lines(s);

    let title = |w: f32, l: &str| txt(l, META, t.ink3).w(w);
    let names = col()
        .child(
            row()
                .h(32.0)
                .pt(6.0)
                .items_start()
                .child(title(PROJECT_W, "Project"))
                .child(title(HEALTH_W, "Health"))
                .child(title(NEXT_W, "Next milestone")),
        )
        .children(lines.iter().map(|l| match l {
            Line::Project(p) => {
                let next = p.ms.iter().find(|m| !hit(p, m));
                project_name(s, p, next)
            }
            Line::Issue(i) => issue_name(s, i),
            Line::More(p, n) => {
                let e = row().h(ISSUE_H).pl(24.0).items_center();
                let e = e.child(txt(format!("{n} more"), BODY, t.ink3).group_color(t.ink));
                focusable(
                    e.key(format!("more-{}", p.id))
                        .hover_group()
                        .role("button")
                        .label(format!("{n} more in {}", p.name))
                        .on_press(on(Act::OpenProject(p.id.clone()))),
                    t,
                )
            }
        }));

    // The border of the panel is drawn over its content and takes no room from it. In a small window
    // the chart goes on behind the edge, where no name may stand.
    let edge = width + 2.0 - 16.0 - PROJECT_W - HEALTH_W - NEXT_W;
    let wide = (edge - 16.0).max(CHART_W);
    let edge = edge.min(wide);
    let day_w = wide / span.days;
    let high: f32 = lines.iter().map(Line::high).sum();
    let mut chart = el()
        .key("chart")
        .grow(1.0)
        .min_w(CHART_W)
        .h(32.0 + high)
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
    if day_w >= SHADE {
        let days = first..=first + span.days.ceil() as i32;
        let free = |d: &i32| tl.date(*d).weekday() == Weekday::Sat;
        chart = chart.children(days.filter(free).map(|d| {
            el().key(format!("weekend-{d}"))
                .pin(None, Some(32.0), None, Some(0.0))
                .left_frac(x(d))
                .w(2.0 * day_w)
                .fill(t.hover)
                .inert()
        }));
    }
    let name_w = match day_w {
        w if w >= LONG_W + 8.0 => LONG_W,
        w if w * 7.0 >= DATE_W + 20.0 => DATE_W,
        _ => 28.0,
    };
    // Today stands left of its line, or right of it when a stretch of the scale has just begun, so it
    // covers as little of the scale as it can. A name it would touch gives way.
    let now = x(tl.today) * wide;
    let since = scale.iter().map(|m| m.0).filter(|d| *d <= tl.today).max();
    let since = now - since.map_or(0.0, |d| x(d) * wide);
    let left = now >= DATE_W + 4.0 && since >= DATE_W - 8.0 || now + DATE_W + 4.0 > edge;
    let label = if left { now - 4.0 - DATE_W } else { now + 4.0 };
    for (d, name) in &scale {
        let at = x(*d) * wide + 8.0;
        let end = at + name_w;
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
    let mut top = 32.0;
    // The day under the hand, at the bar it belongs to.
    let held = |d: &Drag, top: f32| {
        let day = d.to.or(d.from)?;
        // Only the start moves, or the whole bar does and its end says enough.
        let left = d.to.is_none() || x(day) * wide + 12.0 + DATE_W > edge;
        let e = row()
            .key("drag")
            .pin(None, Some(top), None, None)
            .left_frac(x(day))
            .ml(if left { -12.0 - DATE_W } else { 12.0 })
            .size(DATE_W, 18.0)
            .items_center()
            .justify_center()
            .fill(back)
            .child(txt(short(day), num(META_M), t.ink));
        Some(e.inert())
    };
    for line in &lines {
        let at = top;
        top += line.high();
        chart = chart.child(
            el().pin(Some(0.0), Some(top - 1.0), Some(0.0), None)
                .h(1.0)
                .fill(t.line),
        );
        let p: &Project = match line {
            Line::Project(p) => p,
            Line::Issue(i) => {
                chart = chart.children(issue_bar(s, i, at, day_w, x));
                let bar = Bar::Issue(i.lasting().into());
                let drag = dragged(s, &bar).and_then(|d| held(d, at + 7.0));
                chart = chart.children(drag);
                continue;
            }
            Line::More(..) => continue,
        };
        let top = at;
        let (d, total) = s.db.progress(&p.id);
        let open = |i: &Issue| i.project == p.id && !i.draft && i.st != St::Done;
        let dues = s.db.issues.iter().filter(|i| open(i)).filter_map(|i| {
            let i: &Issue = i;
            Some((i.due.as_ref()?.day, i))
        });
        let mut dues: Vec<(i32, &Issue)> = dues.collect();
        dues.sort_by_key(|d| d.0);
        let drag = dragged(s, &Bar::Project(p.id.clone()));
        let from = drag.and_then(|d| d.from).unwrap_or(p.from);
        let end = drag.and_then(|d| d.to).or(p.to);
        let end = end.filter(|to| drag.is_some() || x(*to) >= 0.0);
        if let Some(to) = end.filter(|to| x(from.min(*to)) <= 1.0) {
            // Without a start, or on its last day, a project is still long enough to take hold of.
            let long = ((to - from) as f32 * day_w).max(BAR_H);
            let inside = move |d: i32| (d - from) as f32 / (to - from) as f32;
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
            let holes = gaps(p, (from, to), &dues, tl.today);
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
                let words = format!("Nothing due, {} to {}", short(a), short(b));
                let (from, room) = sight((a, b));
                let need = rune::text::measure("Nothing due", &[], META, None).0 + 2.0 * MARK;
                let says = (need <= room && widest.contains(&(a, b))).then(|| {
                    let e = row().pin(Some(from - x(a) * wide), Some(0.0), None, Some(0.0));
                    let e = e.w(room).items_center().justify_center();
                    e.child(txt("Nothing due", META, t.ink3))
                });
                el().key(format!("gap-{a}"))
                    .pin(None, Some(1.0), None, Some(1.0))
                    .left_frac(inside(a))
                    .w_frac((b - a) as f32 / (to - from) as f32)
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
            let (id, now) = (p.id.clone(), (p.from, p.to.unwrap_or(to)));
            let of = move || Bar::Project(id.clone());
            let bar = bar
                .on_press(on(Act::OpenProject(p.id.clone())))
                .cursor(rune::Cursor::Grab);
            let (whole, started) = (of.clone(), p.started);
            let bar = grab(focusable(bar, t), day_w, move |by| Drag {
                of: whole(),
                from: started.then_some(now.0 + by),
                to: Some(now.1 + by),
            });
            chart = chart.child(actions::menu(bar, On::Project(p.id.clone())));
            // The start has a place of its own only on a bar that is long enough for both.
            if long >= 36.0 {
                let first = of.clone();
                let e = grip(format!("start-{}", p.id), x(from), top + 14.0, BAR_H);
                chart = chart.child(grab(e, day_w, move |by| Drag {
                    of: first(),
                    from: Some((now.0 + by).min(now.1)),
                    to: None,
                }));
            }
            let e = grip(format!("end-{}", p.id), x(to), top + 14.0, BAR_H);
            chart = chart.child(grab(e, day_w, move |by| Drag {
                of: of(),
                from: None,
                to: Some((now.1 + by).max(now.0.min(now.1))),
            }));
        }
        // Overdue is one calm line from the missed date to today. The words stand in the column.
        if let Some(to) = drag.and_then(|d| d.to).or(p.to)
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
        for m in &p.ms {
            let bar = Bar::Milestone(m.id.clone());
            let drag = dragged(s, &bar);
            let day = drag.and_then(|d| d.to).unwrap_or(m.day);
            if !seen(day) {
                continue;
            }
            let e = diamond(t, hit(p, m), MARK)
                .key(format!("milestone-{}", m.id))
                .pin(None, Some(top + (ROW_H - MARK) / 2.0), None, None)
                .left_frac(x(day))
                .ml(-MARK / 2.0)
                .cursor(rune::Cursor::ResizeEw);
            let name = format!("{}, {}", m.name, m.date);
            let e = e
                .role("button")
                .label(&*name)
                .help(name)
                .on_press(on(Do::MilestoneMenu(m.id.clone()).into()));
            let now = m.day;
            let e = grab(focusable(e, t), day_w, move |by| Drag {
                of: bar.clone(),
                from: None,
                to: Some(now + by),
            });
            chart = chart.child(actions::menu(e, On::Milestone(m.id.clone())));
            chart = chart.children(drag.and_then(|d| held(d, top + 17.0)));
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
                name = format!("{name} to {}", short(end));
            }
            let (w, act) = if group.len() == 1 {
                name = format!("{}, {}, {name}", one.number(), one.title);
                (6.0, Act::Open(one.id.clone()))
            } else {
                let ids = group.iter().map(|o| o.1.lasting().into()).collect();
                name = format!("{} issues, {name}", group.len());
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
        chart = chart.children(drag.and_then(|d| held(d, top + 17.0)));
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
    let body = scroll("roadmap")
        .child(row().px(16.0).pb(12.0).child(names).child(chart))
        .child(
            row()
                .px(16.0)
                .pb(24.0)
                .gap(16.0)
                .child(key(diamond(t, true, 10.0), "Milestone reached"))
                .child(key(diamond(t, false, 10.0), "Open milestone"))
                .child(key(
                    el().size(6.0, 6.0).radius(3.0).fill(t.ink2),
                    "Issue due",
                )),
        );
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(tools(s))
        .child(body.grow(1.0))
}

// ── Cycles ─────────────────────────────────────────────────────────────────

fn cycles(s: &State, cx: &mut Cx<State>, room: super::Room) -> El {
    let t = &s.t;
    let Some(c) = &s.db.cycle else {
        return empty(t, "No cycle is running", "", None);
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
            format!("{}, {}", c.dates, left(c.to - s.db.timeline.today)),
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
                .child(cut(&c.name, LEAD.lh(20.0), t.ink))
                .children(days)
                .child(gap())
                .child(txt(
                    format!("{} of {} done", done as usize, pool.len()),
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
    let earlier = s.db.earlier();
    if !earlier.is_empty() {
        e = e.child(
            row()
                .h(32.0)
                .mt(12.0)
                .px(16.0)
                .items_center()
                .child(txt("Earlier", MEDIUM, t.ink2)),
        );
    }
    e.children(earlier.into_iter().map(|c| {
        let (done, all) = s.db.cycle_progress(&c.id);
        row()
            .h(36.0)
            .px(16.0)
            .gap(10.0)
            .items_center()
            .child(cut(&c.name, MEDIUM, t.ink))
            .children((!tight).then(|| cut(&c.dates, num(BODY), t.ink3)))
            .child(gap())
            .child(txt(format!("{done} of {all} done"), num(BODY), t.ink3))
    }))
}
/// How long something still runs.
fn left(days: i32) -> String {
    match days {
        ..=0 => "last day".into(),
        1 => "1 day left".into(),
        n => format!("{n} days left"),
    }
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
        .child(link(t, "Projects", t.ink2, Act::Go(Screen::Projects)))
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
        .child(segments(t, "Health", health))
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(progress_ring(t, d, n))
                .child(txt(format!("{d} of {n} done"), num(BODY), t.ink)),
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
                    if p.target.is_empty() {
                        "No date"
                    } else {
                        &p.target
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
                .child(txt("Milestones", BOLD, t.ink).mb(8.0))
                .children(p.ms.iter().map(|m| {
                    let past = m.day < today;
                    let late = past && p.health == Health::Off;
                    let date = if late {
                        format!("{}, {} days late", m.date, today - m.day)
                    } else {
                        m.date.clone()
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
    if p.product {
        let part = |x: Side, l: &str| (None, l.to_string(), s.side == x, Act::Side(x));
        inner = inner.child(row().mt(28.0).child(segment(
            t,
            "Side",
            vec![part(Side::Sales, "Sales"), part(Side::Product, "Product")],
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
    let head = table_head(t, &[("View", 240.0), ("Shows", 0.0), ("Issues", 60.0)]);
    let hint = txt("Filter any issue list, then press Save view.", META, t.ink3)
        .px(8.0)
        .mt(14.0);
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, "Views", vec![], vec![]))
        .child(outer.child(inner.child(head).children(rows).child(hint)))
}

/// What stands left of the bar of a project. The chevron opens its issues.
fn project_name(s: &State, p: &Project, next: Option<&Milestone>) -> El {
    let t = &s.t;
    let (d, n) = s.db.progress(&p.id);
    let share = (n > 0).then(|| txt(share(d, n), num(META), t.ink3));
    let open = s.plan.open.contains(&s.db.lasting_project(&p.id));
    let chevron = row()
        .size(20.0, 28.0)
        .ml(-4.0)
        .items_center()
        .justify_center()
        .radius(4.0)
        .hover_group()
        .child(ic(if open { &icons::DOWN } else { &icons::CHEV }, 12.0, t.ink3).group_color(t.ink));
    let chevron = focusable(
        chevron
            .key(format!("unfold-{}", p.id))
            .role("button")
            .label(format!("Issues of {}", p.name))
            .expanded(open)
            .on_press(on(Do::Unfold(p.id.clone()).into())),
        t,
    );
    let name = row()
        .grow(1.0)
        .min_w(0.0)
        .h(ROW_H)
        .items_center()
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(
            row()
                .w(PROJECT_W - 16.0)
                .pl(4.0)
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
        .child(next_milestone(s, p, next));
    let name = focusable(
        name.role("button")
            .label(format!("{}, {}", p.name, p.health.name()))
            .on_press(on(Act::OpenProject(p.id.clone()))),
        t,
    );
    row()
        .h(ROW_H)
        .w(PROJECT_W + HEALTH_W + NEXT_W)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(chevron)
        .child(actions::menu(name, On::Project(p.id.clone())))
}
fn issue_name(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let e = row()
        .h(ISSUE_H)
        .w(PROJECT_W + HEALTH_W + NEXT_W)
        .pl(20.0)
        .pr(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(issue_ring(t, i))
        .child(cut(&i.title, BODY, t.ink));
    let e = focusable(
        e.key(format!("line-of-{}", i.lasting()))
            .role("button")
            .label(format!("{}, {}", i.called(), i.title))
            .on_press(on(Act::Open(i.id.clone()))),
        t,
    );
    actions::menu(e, On::Issues(vec![i.id.clone()]))
}
/// The bar of an issue from its first day to the one it is due, with an end to pull on both sides. With
/// one day it is as long as that day. Without any the whole row waits for somebody to draw one.
fn issue_bar(s: &State, i: &Issue, top: f32, day_w: f32, x: impl Fn(i32) -> f32) -> Vec<El> {
    let t = &s.t;
    let bar = Bar::Issue(i.lasting().into());
    let drag = dragged(s, &bar);
    let day = |d: &Option<Due>| d.as_ref().map(|d| d.day);
    let (planned, due) = (day(&i.planned), day(&i.due));
    let (Some(a), Some(b)) = (planned.or(due), due.or(planned)) else {
        let span = s.span;
        // Where the press lands is the first day, and where it ends the last one.
        let e = el()
            .key(format!("draw-{}", i.lasting()))
            .pin(Some(0.0), Some(top), Some(0.0), None)
            .h(ISSUE_H - 1.0)
            .cursor(rune::Cursor::Crosshair)
            .on_drag(move |s: &mut State, d, tx| {
                let at = |x: f32| (span.from + x / day_w).floor() as i32;
                let (a, b) = (at(d.start_x), at(d.start_x + d.dx));
                let to = Drag {
                    of: bar.clone(),
                    from: Some(a.min(b)),
                    to: Some(a.max(b)),
                };
                let far = d.dx.abs() >= PULL;
                tx.instant();
                s.drag = (d.phase != Phase::Up && far).then(|| to.clone());
                if d.phase == Phase::Up && !d.cancelled && !d.escaped && far {
                    s.pointer = true;
                    s.run(Do::Put(to).into(), tx);
                }
            });
        let shown = drag.and_then(|d| Some((d.from?, d.to?)));
        let shown = shown.map(|(a, b)| strip(s, i, x(a), (b - a + 1) as f32 * day_w, top).inert());
        return [Some(e), shown].into_iter().flatten().collect();
    };
    let from = drag.and_then(|d| d.from).unwrap_or(a);
    let to = drag.and_then(|d| d.to).unwrap_or(b);
    let long = ((to - from + 1) as f32 * day_w).max(ISSUE_BAR);
    let key = i.lasting().to_string();
    let words = match (planned, due) {
        (Some(a), Some(b)) => format!("{} to {}", s.said_on(a), s.said_on(b)),
        (Some(a), None) => format!("starts {}", s.said_on(a)),
        _ => format!("due {}", s.said_on(b)),
    };
    let name = format!("{}, {}, {words}", i.called(), i.title);
    let e = strip(s, i, x(from), long, top)
        .key(format!("issue-bar-{key}"))
        .role("button")
        .label(&*name)
        .help(name)
        .cursor(rune::Cursor::Grab)
        .on_press(on(Act::Open(i.id.clone())));
    let of = bar.clone();
    let whole = grab(focusable(e, t), day_w, move |by| Drag {
        of: of.clone(),
        from: planned.map(|d| d + by),
        to: due.map(|d| d + by),
    });
    let mut all = vec![actions::menu(whole, On::Issues(vec![i.id.clone()]))];
    if long >= 36.0 {
        let e = grip(format!("issue-start-{key}"), x(from), top + 8.0, ISSUE_BAR);
        let of = bar.clone();
        all.push(grab(e, day_w, move |by| Drag {
            of: of.clone(),
            from: Some((a + by).min(b)),
            to: None,
        }));
    }
    let e = grip(format!("issue-end-{key}"), x(from), top + 8.0, ISSUE_BAR).ml(long - 6.0);
    all.push(grab(e, day_w, move |by| Drag {
        of: bar.clone(),
        from: None,
        to: Some((b + by).max(a)),
    }));
    all
}
fn strip(s: &State, i: &Issue, x: f32, long: f32, top: f32) -> El {
    let t = &s.t;
    let late = i.due.as_ref().is_some_and(|d| d.day < s.db.timeline.today);
    el().pin(None, Some(top + 8.0), None, None)
        .left_frac(x)
        .w(long)
        .h(ISSUE_BAR)
        .radius(4.0)
        .fill(t.plate)
        .border(1.0, if late { t.needs.glyph } else { t.line2 })
}
