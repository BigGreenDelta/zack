//! Numbers over a period. Every number and every bar opens the deals behind it.
use super::Room;
use super::issues::{ROOMY, TIGHT};
use super::overlays::dialog;
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::crm::CrmAct;
use crate::state::crm_report::{Do, Pick, Sheet, Source};
use crate::state::{Act, State};
use crate::theme::{Accent, Tokens};
use chrono::{Datelike, NaiveDate};
use rune::{Color, El, col, el, row};
use zack_i18n::worded;
use zack_proto::{CrmReportOutput, Money, ReportMonth, ReportPerson, ReportSum, StageKind};

fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Report(a))
}
fn behind(pick: Pick) -> Act {
    act(Do::Behind(pick))
}

/// Won ones are green everywhere in Zack. What is open is blue in every theme and with every accent,
/// so that the two never look alike.
struct Paint {
    won: Color,
    likely: Color,
    rest: Color,
}
fn paint(t: &Tokens) -> Paint {
    let blue = Accent::Cobalt.reference();
    Paint {
        won: t.done.glyph,
        likely: blue,
        rest: blue.alpha(if t.theme.is_dark() { 0.38 } else { 0.28 }),
    }
}

// ── Amounts ────────────────────────────────────────────────────────────────

/// Whole units with the signs of the language: "1.240 EUR".
pub(super) fn whole(cents: i64, currency: &str) -> String {
    let point = if zack_i18n::now() == 0 { ',' } else { '.' };
    let digits = ((cents.abs() + 50) / 100).to_string();
    let mut text = String::from(if cents < 0 { "−" } else { "" });
    for (n, c) in digits.chars().enumerate() {
        if n > 0 && (digits.len() - n).is_multiple_of(3) {
            text.push(point);
        }
        text.push(c);
    }
    format!("{text} {currency}")
}
/// For an axis: "25k", "1.5M", in German "25 Tsd.", "1,5 Mio.".
fn short(cents: i64) -> String {
    let units = cents as f64 / 100.0;
    let text = |x: f64| {
        let text = format!("{x:.1}");
        let text = text.trim_end_matches('0').trim_end_matches('.').to_string();
        match zack_i18n::now() {
            0 => text,
            _ => text.replace('.', ","),
        }
    };
    if units >= 1_000_000.0 {
        t!("crm_day.million", n = text(units / 1_000_000.0))
    } else if units >= 1_000.0 {
        t!("crm_day.thousand", n = text(units / 1_000.0))
    } else {
        text(units)
    }
}
fn of(all: &[Money], currency: &str) -> i64 {
    let one = all.iter().find(|m| m.currency == currency);
    one.map_or(0, |m| m.cents)
}
/// A round number at or above, so that the axis has whole steps.
fn ceiling(most: i64) -> i64 {
    let mut unit = 100;
    loop {
        for n in [1, 2, 3, 4, 5, 6, 8] {
            if unit * n >= most {
                return unit * n;
            }
        }
        unit *= 10;
    }
}
fn percent(part: f64) -> String {
    match zack_i18n::now() {
        0 => format!("{:.0}%", part * 100.0),
        _ => format!("{:.0} %", part * 100.0),
    }
}
fn days(n: f64) -> String {
    tn!("crm_day.days", n.round() as usize)
}

// ── The page ───────────────────────────────────────────────────────────────

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let width = room.width;
    let head = header(t, t!("crm_app.reports"), vec![], vec![]);
    let mut page = col()
        .grow(1.0)
        .min_h(0.0)
        .child(head)
        .child(filters(s, width));
    let Some((out, from)) = s.report() else {
        return page;
    };
    page = page.children(note(s, from));
    let deals = |sum: &ReportSum| sum.count > 0;
    let nothing = !deals(&out.won) && !deals(&out.lost) && !deals(&out.open);
    let nobody = out.people.iter().all(|p| did(p).iter().sum::<u32>() == 0);
    if nothing && nobody {
        let body = empty(
            t,
            t!("crm_day.no_numbers"),
            t!("crm_day.no_numbers_hint"),
            None,
        );
        return page.child(scroll("crm-report").child(body));
    }
    let side = if width < TIGHT { 12.0 } else { 16.0 };
    let inner = (width - 2.0 * side).min(1240.0);
    let two = inner >= 880.0;
    let each = if two { (inner - 16.0) / 2.0 } else { inner };
    let (won, did_) = (goals(s, out, each), activities(s, out, each));
    let lost = reasons(s, out, each);
    let people = match two {
        true => row()
            .gap(16.0)
            .items_start()
            .child(col().w(each).gap(16.0).child(won).child(lost))
            .child(did_.w(each)),
        false => col().gap(16.0).child(won).child(did_).child(lost),
    };
    let several = s.report_currencies().len() > 1;
    let body = col()
        .w(inner)
        .gap(16.0)
        .child(figures(s, out, inner))
        .children(several.then(|| para(t!("crm_day.one_currency"), META, t.ink3)))
        .child(forecast(s, out, inner))
        .child(pipeline(s, out, inner))
        .child(people);
    let body = row()
        .w_full()
        .justify_center()
        .py(16.0)
        .pb(64.0)
        .child(body);
    page.child(scroll("crm-report").child(body))
}

