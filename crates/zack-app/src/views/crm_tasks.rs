//! What has to be done with customers, and working through it.
use super::Room;
use super::issues::{Head, ROOMY, SPACE, TIGHT};
use super::widgets::*;
use crate::actions;
use crate::icons;
use crate::model::*;
use crate::state::crm::CrmAct;
use crate::state::crm_tasks::{
    Block, By, Do, Line, OUTCOMES, Of, Sheet, Typed, Walk, What, When, Whom, kind_icon, kind_name,
    measured, on as about, outcome_name, read,
};
use crate::state::{Act, State};
use rune::{El, TextEdit, Tx, col, el, row, text_input};
use std::rc::Rc;
use zack_i18n::worded;

const ROW: f32 = 36.0;

/// Room for "+1 day" and "+1 week", and for a day with its time, so all rows have the same columns.
const LATER: f32 = 132.0;
const WHEN: f32 = 104.0;

fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Tasks(a))
}

pub fn view(s: &State, room: Room) -> El {
    // A record beside it needs its own width and a list that can still be read.
    let wide = room.width >= super::inspector::DRAWER + TIGHT;
    let body = match &s.crm.tasks.walk {
        Some(w) => walk(s, w, room),
        None => list(s, room),
    };
    body.on_layout_tx(move |s: &mut State, _: [f32; 4], tx: &mut Tx| {
        if s.crm.tasks.wide == wide {
            tx.live_only();
        } else {
            measured(s, wide);
        }
    })
}
/// A dialog of this screen.
pub(super) fn sheet(_: &State, _: (f32, f32), sheet: &Sheet) -> El {
    match *sheet {}
}

// ── The list ───────────────────────────────────────────────────────────────

fn list(s: &State, room: Room) -> El {
    let (t, x) = (&s.t, &s.crm.tasks);
    let (lines, width) = (s.task_lines(), room.list());
    let tab = |name: &str, all| {
        (
            name.to_string(),
            x.everybody == all,
            act(Do::Everybody(all)),
        )
    };
    let tabs = vec![
        tab(t!("phone.mine"), false),
        tab(t!("crm_day.everybody"), true),
    ];
    let now = |l: &&Line| matches!(l.when, When::Overdue | When::Today);
    let due = lines.iter().filter(now).count();
    let work = (due > 0).then(|| {
        let name = match width < TIGHT {
            true => t!("crm_day.start", n = due),
            false => t!("crm_day.work_through", n = due),
        };
        let keys = if width < ROOMY { "" } else { "W" };
        button(
            t,
            Kind::Primary,
            Some(&icons::PLAY),
            &name,
            keys,
            act(Do::Work),
        )
        .key("task-work")
    });
    let head = header(t, t!("crm_app.tasks"), tabs, work.into_iter().collect());
    let blocks = s.task_blocks();
    let body = if blocks.is_empty() {
        let (title, hint) = match x.everybody {
            _ if !lines.is_empty() => (
                t!("crm_day.nothing_planned"),
                t!("crm_day.nothing_planned_hint"),
            ),
            true => (t!("crm_day.no_tasks"), t!("crm_day.no_tasks_hint")),
            false => (
                t!("crm_day.none_of_yours"),
                t!("crm_day.none_of_yours_hint"),
            ),
        };
        scroll("crm-tasks").child(empty(t, title, hint, None))
    } else {
        groups(s, blocks, width)
    };
    let part = |name: &str, by| (None, name.to_string(), x.by == by, act(Do::By(by)));
    let by = segment(
        t,
        t!("crm_day.grouped"),
        vec![
            part(t!("crm_day.group_day"), By::Day),
            part(t!("crm_day.group_customer"), By::Customer),
            part(t!("crm_day.group_month"), By::Month),
        ],
    );
    let by = row()
        .px(if width < TIGHT { 12.0 } else { 16.0 })
        .py(8.0)
        .child(by);
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(head)
        .child(add_line(s, width).mr(room.covered))
        .child(by)
        .child(body.mr(room.covered))
}

