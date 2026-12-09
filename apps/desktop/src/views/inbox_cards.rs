//! The parts of an Inbox card that say who sent it, why it is here and what it asks, the
//! answers of an agent's request, the card opened in place, and the "Notiert" list.

use super::*;
use rune::TextStyle;
use crate::{
    api::{InboxItem, InboxKind, Snapshot, Status},
    requests::{self, Field, Form, Sender},
};

/// Who sent the card, at a glance: a person's face and name; an agent's spark, its handle in
/// mono and whose it is (a colleague's agent carries its owner's face); the project and age.
pub fn sender_head(state: &State, item: &InboxItem, eyebrow: &str, eyebrow_color: Color) -> El {
    let data = state.model.data.as_ref();
    let sender = data.map_or(Sender::System, |d| requests::sender(item, d));
    let handle = match &sender {
        Sender::MyAgent(h) | Sender::TheirAgent(h, _) => Some(h.as_str()),
        Sender::Person(_) => item.from.as_deref(),
        Sender::System => None,
    };
    let actor = data.and_then(|d| d.actor(None, handle));
    let mut face = el().child(avatar(actor, 40.0));
    if let Sender::TheirAgent(..) = &sender {
        let owner = data.and_then(|d| d.actor(actor.and_then(|a| a.owner_id.as_deref()), None));
        face = face.child(
            el().pin(None, None, Some(-5.0), Some(-5.0))
                .radius(999.0)
                .border(2.0, hex("#111422"))
                .child(avatar(owner, 20.0)),
        );
    }
    if sender == Sender::System {
        face = el().size(40.0, 40.0).radius(20.0).center().fill(fill_1()).border(1.0, line())
            .child(icon(&icons::CLOCK, 18.0, text_2()));
    }
    let name = label(
        sender.name(),
        if sender.agent() { TextStyle::new(14.0, 500.0).lh(18.0).mono() } else { STRONG },
        text_1(),
    )
    .truncate();
    let mut sub = row().gap(6.0).center_y().min_w(0.0);
    if let Some(relation) = sender.relation() {
        sub = sub.child(label(relation, META_STRONG, hex(theme::SCHIMMER[0]).alpha(0.9)).truncate());
    }
    let project = item
        .task
        .as_ref()
        .and_then(|task| data.and_then(|d| d.project(task)))
        .or_else(|| {
            let num = item.request.as_ref()?.task?;
            let task = data?.tasks.iter().find(|t| t.num == num)?;
            data?.project(task)
        });
    if let Some(project) = project {
        if sender.relation().is_some() {
            sub = sub.child(label("·", META, text_3()));
        }
        sub = sub
            .child(bead(project_hue(data, project), 7.0))
            .child(label(&project.name, META, text_2()).min_w(48.0).truncate());
    }
    let mut side = col().gap(3.0).items_end().child(super::lists::capsule(eyebrow, eyebrow_color));
    if let Some(age) = ago(item.created_at.as_deref()) {
        side = side.child(label(age, META, text_3()));
    }
    row()
        .key("card-sender")
        .w_full()
        .gap(12.0)
        .center_y()
        .child(face)
        .child(col().grow(1.0).min_w(0.0).gap(1.0).child(name).child(sub))
        .child(side)
}

fn who(item: &InboxItem, data: Option<&Snapshot>) -> String {
    data.map_or_else(|| "Jemand".into(), |d| requests::sender(item, d).name().to_string())
}

/// Line one of three: why you see this card.
pub fn why_line(item: &InboxItem, data: Option<&Snapshot>) -> Option<String> {
    if let Some(request) = &item.request {
        return Some(requests::why(request));
    }
    let who = who(item, data);
    Some(match item.kind {
        InboxKind::Draft => format!("{who} schlägt dir diese Aufgabe vor."),
        InboxKind::Assigned => format!("{who} hat dir diese Aufgabe gegeben."),
        InboxKind::Answer => format!("{who} wartet auf deine Antwort."),
        InboxKind::Approval => format!("{who} meldet das als fertig."),
        InboxKind::Expiry => "Liegt im Backlog und läuft ab, wenn du nichts tust.".into(),
        InboxKind::Suggestion => format!("{who} schlägt eine Änderung vor."),
        InboxKind::Mention => format!("{who} hat dich erwähnt. Nichts wartet auf dich."),
        InboxKind::Request => "Ein Agent hat dich etwas gefragt.".into(),
        // Time items have their own card and Notiert rows (`views::time::inbox_time`).
        InboxKind::Unknown | InboxKind::TimeSubmitted | InboxKind::TimeRejected | InboxKind::TimeReminder | InboxKind::TimeRunaway | InboxKind::TimeBudget => return None,
    })
}

