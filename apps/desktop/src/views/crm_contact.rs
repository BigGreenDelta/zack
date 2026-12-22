//! The open contact and the form for a new one, as on the web
//! (`apps/web/src/crm/ContactSheet.tsx`): the contact's fields, each stored when you leave it,
//! an entry for what happened and what comes next, and the history below.

use super::crm::*;
use super::*;
use crate::api::crm::*;
use crate::i18n::messages;
use rune::{ScrollSpec, edit_access};

const WIDTH: f32 = 520.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    New,
    Open,
}

fn form(state: &mut State, side: Side) -> Option<&mut Form> {
    let crm = &mut state.projects.crm;
    match side {
        Side::New => crm.create.as_mut(),
        Side::Open => crm.open.as_mut()?.form.as_mut(),
    }
}

fn text(state: &mut State, side: Side, field: Field) -> &mut TextEdit {
    if form(state, side).is_none() {
        return &mut state.projects.crm.spare;
    }
    match form(state, side) {
        Some(form) => &mut form.texts[field as usize],
        None => unreachable!(),
    }
}

fn titled(caption: &str, field: El, note: Option<(&str, bool)>, aside: Option<El>) -> El {
    col().grow(1.0).w(0.0).min_w(0.0).gap(4.0)
        .child(row().w_full().gap(10.0).child(label(caption, EYEBROW, text_2()).grow(1.0)).children(aside))
        .child(field)
        .children(note.map(|(note, bad)| label(note, EYEBROW, if bad { glut_ink() } else { text_2() }).wrap().role("status")))
}

/// A small link at the end of a field's caption.
fn aside(key: &str, text: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row().key(key).role("button").label(caption).focusable(true).press_on_return()
        .radius(4.0).hover_fill(fill_2()).focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(press)
        .child(label(text, EYEBROW, text_1()))
}

fn text_field(form: &Form, side: Side, field: Field, aside: Option<El>, off: bool) -> El {
    let value = &form.texts[field as usize];
    let key = format!("crm-field-{}", field.key());
    let problem = form.problem(field);
    let mut input = if field == Field::Notes {
        super::compose_fields::multiline(value, &key, field.label(), 84.0).placeholder(field.hint(), text_3())
    } else {
        input(value, &key, field.label(), field.hint()).h(40.0).py(9.0).px(12.0)
    };
    input = input
        .max_len(field.max())
        .disabled(off)
        .invalid(problem.is_some())
        .on_edit(edit_access(move |s: &mut State| text(s, side, field)));
    input = match side {
        Side::New if field != Field::Notes => input.on_submit(State::crm_create),
        Side::New => input,
        Side::Open => {
            if field != Field::Notes {
                input = input.on_submit(|_: &mut State, tx| tx.blur());
            }
            input
                .on_focus_change(|s: &mut State, focused, _| if !focused { s.crm_field_left() })
                .on_input_key(move |s: &mut State, event, _| {
                    event.key == rune::Key::Escape && self::form(s, side).is_some_and(|form| form.reset(field))
                })
        }
    };
    titled(field.label(), input, problem.map(|problem| (problem, true)), aside)
}

fn day_field(day: &Day, slot: DaySlot, off: bool) -> El {
    let caption = messages::desktop_crm_when();
    let key = if slot == DaySlot::Due { "crm-log-due" } else { "crm-field-when" };
    let note = day.note();
    let field = input(&day.edit, key, caption, messages::desktop_crm_when_placeholder())
        .h(40.0).py(9.0).px(12.0)
        .max_len(crate::plan::DATE_WORDS)
        .disabled(off)
        .invalid(note.as_ref().is_some_and(|(_, bad)| *bad))
        .on_edit(edit_access(move |s: &mut State| s.projects.crm.day_edit(slot)))
        .on_input_change(move |s: &mut State, tx| s.crm_day_typed(slot, tx))
        .on_submit(move |s: &mut State, tx| match slot {
            DaySlot::New => s.crm_create(tx),
            DaySlot::Step => tx.blur(),
            DaySlot::Due => s.crm_log(tx),
        })
        .on_focus_change(|s: &mut State, focused, _| if !focused { s.crm_field_left() });
    titled(caption, field, note.as_ref().map(|(note, bad)| (note.as_str(), *bad)), None).grow(0.0).w(144.0).min_w(144.0)
}