/// "Today", "Tomorrow", or the day.
fn near(s: &State, l: &Line) -> Option<String> {
    let day = l.day?;
    Some(match l.when {
        When::Today => t!("contacts.today").into(),
        When::Tomorrow => t!("lists.tomorrow").into(),
        When::Overdue => s.say_day(day),
        _ => s.say_weekday(day),
    })
}
/// The mark and the name of a block, and what its head says at the end.
fn block_head(s: &State, b: &Block, width: f32) -> (El, String, Option<El>) {
    let t = &s.t;
    let icon = |i| ic(i, 14.0, t.ink3);
    match &b.of {
        Of::When(when) => {
            let mark = match when {
                When::Overdue => ic(&icons::CLOCK, 14.0, t.needs.glyph),
                When::Done => ring(t, St::Done),
                _ => icon(&icons::CALENDAR),
            };
            (mark, when.name().into(), None)
        }
        Of::Month(day) => {
            let name = worded(&day.format("%B").to_string()).into_owned();
            (
                icon(&icons::CALENDAR),
                format!("{name} {}", day.format("%Y")),
                None,
            )
        }
        Of::Deals => (
            icon(&icons::DEAL),
            t!("crm_day.nothing_planned_for").into(),
            None,
        ),
        Of::Customer(None) => (icon(&icons::TASK), t!("crm_day.no_customer").into(), None),
        Of::Customer(Some(r)) => {
            let mark = match r.kind {
                CrmKind::Company => &icons::COMPANY,
                CrmKind::Deal => &icons::DEAL,
                _ => &icons::USER,
            };
            let name = s.db.record_name(r).unwrap_or_default().to_string();
            let next = b.lines.iter().find(|l| l.day.is_some());
            let late = next.is_some_and(|l| l.when == When::Overdue);
            // On a phone the stage needs the room, and the first line below says the same day.
            let folded = s.crm.tasks.folded(&b.key());
            let next = next.filter(|_| folded || width >= TIGHT);
            let day = next.and_then(|l| near(s, l));
            let day = day.map(|d| txt(d, num(META), if late { t.needs.ink } else { t.ink2 }));
            let stage = s.task_stage(r);
            let more = row()
                .min_w(0.0)
                .shrink()
                .gap(10.0)
                .items_center()
                .children(stage.map(|x| tag(t, &x).min_w(0.0).shrink()))
                .children(day);
            (icon(mark), name, Some(more))
        }
    }
}

fn groups(s: &State, blocks: Vec<Block>, width: f32) -> El {
    let groups = blocks.into_iter().map(|b| {
        let key = b.key();
        let folded = s.crm.tasks.folded(&key);
        let (mark, name, more) = block_head(s, &b, width);
        let of = b.lines;
        let head = Head {
            key: format!("tasks-{key}"),
            mark,
            name,
            count: of.len(),
            refuses: None,
            fold: act(Do::Fold(key.clone())),
        };
        let head = head.group(s, None, 0.0, 16.0, folded).children(more);
        let mut g = col().key(format!("group-{key}")).child(head);
        if !folded {
            let of = Rc::new(of);
            let names = of.clone();
            g = g.child(
                col()
                    .growth(rune::GrowthSpec::default())
                    .virtual_rows(
                        of.len(),
                        ROW,
                        move |_: &State, n| {
                            names.get(n).map_or(String::new(), |l| l.key.clone()).into()
                        },
                        move |s: &State, n| of.get(n).map_or_else(el, |l| line(s, l, width)),
                    )
                    .scroll_anchor_off_top(),
            );
        }
        g
    });
    let groups: Vec<El> = groups.collect();
    scroll("crm-tasks")
        .role("listbox")
        .label(t!("crm_app.tasks"))
        .pb(72.0)
        .gap(SPACE)
        .children(groups)
        .child(several_lists())
}

