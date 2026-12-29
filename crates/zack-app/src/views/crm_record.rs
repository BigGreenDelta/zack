//! The page of one contact, company or deal, and the same beside a list: what is known on the left,
//! what happened in the middle, and what belongs to it on the right.
use super::inspector::{DRAWER, drawer, prop_chip};
use super::overlays::{dialog, foot, leave};
use super::widgets::*;
use super::{Room, motion};
use crate::actions::{self, On};
use crate::icons;
use crate::model::{
    CrmKind, DealStage, Direction, Issue, Note, NoteKind, Pipeline, RecordId, StageKind, TaskKind,
};
use crate::state::crm::CrmAct;
use crate::state::crm_field::{self as field, read_moment};
use crate::state::crm_record::{
    self as record, Do, Hit, Part, Seek, Sheet, Tab, Write, outcome, read_plan, stage_glyph,
    typeable, written,
};
use crate::state::{Act, State, wiki_links};
use crate::theme::Tokens;
use chrono::{Datelike, Local, NaiveDate};
use rune::{El, Icon, TextEdit, TextStyle, col, el, row, text_input};
use serde_json::Value;
use zack_i18n::worded;
use zack_proto::crm_fields::{Holds, Known};
use zack_proto::rules;

/// From here on the three columns stand side by side.
const WIDE: f32 = 900.0;

fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Record(a))
}
fn kind_icon(kind: CrmKind) -> &'static Icon {
    match kind {
        CrmKind::Contact => &icons::USER,
        CrmKind::Company => &icons::COMPANY,
        CrmKind::Deal => &icons::DEAL,
        CrmKind::Task => &icons::TASK,
    }
}
fn kind_name(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => t!("contacts.contact_2"),
        CrmKind::Company => t!("crm_rules.company"),
        CrmKind::Deal => t!("crm_app.deal"),
        CrmKind::Task => t!("crm_app.task"),
    }
}
fn is_private(s: &State, r: &RecordId) -> bool {
    match r.kind {
        CrmKind::Contact => s.db.contact(&r.id).is_some_and(|c| c.private),
        CrmKind::Company => {
            let c = s.db.company(&r.id);
            c.is_some_and(|c| c.scope == zack_proto::Scope::Private)
        }
        CrmKind::Deal => {
            let d = s.db.deal(&r.id);
            d.is_some_and(|d| d.scope == zack_proto::Scope::Private)
        }
        CrmKind::Task => false,
    }
}

// ── The page and the panel ─────────────────────────────────────────────────