fn pair(left: El, right: El) -> El {
    row().w_full().gap(12.0).items_start().child(left).child(right)
}

pub fn overlays(state: &State, look: Look, insets: rune::ChromeInsets, width: f32) -> Vec<El> {
    let crm = &state.projects.crm;
    let mut out = Vec::new();
    if let Some(open) = &crm.open {
        out.push(sheet(state, open, look, insets, width));
    }
    if let Some(form) = &crm.create {
        out.push(new_contact(state, form, look));
    }
    out
}

fn new_contact(state: &State, form: &Form, look: Look) -> El {
    let field = |field| text_field(form, Side::New, field, None, false);
    let stage = col().grow(1.0).w(0.0).min_w(0.0).gap(4.0)
        .child(label(messages::desktop_crm_stage(), EYEBROW, text_2()))
        .child(row().h(40.0).center_y().child(stage_button("crm-new-stage", form.stage, messages::desktop_crm_stage(), Pick::NewStage, false)));
    let body = col().w_full().gap(12.0)
        .child(row().w_full().child(field(Field::Name)))
        .child(pair(field(Field::Company), field(Field::Role)))
        .child(pair(field(Field::Email), field(Field::Phone)))
        .child(pair(field(Field::Step), day_field(&form.day, DaySlot::New, false)))
        .child(pair(field(Field::Value), stage))
        .children(form.error.as_ref().map(|error| label(error, META, glut_ink()).wrap().role("alert")))
        .child(row().w_full().justify_end().pt(4.0)
            .child(chrome_button(state, "crm-create", messages::desktop_crm_create(), None, !state.projects.crm.busy, State::crm_create)));
    super::time::modal_shell_with_drop(
        "crm-new-contact",
        messages::desktop_crm_new_title(),
        560.0,
        look,
        |s, tx| {
            s.projects.crm.create = None;
            tx.blur();
        },
        body,
        super::file_drop::Place::Refuse,
        State::crm_dismiss_new,
    )
}