/// The circle that finishes a line. Finished ones carry a check, and a press opens them again.
fn circle(s: &State, line: &Line, name: &str) -> El {
    let t = &s.t;
    let done = line.when == When::Done;
    let help = match done {
        true => t!("crm_day.open_again"),
        false => t!("crm_day.finish"),
    };
    let mark = match done {
        true => ring(t, St::Done),
        false => el()
            .size(16.0, 16.0)
            .radius(8.0)
            .border(1.5, t.idle)
            .items_center()
            .justify_center()
            .child(ic(&icons::CHECK, 10.0, t.ink2).group_opacity(0.0, 1.0)),
    };
    let e = row()
        .key(format!("finish-{}", line.key))
        .size(28.0, 28.0)
        .items_center()
        .justify_center()
        .radius(6.0)
        .hover_group()
        .hover_fill(t.hover)
        .child(mark)
        .role("checkbox")
        .checked(done)
        .label(name.to_string());
    focusable(
        tip(e, help).on_press(on(act(Do::Finish(line.key.clone())))),
        t,
    )
}

/// An open deal that nothing is planned for: whose it is, how far and how much.
fn deal(s: &State, l: &Line, d: &zack_proto::Deal, width: f32) -> El {
    let t = &s.t;
    let cur = s.crm.tasks.cur == l.key;
    let mut e = row()
        .h(ROW)
        .mx(8.0)
        .pl(2.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_group();
    if cur {
        e = e.fill(t.cursor);
    }
    let roomy = width >= ROOMY;
    let of = d.companies.iter().flatten().next();
    let of = of.and_then(|id| s.db.company(&id.to_string()));
    let of = of.map(|c| cut(&*c.name, BODY, t.ink3));
    let stage = s.db.deal_stage(d).map(|x| tag(t, &x.name));
    let amount = d.cents.map(|c| super::crm_report::whole(c, &d.currency));
    let mut e = e
        // Its columns are those of the tasks above it. There is nothing to finish.
        .child(el().w(28.0))
        .child(
            row()
                .w(24.0)
                .justify_center()
                .child(ic(&icons::DEAL, 16.0, t.ink3)),
        )
        .child(
            row()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(cut(&*d.name, BODY, t.ink)),
        );
    if width >= TIGHT {
        let share = if roomy { 0.7 } else { 0.6 };
        e = e.child(row().grow(share).w(0.0).min_w(0.0).children(of));
    }
    let amount = amount.filter(|_| roomy);
    let amount = amount.map(|a| txt(a, num(META), t.ink2));
    let end = row().gap(8.0).items_center().justify_end();
    let end = if roomy {
        end.min_w(LATER + 8.0 + WHEN)
    } else {
        end
    };
    let e = e
        .child(end.children(amount).children(stage))
        .child(badge(s, &s.db.person_of(d.owner)));
    row_acts(s, e, l, &d.name, cur)
}
/// What every line does under the pointer and on a press.
fn row_acts(s: &State, e: El, l: &Line, title: &str, cur: bool) -> El {
    let t = &s.t;
    let (over, open) = (l.key.clone(), l.key.clone());
    let e = e
        .children(cur.then(|| tick(t).key("tick")))
        .held(t.pressed)
        .key(l.key.clone())
        .role("option")
        .label(match l.what {
            What::Deal => title.to_string(),
            _ => format!("{title}, {}", l.when.name()),
        })
        .checked(cur)
        .on_hover_change(move |s: &mut State, on, tx| {
            tx.instant();
            if on && s.ov.is_none() {
                s.crm.tasks.cur.clone_from(&over);
            }
        })
        .on_press(on(act(Do::Open(open))));
    actions::menu(e, about(s, l))
}

fn line(s: &State, l: &Line, width: f32) -> El {
    let t = &s.t;
    if l.what == What::Deal {
        return s.db.deal(&l.id).map_or_else(el, |d| deal(s, l, d, width));
    }
    let by = s.crm.tasks.by;
    let issue = s.db.issue(&l.id).filter(|_| l.what == What::Task);
    let contact = s.db.contact(&l.id).filter(|_| l.what == What::Step);
    let (title, who) = match (issue, contact) {
        (Some(i), _) => (&*i.title, &*i.who),
        (_, Some(c)) => (&*c.next_step, &*c.owner),
        _ => return el(),
    };
    let done = l.when == When::Done;
    let (roomy, tight) = (width >= ROOMY, width < TIGHT);
    let kind = issue.map(|i| i.task.unwrap_or(TaskKind::Todo));
    let cur = s.crm.tasks.cur == l.key;
    let mut e = row()
        .h(ROW)
        .mx(8.0)
        .pl(2.0)
        .pr(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_group();
    if cur {
        e = e.fill(t.cursor);
    }
    let mark = match kind {
        Some(kind) => {
            let press = act(Do::KindMenu(l.key.clone()));
            let e = icon_button(t, kind_icon(kind), kind_name(kind), press);
            e.size(24.0, 24.0).key(format!("kind-{}", l.key))
        }
        None => {
            let e = row().size(24.0, 24.0).items_center().justify_center();
            e.child(ic(&icons::USER, 16.0, t.ink3))
                .help(t!("crm_rules.next_step"))
        }
    };
    let ink = if done { t.ink3 } else { t.ink };
    let mut e = e.child(circle(s, l, title)).child(mark).child(
        row()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .child(cut(title, BODY, ink)),
    );
    if !tight {
        let with = s.task_about(l);
        // The block has the name of the company already.
        let with = with
            .first()
            .filter(|r| by != By::Customer || r.kind != CrmKind::Company);
        let with = with.map(|r| customer(s, r, format!("with-{}", l.key), l, by != By::Customer));
        let share = if roomy { 0.7 } else { 0.6 };
        e = e.child(row().grow(share).w(0.0).min_w(0.0).children(with));
    }
    if !done && roomy {
        let by = |name: &str, tip_: &str, n| {
            let press = act(Do::Later(l.key.clone(), n));
            tip(ghost(t, name, t.ink2, press), tip_).key(format!("later{n}-{}", l.key))
        };
        e = e.child(
            row()
                .min_w(LATER)
                .justify_end()
                .gap(2.0)
                .group_opacity(if cur { 1.0 } else { 0.0 }, 1.0)
                .child(by(t!("crm_day.plus_day"), t!("crm_day.plus_day_keys"), 1))
                .child(by(t!("crm_day.plus_week"), t!("crm_day.plus_week_keys"), 7)),
        );
    }
    let e = e.child(when_text(s, l, issue, !tight)).child(badge(s, who));
    row_acts(s, e, l, title, cur)
}
/// Time and day. A group by day says "today" and "tomorrow" itself, so there only the time stands.
fn when_text(s: &State, l: &Line, i: Option<&Issue>, wide: bool) -> El {
    let t = &s.t;
    let late = l.when == When::Overdue;
    let time = i.map(|i| &*i.due_time).filter(|x| !x.is_empty());
    let time = time.filter(|_| l.when != When::Done);
    let said = s.crm.tasks.by == By::Day;
    let day = l
        .day
        .filter(|_| !said || !matches!(l.when, When::Today | When::Tomorrow));
    let day = day.map(|d| match l.when {
        When::Today => t!("contacts.today").into(),
        When::Tomorrow => t!("lists.tomorrow").into(),
        When::Week => worded(&d.format("%A").to_string()).into_owned(),
        _ => s.say_day(d),
    });
    let ink = if late { t.needs.ink } else { t.ink3 };
    let mut e = row().gap(8.0).justify_end();
    if wide {
        e = e.min_w(WHEN);
    }
    e.children(day.map(|d| txt(d, num(META), ink)))
        .children(time.map(|x| txt(x, num(META), if late { ink } else { t.ink2 })))
}
/// A customer in a line, with the company of a person if `firm`. It opens beside the list.
fn customer(s: &State, r: &RecordId, key: String, l: &Line, firm_: bool) -> El {
    let t = &s.t;
    let name = s.db.record_name(r).unwrap_or_default();
    let firm =
        s.db.contact(&r.id)
            .filter(|_| firm_ && r.kind == CrmKind::Contact);
    let firm = firm.map(|c| &*c.company).filter(|c| !c.is_empty());
    let e = row()
        .key(key)
        .min_w(0.0)
        .shrink()
        .gap(6.0)
        .radius(4.0)
        .hover_group()
        .child(cut(name, BODY, t.ink2).group_color(t.ink))
        // The person stays whole as long as there is room for them.
        .children(firm.map(|f| cut(f, BODY, t.ink3).shrink_by(200.0)))
        .role("button")
        .label(name)
        .on_press(on(act(Do::Show(l.key.clone()))));
    focusable(e, t)
}

/// One line of typing makes a task. What was understood stands below it before it is saved.
fn add_line(s: &State, width: f32) -> El {
    let (t, x) = (&s.t, &s.crm.tasks);
    let hint = match width < TIGHT {
        true => t!("crm_app.new_task"),
        false => t!("crm_day.add_hint"),
    };
    let input = text_input(&x.add, BODY)
        .key("task-add")
        .label(t!("crm_app.new_task"))
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.tasks.add)
        .on_input_change(|s: &mut State, tx| {
            tx.instant();
            s.run(act(Do::Typed), tx);
        })
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.run(act(Do::Add), tx);
        });
    let mut line = row()
        .min_h(24.0)
        .gap(10.0)
        .items_center()
        .child(ic(&icons::PLUS, 16.0, t.ink3))
        .child(input.grow(1.0).min_w(0.0));
    let typing = !x.add.text.trim().is_empty();
    if typing {
        line = line.children(caps(t, "ret", false));
    } else if !x.add.focused {
        line = line.children(caps(t, "N", false));
    }
    let mut e = col()
        .py(8.0)
        .px(16.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(line);
    if typing {
        let mut chips = understood(s, &x.typed);
        chips.extend(whom(s));
        e = e.child(
            row()
                .flex_wrap()
                .gap(6.0)
                .pl(26.0)
                .pt(6.0)
                .pb(2.0)
                .children(chips),
        );
    }
    e
}
fn chip(t: &crate::theme::Tokens, icon: &'static rune::Icon, text: &str) -> El {
    row()
        .h(24.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.plate)
        .max_w_full()
        .child(ic(icon, 12.0, t.ink3))
        .child(cut(text, META_M, t.ink2))
}
/// The kind, the day and the time that a line says.
fn understood(s: &State, typed: &Typed) -> Vec<El> {
    let t = &s.t;
    let kind = typed.kind.unwrap_or(TaskKind::Todo);
    let mut out = vec![chip(t, kind_icon(kind), kind_name(kind))];
    if let Some(day) = typed.day {
        let day = match (day - s.today()).num_days() {
            0 => t!("contacts.today").into(),
            1 => t!("lists.tomorrow").into(),
            _ => s.say_weekday(day),
        };
        let text = [&*day, &*typed.time].join(" ");
        out.push(chip(t, &icons::CALENDAR, text.trim()));
    }
    out
}
fn whom(s: &State) -> Option<El> {
    let t = &s.t;
    match &s.crm.tasks.whom {
        Whom::Nobody => None,
        Whom::One(r) => {
            let name = s.db.record_name(r)?;
            let icon = match r.kind {
                CrmKind::Company => &icons::COMPANY,
                CrmKind::Deal => &icons::DEAL,
                _ => &icons::USER,
            };
            let not = act(Do::Pick(None));
            let x = icon_button(t, &icons::X, t!("crm_day.not_about"), not);
            Some(
                chip(t, icon, name)
                    .pr(2.0)
                    .child(x.size(20.0, 20.0))
                    .key("task-about"),
            )
        }
        Whom::Which(all) => {
            let text = tn!("crm_day.several_people", all.len());
            let e = chip(t, &icons::USER, &text)
                .hover_fill(t.hover)
                .child(ic(&icons::DOWN, 12.0, t.ink3))
                .key("task-whom")
                .role("button")
                .label(t!("crm_day.which_one"))
                .on_press(on(act(Do::Whom)));
            Some(focusable(e, t))
        }
    }
}