pub fn view(s: &State, room: Room) -> El {
    let page = col().grow(1.0).min_h(0.0);
    let Some(r) = &s.crm.on else { return page };
    let Some(name) = s.db.record_name(r) else {
        return page;
    };
    let width = room.list();
    let page = page.mr(room.covered).child(page_head(s, r, name, width));
    let page = page.children(stages(s, r, width));
    let pane = |key: &str, e: El| {
        // Every record starts at the top.
        let e = scroll(&format!("{key}-{}", r.id)).child(e);
        e.px(20.0).pt(16.0).pb(64.0)
    };
    if width >= WIDE {
        let side = (width * 0.24).clamp(256.0, 340.0).round();
        let edge = |e: El, sides| e.border_sides(sides, s.t.line);
        let left = pane("record-facts", facts(s, r)).grow(0.0).min_w(side);
        let right = pane("record-links", links(s, r)).grow(0.0).min_w(side);
        let wide = width - side * 2.0;
        let past = pane("record-past", past(s, r, wide - 40.0))
            .grow(1.0)
            .w(0.0);
        return page.child(
            row()
                .grow(1.0)
                .min_h(0.0)
                .child(edge(left, [0.0, 1.0, 0.0, 0.0]))
                .child(past.min_w(0.0))
                .child(edge(right, [0.0, 0.0, 0.0, 1.0])),
        );
    }
    let (key, body) = match s.crm.record.part {
        Part::Past => ("record-past", past(s, r, width - 40.0)),
        Part::Facts => ("record-facts", facts(s, r)),
        Part::Links => ("record-links", links(s, r)),
    };
    page.child(parts(s)).child(pane(key, body).grow(1.0))
}
/// The three columns as tabs, where they do not fit beside each other.
fn parts(s: &State) -> El {
    let t = &s.t;
    let tab = |part, name: &str| {
        let on_ = s.crm.record.part == part;
        let c = if on_ { t.ink } else { t.ink3 };
        let e = row().h(26.0).px(9.0).items_center().radius(6.0);
        let e = match on_ {
            true => e.fill(t.selected),
            false => e.hover_fill(t.hover).held(t.pressed),
        };
        let e = e.child(txt(name, MEDIUM, c)).role("tab").checked(on_);
        focusable(e.label(name).on_press(on(act(Do::Part(part)))), t)
    };
    row()
        .key("record-parts")
        .h(40.0)
        .px(12.0)
        .gap(2.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(tab(Part::Past, t!("crm_app.history")))
        .child(tab(Part::Facts, t!("crm_app.details")))
        .child(tab(Part::Links, t!("crm_app.linked_to")))
}
fn page_head(s: &State, r: &RecordId, name: &str, width: f32) -> El {
    let t = &s.t;
    let back = icon_button(
        t,
        &icons::CHEVL,
        t!("crm_app.back_esc"),
        Act::Crm(CrmAct::Close),
    );
    // The name stands large on the left. In one column it would be gone with its tab.
    let title = match width >= WIDE {
        true => txt(kind_name(r.kind), BODY, t.ink3),
        false => cut(name, BOLD, t.ink).role("heading"),
    };
    let mut e = head(t)
        .pl(8.0)
        .child(back.key("record-back"))
        .child(ic(kind_icon(r.kind), 16.0, t.ink3))
        .child(title.min_w(0.0).shrink())
        .children(lock(t, is_private(s, r)))
        .child(gap());
    let all = s.around(r);
    if all.len() > 1 {
        let at = all.iter().position(|x| x == r).unwrap_or(0);
        if width >= 520.0 {
            let place = t!("crm_app.one_of", n = at + 1, all = all.len());
            e = e.child(txt(place, num(META), t.ink3).mr(2.0));
        }
        let step = |icon, name: &str, by: i32, there: bool| {
            let b = icon_button(t, icon, name, act(Do::Step(by)));
            if there { b } else { b.opacity(0.35) }
        };
        e = e
            .child(step(&icons::CHEVL, t!("crm_app.previous"), -1, at > 0))
            .child(step(
                &icons::CHEV,
                t!("crm_app.next_one"),
                1,
                at + 1 < all.len(),
            ));
    }
    e.child(more(s, r))
}
/// Everything that can be done with the record.
fn more(s: &State, r: &RecordId) -> El {
    let on_ = On::Records(vec![r.clone()]);
    let b = icon_button(&s.t, &icons::MORE, t!("contacts.more"), act(Do::Menu));
    actions::menu(b.key("record-more"), on_)
}

/// The record beside the list. `None` once it is gone.
pub fn peek(s: &State, r: &RecordId, room: Room) -> Option<El> {
    // In a small window the panel is narrower than it wants to be.
    let wide = DRAWER.min(room.width);
    let t = &s.t;
    let name = s.db.record_name(r)?;
    let open = icon_button(
        t,
        &icons::RIGHT,
        t!("crm_app.open_page"),
        Act::Crm(CrmAct::Open(r.clone())),
    );
    let head = head(t)
        .child(ic(kind_icon(r.kind), 16.0, t.ink3))
        .child(txt(kind_name(r.kind), BODY, t.ink3))
        .children(lock(t, is_private(s, r)))
        .child(gap())
        .child(open.key("record-open"))
        .child(more(s, r))
        .child(icon_button(
            t,
            &icons::X,
            t!("contacts.close_esc"),
            Act::Crm(CrmAct::Close),
        ));
    let body = scroll(&format!("record-peek-{}", r.id))
        .px(24.0)
        .pt(16.0)
        .pb(24.0)
        .children(stages(s, r, wide).map(|e| e.mx(-24.0).mt(-16.0).mb(12.0)))
        .child(facts(s, r))
        .child(links(s, r).mt(20.0))
        .child(timeline(s, r, wide - 48.0).mt(24.0));
    let foot = col()
        .px(16.0)
        .pt(10.0)
        .pb(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(composer(s, wide - 32.0));
    Some(drawer(s, "record", name.into(), [head, body, foot]))
}

// ── The stages of a deal ───────────────────────────────────────────────────

fn mark(s: &State, p: &Pipeline, stage: &DealStage) -> Option<El> {
    let open = p.stages.iter().filter(|x| x.kind == StageKind::Open);
    let at = open.clone().position(|x| x.id == stage.id);
    match at.filter(|at| *at > 0) {
        // Here there is room to say how far it is.
        Some(at) => Some(progress_ring(&s.t, at, open.count())),
        None => glyph(s, &stage_glyph(p, stage.id)),
    }
}
/// One press moves the deal. Where the names do not fit, the stage it is in says its own.
fn stages(s: &State, r: &RecordId, width: f32) -> Option<El> {
    let t = &s.t;
    let d = s.db.deal(&r.id).filter(|_| r.kind == CrmKind::Deal)?;
    let p = s.db.pipeline(&d.pipeline)?;
    let at = p.stages.iter().position(|x| x.id == d.stage)?;
    let now = &p.stages[at];
    let over = now.kind != StageKind::Open;
    let each = (width - 40.0) / p.stages.len() as f32;
    let words = |name: &str| rune::text::measure(name, &[], META_M, None).0;
    let named = p.stages.iter().all(|x| words(&x.name) + 40.0 <= each);
    let part = |(n, x): (usize, &DealStage)| {
        let here = n == at;
        // What lies behind an open deal is done.
        let done = n < at && !over;
        let ink = match here {
            true => t.ink,
            false if done => t.ink2,
            false => t.ink3,
        };
        let mut e = row()
            .key(format!("stage-{n}"))
            .h(30.0)
            .px(8.0)
            .gap(6.0)
            .min_w(0.0)
            .items_center()
            .justify_center()
            .radius(6.0)
            .role("radio")
            .label(x.name.to_string())
            .checked(here);
        e = match here {
            true => e.fill(t.selected).border(1.0, t.accent.mark),
            false => e.hover_fill(t.hover).held(t.pressed),
        };
        e = match named || here {
            true => e.grow(1.0).w(0.0),
            false => e.w(30.0),
        };
        e = e.children(mark(s, p, x));
        e = match named || here {
            true => e.child(cut(x.name.to_string(), META_M, ink)),
            false => e.help(x.name.to_string()),
        };
        focusable(e.on_press(on(act(Do::Stage(x.id)))), t)
    };
    let bar = row()
        .key("record-stages")
        .gap(2.0)
        .role("radiogroup")
        .label(t!("crm_rules.stage"))
        .children(p.stages.iter().enumerate().map(part));
    let lines = [p.is.clone()];
    let days = rules::stage_days(d, s.now());
    let late = rules::stale(d, &lines, s.now());
    let mut say = match now.kind {
        StageKind::Open => vec![tn!("crm_app.days_here", days)],
        _ => {
            let day = d.closed.map(|at| at.with_timezone(&Local).date_naive());
            let day = d.close_on.or(day).map(|day| s.day_words(day));
            day.map(|day| t!("crm_app.closed_on", day = day))
                .into_iter()
                .collect()
        }
    };
    if late {
        say.push(t!("crm_app.stands_still").into());
    }
    if let Some(n) = rules::probability(d, &lines).filter(|_| !over) {
        say.push(t!("crm_app.chance", n = n));
    }
    if let Some(reason) = d.reason.as_deref().filter(|w| over && !w.is_empty()) {
        say.push(reason.into());
    }
    let ink = if late { t.needs.ink } else { t.ink3 };
    let e = col()
        .px(20.0)
        .pt(10.0)
        .pb(8.0)
        .gap(4.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(bar);
    Some(e.child(row().px(2.0).child(cut(say.join(" · "), num(META), ink))))
}

/// A stage that needs something before a deal can come to it.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    let t = &s.t;
    let Sheet::Stage = sheet;
    let Some((m, data)) = s.crm.record.moving.as_ref().zip(s.moving_data()) else {
        return el();
    };
    let all = s.db.pipelines.iter().flat_map(|p| &p.is.stages);
    let stage = all.clone().find(|x| x.id == m.stage);
    let stage = stage.map(|x| x.name.to_string()).unwrap_or_default();
    let title = t!("crm_app.move_to", stage = stage);
    let own = s.record_fields(CrmKind::Deal);
    let need = |name: &String| {
        let f = field::find(CrmKind::Deal, name, &own)?;
        let edit = act(Do::Need(Do::Edit(name.clone()).into()));
        Some(fact(s, &f, &data, s.crm.record.filling(), edit))
    };
    let body = col()
        .child(
            col()
                .px(20.0)
                .pt(18.0)
                .pb(16.0)
                .child(txt(&*title, SECTION, t.ink).role("heading").mb(2.0))
                .child(para(t!("crm_app.stage_needs"), BODY, t.ink3).mb(10.0))
                .children(m.needs.iter().filter_map(need)),
        )
        .child(foot(s).child(button(
            t,
            Kind::Primary,
            None,
            t!("crm_app.move"),
            "cmd ret",
            act(Do::Move),
        )))
        .child(leave(t));
    dialog(s, size, &title, 440.0, body)
}

// ── What is known ──────────────────────────────────────────────────────────

fn facts(s: &State, r: &RecordId) -> El {
    let t = &s.t;
    let data = s.record_data(r).unwrap_or_default();
    let own = s.record_fields(r.kind);
    let x = &s.crm.record;
    let typing = x.typing();
    let [shown, rest] = s.page_fields(r, &own);
    let line = |name: &String| {
        let f = field::find(r.kind, name, &own)?;
        let edit = act(Do::Edit(name.clone()));
        Some(fact(s, &f, &data, typing, edit))
    };
    let mut e = col()
        .child(name(s, r, typing))
        .child(col().mt(10.0).children(shown.iter().filter_map(line)));
    if !rest.is_empty() {
        let words = match x.rest {
            true => t!("crm_app.less").to_string(),
            false => tn!("crm_app.empty_fields", rest.len()),
        };
        let chev = if x.rest { &icons::DOWN } else { &icons::CHEV };
        let more = row()
            .key("record-rest")
            .h(28.0)
            .mt(2.0)
            .mx(-6.0)
            .px(6.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(txt(&*words, META, t.ink3))
            .child(ic(chev, 12.0, t.ink3))
            .role("button")
            .label(words)
            .expanded(x.rest)
            .on_press(on(act(Do::Rest)));
        e = e.child(focusable(more, t));
        if x.rest {
            e = e.children(rest.iter().filter_map(line));
        }
    }
    e.children(origin(&data).map(|say| para(say, META, t.ink3).mt(10.0)))
}
/// Where it comes from, unless somebody typed it in, which the last line of the history says.
fn origin(data: &Value) -> Option<String> {
    let from = data["source"].as_str().filter(|f| !f.is_empty())?;
    let plain = matches!(from, "app" | "web" | "cli" | "agent" | "manual");
    match from {
        "import" | "csv" => Some(t!("crm_app.came_with_import").into()),
        from => (!plain).then(|| t!("crm_app.comes_from", from = from)),
    }
}
/// The name is large, and a press writes in it.
fn name(s: &State, r: &RecordId, typing: Option<&str>) -> El {
    let t = &s.t;
    let label = t!("crm_rules.name");
    if typing == Some("name") {
        return field(
            t,
            input(s, "name", label, QUESTION),
            s.crm.record.text.focused,
        );
    }
    let name = s.db.record_name(r).unwrap_or_default();
    let e = row()
        .key("field-name")
        .mx(-8.0)
        .px(8.0)
        .py(4.0)
        .radius(6.0)
        .hover_fill(t.hover)
        .child(para(name, QUESTION, t.ink).grow(1.0).min_w(0.0))
        .role("button")
        .label(t!("crm_app.change", field = label, value = name));
    focusable(e.on_press(on(act(Do::Edit("name".into())))), t)
}
fn done(s: &mut State, tx: &mut rune::Tx) {
    tx.instant();
    s.run(act(Do::Typed), tx);
    if s.crm.record.typing().is_none() && s.crm.record.filling().is_none() {
        tx.blur();
    }
}
/// The one field that is open at a time.
fn input(s: &State, of: &str, label: &str, style: TextStyle) -> El {
    let of = of.to_owned();
    text_input(&s.crm.record.text, style)
        .key("record-field")
        .label(label)
        // An address without a space stays inside the box.
        .wrap_anywhere()
        .placeholder(t!("contacts.empty"), s.t.ink3)
        .color(s.t.ink)
        .on_edit(|s: &mut State| &mut s.crm.record.text)
        .on_submit(done)
        .on_focus_change(move |s: &mut State, there, _| {
            // The caret may be in the next field already.
            let x = &s.crm.record;
            if !there && x.typing().or(x.filling()) == Some(&*of) {
                s.commit_inspector();
            }
        })
}
/// What a press on the arrow beside a value opens.
fn target(f: &Known, said: &str) -> Option<(&'static Icon, &'static str, String)> {
    let site = |said: &str| match said.contains("://") {
        true => said.to_owned(),
        false => format!("https://{said}"),
    };
    match f.holds() {
        Holds::Mail => Some((
            &icons::MAIL,
            t!("crm_app.write_mail"),
            format!("mailto:{said}"),
        )),
        Holds::Phone => {
            let number: String = said
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '+')
                .collect();
            Some((
                &icons::PHONE,
                t!("crm_app.call_them"),
                format!("tel:{number}"),
            ))
        }
        Holds::Link => Some((&icons::LINK, t!("crm_app.open_link"), site(said))),
        _ if f.name() == "domain" => Some((&icons::LINK, t!("crm_app.open_link"), site(said))),
        _ => None,
    }
}
/// Name and value in one line. A press changes the value where it stands.
fn fact(s: &State, f: &Known, data: &Value, typing: Option<&str>, edit: Act) -> El {
    let t = &s.t;
    let (key, label) = (f.name(), field::name(f));
    let head = |e: El| {
        let name = cut(&*label, META.lh(20.0), t.ink3).w(92.0).min_w(92.0);
        let name = name.help_when_truncated(&*label);
        row().gap(4.0).items_start().child(name.mt(4.0)).child(e)
    };
    if typing == Some(&*key) {
        let long = f.holds() == Holds::Long;
        let box_ = input(s, &key, &label, BODY);
        let box_ = match long {
            true => lines(box_.key("record-long"), 200.0),
            false => box_,
        };
        let e = field(t, box_, s.crm.record.text.focused)
            .min_h(28.0)
            .pl(7.0);
        let e = if long { e.py(5.0) } else { e };
        return head(e.grow(1.0).min_w(0.0)).py(1.0);
    }
    let v = field::value(data, &key);
    let mut said = s.field_said(f, v, data);
    if said.is_empty() && f.holds() == Holds::Yesno {
        said = t!("crm_app.no").into();
    }
    let empty = said.is_empty() || f.holds() == Holds::Yesno && *v != true;
    let mut e = row()
        .key(format!("field-{key}"))
        .grow(1.0)
        .min_w(0.0)
        .min_h(28.0)
        .pl(8.0)
        .pr(2.0)
        .py(4.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed);
    if key == "owner" && !empty {
        let who = s.db.person_called(v);
        e = e.child(badge(s, &who));
    }
    let words = match (empty, &*said) {
        (_, "") => cut(t!("contacts.empty"), BODY, t.ink3),
        (true, no) => cut(no, BODY, t.ink3),
        _ if f.holds() == Holds::Long || !typeable(f) => para(&*said, BODY, t.ink),
        _ => cut(&*said, num(BODY), t.ink).help_when_truncated(&*said),
    };
    e = e.child(words.grow(1.0).min_w(0.0)).label(t!(
        "crm_app.change",
        field = label,
        value = said
    ));
    e = match f.holds() == Holds::Yesno {
        true => e.role("switch").checked(*v == true),
        false => e.role("button"),
    };
    let e = focusable(e.on_press(on(edit)), t);
    let mut line = row()
        .grow(1.0)
        .min_w(0.0)
        .items_center()
        .hover_group()
        .child(e);
    if let Some((icon, name, to)) = target(f, &said).filter(|_| !empty) {
        // Small, so that a whole phone number fits beside it.
        let open = icon_button(t, icon, name, Act::OpenUrl(to)).size(24.0, 24.0);
        line = line.child(open.key(format!("go-{key}")).group_opacity(0.0, 1.0));
    }
    head(line)
}

// ── What happened ──────────────────────────────────────────────────────────

fn past(s: &State, r: &RecordId, width: f32) -> El {
    // Lines stay readable in a very wide window.
    let e = col().w_full().max_w(760.0);
    let pad = col()
        .padding(10.0)
        .radius(10.0)
        .border(1.0, s.t.line)
        .child(composer(s, width.min(760.0) - 22.0));
    let width = width.min(760.0);
    let e = e.child(pad).child(timeline(s, r, width).mt(16.0));
    col().items_center().child(e)
}
fn write_icon(write: Write) -> &'static Icon {
    match write {
        Write::Note => &icons::PEN,
        Write::Call => &icons::PHONE,
        Write::Mail => &icons::MAIL,
        Write::Meeting => &icons::CALENDAR,
        Write::Task => &icons::TASK,
    }
}
fn small(
    s: &State,
    key: &str,
    label: &str,
    edit: &TextEdit,
    of: for<'a> fn(&'a mut State) -> &'a mut TextEdit,
) -> El {
    text_input(edit, BODY)
        .key(key)
        .label(label)
        .placeholder(label, s.t.ink3)
        .color(s.t.ink)
        .on_edit(of)
        .on_submit(save)
}
fn save(s: &mut State, tx: &mut rune::Tx) {
    tx.instant();
    s.run(act(Do::Save), tx);
    if !s.crm.record.writing {
        tx.blur();
    }
}
/// Always there. What a kind needs more shows up once somebody writes.
fn composer(s: &State, width: f32) -> El {
    let t = &s.t;
    let x = &s.crm.record;
    let part = |w: Write| {
        let c = if x.write == w { t.ink } else { t.ink3 };
        let icon = ic(write_icon(w), 14.0, c);
        (
            Some(icon),
            written(w).to_string(),
            x.write == w,
            act(Do::Write(w)),
        )
    };
    let words = Write::ALL.map(|w| rune::text::measure(written(w), &[], MEDIUM, None).0 + 42.0);
    // Where the words do not fit, the icons say it, and the field below says which one it is.
    let kinds = match words.iter().sum::<f32>() <= width {
        true => segment(t, t!("state.kind"), Write::ALL.map(part).into()),
        false => segment_icons(t, t!("state.kind"), Write::ALL.map(part).into()),
    };
    let hint = match x.write {
        Write::Note => t!("contacts.add_a_note"),
        Write::Call | Write::Meeting => t!("contacts.what_was_said"),
        Write::Mail => t!("crm_app.what_it_said"),
        Write::Task => t!("contacts.send_the_offer_on_friday"),
    };
    let note = text_input(&x.note, BODY)
        .key("record-note")
        .label(hint)
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.record.note)
        .on_submit(save)
        .on_focus_change(|s: &mut State, there, _| {
            if there {
                s.crm.record.writing = true;
            }
        });
    // A task is one line, and Enter adds it.
    let task = x.write == Write::Task;
    let note = if task { note } else { lines(note, 200.0) };
    let mut box_ = field(t, note, x.note.focused).py(7.0);
    if !x.writing {
        box_ = box_.children(caps(t, "N", false));
    } else if task {
        box_ = box_.children(caps(t, "ret", false));
    }
    let mut e = col().gap(8.0).child(row().child(kinds));
    if x.write == Write::Mail && x.writing {
        let subject = small(s, "record-title", t!("crm_app.subject"), &x.title, |s| {
            &mut s.crm.record.title
        });
        e = e.child(field(t, subject, x.title.focused));
    }
    e = e.child(box_);
    if !x.writing {
        return e;
    }
    if task {
        return e.children(planned(s, &x.note.text).map(|tag| row().child(tag)));
    }
    let outcomes = x.write.outcomes();
    if !outcomes.is_empty() {
        let chip = |key: &'static str| {
            let on_ = x.outcome == Some(key);
            let e = row()
                .key(format!("outcome-{key}"))
                .h(24.0)
                .px(8.0)
                .items_center()
                .radius(6.0)
                .role("radio")
                .label(outcome(key))
                .checked(on_);
            let e = match on_ {
                true => e.fill(t.selected).border(1.0, t.accent.mark),
                false => e.border(1.0, t.line).hover_fill(t.hover).held(t.pressed),
            };
            let c = if on_ { t.ink } else { t.ink2 };
            let e = e.child(txt(outcome(key), META_M, c));
            focusable(e.on_press(on(act(Do::Outcome(key)))), t)
        };
        let all = outcomes.iter().map(|key| chip(key));
        let all = row().flex_wrap().gap(6.0).children(all);
        e = e.child(all.role("radiogroup").label(t!("crm_app.field_outcome")));
    }
    if x.write == Write::Meeting {
        let with = small(
            s,
            "record-with",
            t!("contacts.who_was_there_2"),
            &x.with,
            |s| &mut s.crm.record.with,
        );
        let with = field(t, with, x.with.focused).min_h(30.0).pl(10.0);
        let with = with.child(ic(&icons::USERS, 14.0, t.ink3));
        e = e.child(with);
    }
    // When it was, and which way it went.
    let when = small(s, "record-when", t!("crm_app.when_now"), &x.when, |s| {
        &mut s.crm.record.when
    });
    let mut when = field(t, when, x.when.focused).min_h(30.0).pl(10.0);
    if !x.when.text.trim().is_empty() {
        let at = read_moment(&x.when.text, s.now(), x.write == Write::Meeting);
        let tag_ = match at {
            Some(at) => tag(t, &s.moment_said(at)),
            None => txt("?", META, t.needs.ink),
        };
        when = when.child(tag_);
    }
    let mut line = row()
        .gap(8.0)
        .items_center()
        .child(when.grow(1.0).min_w(0.0));
    if x.write.both_ways() {
        let (icon, name) = match x.incoming {
            true => (&icons::REPLY, t!("crm_app.incoming")),
            false => (&icons::RIGHT, t!("crm_app.outgoing")),
        };
        let g = ic(icon, 14.0, t.ink2);
        let label = t!("crm_app.direction", way = name);
        let way = prop_chip(s, "record-way".into(), label, g, name, act(Do::Way));
        line = line.child(way);
    }
    e = e.child(line);
    // The next step is part of the same save.
    let then = small(s, "record-then", t!("crm_app.and_then"), &x.then, |s| {
        &mut s.crm.record.then
    });
    let kind = x.then_kind();
    let menu = icon_button(
        t,
        record::task_icon(kind),
        record::task_name(kind),
        act(Do::ThenMenu),
    );
    let mut then = field(t, then, x.then.focused).min_h(30.0).pl(10.0);
    then = then.children(planned(s, &x.then.text));
    then = then.child(menu.key("record-then-kind").size(24.0, 24.0));
    let save = button(
        t,
        Kind::Secondary,
        None,
        t!("phone.save"),
        "cmd ret",
        act(Do::Save),
    );
    let save = save.key("record-save");
    // A sentence and a button do not fit beside each other on a phone.
    if width < 420.0 {
        return e.child(then).child(row().justify_end().child(save));
    }
    let then = then.grow(1.0).min_w(0.0);
    e.child(row().gap(8.0).items_center().child(then).child(save))
}
/// The day and the time that were read out of the line.
fn planned(s: &State, text: &str) -> Option<El> {
    if text.trim().is_empty() {
        return None;
    }
    let (_, day, time) = read_plan(text, s.today());
    let day = day?;
    let mut say = worded(&day.format("%a, %b %-d").to_string()).into_owned();
    if let Some(time) = time {
        say = format!("{say}, {}", time.format("%H:%M"));
    }
    Some(tag(&s.t, &say))
}