/// Line two of three: what is needed from you.
pub fn ask_line(item: &InboxItem) -> Option<String> {
    if let Some(request) = &item.request {
        return requests::until(request);
    }
    Some(
        match item.kind {
            InboxKind::Draft => "Auf deinen Plan setzen?",
            InboxKind::Assigned => "Übernimmst du das?",
            InboxKind::Answer => "Welche Option?",
            InboxKind::Approval => "Als fertig gemeldet. Freigeben?",
            InboxKind::Expiry => "Noch relevant?",
            InboxKind::Suggestion => "Änderung übernehmen?",
            InboxKind::Request => "Die Anfrage wird geladen. Antworten geht, sobald sie da ist.",
            InboxKind::Mention | InboxKind::Unknown | InboxKind::TimeSubmitted | InboxKind::TimeRejected | InboxKind::TimeReminder | InboxKind::TimeRunaway | InboxKind::TimeBudget => return None,
        }
        .into(),
    )
}

/// The card's headline: the one thing being decided.
pub fn title(item: &InboxItem) -> String {
    if let Some(request) = &item.request {
        if request.form() == Form::Approval
            && let Some(payload) = request.approval.as_ref().and_then(|a| a.payload.as_ref())
        {
            return payload.target.clone();
        }
        if !request.question.question.trim().is_empty() {
            return request.question.question.clone();
        }
    }
    item.task.as_ref().map_or_else(|| "Anfrage".into(), |t| t.title.clone())
}

/// One answer row on a card: its number key, the answer, "Empfohlen" and → on the recommended
/// one. A click answers; a step (the first of several clarifications) only moves on.
fn choice_row(state: &State, item: &InboxItem, index: usize, choice: &requests::Choice, interactive: bool) -> El {
    let armed = state.inbox_ui.armed(&item.id, index, state.shell.clock);
    let mut row = row()
        .key(format!("answer-{}", index + 1))
        .w_full()
        .min_h(40.0)
        .px(14.0)
        .py(6.0)
        .gap(12.0)
        .center_y()
        .radius(12.0)
        .fill(if choice.recommended { Color::WHITE.alpha(0.09) } else { Color::WHITE.alpha(0.05) })
        .border(1.0, if choice.recommended || armed { strom().alpha(0.55) } else { line_strong() })
        .child(keycap(&(index + 1).to_string()))
        .child(label(&choice.label, LEDE, if choice.danger { hex("#ffb59e") } else { text_1() }).grow(1.0).min_w(0.0).wrap());
    if armed {
        row = row.child(label("Nochmal zum Bestätigen", META_STRONG, strom()));
    } else if let Some(hint) = choice.hint {
        row = row.child(super::lists::capsule(hint, strom()));
    }
    if choice.side == Some(requests::Side::Right) {
        row = row.child(keycap("→"));
    }
    if interactive {
        let (id, step, shown) = (item.id.clone(), state.inbox_ui.step(item), choice.label.clone());
        row = row
            .role("button")
            .label(choice.label.clone())
            .focusable(true)
            .press_on_return()
            .hover_fill(fill_2())
            .press_scale(0.985)
            .on_press_tx(move |state: &mut State, tx| {
                state.request_press(&id, step, index, &shown, tx);
            });
    }
    row
}