// ── One after the other ────────────────────────────────────────────────────

fn walk(s: &State, w: &Walk, room: Room) -> El {
    let t = &s.t;
    let on_ = w.on().and_then(|key| {
        let mut all = s.task_lines().into_iter();
        all.find(|l| l.key == *key)
    });
    let mut head = head(t)
        .pr(16.0)
        .child(txt(t!("crm_day.working"), BOLD, t.ink).role("heading"));
    if on_.is_some() {
        let n = t!("crm_day.n_of", n = w.at + 1, all = w.all.len());
        head = head.child(txt(n, num(BODY), t.ink3));
    }
    let end = button(
        t,
        Kind::Quiet,
        None,
        t!("crm_day.end"),
        "esc",
        act(Do::Stop),
    )
    .key("walk-end");
    let head = head.child(gap()).child(end);
    let page = col().grow(1.0).min_h(0.0).child(head.mr(room.covered));
    let Some(l) = on_ else {
        let left = w.all.len() - w.finished.min(w.all.len());
        let text = match left {
            0 => tn!("crm_day.all_finished", w.finished),
            _ => t!("crm_day.finished_and_left", n = w.finished, left = left),
        };
        let back = button(
            t,
            Kind::Primary,
            None,
            t!("crm_day.back"),
            "ret",
            act(Do::Stop),
        );
        let body = empty(t, t!("crm_day.through"), &text, Some(back.key("walk-back")));
        return page.child(scroll("walk").child(body));
    };
    // How far it is, as a thin line under the head.
    let part = w.at as f32 / w.all.len().max(1) as f32;
    let bar = row().h(2.0).mr(room.covered).fill(t.line).child(
        el().h(2.0)
            .w((room.list() * part).round())
            .fill(t.accent.mark),
    );
    let body = card(s, w, &l, room.list());
    page.child(bar)
        .child(scroll("walk").mr(room.covered).child(body))
}