fn timeline(s: &State, r: &RecordId, width: f32) -> El {
    let t = &s.t;
    let x = &s.crm.record;
    let name = |tab| match tab {
        Tab::All => t!("crm_app.all"),
        Tab::Notes => t!("contacts.notes"),
        Tab::Mails => t!("crm_app.mails"),
        Tab::Calls => t!("crm_app.calls"),
        Tab::Meetings => t!("crm_app.meetings"),
        Tab::Tasks => t!("crm_app.tasks"),
    };
    let tab = |tab: Tab| {
        let on_ = x.tab == tab;
        let c = if on_ { t.ink } else { t.ink3 };
        let e = row().h(26.0).px(8.0).items_center().radius(6.0);
        let e = match on_ {
            true => e.fill(t.selected),
            false => e.hover_fill(t.hover).held(t.pressed),
        };
        let e = e.child(txt(name(tab), MEDIUM, c)).role("tab").checked(on_);
        focusable(e.label(name(tab)).on_press(on(act(Do::Tab(tab)))), t)
    };
    let tabs = row()
        .key("record-tabs")
        .mx(-8.0)
        .mb(6.0)
        .gap(2.0)
        .scroll_x()
        .role("tablist")
        .children(Tab::ALL.map(tab));
    let e = col().child(tabs);
    if x.tab == Tab::Tasks {
        return e.children(tasks_past(s, r));
    }
    let all = s.timeline(r);
    let (shown, more) = s.past_shown(all.len());
    let today = s.today();
    let mut e = e;
    let mut last = None;
    for n in all.iter().take(shown) {
        let group = when_group(n, today, s.now());
        if last.as_ref() != Some(&group) {
            let top = if last.is_some() { 14.0 } else { 4.0 };
            let line = txt(&*group, META_M, t.ink3).role("heading");
            e = e.child(line.mt(top).mb(2.0));
            last = Some(group);
        }
        e = e.child(entry(s, r, n, width));
    }
    if more {
        let b = ghost(t, t!("crm_app.show_older"), t.ink2, act(Do::Older));
        return e.child(row().ml(-8.0).mt(8.0).child(b.key("record-older")));
    }
    if x.loading() {
        e = e.child(txt(t!("crm_app.looking"), META, t.ink3).mt(8.0));
    } else if x.failed() {
        let b = ghost(t, t!("crm_app.try_again"), t.ink2, act(Do::Older));
        let line = row().mt(8.0).gap(4.0).items_center();
        let line = line.child(txt(t!("crm_app.older_missing"), META, t.ink3));
        e = e.child(line.child(b));
    }
    if all.is_empty() && x.tab != Tab::All {
        return e.child(para(t!("crm_app.none_of_these"), BODY, t.ink3).mt(8.0));
    }
    e.children(began(s, r))
}
/// The heading an entry stands under.
fn when_group(n: &Note, today: NaiveDate, now: chrono::DateTime<chrono::Utc>) -> String {
    if n.pinned {
        return t!("crm_app.pinned_ones").into();
    }
    if record::is_ahead(n.at, now) {
        return t!("crm_app.planned_ones").into();
    }
    let day = n.at.with_timezone(&Local).date_naive();
    match (today - day).num_days() {
        ..=0 => t!("contacts.today").into(),
        1 => t!("contacts.yesterday").into(),
        _ if (day.year(), day.month()) == (today.year(), today.month()) => {
            t!("crm_app.this_month").into()
        }
        _ => {
            let month = zack_i18n::month(day);
            match day.year() == today.year() {
                true => month.to_string(),
                false => format!("{month} {}", day.year()),
            }
        }
    }
}
/// The first thing that happened with everybody: somebody wrote them down.
fn began(s: &State, r: &RecordId) -> Option<El> {
    let t = &s.t;
    let data = s.record_data(r)?;
    let who = s.db.person_called(&data["creator"]);
    let who = Some(s.db.name(&who)).filter(|n| !n.is_empty());
    let at: chrono::DateTime<chrono::Utc> = data["created"].as_str()?.parse().ok()?;
    let say = match who {
        Some(who) => t!("crm_app.added_by", who = who),
        None => t!("crm_app.was_added").into(),
    };
    let line = rail(t, &icons::PLUS)
        .mt(6.0)
        .child(cut(say, BODY, t.ink3).grow(1.0).min_w(0.0).mt(4.0))
        .child(when(s, at));
    Some(line)
}
fn when(s: &State, at: chrono::DateTime<chrono::Utc>) -> El {
    let here = at.with_timezone(&Local);
    let near = (s.today() - here.date_naive()).num_days().abs() < 2;
    let say = match near {
        true => here.format("%H:%M").to_string(),
        false => s.day_words(here.date_naive()),
    };
    txt(say, num(META).lh(20.0), s.t.ink3)
        .mt(4.0)
        .help(s.moment_said(at))
}
fn rail(t: &Tokens, icon: &'static Icon) -> El {
    let mark = row()
        .size(28.0, 28.0)
        .items_center()
        .justify_center()
        .radius(14.0)
        .fill(t.plate)
        .child(ic(icon, 14.0, t.ink2));
    row().gap(10.0).items_start().child(mark)
}
fn note_icon(kind: NoteKind) -> &'static Icon {
    match kind {
        NoteKind::Note => &icons::PEN,
        NoteKind::Call => &icons::PHONE,
        NoteKind::Email => &icons::MAIL,
        NoteKind::Meeting => &icons::CALENDAR,
    }
}
/// How many lines of a text stand there before somebody asks for all of it.
const CLAMP: u32 = 6;