fn sheet(state: &State, open: &Open, look: Look, insets: rune::ChromeInsets, width: f32) -> El {
    let crm = &state.projects.crm;
    let contact = crm.contact(&open.id);
    let top = if insets.trailing > 0.0 { insets.height + 6.0 } else { 10.0 };
    let panel = overlay_sheet(
        col()
            .key("crm-contact")
            .role("dialog")
            .label(contact.map_or(messages::desktop_crm_add(), |c| c.name.as_str()))
            .pin(None, Some(top), Some(10.0), Some(10.0))
            .w((width - 20.0).clamp(0.0, WIDTH))
            .radius(22.0)
            .pt(14.0)
            .pb(6.0)
            .gap(6.0),
    );
    let mut bar = row().w_full().px(20.0).gap(8.0).center_y();
    if let Some(contact) = contact {
        let archived = contact.archived_at.is_some();
        if archived {
            bar = bar.child(chip(label(messages::desktop_crm_archived_mark(), META, text_2())));
        }
        let id = contact.id.clone();
        bar = bar.child(el().grow(1.0)).child(
            ghost("crm-archive", if archived { messages::desktop_crm_restore() } else { messages::desktop_crm_archive() }, None, move |s, tx| {
                s.crm_archive(&id, !archived, tx);
            })
            .disabled(crm.busy),
        );
    } else {
        bar = bar.child(el().grow(1.0));
    }
    let bar = bar.child(round("crm-close", messages::common_close(), &icons::CLOSE, State::crm_close));
    let mut body = col()
        .key("crm-contact-scroll")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .px(24.0)
        .pt(4.0)
        .pb(28.0)
        .gap(18.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(28.0);
    if let Some(Err(error)) = &open.dossier {
        body = body.child(col().key("crm-contact-error").w_full().gap(10.0)
            .child(label(messages::desktop_crm_contact_load_failed(), LEDE, text_1()).role("alert"))
            .child(label(error.one_line(), META, text_2()).wrap())
            .child(row().child(ghost("crm-contact-retry", messages::desktop_crm_retry(), None, |s, _| {
                if let Some(open) = &mut s.projects.crm.open {
                    open.dossier = None;
                }
                s.load_crm();
            }))));
    } else if let (Some(contact), Some(form)) = (contact, &open.form) {
        body = body.children(fields(state, open, contact, form));
    } else {
        body = body.child(label(messages::desktop_crm_contact_loading(), BODY, text_2()).role("status"));
    }
    let panel = super::sheets::overlay_motion(panel, look, Transition::offset(36.0, 0.0)).child(bar).child(body);
    super::file_drop::Place::Refuse.target(overlay_fade(el().key("crm-contact-overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).modal_trap()))
        .on_escape(State::crm_close)
        .child(layer().fill(shade(0.25)).on_press_tx(State::crm_close))
        .child(panel)
}

fn copy_chip(key: &str, value: &str, caption: &str, copied: fn() -> &'static str) -> El {
    let text = value.to_owned();
    ghost(key, value, Some(&icons::COPY), move |s, tx| {
        tx.copy(text.clone());
        s.notice(copied(), false);
    })
    .label(format!("{caption}: {value}"))
    .help(caption)
    .max_w(300.0)
}

fn fields(state: &State, open: &Open, contact: &Contact, form: &Form) -> Vec<El> {
    let field = |field| text_field(form, Side::Open, field, None, false);
    let sub: Vec<&str> = [&contact.role, &contact.company].into_iter().flatten().map(String::as_str).collect();
    let head = col().w_full().gap(12.0)
        .child(col().w_full().gap(3.0)
            .child(label(&contact.name, PANEL, text_1()).w_full().wrap_anywhere())
            .children((!sub.is_empty()).then(|| label(sub.join(" · "), BODY, text_2()).w_full().wrap_anywhere())))
        .child(row().w_full().gap(8.0).flex_wrap().center_y()
            .child(stage_button("crm-stage", contact.stage, messages::desktop_crm_stage(), Pick::Stage(contact.id.clone()), false))
            .children(contact.email.as_ref().map(|email| copy_chip("crm-copy-email", email, messages::desktop_crm_copy_email(), messages::desktop_crm_email_copied)))
            .children(contact.phone.as_ref().map(|phone| copy_chip("crm-copy-phone", phone, messages::desktop_crm_copy_phone(), messages::desktop_crm_phone_copied))));
    let archived = contact.archived_at.is_some();
    let dossier = open.dossier.as_ref().and_then(|d| d.as_ref().ok());
    let id = contact.id.clone();
    let step = match contact.next_step_task {
        Some(num) => Some(aside("crm-step-open-task", &format!("Z-{num}"), &messages::desktop_crm_open_task(num), move |s, tx| s.crm_open_task(num, tx))),
        None if contact.next_step.is_some() && !archived => {
            let caption = messages::crm_step_to_task();
            Some(aside("crm-step-task", caption, caption, move |s, tx| s.crm_task(&id, tx)))
        }
        None => None,
    };
    let step = pair(
        text_field(form, Side::Open, Field::Step, step, archived),
        day_field(&form.day, DaySlot::Step, archived),
    );
    let details = col().w_full().gap(12.0)
        .child(step)
        .child(pair(field(Field::Name), field(Field::Role)))
        .child(pair(field(Field::Company), field(Field::Value)))
        .child(pair(field(Field::Email), field(Field::Phone)))
        .child(row().w_full().child(field(Field::Notes)));
    let entry = if archived {
        label(messages::desktop_crm_archived_note(), META, text_2()).wrap()
    } else {
        composer(state, open)
    };
    let mut history = col().w_full().gap(10.0).child(label(messages::desktop_crm_activity(), TITLE, text_1()));
    history = match dossier {
        None => history.child(label(messages::desktop_crm_contact_loading(), META, text_2()).role("status")),
        Some(dossier) if dossier.interactions.is_empty() => history.child(label(messages::desktop_crm_no_history(), META, text_2()).wrap()),
        Some(dossier) => {
            let last = dossier.interactions.len() - 1;
            history.child(col().w_full().children(dossier.interactions.iter().enumerate().map(|(n, item)| interaction(state, item, n == last))))
        }
    };
    vec![head, details, entry, history]
}

fn log(state: &mut State) -> Option<&mut Log> {
    state.projects.crm.open.as_mut().map(|open| &mut open.log)
}

fn log_edit(pick: fn(&mut Log) -> &mut TextEdit) -> impl for<'a> Fn(&'a mut State) -> &'a mut TextEdit {
    edit_access(move |s: &mut State| match &mut s.projects.crm.open {
        Some(open) => pick(&mut open.log),
        None => &mut s.projects.crm.spare,
    })
}

fn composer(state: &State, open: &Open) -> El {
    let entry = &open.log;
    let busy = state.projects.crm.busy;
    let kinds = Kind::ALL.into_iter().map(|kind| {
        super::bar::segment(&format!("crm-kind-{}", kind as usize), kind.label(), kind.label(), entry.kind == kind, move |s, _| {
            if let Some(log) = log(s) {
                log.kind = kind;
            }
        })
    }).collect();
    let hint = match entry.kind {
        Kind::Meeting => messages::desktop_crm_log_meeting_placeholder(),
        Kind::Call => messages::desktop_crm_log_call_placeholder(),
        Kind::Email => messages::desktop_crm_log_email_placeholder(),
        Kind::Note => messages::desktop_crm_log_note_placeholder(),
    };
    let mut card = tile(col().key("crm-log").w_full().padding(14.0).gap(10.0).radius(18.0))
        .child(label(messages::desktop_crm_log_title(), META_STRONG, text_1()))
        .child(row().child(super::bar::segments(kinds)))
        .child(input(&entry.title, "crm-log-title", messages::desktop_crm_log_title(), hint).h(40.0).py(9.0).px(12.0)
            .max_len(TITLE_MAX).disabled(busy).on_edit(log_edit(|log| &mut log.title)).on_submit(State::crm_log))
        .child(super::compose_fields::multiline(&entry.summary, "crm-log-summary", messages::desktop_crm_summary(), 68.0)
            .max_len(crate::text_limits::CRM_TEXT).disabled(busy).on_edit(log_edit(|log| &mut log.summary))
            .on_input_key(|s: &mut State, event, tx| {
                let send = event.key == rune::Key::Enter && (event.mods.ctrl || event.mods.cmd);
                if send {
                    s.crm_log(tx);
                }
                send
            }));
    let meetings = state.projects.crm.meetings();
    if entry.kind == Kind::Meeting && !meetings.is_empty() {
        let selected = entry.meeting.as_ref().and_then(|m| meetings.iter().position(|other| other.id == m.id)).map_or(0, |n| n + 1);
        let caption = entry.meeting.as_ref().map_or(messages::desktop_crm_link_meeting(), |m| m.title.as_str());
        card = card.child(row().child(ghost("crm-log-meeting", caption, Some(&icons::CALENDAR), move |s, _| {
            s.picker = Some(crate::Picker { pick: crate::Pick::Crm(Pick::Meeting), selected });
        }).max_w(420.0)));
    }
    card = card.child(pair(
        titled(messages::desktop_crm_next(),
            input(&entry.step, "crm-log-step", messages::desktop_crm_next(), messages::desktop_crm_next_placeholder()).h(40.0).py(9.0).px(12.0)
                .max_len(Field::Step.max()).disabled(busy).on_edit(log_edit(|log| &mut log.step)).on_submit(State::crm_log), None, None),
        day_field(&entry.due, DaySlot::Due, busy),
    ));
    card.child(row().w_full().justify_end()
        .child(chrome_button(state, "crm-log-save", messages::desktop_crm_log(), None, open.can_log() && !busy, State::crm_log)))
}

fn interaction(state: &State, item: &Interaction, last: bool) -> El {
    let dot = el().size(8.0, 8.0).radius(4.0);
    let dot = match item.kind {
        Kind::Meeting => dot.fill(strom().alpha(0.75)),
        Kind::Call => dot.fill(text_2()),
        Kind::Email => dot.fill(text_3()),
        Kind::Note => dot.border(1.5, text_3()),
    };
    let author = item.author.as_ref().and_then(|a| state.model.data.as_ref()?.actor(None, a.handle.as_deref()));
    let name = item.author.as_ref().and_then(|a| a.name.as_deref());
    let mut head = row().w_full().gap(8.0).center_y()
        .child(label(item.kind.label(), META_STRONG, text_2()))
        .child(label(happened(&item.occurred_at), META, text_3()));
    if let Some(name) = name {
        head = head.child(row().gap(5.0).center_y().min_w(0.0).shrink()
            .children(author.map(|author| avatar(Some(author), 16.0)))
            .child(label(name, META, text_3()).truncate()));
    }
    let mut body = col().grow(1.0).w(0.0).min_w(0.0).gap(3.0).pb(if last { 0.0 } else { 18.0 })
        .child(head)
        .child(label(&item.title, STRONG, text_1()).w_full().wrap_anywhere());
    if let Some(summary) = &item.summary {
        body = body.child(label(summary, BODY, text_2()).w_full().wrap_anywhere());
    }
    if item.task_num.is_some() || item.meeting_title.is_some() {
        body = body.child(row().w_full().pt(4.0).gap(6.0).flex_wrap()
            .children(item.task_num.map(|num| {
                ghost(&format!("crm-entry-task-{}", item.id), &format!("Z-{num}"), None, move |s, tx| s.crm_open_task(num, tx))
                    .label(messages::desktop_crm_open_task(num))
            }))
            .children(item.meeting_title.as_ref().map(|title| chip(row().gap(6.0).center_y().min_w(0.0)
                .child(icon(&icons::CALENDAR, 13.0, text_2()))
                .child(label(title, META, text_2()).truncate())).max_w(380.0))));
    }
    let rail = col().w(8.0).pt(5.0).gap(5.0).items_center().child(dot)
        .children((!last).then(|| el().w(1.0).grow(1.0).fill(line_strong())));
    row().key(format!("crm-entry-{}", item.id)).w_full().gap(12.0).items_stretch().child(rail).child(body)
}

/// "vor 3 Stunden", and the day once it is a month ago.
fn happened(at: &str) -> String {
    let old = crate::api::parse_time(at).filter(|time| (chrono::Utc::now() - *time).num_days() >= 30);
    old.map_or_else(|| ago(Some(at)).unwrap_or_default(), |time| day_text(&time.with_timezone(&chrono::Local).date_naive().to_string()))
}

/// In a task's panel: the contact whose next step it is.
pub fn task_link(task: &crate::api::Task) -> Option<El> {
    let contact = task.contact.clone()?;
    let caption = messages::crm_step_of(&contact.name);
    Some(row().key("task-contact-link").role("button").label(&caption).focusable(true).press_on_return()
        .gap(6.0).center_y().px(8.0).py(4.0).radius(8.0).hover_fill(fill_1()).focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, tx| s.crm_show(&contact, tx))
        .child(icon(&icons::USER, 13.0, text_2()))
        .child(label(caption, META, text_2()).wrap()))
}