fn card(s: &State, w: &Walk, l: &Line, width: f32) -> El {
    let t = &s.t;
    let issue = s.db.issue(&l.id).filter(|_| l.what == What::Task);
    let contact = s.db.contact(&l.id).filter(|_| l.what == What::Step);
    let title = issue.map(|i| &*i.title).or(contact.map(|c| &*c.next_step));
    let kind = issue.map(|i| i.task.unwrap_or(TaskKind::Todo));
    let side = if width < TIGHT { 16.0 } else { 24.0 };
    let (icon, name) = match kind {
        Some(kind) => (kind_icon(kind), kind_name(kind)),
        None => (&icons::USER, t!("crm_rules.next_step")),
    };
    let late = l.when == When::Overdue;
    let day = near(s, l);
    let time = issue.map(|i| i.due_time.clone()).unwrap_or_default();
    let day = day.map(|d| {
        let ink = if late { t.needs.ink } else { t.ink3 };
        txt(format!("{d} {time}").trim().to_string(), num(BODY), ink)
    });
    let mut e = col()
        .w_full()
        .max_w(600.0)
        .px(side)
        .py(24.0)
        .child(
            row()
                .gap(8.0)
                .items_center()
                .child(ic(icon, 16.0, t.ink2))
                .child(txt(name, MEDIUM, t.ink2))
                .children(day),
        )
        .child(
            para(title.unwrap_or_default(), QUESTION, t.ink)
                .mt(6.0)
                .selectable(true),
        );
    let about = s.task_about(l);
    if !about.is_empty() {
        let all = about.iter().map(|r| person(s, r, l));
        e = e.child(col().mt(14.0).children(all));
    }
    if let Some(i) = issue.filter(|i| !i.desc.trim().is_empty()) {
        e = e.child(para(&i.desc, BODY, t.ink2).mt(14.0).selectable(true));
    }
    if !about.is_empty() {
        let mut said = col().mt(22.0).gap(8.0);
        if kind == Some(TaskKind::Call) {
            let part = |key: &'static str| {
                let now = w.outcome == Some(key);
                (
                    None,
                    outcome_name(key).to_string(),
                    now,
                    act(Do::Outcome(key)),
                )
            };
            let name = t!("crm_day.how_it_went");
            said = said
                .child(txt(name, META_M, t.ink2))
                .child(row().child(segments(t, name, OUTCOMES.map(part).into())));
        }
        let hint = t!("crm_day.said_hint");
        let input = write(s, "task-said", &w.said, hint, |s| said_of(s))
            .wrap()
            .max_h(160.0)
            .on_submit(|_: &mut State, tx| tx.focus("task-next", false));
        e = e.child(said.child(field(t, input, w.said.focused).py(7.0)));
    }
    let hint = t!("crm_day.next_hint");
    let input =
        write(s, "task-next", &w.next, hint, |s| next_of(s)).on_submit(|s: &mut State, tx| {
            tx.instant();
            s.run(act(Do::Next(true)), tx);
        });
    let mut next = col()
        .mt(18.0)
        .gap(8.0)
        .child(txt(t!("crm_rules.next_task"), META_M, t.ink2))
        .child(field(t, input, w.next.focused));
    if !w.next.text.trim().is_empty() {
        let chips = understood(s, &read(&w.next.text, s.today()));
        next = next.child(row().flex_wrap().gap(6.0).children(chips));
    }
    let done = match w.next.text.trim().is_empty() {
        true => t!("crm_day.finish_and_on"),
        false => t!("crm_day.finish_plan_and_on"),
    };
    let feet = row()
        .flex_wrap()
        .mt(22.0)
        .gap(8.0)
        .items_center()
        .child(
            button(
                t,
                Kind::Primary,
                Some(&icons::CHECK),
                done,
                "cmd ret",
                act(Do::Next(true)),
            )
            .key("walk-done"),
        )
        .child(
            button(
                t,
                Kind::Secondary,
                None,
                t!("crm_day.skip"),
                "S",
                act(Do::Next(false)),
            )
            .key("walk-skip"),
        );
    let e = e.child(next).child(feet);
    row().w_full().justify_center().child(e)
}
fn walk_of(s: &mut State) -> &mut Walk {
    s.crm.tasks.walk.get_or_insert_default()
}
fn said_of(s: &mut State) -> &mut TextEdit {
    &mut walk_of(s).said
}
fn next_of(s: &mut State) -> &mut TextEdit {
    &mut walk_of(s).next
}
fn write(
    s: &State,
    key: &'static str,
    edit: &TextEdit,
    hint: &'static str,
    of: for<'a> fn(&'a mut State) -> &'a mut TextEdit,
) -> El {
    let t = &s.t;
    text_input(edit, BODY)
        .key(key)
        .label(hint)
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_edit(of)
}
/// Who it is, with everything somebody needs to call or to write.
fn person(s: &State, r: &RecordId, l: &Line) -> El {
    let t = &s.t;
    let icon = match r.kind {
        CrmKind::Company => &icons::COMPANY,
        CrmKind::Deal => &icons::DEAL,
        _ => &icons::USER,
    };
    let to = Act::Crm(match s.crm.tasks.wide {
        true => CrmAct::Peek(r.clone()),
        false => CrmAct::Open(r.clone()),
    });
    let name = s.db.record_name(r).unwrap_or_default();
    let mut more: Vec<El> = vec![];
    if r.kind == CrmKind::Contact
        && let Some(c) = s.db.contact(&r.id)
    {
        let text = |x: &str| (!x.is_empty()).then(|| cut(x, BODY, t.ink3));
        more.extend(text(&c.company));
        let phones = [&c.phone, &c.mobile].into_iter().filter(|p| !p.is_empty());
        more.extend(phones.map(|p| txt(p, num(BODY), t.ink).selectable(true)));
        if !c.email.is_empty() {
            let to = Act::OpenUrl(format!("mailto:{}", c.email));
            more.push(link_cut(t, &c.email, t.ink2, to).key("walk-mail"));
        }
    }
    if let Some(d) = s.db.deal(&r.id).filter(|_| r.kind == CrmKind::Deal) {
        let stage = s.db.deal_stage(d).map(|x| cut(&*x.name, BODY, t.ink3));
        more.extend(stage);
        let money = d.cents.map(|c| crate::state::time::money(c, &d.currency));
        more.extend(money.map(|m| txt(m, num(BODY), t.ink3)));
    }
    row()
        .min_h(28.0)
        .py(4.0)
        .gap(8.0)
        .items_start()
        .child(row().h(20.0).items_center().child(ic(icon, 14.0, t.ink3)))
        .child(
            row()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .flex_wrap()
                .gap(10.0)
                .child(link_cut(t, name, t.ink, to).key(format!("walk-{}-{}", r.row(), l.key)))
                .children(more),
        )
}
