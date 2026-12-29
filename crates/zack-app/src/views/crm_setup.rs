//! Own fields, pipelines and what holds for all customers of a team, as a page of the settings.
use super::Room;
use super::issues::{TIGHT, lifts};
use super::overlays::{dialog, foot, leave};
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::crm::CrmAct;
use crate::state::crm_setup::{
    self, ActionForm, Do, Part, Sheet, Tab, cents, holds, known_name, own_fields, stage_homes,
    stage_stays, type_name,
};
use crate::state::{Act, State};
use crate::theme::Tokens;
use rune::{El, TextEdit, col, el, row, text_input};
use zack_proto::{
    DealStage, Field, FieldType, FieldValue, StageAction, StageKind,
    crm_fields::{self, Holds, Known},
};

const WIDTH: f32 = 760.0;

fn act(a: Do) -> Act {
    Act::Crm(CrmAct::Setup(a))
}

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let x = &s.crm.setup;
    let narrow = room.width < TIGHT;
    let part = |name: &str, tab| (None, name.to_string(), x.tab == tab, act(Do::Show(tab)));
    let parts = segment(
        t,
        t!("crm_app.customers"),
        vec![
            part(t!("crm_day.fields"), Tab::Fields),
            part(t!("crm_day.pipelines"), Tab::Pipelines),
            part(t!("crm_day.general"), Tab::General),
        ],
    );
    let (outer, inner) = tables("crm-setup");
    let note = (!s.sets_up()).then(|| {
        row()
            .key("setup-note")
            .role("status")
            .px(8.0)
            .pt(12.0)
            .gap(8.0)
            .items_center()
            .child(ic(&icons::LOCK, 14.0, t.ink3))
            .child(
                para(t!("crm_day.only_admins"), META, t.ink3)
                    .grow(1.0)
                    .w(0.0),
            )
    });
    let inner = inner
        .max_w(WIDTH)
        .child(row().px(8.0).child(parts))
        .children(note)
        .child(
            col()
                .key(format!("setup-{:?}", x.tab))
                .children(match x.tab {
                    Tab::Fields => fields(s, narrow),
                    Tab::Pipelines => pipelines(s, narrow),
                    Tab::General => general(s),
                }),
        );
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(super::settings::top(s, room.width))
        .child(outer.child(inner))
}