/// A link reads as its name in the sentence and can be opened below it.
fn named(s: &State, text: &str) -> (String, Vec<El>) {
    let (mut out, mut chips) = (text.to_owned(), vec![]);
    for l in wiki_links(text) {
        let mut name = l.clone();
        if s.db.issue(&l).is_some() {
            chips.push(issue_chip(s, &l, true));
        } else if let Some(p) = s.db.page(&l) {
            name.clone_from(&p.name);
            if !s.off(zack_proto::parts::Part::Wiki) {
                chips.push(link(&s.t, &p.name, s.t.ink2, Act::OpenPage(p.id.clone())));
            }
        }
        out = out.replace(&format!("[[{l}]]"), &name);
    }
    (out, chips)
}
fn entry(s: &State, r: &RecordId, n: &Note, width: f32) -> El {
    let t = &s.t;
    let kind = match n.kind {
        NoteKind::Note => t!("contacts.note"),
        NoteKind::Call => t!("crm_app.call"),
        NoteKind::Email => t!("crm_app.mail"),
        NoteKind::Meeting => t!("contacts.meeting"),
    };
    // A call without words has its kind as the title, which stands there already.
    let titled = !n.title.is_empty() && n.title != kind;
    let title = if titled { &*n.title } else { kind };
    let mut top = row()
        .min_h(20.0)
        .gap(8.0)
        .items_center()
        .child(cut(title, MEDIUM, t.ink).min_w(0.0).shrink());
    let said = outcome(&n.outcome);
    if !said.is_empty() {
        top = top.child(tag(t, said));
    }
    let way = match (n.kind, n.direction) {
        (NoteKind::Call | NoteKind::Email, Some(Direction::In)) => t!("crm_app.incoming"),
        _ => "",
    };
    let mut by: Vec<String> = vec![];
    if titled && n.kind != NoteKind::Note {
        by.push(kind.into());
    }
    if !way.is_empty() {
        by.push(way.into());
    }
    let who = s.db.name(&n.who);
    if !who.is_empty() {
        by.push(who.into());
    }
    if let Some(m) = n.minutes.filter(|m| *m > 0) {
        by.push(t!("crm_app.minutes", n = m));
    }
    // On another page it says with whom it was.
    let other = n
        .about
        .iter()
        .filter(|a| *a != r && a.kind == CrmKind::Contact);
    let other = other.filter_map(|a| s.db.record_name(a)).next();
    // A meeting names everybody anyway.
    let single = r.kind != CrmKind::Contact && n.with.is_empty();
    if let Some(other) = other.filter(|_| single) {
        by.push(other.into());
    }
    let id = &n.id;
    let mine = s.db.notes.by_id(id).is_some();
    let mut words = col().child(top);
    words = words.child(cut(by.join(" · "), META, t.ink3));
    if !n.with.is_empty() {
        let with = t!("contacts.with", join = n.with.join(", "));
        words = words.child(para(with, META, t.ink3));
    }
    let x = &s.crm.record;
    if x.fix.as_ref() == Some(id) {
        let input = text_input(&x.words, BODY)
            .key("record-fix")
            .label(t!("contacts.text_of_the_note"))
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.crm.record.words)
            .on_submit(|s: &mut State, tx: &mut rune::Tx| {
                s.commit_inspector();
                tx.blur();
            });
        let input = field(t, lines(input, 280.0), x.words.focused).py(7.0);
        words = words.child(input.mt(4.0).children(caps(t, "cmd ret", false)));
    } else if !n.text.is_empty() {
        let (text, chips) = named(s, &n.text);
        let whole = x.whole.contains(id);
        let room = (width - 28.0 - 10.0 - 76.0).max(120.0);
        let high = rune::text::measure(&text, &[], BODY, Some(room)).1;
        let long = high > BODY.line_height * CLAMP as f32 + 1.0;
        let mut e = para(text, BODY, t.ink).selectable(true).mt(4.0);
        if long && !whole {
            e = e.max_lines(CLAMP as usize);
        }
        words = words.child(e);
        if long {
            let say = match whole {
                true => t!("crm_app.less"),
                false => t!("crm_app.show_all"),
            };
            let b = link(t, say, t.ink3, act(Do::Whole(id.clone())));
            words = words.child(row().mt(2.0).child(b.key(format!("whole-{id}"))));
        }
        if !chips.is_empty() {
            words = words.child(row().flex_wrap().gap(6.0).mt(6.0).children(chips));
        }
    }
    let mut line = rail(t, note_icon(n.kind))
        .key(format!("entry-{id}"))
        .py(6.0)
        .hover_group()
        .child(words.grow(1.0).w(0.0).min_w(0.0).mt(4.0));
    if mine && may_change(s, r, n) {
        let menu = act(Do::More(id.clone()));
        let more = icon_button(t, &icons::MORE, t!("crm_app.entry_menu"), menu)
            .size(28.0, 28.0)
            .group_opacity(0.0, 1.0)
            .key(format!("entry-more-{id}"));
        line = line.child(more);
    }
    line.child(when(s, n.at))
}
/// Whoever wrote it, and whoever keeps the person it is about.
fn may_change(s: &State, r: &RecordId, n: &Note) -> bool {
    let keeps = s.db.contact(&r.id).is_some_and(|c| s.db.keeps(c));
    s.db.is_mine(&n.who) || keeps
}