/// A free-text answer: a quiet row that opens into a field (R), Enter sends.
fn field_row(state: &State, item: &InboxItem, field: Field, interactive: bool) -> El {
    let open = state.inbox_ui.field.as_ref().is_some_and(|(id, f)| *id == item.id && *f == field);
    if !open || !interactive {
        let caption = match field {
            Field::Reply => "Etwas anderes …",
            Field::Change => "Ändern …",
            Field::Credential => "Zugangsdaten übergeben …",
        };
        let mut quiet = row()
            .key(format!("{}-open", field.key()))
            .w_full()
            .h(36.0)
            .px(14.0)
            .gap(10.0)
            .center_y()
            .radius(12.0)
            .border(1.0, line())
            .border_dash(4.0, 4.0)
            .child(label(caption, BODY, text_2()).grow(1.0));
        if field == Field::Reply {
            quiet = quiet.child(keycap("R"));
        }
        if interactive {
            let id = item.id.clone();
            quiet = quiet
                .role("button")
                .label(caption)
                .focusable(true)
                .press_on_return()
                .hover_fill(fill_1())
                .on_press_tx(move |state: &mut State, tx| {
                    if state.on_card(&id) {
                        state.request_field(Some(field), tx);
                    }
                });
        }
        return quiet;
    }
    let value = match field {
        Field::Reply => &state.inbox_ui.reply,
        Field::Change => &state.inbox_ui.change,
        Field::Credential => &state.inbox_ui.credential,
    };
    let id = item.id.clone();
    let mut input = input(value, field.key(), field.caption(), field.hint())
        .max_len(if field == Field::Credential { crate::text_limits::CREDENTIAL } else { crate::text_limits::REQUEST_REPLY })
        .on_submit(move |state: &mut State, tx| {
            if state.on_card(&id) {
                state.request_send(field, tx);
            }
        });
    input = match field {
        Field::Reply => input.on_edit(|state: &mut State| &mut state.inbox_ui.reply),
        Field::Change => input.on_edit(|state: &mut State| &mut state.inbox_ui.change),
        Field::Credential => input.secure().on_edit(|state: &mut State| &mut state.inbox_ui.credential),
    };
    let mut column = col().w_full().gap(6.0).child(input);
    let slot = item.request.as_ref().and_then(|r| r.credential_delivery()).flatten();
    let note = match (field, slot) {
        (Field::Credential, Some(slot)) => format!("Geht nur an „{slot}“, Zack behält nichts davon. Enter sendet · Esc verwirft."),
        (Field::Credential, None) => "Wird nicht gespeichert, nur übergeben. Enter sendet · Esc verwirft.".into(),
        _ => "Enter sendet · Esc schließt".into(),
    };
    column = column.child(label(note, META, text_3()));
    column
}

/// What a request card shows between its headline and its footer.
pub fn request_content(state: &State, item: &InboxItem, interactive: bool) -> El {
    let open = interactive && state.inbox_ui.open.as_deref() == Some(item.id.as_str());
    let (choices, mut fields) = state.request_choices(item);
    // A question with options rarely wants a secret: its credential field waits in the
    // opened card (or stays when it is the one being typed into).
    let has_options = item.request.as_ref().is_some_and(|r| !r.question.options.is_empty());
    let typing = state.inbox_ui.field.as_ref().filter(|(id, _)| *id == item.id).map(|(_, f)| *f);
    if has_options && !open {
        fields.retain(|f| *f != Field::Credential || typing == Some(Field::Credential));
    }
    let mut content = col().w_full().gap(10.0);
    if let Some(request) = &item.request {
        match request.form() {
            Form::Approval => {
                let facts = requests::facts(request);
                if request.complete_payload().is_none() {
                    content = content.child(
                        label("Die Anfrage ist unvollständig und kann nicht freigegeben werden. Bitte lass sie erneut anfragen.", LEDE, text_2())
                            .key("approval-incomplete")
                            .wrap(),
                    );
                } else {
                    let mut list = col().key("approval-facts").w_full().gap(6.0).px(14.0).py(10.0).radius(14.0)
                        .fill(shade(0.25)).border(1.0, line())
                        .child(label("Genau das wird freigegeben", META_STRONG, text_2()));
                    for (name, value) in facts {
                        // Never cut: two bound parameters must never read the same.
                        list = list.child(
                            col().w_full().gap(1.0)
                                .child(label(name, META, text_2()).w_full().wrap())
                                .child(label(value, TextStyle::new(13.0, 450.0).lh(18.0).mono(), text_1()).w_full().wrap()),
                        );
                    }
                    content = content.child(list);
                }
            }
            Form::Action => {
                if let Some(action) = &request.action {
                    content = content.child(
                        row().gap(8.0).center_y()
                            .child(icon(&icons::EXTERNAL, 14.0, text_2()))
                            .child(label(&action.location, LEDE, text_2()).wrap()),
                    );
                }
            }
            Form::Clarify => {
                let all = request.clarify.as_deref().unwrap_or_default();
                let step = state.inbox_ui.picked(item).len().min(all.len().saturating_sub(1));
                if all.len() > 1 {
                    content = content.child(label(format!("Frage {} von {}", step + 1, all.len()), META_STRONG, text_2()));
                }
                if let Some(current) = all.get(step) {
                    content = content.child(label(&current.question, TITLE, text_1()).wrap());
                }
            }
            Form::Ask | Form::Prompt | Form::Handoff => {
                // What blocks and why it was asked are in the opened card; the face keeps
                // the answers in view.
                if let Some(handoff) = &request.handoff {
                    content = content.child(label(format!("Fertig, wenn · {}", handoff.evidence_needed), BODY, text_2()).wrap());
                }
                // Where a credential goes, said before it is typed.
                if let Some(slot) = request.credential_delivery() {
                    let to = slot.map_or_else(
                        || format!("verschlüsselt an {}, eine Stunde lang abrufbar", request.who()),
                        |slot| format!("nur in „{slot}“"),
                    );
                    content = content.child(
                        row().key("credential-destination").gap(8.0).center_y()
                            .child(icon(&icons::EXTERNAL, 14.0, text_2()))
                            .child(label(format!("Zugangsdaten gehen {to}"), BODY, text_1()).wrap()),
                    );
                }
            }
        }
    }
    // Answers as rows when there is a choice; a single yes or no lives on the round actions.
    let several = choices.len() > 1 && item.request.as_ref().is_some_and(|r| {
        matches!(r.form(), Form::Ask | Form::Clarify | Form::Prompt)
    });
    if several {
        // Keyed by the question: a press or release that began on one clarification step
        // finds nothing to land on once the next is shown.
        let mut rows = col().key(format!("answers-{}", state.inbox_ui.step(item))).w_full().gap(10.0);
        for (index, choice) in choices.iter().enumerate() {
            rows = rows.child(choice_row(state, item, index, choice, interactive));
        }
        content = content.child(rows);
    }
    for field in fields {
        content = content.child(field_row(state, item, field, interactive));
    }
    content
}