/// The words above a part of the page, and what can be done with it.
fn part(t: &Tokens, name: &str, more: Vec<El>) -> El {
    let e = table_title(t, name).mt(12.0).child(gap()).children(more);
    e.key(format!("part-{name}"))
}
fn hint(t: &Tokens, text: &str) -> El {
    para(text, META, t.ink3).px(8.0).pb(8.0)
}
fn add(t: &Tokens, key: &str, name: &str, a: Do) -> El {
    button(t, Kind::Secondary, Some(&icons::PLUS), name, "", act(a)).key(key.to_string())
}
/// Six dots: this can be dragged.
fn grip(t: &Tokens) -> El {
    let dots = || {
        col()
            .gap(3.0)
            .children((0..3).map(|_| el().size(2.0, 2.0).radius(1.0).fill(t.ink3)))
    };
    row()
        .w(12.0)
        .gap(3.0)
        .justify_center()
        .child(dots())
        .child(dots())
        .group_opacity(0.35, 1.0)
}
/// A line that opens its dialog and can be dragged to the place of another one.
fn line(s: &State, key: String, name: &str, body: El, open: Do) -> El {
    let t = &s.t;
    let x = &s.crm.setup;
    let edits = s.sets_up();
    let mut e = row()
        .min_h(52.0)
        .px(8.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .hover_group();
    if x.cur == key {
        e = e.fill(t.cursor);
    }
    if !edits {
        return e.child(body.grow(1.0).w(0.0).min_w(0.0)).key(key);
    }
    if x.aim.as_ref() == Some(&key) && s.lift.as_ref().is_some_and(|l| *l != key) {
        e = e.fill(t.selected);
    }
    let (over, on_) = (key.clone(), key.clone());
    let e = e
        .hover_fill(t.hover)
        .child(grip(t))
        .child(body.grow(1.0).w(0.0).min_w(0.0))
        .child(ic(&icons::CHEV, 12.0, t.ink3))
        .role("button")
        .label(name)
        .on_press(on(act(open)))
        .on_payload_hover(move |s: &mut State, h, tx| {
            tx.instant();
            if !h.left() {
                s.crm.setup.aim = Some(over.clone());
            } else if s.crm.setup.aim.as_ref() == Some(&over) {
                s.crm.setup.aim = None;
            }
        })
        .on_payload_drop_as::<State, String>(move |s, from, _, tx| {
            s.pointer = true;
            tx.instant();
            s.run(act(Do::Drop(from.clone(), on_.clone())), tx);
        });
    focusable(lifts(s, e, &key).drag_preview_label(name.to_string()), t).key(key)
}

// ── Fields ─────────────────────────────────────────────────────────────────

fn kind_name(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => t!("crm_app.contacts"),
        CrmKind::Company => t!("crm_app.companies"),
        CrmKind::Deal => t!("crm_app.deals"),
        CrmKind::Task => t!("crm_app.tasks"),
    }
}
/// "Choice: Kiosk, Tablet" for a field.
fn says(f: &Field) -> String {
    let kind = type_name(holds(f.r#type));
    let options: Vec<&str> = f.options.iter().flatten().map(|o| &*o.name).collect();
    let mut text = match options.is_empty() {
        true => kind.to_string(),
        false => format!("{kind}: {}", options.join(", ")),
    };
    if let Some(group) = f.group.as_deref().filter(|g| !g.is_empty()) {
        text = format!("{group} · {text}");
    }
    text
}
fn fields(s: &State, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let x = &s.crm.setup;
    let kinds = [CrmKind::Contact, CrmKind::Company, CrmKind::Deal];
    let kinds = kinds.map(|k| (None, kind_name(k).to_string(), x.of() == k, act(Do::Of(k))));
    let kinds = segment(t, t!("crm_day.fields_of"), kinds.into());
    let new = s
        .sets_up()
        .then(|| add(t, "field-new", t!("crm_day.new_field"), Do::Field(None)));
    let mut out = vec![match narrow {
        true => col()
            .px(8.0)
            .pt(16.0)
            .pb(8.0)
            .gap(10.0)
            .items_start()
            .child(kinds)
            .children(new),
        false => row()
            .px(8.0)
            .pt(16.0)
            .pb(8.0)
            .items_center()
            .child(kinds)
            .child(gap())
            .children(new),
    }];
    let (off, all): (Vec<_>, Vec<_>) = own_fields(s).partition(|f| f.archived);
    if all.is_empty() {
        let text = t!("crm_day.no_fields");
        out.push(row().px(8.0).py(20.0).child(para(text, BODY, t.ink3)));
    }
    for f in &all {
        let mut name = row()
            .gap(8.0)
            .items_center()
            .child(cut(&*f.name, MEDIUM, t.ink));
        if f.required == Some(true) {
            name = name.child(tag(t, t!("crm_day.required")));
        }
        let body = col().child(name).child(cut(says(f), META, t.ink3));
        let open = Do::Field(Some(f.id.clone()));
        out.push(line(s, format!("field-{}", f.id), &f.name, body, open));
    }
    if !off.is_empty() {
        out.push(part(t, t!("crm_day.switched_off"), vec![]));
        out.push(hint(t, t!("crm_day.switched_off_means")));
        out.extend(off.into_iter().map(|f| {
            let back = s.sets_up().then(|| {
                let back = act(Do::OffField(f.id.clone(), false));
                let label = t!("crm_day.switch_on_named", name = f.name);
                micro(t, t!("crm_day.switch_on"), label, back)
            });
            quiet(t, &f.name, says(f), back).key(format!("off-{}", f.id))
        }));
    }
    let of = crm_fields::all(x.of(), &[]);
    let own = of
        .iter()
        .filter(|f| matches!(f, Known::Builtin(_)) && f.edits());
    let own: Vec<&Known> = own.collect();
    let chev = if x.builtin {
        &icons::DOWN
    } else {
        &icons::CHEV
    };
    let name = tn!("crm_day.builtin", own.len());
    let fold = row()
        .key("setup-builtin")
        .mt(16.0)
        .min_h(36.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(ic(chev, 12.0, t.ink3))
        .child(cut(&*name, META, t.ink3))
        .role("button")
        .label(name)
        .expanded(x.builtin)
        .on_press(on(act(Do::Builtin)));
    out.push(focusable(fold, t));
    if x.builtin {
        let all = own.into_iter();
        out.extend(all.map(|f| quiet(t, &known_name(f), type_name(f.holds()).into(), None)));
    }
    out
}
/// A line that only says something, and what can be done at its end.
fn quiet(t: &Tokens, name: &str, text: String, end: Option<El>) -> El {
    row()
        .min_h(40.0)
        .px(8.0)
        .gap(12.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(cut(name, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(cut(text, META, t.ink3).max_w(260.0))
        .children(end)
}

// ── Pipelines ──────────────────────────────────────────────────────────────

fn stage_icon(t: &Tokens, kind: StageKind) -> El {
    let e = match kind {
        StageKind::Open => ring(t, St::Todo),
        StageKind::Won => ring(t, St::Done),
        StageKind::Lost => ic(&icons::X, 14.0, t.ink3),
    };
    row().w(16.0).justify_center().child(e)
}
fn stage_kind(kind: StageKind) -> &'static str {
    match kind {
        StageKind::Open => t!("crm_rules.state_open"),
        StageKind::Won => t!("crm_rules.state_won"),
        StageKind::Lost => t!("crm_rules.state_lost"),
    }
}
/// The name of a field that a stage asks for.
fn need_name(all: &[(String, String, Holds)], name: &str) -> String {
    let one = all.iter().find(|f| f.0 == name);
    one.map_or_else(|| name.to_string(), |f| f.1.clone())
}
/// What a stage does when a deal comes to it, in a few words.
fn does(s: &State, all: &[(String, String, Holds)], action: &StageAction) -> String {
    match action {
        StageAction::Task { title, days: 0, .. } => t!("crm_day.does_task_now", title = &**title),
        StageAction::Task { title, days, .. } => {
            tn!("crm_day.does_task", *days as usize, title = &**title)
        }
        StageAction::Tell { who } => {
            let who = s.db.person_of(Some(*who));
            t!("crm_day.does_tell", name = s.db.name(&who))
        }
        StageAction::Set { field, .. } => {
            t!("crm_day.does_set", name = need_name(all, field))
        }
    }
}
fn stage(s: &State, all: &[(String, String, Holds)], x: &DealStage) -> El {
    let t = &s.t;
    let mut says = vec![];
    if x.kind == StageKind::Open {
        says.push(format!("{} %", x.probability));
    }
    if let Some(days) = x.stale_days {
        says.push(tn!("crm_day.stands_still_after", days as usize));
    }
    let needs: Vec<_> = x
        .needs
        .iter()
        .flatten()
        .map(|n| need_name(all, n))
        .collect();
    if !needs.is_empty() {
        says.push(t!("crm_day.needs", names = needs.join(", ")));
    }
    says.extend(x.on_enter.iter().flatten().map(|a| does(s, all, a)));
    // Two teams name them differently, so the kind is said unless the name says it.
    if says.is_empty() && *x.name != *stage_kind(x.kind) {
        says.push(stage_kind(x.kind).to_string());
    }
    let says = (!says.is_empty()).then(|| para(says.join(" · "), META, t.ink3).max_lines(2));
    let count = s.db.deals.iter().filter(|d| d.stage == x.id).count();
    let body = row()
        .gap(10.0)
        .items_center()
        .child(stage_icon(t, x.kind))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(cut(&*x.name, MEDIUM, t.ink))
                .children(says),
        )
        .child(txt(tn!("crm_day.deals", count), num(META), t.ink3));
    line(
        s,
        format!("stage-{}", x.id),
        &x.name,
        body,
        Do::Stage(Some(x.id)),
    )
}
fn pipelines(s: &State, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let edits = s.sets_up();
    let now = s.setup_pipeline();
    let on_ = |p: &Rec<Pipeline>| now.is_some_and(|n| n.id == p.id);
    let all: Vec<_> = s.db.open_pipelines().collect();
    let parts = all.iter().map(|p| {
        let id = p.id.clone();
        (None, p.name.clone(), on_(p), act(Do::Pipeline(id)))
    });
    let new = || {
        add(
            t,
            "pipeline-new",
            t!("crm_day.new_pipeline"),
            Do::NewPipeline,
        )
    };
    let mut new = edits.then(new);
    let mut out = vec![];
    // With a single one there is nothing to choose, and its name stands below.
    if all.len() > 1 {
        let parts = segments(t, t!("crm_day.pipelines"), parts.collect());
        let (head, new) = match narrow {
            true => (col().items_start(), new.take()),
            false => (row().items_center().justify_between(), new.take()),
        };
        let head = head.px(8.0).pt(16.0).gap(10.0);
        out.push(head.child(parts.shrink().min_w(0.0)).children(new));
    }
    let Some(p) = now else {
        let text = t!("crm_day.no_pipelines");
        out.push(row().px(8.0).py(20.0).child(para(text, BODY, t.ink3)));
        out.extend(new.map(|b| row().px(8.0).child(b)));
        return out;
    };
    if edits {
        let edit = &s.crm.setup.name;
        let input = text_input(edit, MEDIUM)
            .key("pipeline-name")
            .label(t!("crm_day.pipeline_name"))
            .placeholder(t!("crm_day.pipeline_name"), t.ink3)
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.crm.setup.name)
            .on_submit(save);
        let more = icon_button(t, &icons::MORE, t!("contacts.more"), act(Do::PipelineMenu));
        let name = row()
            .gap(8.0)
            .items_center()
            .child(field(t, input, edit.focused).grow(1.0).w(0.0).max_w(360.0))
            .child(more.key("pipeline-more"));
        let line = match narrow {
            true => col()
                .items_stretch()
                .child(name)
                .children(new.map(|b| row().child(b))),
            false => row()
                .items_center()
                .child(name.grow(1.0).w(0.0))
                .children(new),
        };
        out.push(line.px(8.0).pt(16.0).pb(4.0).gap(10.0));
    } else {
        out.push(part(t, &p.name, vec![]));
    }
    let needs = s.stage_needs();
    out.push(part(
        t,
        t!("crm_day.stages"),
        edits
            .then(|| add(t, "stage-new", t!("crm_day.new_stage"), Do::Stage(None)))
            .into_iter()
            .collect(),
    ));
    out.extend(p.stages.iter().map(|x| stage(s, &needs, x)));
    out.push(part(t, t!("crm_day.goals"), vec![]));
    out.push(hint(t, t!("crm_day.goals_mean")));
    out.extend(
        s.crm
            .setup
            .goals
            .iter()
            .filter_map(|(id, edit)| goal(s, *id, edit)),
    );
    let away: Vec<_> = s.db.pipelines.iter().filter(|p| p.archived).collect();
    if !away.is_empty() {
        out.push(part(t, t!("crm_day.away"), vec![]));
        out.extend(away.into_iter().map(|p| {
            let back = edits.then(|| {
                let back = act(Do::OffPipeline(p.id.clone(), false));
                let label = t!("crm_day.take_back_named", name = p.name);
                micro(t, t!("crm_day.take_back"), label, back)
            });
            let count = tn!("crm_day.stage_count", p.stages.len());
            quiet(t, &p.name, count, back).key(format!("away-{}", p.id))
        }));
    }
    out
}
/// Enter in a field of the page saves it. So does leaving it.
fn save(s: &mut State, tx: &mut rune::Tx) {
    tx.instant();
    s.commit_inspector();
}
fn goal(s: &State, id: Id, edit: &TextEdit) -> Option<El> {
    let t = &s.t;
    let who = s.db.person_of(Some(id));
    let name = s.db.name(&who).to_string();
    let currency = s.db.currency().to_string();
    let edits = s.sets_up();
    if !edits && edit.text.is_empty() {
        return None;
    }
    let end = if edits {
        let input = text_input(edit, num(BODY))
            .key(format!("goal-{id}"))
            .label(t!("crm_day.goal_of", name = name))
            .placeholder("–", t.ink3)
            .color(t.ink)
            .on_edit(move |s: &mut State| s.crm.setup.goal(id))
            .on_submit(save);
        field(t, input, edit.focused)
            .min_h(30.0)
            .w(168.0)
            .child(txt(currency, META, t.ink3))
    } else {
        let amount = cents(&edit.text).unwrap_or_default();
        txt(
            super::crm_report::whole(amount, &currency),
            num(BODY),
            t.ink2,
        )
    };
    let e = row()
        .min_h(44.0)
        .px(8.0)
        .gap(10.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(badge(s, &who))
        .child(cut(name, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
        .child(end);
    Some(e)
}

// ── For everything ─────────────────────────────────────────────────────────

fn general(s: &State) -> Vec<El> {
    let t = &s.t;
    let edits = s.sets_up();
    let words = |name: &str, text: &str| {
        col()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .child(para(name, MEDIUM, t.ink))
            .child(para(text, META, t.ink3))
    };
    let line = || {
        row()
            .min_h(52.0)
            .px(8.0)
            .py(8.0)
            .gap(16.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
    };
    let currency = s.db.currency().to_string();
    let currency = match edits {
        true => chooser(
            t,
            "setup-currency",
            t!("crm_rules.currency"),
            &currency,
            Do::CurrencyMenu,
        ),
        false => txt(currency, BODY, t.ink2),
    };
    let on_ = crm_setup::by_mail(s);
    let name = t!("crm_day.by_mail");
    let by_mail = line()
        .key("set-by-mail")
        .child(words(name, t!("crm_day.by_mail_means")))
        .child(checkbox(t, on_))
        .role("switch")
        .label(name)
        .checked(on_);
    vec![
        line()
            .mt(12.0)
            .child(words(
                t!("crm_rules.currency"),
                t!("crm_day.currency_means"),
            ))
            .child(currency),
        match edits {
            true => focusable(
                by_mail
                    .hover_fill(t.hover)
                    .held(t.pressed)
                    .on_press(on(act(Do::ByMail))),
                t,
            ),
            false => by_mail.opacity(0.6),
        },
    ]
}

// ── Dialogs ────────────────────────────────────────────────────────────────

/// A button that opens a menu and says what is chosen.
fn chooser(t: &Tokens, key: &str, name: &str, text: &str, a: Do) -> El {
    let e = row()
        .key(key.to_string())
        .h(30.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.control)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .max_w_full()
        .child(cut(text, BODY, t.ink))
        .child(ic(&icons::DOWN, 12.0, t.ink3))
        .role("button")
        .label(format!("{name}: {text}"))
        .on_press(on(act(a)));
    focusable(e, t)
}
/// A name above what belongs to it.
fn labeled(t: &Tokens, name: &str, body: El) -> El {
    col()
        .gap(5.0)
        .items_stretch()
        .child(txt(name, META_M, t.ink2))
        .child(body)
}
fn tickable(t: &Tokens, key: &str, name: &str, text: &str, on_: bool, a: Do) -> El {
    let e = row()
        .key(key.to_string())
        .mx(-8.0)
        .px(8.0)
        .py(6.0)
        .gap(10.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(checkbox(t, on_))
        .child(
            col()
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .child(para(name, BODY, t.ink))
                .child(para(text, META, t.ink3)),
        )
        .role("checkbox")
        .label(name)
        .checked(on_)
        .on_press(on(act(a)));
    focusable(e, t)
}
/// A dialog with a title, a form that scrolls, and its buttons.
fn form(
    s: &State,
    size: (f32, f32),
    title: &str,
    wrong: Option<&str>,
    body: El,
    start: Option<El>,
    end: El,
) -> El {
    let t = &s.t;
    let head = row()
        .pl(20.0)
        .pr(52.0)
        .pt(16.0)
        .pb(10.0)
        .child(cut(title, SECTION, t.ink).role("heading"));
    let wrong = wrong.map(|why| {
        row()
            .key("setup-wrong")
            .role("alert")
            .px(20.0)
            .py(8.0)
            .gap(8.0)
            .items_center()
            .child(ic(&icons::WARN, 14.0, t.needs.glyph))
            .child(para(why, META, t.ink).grow(1.0).w(0.0).min_w(0.0))
    });
    let foot = foot(s).children(start).child(gap()).child(end);
    let body = body.px(20.0).pt(4.0).pb(16.0).gap(16.0);
    let all = col()
        .min_h(0.0)
        .child(head)
        .child(
            pane("setup-form")
                .shrink()
                .child(body.key(title.to_string())),
        )
        .children(wrong)
        .child(foot)
        .child(leave(t));
    dialog(s, size, title, 500.0, all)
}
fn done(t: &Tokens, name: &str, a: Do) -> El {
    button(t, Kind::Primary, None, name, "ret", act(a)).key("setup-save")
}

/// A dialog of this screen.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Field => field_form(s, size),
        Sheet::Stage => stage_form(s, size),
        Sheet::Deals => move_deals(s, size),
    }
}
fn field_form(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let f = &s.crm.setup.field;
    let enter = || on(act(Do::SaveField));
    let name = text_input(&f.name, BODY)
        .key("field-name")
        .label(t!("contacts.name_2"))
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.setup.field.name)
        .on_submit(enter());
    let kind = f.kind.unwrap_or(FieldType::Text);
    let types = chooser(
        t,
        "field-type",
        t!("crm_day.type"),
        type_name(holds(kind)),
        Do::TypeMenu,
    );
    let mut types = col().gap(5.0).items_start().child(types);
    if f.used {
        types = types.child(para(t!("crm_day.type_is_used"), META, t.ink3));
    }
    let mut body = col()
        .child(labeled(
            t,
            t!("contacts.name_2"),
            field(t, name, f.name.focused),
        ))
        .child(labeled(t, t!("crm_day.type"), types));
    if matches!(kind, FieldType::Choice | FieldType::Choices) {
        let last = f.options.len().saturating_sub(1);
        let options = f.options.iter().enumerate().map(|(n, (_, edit))| {
            let input = text_input(edit, BODY)
                .key(format!("option-{n}"))
                .label(t!("crm_day.option_n", n = n + 1))
                .placeholder(t!("crm_day.option_n", n = n + 1), t.ink3)
                .color(t.ink)
                .on_edit(move |s: &mut State| s.crm.setup.option(n))
                // The next one, as when a list is typed.
                .on_submit(move |s: &mut State, tx| {
                    tx.instant();
                    match n == last {
                        true => s.run(act(Do::AddOption), tx),
                        false => tx.focus(format!("option-{}", n + 1), false),
                    }
                });
            let up = icon_button(
                t,
                &icons::DOWN,
                t!("crm_day.option_up"),
                act(Do::MoveOption(n, -1)),
            );
            let gone = icon_button(
                t,
                &icons::X,
                t!("crm_day.option_gone"),
                act(Do::DropOption(n)),
            );
            let up = match n {
                0 => el().w(28.0),
                _ => up.rotate(std::f32::consts::PI),
            };
            row()
                .gap(4.0)
                .items_center()
                .child(field(t, input, edit.focused).min_h(32.0).grow(1.0).w(0.0))
                .child(up)
                .child(gone)
        });
        let more = ghost(t, t!("crm_day.add_option"), t.ink2, act(Do::AddOption));
        let options = col()
            .gap(6.0)
            .children(options)
            .child(row().child(more.key("option-new")));
        body = body.child(labeled(t, t!("crm_day.options"), options));
    }
    let group = text_input(&f.group, BODY)
        .key("field-group")
        .label(t!("crm_day.group"))
        .placeholder(t!("crm_day.group_example"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.setup.field.group)
        .on_submit(enter());
    let group = col()
        .gap(5.0)
        .child(field(t, group, f.group.focused))
        .child(para(t!("crm_day.group_means"), META, t.ink3));
    body = body
        .child(labeled(t, t!("crm_day.group"), group))
        .child(tickable(
            t,
            "field-required",
            t!("crm_day.required"),
            t!("crm_day.required_means"),
            f.required,
            Do::Required,
        ));
    let start = (!f.new).then(|| {
        let off = act(Do::OffField(f.id.clone(), !f.off));
        let name = match f.off {
            true => t!("crm_day.switch_on"),
            false => t!("crm_day.switch_off"),
        };
        button(t, Kind::Quiet, None, name, "", off).key("field-off")
    });
    let title = match (f.new, f.of) {
        (false, _) => t!("crm_day.field"),
        (_, Some(CrmKind::Company)) => t!("crm_day.new_field_company"),
        (_, Some(CrmKind::Deal)) => t!("crm_day.new_field_deal"),
        _ => t!("crm_day.new_field_contact"),
    };
    let save = match f.new {
        true => t!("crm_day.add_field"),
        false => t!("phone.save"),
    };
    let end = done(t, save, Do::SaveField);
    form(s, size, title, f.wrong.as_deref(), body, start, end)
}

fn small(t: &Tokens, input: El, focused: bool, after: &str) -> El {
    let e = field(t, input, focused).min_h(32.0).w(120.0);
    e.child(txt(after, META, t.ink3))
}
fn stage_form(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let f = &s.crm.setup.stage;
    let kind = f.kind.unwrap_or(StageKind::Open);
    let enter = || on(act(Do::SaveStage));
    let name = text_input(&f.name, BODY)
        .key("stage-name")
        .label(t!("contacts.name_2"))
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.setup.stage.name)
        .on_submit(enter());
    let mut body = col().child(labeled(
        t,
        t!("contacts.name_2"),
        field(t, name, f.name.focused),
    ));
    // There is one stage for what is won. A stage with deals keeps what it means.
    let fixed = match (kind, f.deals) {
        (StageKind::Won, _) => Some(t!("crm_day.won_means").to_string()),
        (StageKind::Open, n) if n > 0 => Some(tn!("crm_day.open_with_deals", n)),
        (StageKind::Lost, n) if n > 0 => Some(tn!("crm_day.lost_with_deals", n)),
        _ => stage_stays(s).map(|_| stage_kind(kind).to_string()),
    };
    let means = match fixed {
        Some(text) => row()
            .gap(8.0)
            .items_center()
            .child(stage_icon(t, kind))
            .child(para(text, BODY, t.ink2).grow(1.0).w(0.0)),
        None => {
            let one = |k| (None, stage_kind(k).to_string(), kind == k, act(Do::Kind(k)));
            let parts = vec![one(StageKind::Open), one(StageKind::Lost)];
            row().child(segment(t, t!("crm_day.means"), parts))
        }
    };
    body = body.child(labeled(t, t!("crm_day.means"), means));
    if kind == StageKind::Open {
        let percent = text_input(&f.percent, num(BODY))
            .key("stage-percent")
            .label(t!("crm_day.chance"))
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.crm.setup.stage.percent)
            .on_submit(enter());
        let days = text_input(&f.days, num(BODY))
            .key("stage-days")
            .label(t!("crm_day.stale"))
            .placeholder("–", t.ink3)
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.crm.setup.stage.days)
            .on_submit(enter());
        let chance = small(t, percent, f.percent.focused, "%");
        let stale = small(t, days, f.days.focused, t!("crm_day.days_unit"));
        body = body.child(
            row()
                .flex_wrap()
                .gap(24.0)
                .items_start()
                .child(labeled(t, t!("crm_day.chance"), chance))
                .child(labeled(t, t!("crm_day.stale"), stale)),
        );
    }
    let all = s.stage_needs();
    let needs: Vec<_> = f.needs.iter().map(|n| need_name(&all, n)).collect();
    let needs = match needs.is_empty() {
        true => t!("crm_day.nothing_needed").to_string(),
        false => needs.join(", "),
    };
    let needs = chooser(t, "stage-need", t!("crm_day.needed"), &needs, Do::NeedMenu);
    let needs = col().gap(5.0).items_start().child(needs).child(para(
        t!("crm_day.needed_means"),
        META,
        t.ink3,
    ));
    body = body.child(labeled(t, t!("crm_day.needed"), needs));

    let actions = f.actions.iter().enumerate().map(|(n, a)| action(s, n, a));
    let more = ghost(t, t!("crm_day.add_action"), t.ink2, act(Do::ActionMenu));
    let actions = col()
        .gap(8.0)
        .children(actions)
        .child(row().child(more.key("stage-action")));
    body = body.child(labeled(t, t!("crm_day.on_enter"), actions));
    let start = (!f.new && kind != StageKind::Won).then(|| {
        let name = t!("crm_day.remove_stage");
        button(t, Kind::Quiet, None, name, "", act(Do::DropStage)).key("stage-drop")
    });
    let title = match f.new {
        true => t!("crm_day.new_stage"),
        false => t!("crm_day.stage"),
    };
    let save = match f.new {
        true => t!("crm_day.add_stage"),
        false => t!("phone.save"),
    };
    let end = done(t, save, Do::SaveStage);
    form(s, size, title, f.wrong.as_deref(), body, start, end)
}
/// One thing that happens when a deal comes to a stage, as a sentence with its parts to choose.
fn action(s: &State, n: usize, a: &ActionForm) -> El {
    let t = &s.t;
    let name = |id: &Option<Id>| id.map(|id| s.db.name(&s.db.person_of(Some(id))).to_string());
    let part = |part: Part, name: &str, text: &str| {
        chooser(
            t,
            &format!("part-{n}-{part:?}"),
            name,
            text,
            Do::PartMenu(n, part),
        )
    };
    let typed = |edit: &TextEdit, hint: &str| {
        let input = text_input(edit, BODY)
            .key(format!("action-{n}"))
            .label(hint)
            .placeholder(hint, t.ink3)
            .color(t.ink)
            .on_edit(move |s: &mut State| s.crm.setup.action(n, false))
            .on_submit(on(act(Do::SaveStage)));
        field(t, input, edit.focused).min_h(32.0)
    };
    let (title, body) = match a {
        ActionForm::Task {
            title,
            days,
            to,
            task,
        } => {
            let input = text_input(days, num(BODY))
                .key(format!("action-days-{n}"))
                .label(t!("crm_day.due_after"))
                .color(t.ink)
                .on_edit(move |s: &mut State| s.crm.setup.action(n, true))
                .on_submit(on(act(Do::SaveStage)));
            let who = name(to).unwrap_or_else(|| t!("crm_day.owner_of_deal").into());
            let kind = crate::state::crm_tasks::kind_name(*task);
            let more = row()
                .flex_wrap()
                .gap(8.0)
                .items_center()
                .child(part(Part::Kind, t!("crm_day.type"), kind))
                .child(small(t, input, days.focused, t!("crm_day.days_after")).w(132.0))
                .child(part(Part::Who, t!("crm_day.person"), &who));
            let body = col().gap(8.0).child(typed(title, t!("crm_day.task_title")));
            (t!("crm_day.do_task"), body.child(more))
        }
        ActionForm::Tell(who) => {
            let who = name(who).unwrap_or_else(|| t!("crm_day.choose_who").into());
            let who = part(Part::Who, t!("crm_day.person"), &who);
            (t!("crm_day.do_tell"), row().child(who))
        }
        ActionForm::Set { field, value, text } => {
            let all = s.stage_sets();
            let one = all.iter().find(|f| f.0 == *field);
            let name = one.map_or(t!("crm_day.choose_a_field"), |f| &*f.1);
            let mut body = col().gap(8.0).items_stretch().child(row().child(part(
                Part::Field,
                t!("crm_day.field"),
                name,
            )));
            if let Some((name, _, holds)) = one {
                let to = t!("crm_day.set_to");
                body = body.child(match holds {
                    Holds::Yesno | Holds::Choice | Holds::One(_) => {
                        let is = |c: &(FieldValue, String)| value.as_ref() == Some(&c.0);
                        let words = s.field_choices(name).into_iter().find(is);
                        let words = words.map_or(t!("files.pick").into(), |c| c.1);
                        row().child(part(Part::Value, to, &words))
                    }
                    _ => typed(text, to),
                });
            }
            (t!("crm_day.do_set"), body)
        }
    };
    let gone = icon_button(
        t,
        &icons::X,
        t!("crm_day.action_gone"),
        act(Do::DropAction(n)),
    );
    let head = row()
        .items_center()
        .child(txt(title, MEDIUM, t.ink))
        .child(gap())
        .child(gone);
    col()
        .key(format!("stage-does-{n}"))
        .pl(12.0)
        .pr(8.0)
        .pt(4.0)
        .pb(12.0)
        .gap(4.0)
        .radius(8.0)
        .border(1.0, t.line2)
        .child(head)
        .child(body.pr(4.0))
}

/// A stage that has deals asks where they go.
fn move_deals(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let f = &s.crm.setup.stage;
    let name = f.name.text.trim();
    let homes = stage_homes(s).into_iter().map(|(id, name)| {
        let on_ = f.to == Some(id);
        let e = row()
            .key(format!("home-{id}"))
            .h(36.0)
            .px(10.0)
            .gap(10.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(stage_icon(t, f.kind.unwrap_or(StageKind::Open)))
            .child(cut(&*name, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
            .children(on_.then(|| tick(t)))
            .role("radio")
            .checked(on_)
            .label(name)
            .on_press(on(act(Do::To(id))));
        focusable(if on_ { e.fill(t.selected) } else { e }, t)
    });
    let body = col()
        .child(para(
            tn!("crm_day.where_to", f.deals, name = name),
            BODY,
            t.ink2,
        ))
        .child(col().mx(-10.0).gap(2.0).role("radiogroup").children(homes));
    let end = done(t, t!("crm_day.move_and_remove"), Do::MoveDeals);
    form(s, size, t!("crm_day.remove_stage"), None, body, None, end)
}