// ── What belongs to it ─────────────────────────────────────────────────────

fn task_line(s: &State, i: &Issue) -> El {
    let t = &s.t;
    let done = i.st == crate::model::St::Done;
    let ring = row()
        .key(format!("task-ring-{}", i.id))
        .size(24.0, 24.0)
        .items_center()
        .justify_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(issue_ring(t, i))
        .role("checkbox")
        .label(t!("crm_app.finish", name = i.title))
        .checked(done)
        .on_press(on(act(Do::Finish(i.id.clone()))));
    let ink = if done { t.ink3 } else { t.ink };
    let mut e = row()
        .key(format!("task-{}", i.id))
        .grow(1.0)
        .min_w(0.0)
        .h(30.0)
        .px(6.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(cut(&i.title, BODY, ink).grow(1.0).min_w(0.0));
    if let Some(kind) = i.task.filter(|k| *k != TaskKind::Todo) {
        e = e.child(ic(record::task_icon(kind), 14.0, t.ink3));
    }
    if let Some(d) = &i.due {
        e = e.child(due_text(s, d, META));
    }
    let e = e
        .role("button")
        .label(&*i.title)
        .on_press(on(Act::Open(i.id.clone())));
    row()
        .mx(-6.0)
        .items_center()
        .child(focusable(ring, t))
        .child(focusable(e, t))
}
fn tasks_past(s: &State, r: &RecordId) -> Vec<El> {
    let t = &s.t;
    let all = s.db.tasks_of(&r.id);
    if all.is_empty() {
        return vec![para(t!("crm_app.no_tasks"), BODY, t.ink3).mt(8.0)];
    }
    all.into_iter().map(|i| task_line(s, i)).collect()
}
fn section(s: &State, title: &str, count: usize, plus: Option<(String, &str, Act)>) -> El {
    let t = &s.t;
    let mut head = row()
        .h(28.0)
        .gap(6.0)
        .items_center()
        .child(txt(title, BOLD, t.ink).role("heading"));
    if count > 1 {
        head = head.child(txt(count.to_string(), num(BODY), t.ink3));
    }
    head = head.child(gap());
    if let Some((key, name, act)) = plus {
        head = head.child(icon_button(t, &icons::PLUS, name, act).key(key).mr(-6.0));
    }
    col().mb(14.0).child(head)
}
fn links(s: &State, r: &RecordId) -> El {
    let t = &s.t;
    let mut open = s.db.tasks_of(&r.id);
    open.retain(|i| i.st != crate::model::St::Done);
    let add = act(Do::Write(Write::Task));
    let plus = ("link-add-task".into(), t!("crm_app.new_task"), add);
    let tasks = section(s, t!("crm_app.tasks"), open.len(), Some(plus));
    let tasks = tasks.children(open.into_iter().take(8).map(|i| task_line(s, i)));
    let mut e = col().child(tasks);
    let kinds: &[(CrmKind, &str, &str)] = &match r.kind {
        CrmKind::Contact => [
            (
                CrmKind::Company,
                t!("crm_app.companies"),
                t!("crm_app.add_company"),
            ),
            (CrmKind::Deal, t!("crm_app.deals"), t!("crm_app.add_deal")),
        ]
        .to_vec(),
        CrmKind::Deal => [
            (
                CrmKind::Company,
                t!("crm_app.companies"),
                t!("crm_app.add_company"),
            ),
            (
                CrmKind::Contact,
                t!("crm_app.contacts"),
                t!("crm_app.add_contact"),
            ),
        ]
        .to_vec(),
        _ => [
            (
                CrmKind::Contact,
                t!("crm_app.contacts"),
                t!("crm_app.add_contact"),
            ),
            (CrmKind::Deal, t!("crm_app.deals"), t!("crm_app.add_deal")),
            (
                CrmKind::Company,
                t!("crm_app.companies_below"),
                t!("crm_app.add_company"),
            ),
        ]
        .to_vec(),
    };
    for (kind, title, plus) in kinds {
        let all = s.linked(r, *kind);
        let seek = Seek::Of(*kind);
        let key = format!("link-add-{}", RecordId::new(*kind, "").row());
        let head = section(s, title, all.len(), Some((key, plus, act(Do::Seek(seek)))));
        let mut part = head;
        if s.crm.record.seek == Some(seek) {
            part = part.child(picker(s, plus));
        }
        let several = all.len() > 1 && s.has_main(r, *kind);
        for (n, on_) in all.iter().enumerate() {
            part = part.child(linked(s, on_, several && n == 0));
        }
        // The words somebody typed as the company, before companies were records.
        let named = s.db.contact(&r.id).map(|c| &c.company);
        if let Some(named) = named.filter(|c| *kind == CrmKind::Company && !c.is_empty())
            && all.is_empty()
            && s.crm.record.seek != Some(seek)
        {
            let e = row()
                .key("link-named")
                .h(30.0)
                .mx(-6.0)
                .px(6.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .hover_fill(t.hover)
                .held(t.pressed)
                .child(logo(t, named, &icons::COMPANY))
                .child(cut(named, BODY, t.ink).grow(1.0).min_w(0.0))
                .child(txt(t!("crm_app.connect"), META, t.ink3))
                .role("button")
                .label(t!("crm_app.connect_it", name = named));
            part = part.child(focusable(e.on_press(on(act(Do::Seek(seek)))), t));
        }
        e = e.child(part);
    }
    // The company above, chosen from the field on the left.
    if s.crm.record.seek == Some(Seek::Parent) {
        let title = t!("crm_rules.parent");
        e = e.child(section(s, title, 0, None).child(picker(s, title)));
    }
    e
}
/// A record that belongs to this one, with the two things worth knowing about it.
fn linked(s: &State, r: &RecordId, main: bool) -> El {
    let t = &s.t;
    let name = s.db.record_name(r).unwrap_or_default();
    let mut under = String::new();
    let mut mark_ = logo(t, name, kind_icon(r.kind));
    match r.kind {
        CrmKind::Contact => {
            if let Some(c) = s.db.contact(&r.id) {
                under = match c.role.is_empty() {
                    true => c.email.clone(),
                    false => c.role.clone(),
                };
            }
            mark_ = ic(&icons::USER, 16.0, t.ink3);
        }
        CrmKind::Company => {
            let c = s.db.company(&r.id);
            under = c.and_then(|c| c.domain.clone()).unwrap_or_default();
        }
        CrmKind::Deal => {
            if let Some(d) = s.db.deal(&r.id) {
                let p = s.db.pipeline(&d.pipeline);
                let stage = s.db.deal_stage(d);
                if let Some((p, stage)) = p.zip(stage) {
                    mark_ = mark(s, p, stage).unwrap_or(mark_);
                    under = stage.name.to_string();
                }
                // Below the name: the deals of one company often begin with the same words.
                if let Some(cents) = d.cents {
                    under = format!("{} · {under}", field::amount(cents, &d.currency));
                }
            }
        }
        CrmKind::Task => {}
    }
    let mut words = col().grow(1.0).min_w(0.0);
    let mut line = row()
        .gap(6.0)
        .items_center()
        .child(cut(name, MEDIUM, t.ink).min_w(0.0).shrink());
    if main {
        line = line.child(tag(t, t!("crm_app.main_one")));
    }
    words = words.child(line);
    if !under.is_empty() {
        words = words.child(cut(under, num(META), t.ink3));
    }
    let e = row()
        .key(format!("link-{}", r.id))
        .grow(1.0)
        .min_w(0.0)
        .min_h(30.0)
        .px(6.0)
        .py(4.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .held(t.pressed)
        .child(mark_)
        .child(words)
        .role("button")
        .label(name);
    let e = focusable(e.on_press(on(Act::Crm(CrmAct::Open(r.clone())))), t);
    let menu = act(Do::LinkMenu(r.clone()));
    let more = icon_button(t, &icons::MORE, &t!("crm_app.link_menu", name = name), menu)
        .size(24.0, 24.0)
        .group_opacity(0.0, 1.0)
        .key(format!("link-more-{}", r.id));
    row()
        .mx(-6.0)
        .items_center()
        .hover_group()
        .child(e)
        .child(more)
}
/// Typing finds it, or makes it.
fn picker(s: &State, label: &str) -> El {
    let t = &s.t;
    let x = &s.crm.record;
    let input = text_input(&x.find, BODY)
        .key("record-find")
        .label(label)
        .placeholder(t!("crm_app.type_a_name"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| {
            s.crm.record.pick = 0;
            &mut s.crm.record.find
        });
    let hits = s.hits();
    let pick = x.pick.min(hits.len().saturating_sub(1));
    let one = |(n, hit): (usize, Hit)| {
        let (mark_, name, more) = match &hit {
            Hit::Record(r) => {
                let name = s.db.record_name(r).unwrap_or_default().to_string();
                let more = match r.kind {
                    CrmKind::Contact => s.db.contact(&r.id).map(|c| match c.company.is_empty() {
                        true => c.email.clone(),
                        false => c.company.clone(),
                    }),
                    CrmKind::Company => s.db.company(&r.id).and_then(|c| c.domain.clone()),
                    _ => None,
                };
                (
                    ic(kind_icon(r.kind), 14.0, t.ink3),
                    name,
                    more.unwrap_or_default(),
                )
            }
            Hit::New(name) => {
                let say = t!("crm_app.make_new", name = name);
                (ic(&icons::PLUS, 14.0, t.ink3), say, String::new())
            }
        };
        let e = row()
            .key(format!("hit-{n}"))
            .h(30.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(mark_)
            .child(cut(&*name, BODY, t.ink).min_w(0.0).shrink())
            .child(cut(more, META, t.ink3).grow(1.0).min_w(0.0))
            .role("option")
            .label(name)
            .checked(n == pick)
            .preserve_focus_on_press(true)
            .on_press(on(act(Do::Found(n))));
        if n == pick { e.fill(t.selected) } else { e }
    };
    let input = field(t, input, x.find.focused).min_h(30.0).pl(10.0);
    let list = col().role("listbox").label(label);
    let list = list.children(hits.into_iter().enumerate().map(one));
    motion::still(col().gap(4.0).mb(8.0).child(input).child(list))
}