fn section(name: &str, body: El) -> El {
    col().w_full().gap(2.0).child(label(name, META_STRONG, text_2())).child(body)
}

fn text(value: impl AsRef<str>) -> El {
    label(value, BODY, text_1()).w_full().wrap()
}

/// The card opened in place: the whole text, who asked and why, the task with its state and
/// the latest comments. The pile stays where it was; Enter or Esc closes it.
pub fn opened(state: &State, item: &InboxItem) -> El {
    let data = state.model.data.as_ref();
    let mut sections = col().key("card-opened").w_full().gap(14.0);
    if let Some(why) = why_line(item, data) {
        sections = sections.child(section("Warum du das siehst", text(why)));
    }
    if let Some(request) = &item.request {
        let q = &request.question;
        for (name, value) in [
            ("Warum gefragt", &q.reason),
            ("Was blockiert ist", &q.blocker),
            ("Was der Agent währenddessen tut", &q.activity),
            ("Ohne Antwort", &q.fallback),
        ] {
            if !value.trim().is_empty() {
                sections = sections.child(section(name, text(value)));
            }
        }
        if let Some(at) = requests::deadline_label(&request.deadline) {
            sections = sections.child(section("Bis", text(at)));
        }
    }
    let task = state
        .inbox_ui
        .detail
        .as_ref()
        .map(|(task, _)| task)
        .or(item.task.as_ref());
    if let Some(task) = task {
        let body = task.body.as_ref().or(task.preview.as_ref()).filter(|b| !b.trim().is_empty());
        sections = sections.child(section(
            "Der ganze Text",
            text(body.map_or("Kein weiterer Text.", String::as_str)),
        ));
        let person = |id: Option<&str>, handle: Option<&str>| {
            data.and_then(|d| d.actor(id, handle)).map(|a| a.display().to_string())
                .or_else(|| handle.map(str::to_string))
                .unwrap_or_else(|| "Niemand".into())
        };
        let status = if task.status == Status::Unknown { "Unbekannt" } else { task.status.label() };
        sections = sections.child(section(
            "Stand",
            col().w_full().gap(2.0)
                .child(label(format!("{} · {}", task.reference(), status), STRONG, text_1()))
                .child(label(
                    format!(
                        "Angelegt von {} · Zugewiesen an {}",
                        person(task.creator_id.as_deref(), task.creator.as_deref()),
                        person(task.assignee_id.as_deref(), task.assignee.as_deref()),
                    ),
                    META,
                    text_2(),
                ).wrap()),
        ));
    }
    if let Some((_, comments)) = &state.inbox_ui.detail
        && !comments.is_empty()
    {
        let mut list = col().w_full().gap(6.0);
        for comment in comments.iter().rev().take(3).rev() {
            list = list.child(
                row().w_full().gap(6.0)
                    .child(label(comment.author.as_deref().unwrap_or("?"), META_STRONG, text_1()))
                    .child(label(&comment.body, META, text_2()).grow(1.0).min_w(0.0).wrap()),
            );
        }
        sections = sections.child(section("Zuletzt dazu geschrieben", list));
    }
    sections
}