/// A button that opens a menu and says what is chosen.
fn choice(s: &State, key: &str, name: &str, icon: El, text: &str, act: Act) -> El {
    let t = &s.t;
    let e = row()
        .key(key.to_string())
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .max_w(260.0)
        .child(icon)
        .child(cut(text, MEDIUM, t.ink))
        .child(ic(&icons::DOWN, 12.0, t.ink3))
        .role("button")
        .label(format!("{name}: {text}"))
        .on_press(on(act));
    focusable(e, t)
}
fn filters(s: &State, width: f32) -> El {
    let (t, x) = (&s.t, &s.crm.report);
    let mark = |i| ic(i, 14.0, t.ink2);
    let who = x.person.map(|id| s.db.person_of(Some(id)));
    let (face, name) = match &who {
        Some(who) => (badge(s, who), s.db.name(who)),
        None => (mark(&icons::USERS), t!("crm_day.everybody")),
    };
    let period = choice(
        s,
        "report-period",
        t!("crm_day.period"),
        mark(&icons::CALENDAR),
        x.period.name(),
        act(Do::PeriodMenu),
    );
    let person = choice(
        s,
        "report-person",
        t!("crm_day.person"),
        face,
        name,
        act(Do::PersonMenu),
    );
    let mut e = row()
        .flex_wrap()
        .px(if width < TIGHT { 12.0 } else { 16.0 })
        .py(8.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(period)
        .child(person);
    if s.db.open_pipelines().count() > 1 {
        let name = x.pipeline.and_then(|p| s.db.pipeline(&p)).map(|p| &*p.name);
        let name = name.unwrap_or(t!("crm_day.all_pipelines"));
        e = e.child(choice(
            s,
            "report-pipeline",
            t!("crm_rules.pipeline"),
            mark(&icons::DEAL),
            name,
            act(Do::PipelineMenu),
        ));
    }
    let all = s.report_currencies();
    if all.len() > 1 {
        let now = s.report_currency();
        let part = |c: String| (None, c.clone(), c == now, act(Do::Currency(c)));
        let parts = all.into_iter().map(part).collect();
        let e_ = segment(t, t!("crm_rules.currency"), parts).key("report-currency");
        e = e.child(e_.help(t!("crm_day.one_currency")));
    }
    let (from, to) = s.report_days();
    let span = format!("{} – {}", day(from), day(to));
    if width >= ROOMY {
        e = e.child(gap()).child(txt(span, num(META), t.ink3));
    }
    e
}
/// A day with its year, for the ends of a period.
fn day(d: NaiveDate) -> String {
    match zack_i18n::now() {
        0 => worded(&d.format("%b %-d, %Y").to_string()).into(),
        _ => d.format("%-d.%-m.%Y").to_string(),
    }
}
/// Where the numbers are from, unless they just came from the server.
fn note(s: &State, from: Source) -> Option<El> {
    let t = &s.t;
    // The sample is no copy of anything.
    s.live.as_ref()?;
    let why = s.crm.report.refused.as_deref();
    let (text, again) = match (from, why) {
        (Source::Server(at), _) if s.offline => {
            let at = at.with_timezone(&chrono::Local);
            let when = format!("{} {}", s.say_day(at.date_naive()), at.format("%H:%M"));
            (t!("crm_day.offline_last", when = when), false)
        }
        (Source::Here, _) if s.offline => (t!("crm_day.offline_here").into(), false),
        (_, Some(why)) => (t!("crm_day.not_answered", why = worded(why)), true),
        (Source::Here, None) if s.report_waits() => (t!("crm_day.report_loads").into(), false),
        _ => return None,
    };
    let mut e = row()
        .px(16.0)
        .py(8.0)
        .gap(8.0)
        .items_center()
        .fill(t.group)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .role("status")
        .key("report-note")
        .child(ic(&icons::CLOCK, 14.0, t.ink3))
        .child(para(text, META, t.ink2).grow(1.0).w(0.0).min_w(0.0));
    if again {
        e = e.child(ghost(t, t!("mod.try_again"), t.ink, act(Do::Again)).key("report-again"));
    }
    Some(e)
}

/// Something with numbers behind it: it opens the deals and says so to those who listen.
fn opens(s: &State, e: El, key: String, name: String, pick: Pick) -> El {
    let t = &s.t;
    let e = e
        .key(key)
        .role("button")
        .label(name)
        .on_press(on(behind(pick)));
    focusable(e, t)
}

/// The numbers somebody looks for first.
fn figures(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let t = &s.t;
    let currency = s.report_currency();
    let amount = |all: &[Money]| whole(of(all, &currency), &currency);
    let deals = |n: u32| tn!("crm_day.deals", n as usize);
    let closed = out.won.count + out.lost.count;
    let rate = f64::from(out.won.count) / f64::from(closed.max(1));
    let rate = if closed > 0 {
        percent(rate)
    } else {
        "–".into()
    };
    let of_ = t!("crm_day.won_of", won = out.won.count, all = closed);
    let took = out.days_to_win.map_or("–".into(), days);
    let all = [
        (
            "won",
            t!("crm_rules.state_won"),
            amount(&out.won.money),
            deals(out.won.count),
            Pick::Won,
        ),
        (
            "open",
            t!("crm_rules.state_open"),
            amount(&out.open.money),
            deals(out.open.count),
            Pick::Open,
        ),
        (
            "weighted",
            t!("crm_day.weighted"),
            amount(&out.weighted),
            t!("crm_day.weighted_means").into(),
            Pick::Open,
        ),
        (
            "created",
            t!("crm_day.new_deals"),
            out.created.count.to_string(),
            amount(&out.created.money),
            Pick::Created,
        ),
        ("rate", t!("crm_day.win_rate"), rate, of_, Pick::Closed),
        (
            "took",
            t!("crm_day.days_to_win"),
            took,
            t!("crm_day.days_to_win_means").into(),
            Pick::Won,
        ),
    ];
    let in_row = match width {
        w if w >= 1000.0 => 6,
        w if w >= 480.0 => 3,
        _ => 2,
    };
    let each = ((width - 2.0) / in_row as f32).floor();
    let total = all.len();
    let tiles = all
        .into_iter()
        .enumerate()
        .map(|(n, (key, name, value, more, pick))| {
            let last = (n + 1) % in_row == 0;
            let below = n + in_row < total;
            let sides = [
                0.0,
                f32::from(u8::from(!last)),
                f32::from(u8::from(below)),
                0.0,
            ];
            let e = col()
                .w(if last {
                    width - 2.0 - each * (in_row as f32 - 1.0)
                } else {
                    each
                })
                .px(if width < TIGHT { 12.0 } else { 16.0 })
                .py(12.0)
                .border_sides(sides, t.line)
                .hover_fill(t.hover)
                .held(t.pressed)
                .child(cut(name, META, t.ink3))
                .child(cut(&*value, num(SECTION), t.ink).mt(2.0))
                .child(cut(&*more, num(META), t.ink3).mt(2.0));
            let said = format!("{name}: {value}, {more}");
            opens(s, e, format!("figure-{key}"), said, pick)
        });
    row()
        .flex_wrap()
        .w(width)
        .radius(10.0)
        .border(1.0, t.line)
        .clip_rounded(10.0)
        .children(tiles)
}

/// A box with a title around one chart.
fn card(t: &Tokens, title: &str, more: Option<El>, body: El) -> El {
    let head = row()
        .min_h(24.0)
        .gap(12.0)
        .flex_wrap()
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"))
        .child(gap())
        .children(more);
    col()
        .w_full()
        .radius(10.0)
        .border(1.0, t.line)
        .px(16.0)
        .pt(12.0)
        .pb(14.0)
        .child(head)
        .child(body.mt(12.0))
}
fn nothing(t: &Tokens, text: &str) -> El {
    row().py(20.0).child(para(text, BODY, t.ink3))
}
fn legend(t: &Tokens, parts: Vec<(El, String)>) -> El {
    let one = |(mark, name): (El, String)| {
        let e = row().gap(6.0).items_center();
        e.child(mark).child(txt(name, META, t.ink2))
    };
    row()
        .flex_wrap()
        .gap(14.0)
        .items_center()
        .children(parts.into_iter().map(one))
}
fn swatch(c: Color) -> El {
    el().size(10.0, 10.0).radius(3.0).fill(c)
}

// ── Month by month ─────────────────────────────────────────────────────────

const HIGH: f32 = 180.0;
const AXIS: f32 = 56.0;

/// What is won stands below, on it what is likely, and on top the rest of what is open.
fn forecast(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let (t, p) = (&s.t, paint(&s.t));
    let currency = s.report_currency();
    let sums = |m: &ReportMonth| {
        let open = of(&m.open, &currency);
        let likely = of(&m.weighted, &currency).min(open);
        [of(&m.won, &currency), likely, open - likely]
    };
    let goal = out.months.first().and_then(|m| m.goal.as_ref());
    let goal = goal.map(|g| of(g, &currency)).filter(|g| *g > 0);
    let most = out.months.iter().map(|m| sums(m).iter().sum::<i64>()).max();
    let most = most.unwrap_or_default().max(goal.unwrap_or_default());
    let mut names = vec![
        (swatch(p.won), t!("crm_rules.state_won").to_string()),
        (swatch(p.likely), t!("crm_day.weighted").into()),
        (swatch(p.rest), t!("crm_day.rest_open").into()),
    ];
    if let Some(goal) = goal {
        let text = t!("crm_day.goal_a_month", goal = whole(goal, &currency));
        names.push((dashes(t, 16.0), text));
    }
    let names = legend(t, names);
    let title = t!("crm_day.by_month");
    if most == 0 {
        let body = nothing(t, t!("crm_day.no_months"));
        return card(t, title, None, body);
    }
    let top = ceiling(most);
    let plot = width - 34.0 - AXIS;
    let count = out.months.len().max(1) as f32;
    let slot = (plot / count).floor();
    let bar = (slot * 0.6).clamp(6.0, 24.0);
    let up = |cents: i64| (cents as f64 / top as f64) as f32 * HIGH;
    let lines = (0..=4).map(|n| {
        let y = HIGH - HIGH * n as f32 / 4.0;
        let name = txt(short(top * n / 4), num(META), t.ink3);
        row()
            .absolute(0.0, y - 9.0)
            .w(AXIS + plot)
            .h(18.0)
            .items_center()
            .inert()
            .child(row().w(AXIS - 8.0).justify_end().child(name))
            .child(el().w(8.0))
            .child(
                el().h(1.0)
                    .grow(1.0)
                    .fill(if n == 0 { t.line2 } else { t.line }),
            )
    });
    let (year, today) = (out.from.year(), s.today());
    let columns = out.months.iter().enumerate().map(|(n, m)| {
        let [won, likely, rest] = sums(m);
        let parts = [(won, p.won), (likely, p.likely), (rest, p.rest)];
        let parts: Vec<_> = parts.into_iter().filter(|x| x.0 > 0).collect();
        // The upper end is round, and two parts never touch.
        let upper = parts.len().saturating_sub(1);
        let stack = parts.iter().enumerate().rev().map(|(n, (cents, c))| {
            let space = if n == 0 { 0.0 } else { 2.0 };
            let e = el()
                .w(bar)
                .h((up(*cents) - space).max(1.0))
                .fill(*c)
                .mb(space);
            match n == upper {
                true => e.clip_corners([4.0, 4.0, 0.0, 0.0]),
                false => e,
            }
        });
        let name = month(m.month, slot, n == 0 || m.month.month() == 1, year);
        let now = m.month.with_day(1) == today.with_day(1);
        let ink = if now { t.ink } else { t.ink3 };
        let all = [
            (t!("crm_rules.state_won"), won),
            (t!("crm_rules.state_open"), likely + rest),
            (t!("crm_day.weighted"), likely),
        ];
        let said = all.map(|(name, cents)| format!("{name}: {}", whole(cents, &currency)));
        let long = worded(&m.month.format("%B").to_string()).into_owned();
        let title = format!("{long} {}", m.month.year());
        let e = col()
            .w(slot)
            .h(HIGH + 24.0)
            .radius(6.0)
            .items_center()
            .hover_fill(t.hover)
            .child(col().h(HIGH).justify_end().items_center().children(stack))
            .child(row().h(24.0).items_center().child(txt(name, META, ink)));
        let mut e = e.help(title.clone());
        for line in &said {
            e = e.help_row(line.clone());
        }
        let words = format!("{title}. {}", said.join(", "));
        opens(
            s,
            e,
            format!("month-{}", m.month),
            words,
            Pick::Month(m.month),
        )
    });
    let line = goal.map(|goal| {
        dashes(t, plot)
            .absolute(AXIS, HIGH - up(goal))
            .inert()
            .key("report-goal")
    });
    let body = el()
        .w(AXIS + plot)
        .h(HIGH + 24.0)
        .children(lines)
        .child(row().absolute(AXIS, 0.0).children(columns))
        .children(line);
    // The numbers above the first line need half a line of room.
    let body = col().gap(14.0).child(names).child(body.mt(9.0));
    card(t, title, None, body)
}
fn dashes(t: &Tokens, width: f32) -> El {
    let count = (width / 9.0).ceil() as usize;
    let dash = |_| el().size(5.0, 1.5).fill(t.ink2);
    row()
        .w(width)
        .gap(4.0)
        .clip_rounded(0.0)
        .children((0..count).map(dash))
}
/// "Jan", with the year where one begins, or a letter where there is little room.
fn month(m: NaiveDate, slot: f32, with_year: bool, year: i32) -> String {
    let name = worded(&m.format("%b").to_string()).into_owned();
    match with_year && (m.year() != year) {
        _ if slot < 30.0 => name.chars().take(1).collect(),
        true if slot >= 52.0 => format!("{name} {}", m.format("%y")),
        _ => name,
    }
}

// ── Rows with a bar ────────────────────────────────────────────────────────

/// One line across: its share of the longest one, in a track that shows the whole.
fn track(width: f32, part: f32, c: Color) -> El {
    let w = (width * part.clamp(0.0, 1.0)).max(if part > 0.0 { 2.0 } else { 0.0 });
    el().w(width)
        .h(12.0)
        .child(el().w(w).h(12.0).clip_corners([0.0, 4.0, 4.0, 0.0]).fill(c))
}
/// The names above the columns of such a list.
fn columns(t: &Tokens, names: &[(&str, f32)]) -> El {
    row()
        .h(22.0)
        .gap(12.0)
        .items_center()
        .children(names.iter().map(|(name, w)| {
            let name = cut(*name, META, t.ink3);
            match *w {
                0.0 => row().grow(1.0).w(0.0).min_w(0.0).child(name),
                w => row().w(w).justify_end().child(name),
            }
        }))
}
fn number(text: String, w: f32, c: Color) -> El {
    row().w(w).justify_end().child(txt(text, num(BODY), c))
}

/// Stage by stage: what stands there, how many go on and how long they stay.
fn pipeline(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let (t, p) = (&s.t, paint(&s.t));
    let currency = s.report_currency();
    let wide = width >= 700.0;
    let tight = width < 480.0;
    let mut pipelines: Vec<Id> = out.stages.iter().map(|x| x.pipeline).collect();
    pipelines.dedup();
    let open = |x: &&zack_proto::ReportStage| {
        let of = s.db.pipeline(&x.pipeline);
        let of = of.and_then(|p| p.stages.iter().find(|y| y.id == x.stage));
        of.is_some_and(|y| y.kind == StageKind::Open)
    };
    let most = out
        .stages
        .iter()
        .filter(open)
        .map(|x| of(&x.now.money, &currency))
        .max();
    let most = most.unwrap_or_default().max(1);
    // The name, the bar, the amount, the count, how many go on, how long they stay.
    let name_w = if wide { 170.0 } else { 0.0 };
    let mut names = vec![(t!("crm_rules.stage"), name_w)];
    if wide {
        names[0].1 = 0.0;
        names.push(("", (width * 0.34).round()));
    }
    let count_w = if tight { 44.0 } else { 56.0 };
    names.extend([
        (t!("crm_rules.amount"), 104.0),
        (t!("crm_app.deals"), count_w),
    ]);
    if !tight {
        names.extend([(t!("crm_day.goes_on"), 78.0), (t!("crm_day.stays"), 78.0)]);
    }
    let mut body = col().child(columns(t, &names));
    let several = pipelines.len() > 1;
    for id in pipelines {
        let Some(pipe) = s.db.pipeline(&id) else {
            continue;
        };
        if several {
            body = body.child(txt(&*pipe.name, META_M, t.ink2).mt(10.0).mb(2.0));
        }
        for x in out.stages.iter().filter(|x| x.pipeline == id).filter(open) {
            let Some(stage) = pipe.stages.iter().find(|y| y.id == x.stage) else {
                continue;
            };
            let cents = of(&x.now.money, &currency);
            let went = (x.came > 0).then(|| f64::from(x.went_on) / f64::from(x.came));
            let (went, stay) = (went.map(percent), x.days.map(days));
            let dash = || "–".to_string();
            let mut e = row()
                .h(32.0)
                .mx(-8.0)
                .px(8.0)
                .gap(12.0)
                .items_center()
                .radius(6.0)
                .hover_fill(t.hover)
                .child(
                    row()
                        .grow(1.0)
                        .w(0.0)
                        .min_w(0.0)
                        .child(cut(&*stage.name, BODY, t.ink)),
                );
            if wide {
                let part = cents as f32 / most as f32;
                e = e.child(track((width * 0.34).round(), part, p.likely));
            }
            e = e
                .child(number(whole(cents, &currency), 104.0, t.ink))
                .child(number(x.now.count.to_string(), count_w, t.ink2));
            if !tight {
                e = e
                    .child(number(went.clone().unwrap_or_else(dash), 78.0, t.ink2))
                    .child(number(stay.clone().unwrap_or_else(dash), 78.0, t.ink2));
            }
            if x.came > 0 {
                e = e.help(t!("crm_day.went_on_of", n = x.went_on, all = x.came));
            }
            let words = [
                stage.name.to_string(),
                whole(cents, &currency),
                tn!("crm_day.deals", x.now.count as usize),
                went.map_or_else(String::new, |w| format!("{} {w}", t!("crm_day.goes_on"))),
                stay.unwrap_or_default(),
            ];
            let words: Vec<_> = words.into_iter().filter(|w| !w.is_empty()).collect();
            let key = format!("stage-{}", x.stage);
            body = body.child(opens(s, e, key, words.join(", "), Pick::Stage(x.stage)));
        }
    }
    card(t, t!("crm_day.by_stage"), None, body)
}

fn who(s: &State, person: Option<Id>) -> (El, String) {
    let who = person.map(|id| s.db.person_of(Some(id)));
    let who = who.filter(|w| !w.is_empty()).unwrap_or_default();
    let name = match who.is_empty() {
        true => t!("lists.nobody").into(),
        false => s.db.name(&who).to_string(),
    };
    (badge(s, &who), name)
}
/// What everybody won, against what they set out to win.
fn goals(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let (t, p) = (&s.t, paint(&s.t));
    let currency = s.report_currency();
    let goal = |x: &ReportPerson| x.goal.as_ref().map_or(0, |g| of(g, &currency));
    let mut all: Vec<_> = out.people.iter().collect();
    all.retain(|x| x.won.count > 0 || goal(x) > 0);
    all.sort_by_key(|x| std::cmp::Reverse((of(&x.won.money, &currency), goal(x))));
    let title = t!("crm_day.won_by_person");
    if all.is_empty() {
        return card(t, title, None, nothing(t, t!("crm_day.nothing_won")));
    }
    let most = all
        .iter()
        .map(|x| of(&x.won.money, &currency).max(goal(x)))
        .max();
    let most = most.unwrap_or_default().max(1) as f32;
    let any = all.iter().any(|x| goal(x) > 0);
    let long = width - 34.0;
    let rows = all.into_iter().map(|x| {
        let (won, aim) = (of(&x.won.money, &currency), goal(x));
        let (face, name) = who(s, x.person);
        let amount = whole(won, &currency);
        let of_ = (aim > 0).then(|| {
            let part = percent(won as f64 / aim as f64);
            let text = t!("crm_day.of_goal", part = part, goal = whole(aim, &currency));
            txt(text, num(META), t.ink3)
        });
        let mark = (aim > 0).then(|| {
            let x = (long * aim as f32 / most).min(long - 2.0);
            el().absolute(x, -3.0)
                .size(2.0, 18.0)
                .radius(1.0)
                .fill(t.ink2)
        });
        let e = col()
            .mx(-8.0)
            .px(8.0)
            .py(8.0)
            .gap(6.0)
            .radius(6.0)
            .hover_fill(t.hover)
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(face)
                    .child(cut(&*name, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
                    .children(of_)
                    .child(txt(&*amount, num(MEDIUM), t.ink)),
            )
            .child(track(long, won as f32 / most, p.won).children(mark));
        let key = format!(
            "won-{}",
            x.person.map_or("nobody".into(), |p| p.to_string())
        );
        let words = match aim {
            0 => format!("{name}: {amount}"),
            _ => format!(
                "{name}: {amount}, {} {}",
                t!("inspector.goal"),
                whole(aim, &currency)
            ),
        };
        opens(s, e, key, words, Pick::Person(x.person))
    });
    let names = any.then(|| {
        let goal = el().size(2.0, 12.0).radius(1.0).fill(t.ink2);
        let won = (swatch(p.won), t!("crm_rules.state_won").to_string());
        legend(t, vec![won, (goal, t!("inspector.goal").into())])
    });
    card(t, title, names, col().children(rows))
}

/// Calls, mails, meetings, notes and finished tasks.
fn did(p: &ReportPerson) -> [u32; 5] {
    [p.calls, p.emails, p.meetings, p.notes, p.tasks]
}
fn activities(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let t = &s.t;
    let total = |x: &ReportPerson| did(x).iter().sum::<u32>();
    let mut all: Vec<_> = out.people.iter().filter(|x| total(x) > 0).collect();
    all.sort_by_key(|x| std::cmp::Reverse(total(x)));
    let title = t!("crm_day.by_activity");
    if all.is_empty() {
        return card(t, title, None, nothing(t, t!("crm_day.nothing_done")));
    }
    let kinds = [
        (&icons::PHONE, t!("crm_day.calls")),
        (&icons::MAIL, t!("crm_day.mails")),
        (&icons::USERS, t!("files.meetings")),
        (&icons::PEN, t!("crm_day.notes")),
        (&icons::TASK, t!("crm_app.tasks")),
    ];
    // Words where they fit, else the signs that stand for them everywhere.
    let words = width >= 540.0;
    let w = if words { 66.0 } else { 34.0 };
    let heads = kinds.iter().map(|(icon, name)| {
        let e = row().w(w).justify_end();
        match words {
            true => e.child(cut(*name, META, t.ink3)),
            false => e
                .child(ic(icon, 14.0, t.ink3))
                .help(*name)
                .role("image")
                .label(*name),
        }
    });
    let gap_ = if words { 8.0 } else { 6.0 };
    let head = row()
        .h(22.0)
        .gap(gap_)
        .items_center()
        .child(gap())
        .children(heads);
    let rows = all.into_iter().map(|x| {
        let (face, name) = who(s, x.person);
        let counts = did(x).map(|n| {
            let ink = if n == 0 { t.ink3 } else { t.ink };
            let text = if n == 0 { "–".into() } else { n.to_string() };
            number(text, w, ink)
        });
        let e = row()
            .h(36.0)
            .mx(-8.0)
            .px(8.0)
            .gap(gap_)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(face)
            .child(cut(&*name, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
            .children(counts);
        let said = kinds
            .iter()
            .zip(did(x))
            .map(|((_, name), n)| format!("{name} {n}"));
        let said: Vec<_> = said.collect();
        let key = format!(
            "did-{}",
            x.person.map_or("nobody".into(), |p| p.to_string())
        );
        opens(
            s,
            e,
            key,
            format!("{name}: {}", said.join(", ")),
            Pick::Touched(x.person),
        )
    });
    card(t, title, None, col().child(head).children(rows))
}

fn reasons(s: &State, out: &CrmReportOutput, width: f32) -> El {
    let t = &s.t;
    let currency = s.report_currency();
    let title = t!("crm_day.why_lost");
    let mut all: Vec<_> = out.reasons.iter().collect();
    if all.is_empty() {
        return card(t, title, None, nothing(t, t!("crm_day.nothing_lost")));
    }
    let cents = |x: &zack_proto::ReportReason| of(&x.lost.money, &currency);
    all.sort_by_key(|x| std::cmp::Reverse((x.lost.count, cents(x))));
    let most = all.iter().map(|x| x.lost.count).max().unwrap_or(1).max(1) as f32;
    let long = width - 34.0;
    let rows = all.into_iter().map(|x| {
        let name = x.reason.as_deref().unwrap_or(t!("crm_day.no_reason"));
        let (count, amount) = (
            tn!("crm_day.deals", x.lost.count as usize),
            whole(cents(x), &currency),
        );
        let ink = if x.reason.is_some() { t.ink } else { t.ink3 };
        let e = col()
            .mx(-8.0)
            .px(8.0)
            .py(8.0)
            .gap(6.0)
            .radius(6.0)
            .hover_fill(t.hover)
            .child(
                row()
                    .gap(10.0)
                    .items_center()
                    .child(cut(name, BODY, ink).grow(1.0).w(0.0).min_w(0.0))
                    .child(txt(&*amount, num(META), t.ink3))
                    .child(txt(&*count, num(MEDIUM), t.ink)),
            )
            .child(track(long, x.lost.count as f32 / most, t.idle));
        let key = format!(
            "reason-{}",
            x.reason.as_deref().unwrap_or_default().to_lowercase()
        );
        let pick = Pick::Reason(x.reason.clone());
        opens(s, e, key, format!("{name}: {count}, {amount}"), pick)
    });
    card(t, title, None, col().children(rows))
}

// ── The deals behind a number ──────────────────────────────────────────────

fn title_of(s: &State, pick: &Pick) -> String {
    let person = |who_: &Option<Id>| who(s, *who_).1;
    match pick {
        Pick::Won => t!("crm_rules.state_won").into(),
        Pick::Lost => t!("crm_rules.state_lost").into(),
        Pick::Open => t!("crm_rules.state_open").into(),
        Pick::Closed => t!("crm_day.closed").into(),
        Pick::Created => t!("crm_day.new_deals").into(),
        Pick::Month(m) => {
            let name = worded(&m.format("%B").to_string()).into_owned();
            format!("{name} {}", m.year())
        }
        Pick::Stage(id) => {
            let all = s.db.pipelines.iter().flat_map(|p| p.stages.iter());
            let mut all = all.filter(|x| x.id == *id);
            all.next().map(|x| x.name.to_string()).unwrap_or_default()
        }
        Pick::Person(p) => person(p),
        Pick::Touched(p) => t!("crm_day.worked_on", name = person(p)),
        Pick::Reason(why) => why
            .clone()
            .unwrap_or_else(|| t!("crm_day.no_reason").into()),
    }
}
/// A dialog of this screen.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    let t = &s.t;
    let Sheet::Behind(pick) = sheet;
    let deals = s.report_behind(pick);
    // The list has all of them, so every currency has its own sum, the one on the page first.
    let mut all = s.report_currencies();
    let now = s.report_currency();
    all.sort_by_key(|c| *c != now);
    let sums = all.iter().filter_map(|c| {
        let its: Vec<_> = deals.iter().filter(|d| d.currency == **c).collect();
        let sum = its.iter().map(|d| d.cents.unwrap_or_default()).sum();
        (!its.is_empty()).then(|| whole(sum, c))
    });
    let sums: Vec<_> = sums.collect();
    let title = title_of(s, pick);
    let count = tn!("crm_day.deals", deals.len());
    let head = row()
        .px(20.0)
        .pt(16.0)
        .pb(10.0)
        .pr(52.0)
        .flex_wrap()
        .gap(10.0)
        .items_center()
        .child(cut(&*title, SECTION, t.ink).max_w_full().role("heading"))
        .child(txt(
            [&[count][..], &sums].concat().join(", "),
            num(BODY),
            t.ink3,
        ));
    let wide = size.0 >= 620.0;
    let ids: Vec<String> = deals.iter().map(|d| d.id.to_string()).collect();
    let body = if ids.is_empty() {
        let hint = match pick {
            Pick::Touched(_) => t!("crm_day.none_touched"),
            _ => t!("crm_day.none_behind"),
        };
        row().px(20.0).py(24.0).child(para(hint, BODY, t.ink3))
    } else {
        let count = ids.len();
        let rows = col().growth(rune::GrowthSpec::default()).virtual_rows(
            count,
            44.0,
            |_: &State, n| format!("behind-{n}").into(),
            move |s: &State, n| ids.get(n).map_or_else(el, |id| deal(s, id, n, wide)),
        );
        pane("report-behind")
            .shrink()
            .role("listbox")
            .label(title.clone())
            .px(8.0)
            .pb(10.0)
            .child(rows)
    };
    let body = col()
        .min_h(0.0)
        .child(head)
        .child(body)
        .child(super::overlays::leave(t));
    dialog(s, size, &title, 680.0, body)
}
fn deal(s: &State, id: &str, n: usize, wide: bool) -> El {
    let t = &s.t;
    let Some(d) = s.db.deal(id) else { return el() };
    let stage = s.db.deal_stage(d);
    let mark = match stage.map(|x| x.kind) {
        Some(StageKind::Won) => ring(t, St::Done),
        Some(StageKind::Lost) => ic(&icons::X, 14.0, t.ink3),
        _ => ic(&icons::DEAL, 14.0, t.ink3),
    };
    let cur = s.crm.report.sel == n;
    let mut e = row()
        .h(44.0)
        .px(12.0)
        .gap(10.0)
        .items_center()
        .radius(6.0)
        .child(row().w(16.0).justify_center().child(mark));
    if cur {
        e = e.fill(t.cursor);
    }
    let day = d.close_on.map(|d| s.say_day(d));
    let below = [stage.map(|x| x.name.to_string()), day];
    let below: Vec<_> = below.into_iter().flatten().collect();
    let amount = d.cents.map_or("–".into(), |c| whole(c, &d.currency));
    let mut e = e.child(
        col()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .child(cut(&d.name, MEDIUM, t.ink))
            .child(cut(below.join(", "), META, t.ink3)),
    );
    if wide {
        e = e.child(badge(s, &s.db.person_of(d.owner)));
    }
    let on_ = RecordId::new(CrmKind::Deal, id);
    let e = e
        .child(txt(&*amount, num(BODY), t.ink))
        .children(cur.then(|| tick(t).key("tick")))
        .role("option")
        .checked(cur)
        .label(format!("{}, {amount}", d.name))
        .on_hover_change(move |s: &mut State, over, tx| {
            tx.instant();
            if over {
                s.run(act(Do::Choose(n)), tx);
            }
        })
        .on_press(move |s: &mut State, tx: &mut rune::Tx| {
            tx.instant();
            s.ov = None;
            s.run(Act::Crm(CrmAct::Open(on_.clone())), tx);
        });
    e.key(format!("behind-{n}"))
}