/// "Für dich" and "Notiert": the pile and the records list, never mistaken for each other.
pub fn switch(state: &State) -> El {
    let waiting = state.model.waiting();
    let noted = state.model.records().len() + state.model.harvests().len();
    let pill = |key: &'static str, caption: String, active: bool, agents: bool| {
        let mut pill = row()
            .key(key)
            .role("tab")
            .label(caption.clone())
            .a11y_selected(active)
            .focusable(true)
            .press_on_return()
            .h(32.0)
            .px(13.0)
            .gap(7.0)
            .center_y()
            .radius(999.0)
            .hover_fill(fill_1())
            .on_press_tx(move |state: &mut State, tx| {
                if state.inbox_ui.notiert != (key == "inbox-tab-notiert") {
                    state.toggle_records(tx);
                }
            });
        if agents {
            pill = pill.child(icon(&icons::SPARK, 12.0, hex(theme::SCHIMMER[0])));
        }
        pill = pill.child(label(caption, META_STRONG, if active { text_1() } else { text_2() }));
        if active { lit(pill) } else { pill }
    };
    row()
        .key("inbox-switch")
        .px(16.0)
        .pb(14.0)
        .gap(6.0)
        .center_y()
        .child(pill("inbox-tab-pile", format!("Für dich · {waiting}"), !state.inbox_ui.notiert, false))
        .child(pill("inbox-tab-notiert", format!("Notiert · {noted}"), state.inbox_ui.notiert, true))
        .child(el().w(6.0))
        .child(shortcut("N", "wechseln"))
}

/// Where the last answer went, under the pile: "„Breit“ · claude-robin arbeitet weiter".
pub fn receipt(state: &State) -> Option<El> {
    let receipt = state.inbox_ui.receipt.as_ref()?;
    let (glyph, color, line) = if receipt.sending {
        (&icons::CLOCK, text_2(), format!("Wird gesendet · {}", receipt.title))
    } else {
        (&icons::CHECK, strom(), receipt.text.clone())
    };
    Some(
        row()
            .key("inbox-receipt")
            .role("status")
            .w_full()
            .px(18.0)
            .pb(12.0)
            .gap(8.0)
            .center_y()
            .child(icon(glyph, 14.0, color))
            .child(label(line, META_STRONG, text_2()).grow(1.0).min_w(0.0).truncate()),
    )
}

/// The "Notiert" list: what agents noted for their own work, grouped by agent and project,
/// visibly agent-made, with one action for all and one per row.
pub fn records(state: &State, look: Look) -> El {
    let data = state.model.data.as_ref();
    let records = state.model.records();
    let mut column = col().key("inbox-records").w_full().gap(10.0).px(16.0);
    let intro = col().grow(1.0).min_w(0.0).gap(4.0)
        .child(label("Deine Agents haben das für ihre eigene Arbeit notiert.", TITLE, text_1()).wrap())
        .child(label("Nichts davon wartet auf dich. Was du festschreibst, bleibt als Eintrag im Projekt.", BODY, text_2()).wrap());
    let mut top = row().w_full().gap(16.0).center_y().child(intro);
    if !records.is_empty() {
        top = top.child(super::primary(state, "records-keep-all", "Alle festschreiben", 168.0, |state, tx| {
            state.keep_all_records(tx)
        }));
    }
    column = column.child(top.pb(6.0));
    let harvests = state.model.harvests();
    if records.is_empty() && harvests.is_empty() {
        return column.child(super::empty("Nichts notiert.", "records-empty"));
    }
    let mut list = col().w_full().gap(14.0).scroll(rune::ScrollSpec { stick_bottom: false }).scroll_edge_fade(24.0).min_h(0.0).shrink();
    // A harvest is one row with one action, as on the web: "Durchsehen" shows its drafts here,
    // and only then is "Alle übernehmen" offered. "Alle festschreiben" leaves it alone.
    for (source, items) in &harvests {
        let count = items.len();
        let caption = if count == 1 { "1 Vorschlag aus der Ernte".to_string() } else { format!("{count} Vorschläge aus der Ernte") };
        let from = items.first().map(|item| who(item, data)).unwrap_or_default();
        let open = state.inbox_ui.harvests.iter().any(|s| s == source);
        let toggle = source.clone();
        let mut batch = col().key(format!("harvest-{source}")).w_full().gap(6.0).child(
            tile(row().w_full().min_h(52.0).px(12.0).py(8.0).gap(10.0).center_y().radius(14.0))
                .child(icon(&icons::SPARK, 14.0, hex(theme::SCHIMMER[0])))
                .child(
                    col().grow(1.0).min_w(0.0).gap(1.0)
                        .child(label(caption, BODY, text_1()).truncate())
                        .child(label(format!("{from} hat sie aus einem Transkript gezogen"), META, text_2()).truncate()),
                )
                .child(super::ghost(
                    &format!("harvest-review-{source}"),
                    if open { "Zuklappen" } else { "Durchsehen" },
                    Some(&icons::CHEVRON),
                    move |s, _| s.review_harvest(&toggle),
                )),
        );
        if open {
            for item in items {
                batch = batch.child(record_row(state, item, look));
            }
            let accept = source.clone();
            batch = batch.child(
                row().w_full().justify_end().child(super::ghost(
                    &format!("harvest-accept-{source}"),
                    "Alle übernehmen",
                    Some(&icons::CHECK),
                    move |s, tx| s.accept_harvest(&accept, tx),
                )),
            );
        }
        list = list.child(batch);
    }
    let mut current: Option<String> = None;
    let mut group = col().w_full().gap(6.0);
    for item in records {
        let sender = data.map_or(Sender::System, |d| requests::sender(item, d));
        let name = sender.name().to_string();
        if current.as_ref() != Some(&name) {
            if current.is_some() {
                list = list.child(group);
            }
            let actor = data.and_then(|d| d.actor(None, item.from.as_deref()));
            let mut head = row().w_full().gap(8.0).center_y().pt(4.0)
                .child(avatar(actor, 24.0))
                .child(label(&name, if sender.agent() { TextStyle::new(13.5, 500.0).lh(18.0).mono() } else { META_STRONG }, text_1()));
            if let Some(relation) = sender.relation() {
                head = head.child(label(relation, META, hex(theme::SCHIMMER[0]).alpha(0.85)));
            }
            group = col().key(format!("records-from-{name}")).w_full().gap(6.0).child(head);
            current = Some(name);
        }
        group = group.child(record_row(state, item, look));
    }
    if current.is_some() {
        list = list.child(group);
    }
    column.child(list).grow(1.0).min_h(0.0)
}

fn record_row(state: &State, item: &InboxItem, look: Look) -> El {
    let data = state.model.data.as_ref();
    let id = item.id.clone();
    let mut text = col().grow(1.0).min_w(0.0).gap(1.0);
    let headline = match (item.kind, &item.task) {
        (InboxKind::Mention, _) => item.comment.clone().unwrap_or_else(|| "Erwähnung".into()),
        (_, Some(task)) => task.title.clone(),
        _ => title(item),
    };
    text = text.child(label(headline, BODY, text_1()).truncate());
    let mut meta = row().gap(6.0).center_y();
    if let Some(task) = &item.task {
        if let Some(project) = data.and_then(|d| d.project(task)) {
            meta = meta.child(bead(project_hue(data, project), 6.0)).child(label(&project.name, META, text_2()));
        }
        meta = meta.child(label(task.reference(), MONO, text_3()));
        if let Some(at) = task.expires_at {
            let days = (at - chrono::Utc::now()).num_days().max(0);
            meta = meta.child(label(format!("verfällt in {days} Tagen"), META, text_3()));
        }
    }
    let kind = match item.kind {
        InboxKind::Draft => "Notiert",
        InboxKind::Mention => "Erwähnung",
        _ => "Zur Kenntnis",
    };
    meta = meta.child(label(kind, META, text_3()));
    if let Some(age) = ago(item.created_at.as_deref()) {
        meta = meta.child(label(age, META, text_3()));
    }
    text = text.child(meta);
    let keep_caption = match item.kind {
        InboxKind::Draft => "Festschreiben",
        InboxKind::Request => "Gesehen",
        _ => "Gelesen",
    };
    let keep_id = id.clone();
    let mut actions = row().gap(6.0).center_y()
        .child(super::ghost(&format!("record-keep-{id}"), keep_caption, Some(&icons::CHECK), move |s, tx| {
            s.record_action(&keep_id, true, tx)
        }));
    if item.kind == InboxKind::Draft {
        let drop_id = id.clone();
        actions = actions.child(super::round(&format!("record-drop-{id}"), "Verwerfen", &icons::CLOSE, move |s, tx| {
            s.record_action(&drop_id, false, tx)
        }));
    }
    if let Some(num) = item.task.as_ref().map(|t| t.num) {
        actions = actions.child(super::round(&format!("record-open-{id}"), "Öffnen", &icons::CHEVRON, move |s, tx| {
            s.open_task(num, tx)
        }));
    }
    let _ = look;
    tile(
        row().key(format!("record-{id}")).w_full().min_h(52.0).px(12.0).py(8.0).gap(10.0).center_y().radius(14.0),
    )
    .border_dash(4.0, 4.0)
    .child(el().size(16.0, 16.0).radius(8.0).border(1.4, Color::WHITE.alpha(0.4)).border_dash(2.5, 2.5))
    .child(text)
    .child(actions)
}

/// Debug scenes on the made-up team of `mock::inbox::fragen`.
pub mod scenes {
    use crate::{State, api::Api, state::Screen};
    use rune::Tx;

    fn team(state: &mut State) {
        if let Some(mock) = &mut state.mock {
            crate::mock::inbox::fragen(mock);
            if let Ok(snapshot) = mock.snapshot() {
                state.model.replace(snapshot);
            }
        }
        state.model.show(Screen::Inbox);
    }

    /// The agent's question on top: Mara's card, a person's, comes first and is put back.
    pub fn question(state: &mut State) {
        team(state);
        if let Some(id) = state.card().filter(|c| c.from.as_deref() == Some("mara")).map(|c| c.id.clone()) {
            state.model.skip(&id);
        }
    }

    pub fn opened(state: &mut State) {
        question(state);
        state.toggle_card(&mut Tx::default());
    }

    pub fn answered(state: &mut State) {
        question(state);
        state.assume_presented();
        state.request_choose(1, true, &mut Tx::default());
    }

    /// The question as a two-step clarification (`request.clarify`).
    pub fn clarify(state: &mut State) {
        question(state);
        if let Some(request) = state.model.data.as_mut().and_then(|d| d.inbox.iter_mut().find(|c| c.id == "in-r1"))
            .and_then(|card| card.request.as_mut())
        {
            request.clarify = Some(vec![
                crate::requests::Clarify { question: "Welche Breite soll die Startseite haben?".into(), options: vec!["Schmal".into(), "Breit".into()], recommended: "Breit".into() },
                crate::requests::Clarify { question: "Mit Seitenleiste?".into(), options: vec!["Ja".into(), "Nein".into()], recommended: "Nein".into() },
            ]);
        }
    }

    /// The approval on top, one of its bound values arrived without a value.
    pub fn incomplete(state: &mut State) {
        team(state);
        if let Some(data) = state.model.data.as_mut()
            && let Some(payload) = data.inbox.iter_mut().find(|c| c.id == "in-r2")
                .and_then(|card| card.request.as_mut()?.approval.as_mut()?.payload.as_mut())
        {
            payload.values[1].value = serde_json::Value::Null;
        }
        state.bring_card("in-r2");
    }

    /// The key request on top with its private field open.
    pub fn credential(state: &mut State) {
        team(state);
        state.bring_card("in-r4");
        state.request_field(Some(crate::requests::Field::Credential), &mut Tx::default());
    }

    pub fn notiert(state: &mut State) {
        team(state);
        state.inbox_ui.notiert = true;
    }

    pub fn senders(state: &mut State) {
        team(state);
        state.inbox_ui.gallery = true;
    }
}
