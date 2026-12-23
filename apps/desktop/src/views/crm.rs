//! A project's contacts ("CRM"), as on the web (`apps/web/src/crm`): who they are, where each
//! one stands and what comes next, the next date on top. This file keeps the state and the
//! list; the open contact and the form for a new one are in `crm_contact`.
//!
//! Fields save when you leave them. Writes go out one after another through `queue`, since the
//! app sends one write at a time and a field left by pressing a button would swallow the press.

use super::context::{Actions, Item};
use super::*;
use crate::api::crm::*;
use crate::api::{Edit, Loaded, Outcome, Page, Result};
use crate::i18n::messages;
use crate::{Picker, Submitted};
use std::collections::{HashMap, VecDeque};

/// Below this list width a row takes two lines instead of cutting the next step.
const TABLE_MIN: f32 = 700.0;
/// How long typing rests before the server reads a day in words.
const DAY_PAUSE: f64 = 0.35;
const DAY_WAKE: rune::WakeKey = rune::WakeKey::new(81);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Name,
    Company,
    Role,
    Email,
    Phone,
    Value,
    Step,
    Notes,
}

impl Field {
    pub const ALL: [Self; 8] = [Self::Name, Self::Company, Self::Role, Self::Email, Self::Phone, Self::Value, Self::Step, Self::Notes];

    pub fn key(self) -> &'static str {
        match self {
            Self::Name => "name",
            Self::Company => "company",
            Self::Role => "role",
            Self::Email => "email",
            Self::Phone => "phone",
            Self::Value => "value",
            Self::Step => "step",
            Self::Notes => "notes",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => messages::desktop_crm_name(),
            Self::Company => messages::desktop_crm_company(),
            Self::Role => messages::desktop_crm_role(),
            Self::Email => messages::desktop_crm_email(),
            Self::Phone => messages::desktop_crm_phone(),
            Self::Value => messages::desktop_crm_value_euro(),
            Self::Step => messages::desktop_crm_next(),
            Self::Notes => messages::desktop_crm_notes(),
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            Self::Value => messages::desktop_crm_value_placeholder(),
            Self::Step => messages::desktop_crm_next_placeholder(),
            Self::Notes => messages::desktop_crm_notes_placeholder(),
            _ => "",
        }
    }

    /// The server's caps (packages/core/src/crm.ts).
    pub fn max(self) -> usize {
        match self {
            Self::Name | Self::Company => 160,
            Self::Role => 120,
            Self::Email => 200,
            Self::Phone | Self::Value => 60,
            Self::Step => 300,
            Self::Notes => 8000,
        }
    }

    fn of(self, contact: &Contact) -> String {
        match self {
            Self::Name => Some(contact.name.clone()),
            Self::Company => contact.company.clone(),
            Self::Role => contact.role.clone(),
            Self::Email => contact.email.clone(),
            Self::Phone => contact.phone.clone(),
            Self::Value => contact.value_cents.map(money),
            Self::Step => contact.next_step.clone(),
            Self::Notes => contact.notes.clone(),
        }
        .unwrap_or_default()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Read {
    Day(Option<String>),
    Typed,
    Asked(String),
    Bad(String),
}

/// A day typed as people say it ("Freitag", "12.1."); the server reads what this app cannot.
pub struct Day {
    pub edit: TextEdit,
    base: Option<String>,
    read: Read,
    due: f64,
}

impl Default for Day {
    fn default() -> Self {
        Self::on(None)
    }
}

impl Day {
    fn on(day: Option<&str>) -> Self {
        let mut edit = TextEdit::default();
        edit.replace_text(day.map(day_text).unwrap_or_default());
        Self { edit, base: day.map(Into::into), read: Read::Day(day.map(Into::into)), due: 0.0 }
    }

    fn typed(&mut self, clock: f64) {
        let text = self.edit.text.trim();
        self.read = if text.is_empty() {
            Read::Day(None)
        } else if self.base.as_deref().map(day_text).as_deref() == Some(text) {
            Read::Day(self.base.clone())
        } else if let Some(day) = read_day(text, today_date()) {
            Read::Day(Some(day.to_string()))
        } else {
            self.due = clock + DAY_PAUSE;
            Read::Typed
        };
    }

    fn waits(&self) -> bool {
        matches!(self.read, Read::Typed | Read::Asked(_))
    }

    fn dirty(&self) -> bool {
        !matches!(&self.read, Read::Day(day) if *day == self.base)
    }

    fn day(&self) -> Option<&str> {
        if let Read::Day(day) = &self.read { day.as_deref() } else { None }
    }

    /// Under the field: the day it was read as, or that it was not.
    pub fn note(&self) -> Option<(String, bool)> {
        match &self.read {
            Read::Bad(message) => Some((message.clone(), true)),
            Read::Day(Some(day)) if Some(day) != self.base.as_ref() => Some((day_text(day), false)),
            _ => None,
        }
    }
}

/// A contact's fields while they are edited: a new contact's, or the open one's.
pub struct Form {
    pub texts: [TextEdit; 8],
    base: [String; 8],
    /// What is on its way to the server, so leaving another field does not send it twice.
    sent: [Option<String>; 8],
    pub day: Day,
    sent_day: Option<Option<String>>,
    /// A new contact's stage; an open one changes its stage at once.
    pub stage: Stage,
    pub error: Option<String>,
}

impl Form {
    fn of(contact: &Contact) -> Self {
        let base = Field::ALL.map(|field| field.of(contact));
        let texts = base.each_ref().map(|text| {
            let mut edit = TextEdit::default();
            edit.replace_text(text);
            edit
        });
        Self { texts, base, sent: Default::default(), day: Day::on(contact.next_step_on.as_deref()), sent_day: None, stage: contact.stage, error: None }
    }

    pub fn text(&self, field: Field) -> &str {
        self.texts[field as usize].text.trim()
    }

    fn dirty(&self) -> bool {
        self.day.dirty() || Field::ALL.iter().any(|f| self.text(*f) != self.base[*f as usize])
    }

    /// Puts a field back to what is stored.
    pub fn reset(&mut self, field: Field) -> bool {
        let changed = self.text(field) != self.base[field as usize];
        if changed {
            self.texts[field as usize].replace_text(&self.base[field as usize]);
        }
        changed
    }

    /// A field that cannot be stored as typed, and why.
    pub fn problem(&self, field: Field) -> Option<&'static str> {
        let text = self.text(field);
        if text == self.base[field as usize] {
            return None;
        }
        match field {
            Field::Name if text.is_empty() => Some(messages::desktop_crm_name_required()),
            Field::Value if parse_euros(text).is_err() => Some(messages::desktop_crm_bad_value()),
            _ => None,
        }
    }

    /// The changed fields that can be stored, without the one being typed in.
    fn patch(&mut self, focused: Option<&str>) -> ContactPatch {
        let mut patch = ContactPatch::default();
        for field in Field::ALL {
            let index = field as usize;
            let text = self.text(field).to_owned();
            // The newest text on its way counts, so going back to the stored one is a change too.
            if self.sent[index].as_ref().unwrap_or(&self.base[index]) == &text || focused == Some(field.key()) || self.problem(field).is_some() {
                continue;
            }
            let value = Some(Some(text.clone()).filter(|t| !t.is_empty()));
            match field {
                Field::Name => patch.name = Some(text.clone()),
                Field::Company => patch.company = value,
                Field::Role => patch.role = value,
                Field::Email => patch.email = value,
                Field::Phone => patch.phone = value,
                Field::Value => patch.value_cents = parse_euros(&text).ok(),
                Field::Step => patch.next_step = value,
                Field::Notes => patch.notes = value,
            }
            self.sent[index] = Some(text);
        }
        if focused != Some("when") && let Read::Day(day) = &self.day.read && self.sent_day.as_ref().unwrap_or(&self.day.base) != day {
            patch.next_step_on = Some(day.clone());
            self.sent_day = Some(day.clone());
        }
        patch
    }

    /// The server's contact, under what is being typed: a field changed here keeps its text.
    fn refresh(&mut self, contact: &Contact) {
        for field in Field::ALL {
            let index = field as usize;
            let next = field.of(contact);
            let text = self.text(field);
            // Typed again while a write was on its way, even back to the old text: that is newer.
            let untouched = self.sent[index].as_ref().unwrap_or(&self.base[index]) == text;
            if untouched && self.texts[index].text != next {
                self.texts[index].replace_text(&next);
            }
            self.base[index] = next;
            self.sent[index] = None;
        }
        let kept = match &self.sent_day {
            Some(sent) => matches!(&self.day.read, Read::Day(day) if day == sent),
            None => !self.day.dirty(),
        };
        if kept {
            if self.day.base != contact.next_step_on || self.day.dirty() {
                self.day = Day::on(contact.next_step_on.as_deref());
            }
        } else {
            self.day.base.clone_from(&contact.next_step_on);
        }
        self.sent_day = None;
    }

    fn unsent(&mut self) {
        self.sent = Default::default();
        self.sent_day = None;
    }
}

/// "Was ist passiert?" for one contact.
#[derive(Default)]
pub struct Log {
    pub kind: Kind,
    pub title: TextEdit,
    pub summary: TextEdit,
    pub meeting: Option<MeetingRef>,
    pub step: TextEdit,
    pub due: Day,
}

impl Log {
    fn has_text(&self) -> bool {
        [&self.title, &self.summary, &self.step].iter().any(|edit| !edit.text.trim().is_empty())
    }

    /// `moves`: the contact has a next step a day alone can move.
    pub fn ready(&self, moves: bool) -> bool {
        !self.title.text.trim().is_empty()
            && !matches!(self.due.read, Read::Bad(_))
            && (moves || !self.step.text.trim().is_empty() || self.due.edit.text.trim().is_empty())
    }
}

pub struct Open {
    pub id: String,
    pub dossier: Option<Result<Dossier>>,
    pub form: Option<Form>,
    pub log: Log,
}

impl Open {
    pub fn can_log(&self) -> bool {
        self.log.ready(matches!(&self.dossier, Some(Ok(dossier)) if dossier.contact.next_step.is_some()))
    }
}

/// Pressed before the server had read a typed day: goes on once it has.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Wait {
    Create,
    Log,
}

#[derive(Default)]
pub struct Crm {
    list: Option<Result<Vec<Contact>>>,
    stage: Option<Stage>,
    pub search: TextEdit,
    archived: bool,
    pub create: Option<Form>,
    pub open: Option<Open>,
    /// Entries begun and not sent, by contact: they are there again when it opens.
    logs: HashMap<String, Log>,
    queue: VecDeque<(CrmEdit, Action)>,
    /// A contact closed while its typed day was still being read, and that text.
    late: Option<(String, String)>,
    /// A field was left: store what changed.
    flush: bool,
    wait: Option<Wait>,
    /// A write of this area is on its way.
    flying: bool,
    /// Adding, logging or archiving: its buttons wait for the answer.
    pub busy: bool,
    pub spare: TextEdit,
}

/// What a finished write means for the page.
pub enum Action {
    Created,
    /// The contact as it was, for a write the server refuses.
    Changed(Option<Box<Contact>>),
    Archived,
    Logged(String),
}

/// What a picker sets.
#[derive(Clone, Debug)]
pub enum Pick {
    Stage(String),
    NewStage,
    Meeting,
}

impl Pick {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::NewStage => messages::desktop_crm_stage(),
            Self::Meeting => messages::desktop_crm_link_meeting(),
        }
    }
}

pub fn pick_options(state: &State, pick: &Pick) -> Vec<(String, Option<String>)> {
    match pick {
        Pick::Stage(_) | Pick::NewStage => Stage::ALL.iter().enumerate().map(|(n, stage)| (stage.label().into(), Some(n.to_string()))).collect(),
        Pick::Meeting => std::iter::once((messages::desktop_crm_no_meeting().into(), None))
            .chain(state.projects.crm.meetings().iter().map(|meeting| (meeting_caption(meeting), Some(meeting.id.clone()))))
            .collect(),
    }
}

fn meeting_caption(meeting: &MeetingRef) -> String {
    let day = meeting.started_at.as_deref().and_then(crate::api::parse_time).map(|at| at.with_timezone(&chrono::Local).date_naive());
    day.map_or_else(|| meeting.title.clone(), |day| format!("{} · {}", messages::desktop_dates_short_with_month(day.day(), i18n::short_month(day.month())), meeting.title))
}

impl Crm {
    /// The contact as this view knows it now, with changes on their way applied.
    pub fn contact(&self, id: &str) -> Option<&Contact> {
        self.open.as_ref()
            .and_then(|open| open.dossier.as_ref()?.as_ref().ok())
            .map(|dossier| &dossier.contact)
            .filter(|contact| contact.id == id)
            .or_else(|| self.contacts().iter().find(|contact| contact.id == id))
    }

    fn contacts(&self) -> &[Contact] {
        self.list.as_ref().and_then(|list| list.as_ref().ok()).map_or(&[], Vec::as_slice)
    }

    pub fn meetings(&self) -> &[MeetingRef] {
        self.open.as_ref().and_then(|open| open.dossier.as_ref()?.as_ref().ok()).map_or(&[], |dossier| &dossier.meetings)
    }

    fn store(&mut self, contact: &Contact) {
        if let Some(Ok(list)) = &mut self.list && let Some(row) = list.iter_mut().find(|row| row.id == contact.id) {
            *row = contact.clone();
        }
        if let Some(Ok(dossier)) = self.open.as_mut().and_then(|open| open.dossier.as_mut()) && dossier.contact.id == contact.id {
            dossier.contact = contact.clone();
        }
    }

    fn writing(&self) -> bool {
        self.flying || !self.queue.is_empty()
    }

    /// Another project opened: nothing of the last one's list stays; writes still go out.
    pub fn leave_project(&mut self) {
        self.list = None;
        self.stage = None;
        self.search.clear();
        self.archived = false;
    }

    /// Text or changes the server does not have yet.
    pub fn unsaved(&self) -> bool {
        self.writing()
            || self.late.is_some()
            || self.create.as_ref().is_some_and(Form::dirty)
            || self.open.as_ref().is_some_and(|open| open.log.has_text() || open.form.as_ref().is_some_and(Form::dirty))
    }

    fn day(&mut self, slot: DaySlot) -> Option<&mut Day> {
        match slot {
            DaySlot::New => self.create.as_mut().map(|form| &mut form.day),
            DaySlot::Step => self.open.as_mut()?.form.as_mut().map(|form| &mut form.day),
            DaySlot::Due => self.open.as_mut().map(|open| &mut open.log.due),
        }
    }

    pub fn day_edit(&mut self, slot: DaySlot) -> &mut TextEdit {
        if self.day(slot).is_none() {
            return &mut self.spare;
        }
        // Looked up twice: the borrow of a found field would keep `spare` from being the fallback.
        match self.day(slot) {
            Some(day) => &mut day.edit,
            None => unreachable!(),
        }
    }

    /// What needs doing first, as on the web: open contacts by their next date (none last),
    /// then name; won and lost below, archived last.
    fn rows(&self) -> Vec<&Contact> {
        let words: Vec<String> = self.search.text.to_lowercase().split_whitespace().map(Into::into).collect();
        let mut rows: Vec<&Contact> = self.contacts().iter()
            .filter(|c| self.stage.is_none_or(|stage| c.stage == stage) && matches(c, &words))
            .collect();
        rows.sort_by(|a, b| {
            let rank = |c: &Contact| (c.archived_at.is_some(), c.stage.closed(), c.next_step_on.is_none(), c.next_step_on.clone(), c.name.to_lowercase());
            rank(a).cmp(&rank(b))
        });
        rows
    }
}

fn matches(contact: &Contact, words: &[String]) -> bool {
    let hay = [Some(&contact.name), contact.company.as_ref(), contact.role.as_ref(), contact.email.as_ref(),
        contact.phone.as_ref(), contact.next_step.as_ref(), contact.last_interaction_title.as_ref()]
        .into_iter().flatten().map(|text| text.to_lowercase()).collect::<Vec<_>>().join(" ");
    words.iter().all(|word| hay.contains(word.as_str()))
}

impl State {
    pub fn crm_overlay_open(&self) -> bool {
        self.projects.crm.open.is_some() || self.projects.crm.create.is_some()
    }

    /// The list, and the open contact with its history.
    pub fn load_crm(&mut self) {
        let Some(project) = self.model.current_project().map(|p| p.slug.clone()) else { return };
        let archived = self.projects.crm.archived;
        self.load(Page::Crm(CrmPage::Contacts { project, archived }));
        if let Some(id) = self.projects.crm.open.as_ref().map(|open| open.id.clone()) {
            self.load(Page::Crm(CrmPage::Contact(id)));
        }
    }

    pub fn crm_loaded(&mut self, page: CrmPage, result: Result<Loaded>) {
        let project = self.model.project.clone();
        let result = result.map(|loaded| if let Loaded::Crm(data) = loaded { Some(data) } else { None });
        let crm = &mut self.projects.crm;
        match (page, result) {
            // A list read before a change went out would show the old stage for a moment; the
            // next one comes with the write's answer.
            (CrmPage::Contacts { project: slug, archived }, result) if Some(&slug) == project.as_ref() && archived == crm.archived => match result {
                Ok(Some(CrmData::Contacts(_))) if crm.writing() && crm.list.is_some() => {}
                Ok(Some(CrmData::Contacts(list))) => crm.list = Some(Ok(list)),
                Err(error) if !matches!(crm.list, Some(Ok(_))) => crm.list = Some(Err(error)),
                _ => {}
            },
            (CrmPage::Contact(id), result) => {
                crm.busy &= crm.writing();
                let writing = crm.writing();
                let Some(open) = crm.open.as_mut().filter(|open| open.id == id) else { return };
                match result {
                    Ok(Some(CrmData::Contact(_))) if writing && matches!(open.dossier, Some(Ok(_))) => {}
                    Ok(Some(CrmData::Contact(dossier))) => {
                        match &mut open.form {
                            Some(form) => form.refresh(&dossier.contact),
                            None => open.form = Some(Form::of(&dossier.contact)),
                        }
                        open.dossier = Some(Ok(*dossier));
                    }
                    Err(error) if !matches!(open.dossier, Some(Ok(_))) => open.dossier = Some(Err(error)),
                    _ => {}
                }
            }
            (CrmPage::Day(slot, text), result) => {
                let read = match result {
                    Ok(Some(CrmData::Day(Some(day)))) => Read::Day(Some(day)),
                    Ok(_) => Read::Bad(messages::desktop_crm_bad_date().into()),
                    Err(error) => Read::Bad(error.one_line()),
                };
                if let Some((id, _)) = crm.late.take_if(|(_, late)| slot == DaySlot::Step && *late == text) {
                    match read {
                        Read::Day(day) => self.crm_change(&id, ContactPatch { next_step_on: Some(day), ..ContactPatch::default() }),
                        Read::Bad(message) => self.error = Some(message),
                        _ => {}
                    }
                } else if let Some(day) = crm.day(slot).filter(|day| day.read == Read::Asked(text)) {
                    day.read = read;
                    crm.flush |= slot == DaySlot::Step;
                }
            }
            _ => {}
        }
    }

    fn crm_ask(&mut self, slot: DaySlot) {
        // `time.parse` belongs to the Zeit area.
        let server = self.time_on();
        let Some(day) = self.projects.crm.day(slot).filter(|day| day.read == Read::Typed) else { return };
        let text = day.edit.text.trim().to_owned();
        if !server {
            day.read = Read::Bad(messages::desktop_crm_bad_date().into());
            return;
        }
        day.read = Read::Asked(text.clone());
        self.load(Page::Crm(CrmPage::Day(slot, text)));
    }

    pub fn crm_day_typed(&mut self, slot: DaySlot, tx: &mut Tx) {
        if let Some(day) = self.projects.crm.day(slot) {
            day.typed(tx.clock());
            tx.wake_at_key(DAY_WAKE, tx.clock() + DAY_PAUSE);
        }
    }

    pub fn crm_field_left(&mut self) {
        self.projects.crm.flush = true;
    }

    /// Changes a contact here at once and on the server as soon as it can be sent.
    fn crm_change(&mut self, id: &str, patch: ContactPatch) {
        let crm = &mut self.projects.crm;
        let before = crm.contact(id).cloned();
        if let Some(mut after) = before.clone() {
            patch.apply(&mut after);
            crm.store(&after);
        }
        if let Some((CrmEdit::Update { id: last, patch: waiting }, _)) = crm.queue.back_mut() && last == id {
            waiting.merge(patch);
        } else {
            crm.queue.push_back((CrmEdit::Update { id: id.into(), patch }, Action::Changed(before.map(Box::new))));
        }
    }

    /// Queues what changed in the open contact, except the field still being typed in.
    fn crm_store_fields(&mut self, focused: Option<&str>) {
        if focused != Some("when") {
            self.crm_ask(DaySlot::Step);
        }
        let Some(open) = &mut self.projects.crm.open else { return };
        let Some(form) = &mut open.form else { return };
        let (id, patch) = (open.id.clone(), form.patch(focused));
        if !patch.is_empty() {
            self.crm_change(&id, patch);
        }
    }

    fn crm_send(&mut self, tx: &mut Tx) -> bool {
        let mut sent = false;
        while self.pending.is_none() && let Some((edit, action)) = self.projects.crm.queue.pop_front() {
            self.projects.crm.flying = true;
            self.submit(Edit::Crm(edit), Submitted::Crm(action), tx);
            sent = true;
        }
        sent
    }

    pub fn poll_crm(&mut self, clock: f64, tx: &mut Tx) -> bool {
        for slot in [DaySlot::New, DaySlot::Step, DaySlot::Due] {
            if self.projects.crm.day(slot).is_some_and(|day| day.read == Read::Typed && day.due <= clock) {
                self.crm_ask(slot);
            }
        }
        if std::mem::take(&mut self.projects.crm.flush) {
            let focused = tx.focused().and_then(|key| key.strip_prefix("crm-field-")).map(str::to_owned);
            self.crm_store_fields(focused.as_deref());
        }
        if let Some(wait) = self.projects.crm.wait {
            let slot = match wait { Wait::Create => DaySlot::New, Wait::Log => DaySlot::Due };
            if self.projects.crm.day(slot).is_none_or(|day| !day.waits()) {
                self.projects.crm.wait = None;
                match wait {
                    Wait::Create => self.crm_create(tx),
                    Wait::Log => self.crm_log(tx),
                }
            }
        }
        self.crm_send(tx)
    }

    /// Whether a press has to wait for a typed day; it goes on by itself (`poll_crm`).
    fn crm_waits(&mut self, slot: DaySlot, wait: Wait) -> bool {
        self.crm_ask(slot);
        let waits = self.projects.crm.day(slot).is_some_and(|day| day.waits());
        if waits {
            self.projects.crm.wait = Some(wait);
        }
        waits
    }

    pub fn crm_edited(&mut self, action: Action, outcome: &Outcome, tx: &mut Tx) {
        let crm = &mut self.projects.crm;
        crm.flying = false;
        match (action, &outcome.crm) {
            (Action::Logged(id), Some(Saved::Logged { task })) => {
                if let Some(open) = crm.open.as_mut().filter(|open| open.id == id) {
                    open.log = Log { kind: open.log.kind, ..Log::default() };
                }
                let notice = match task {
                    Some(num) => messages::desktop_crm_logged_task(num),
                    None => messages::desktop_crm_logged().into(),
                };
                // The history, which then shows the entry and its task.
                self.load(Page::Crm(CrmPage::Contact(id)));
                self.notice(notice, false);
            }
            (action, Some(Saved::Contact(contact))) => {
                crm.busy = !crm.queue.is_empty() && crm.busy;
                if !crm.queue.iter().any(|(edit, _)| matches!(edit, CrmEdit::Update { id, .. } if *id == contact.id)) {
                    crm.store(contact);
                }
                if let Some(form) = crm.open.as_mut().filter(|open| open.id == contact.id).and_then(|open| open.form.as_mut()) {
                    form.refresh(contact);
                }
                match action {
                    Action::Created => {
                        crm.create = None;
                        if let Some(Ok(list)) = &mut crm.list {
                            list.push((**contact).clone());
                        }
                        // The new row may be outside the filter that is on.
                        crm.stage = None;
                        crm.search.clear();
                        tx.focus_when_shown(row_key(&contact.id), true);
                        self.notice(messages::desktop_crm_created(&contact.name), false);
                    }
                    Action::Archived => {
                        let archived = contact.archived_at.is_some();
                        if archived && crm.open.as_ref().is_some_and(|open| open.id == contact.id) {
                            self.crm_close(tx);
                        }
                        let notice = if archived { messages::desktop_crm_archived } else { messages::desktop_crm_restored };
                        self.notice(notice(&contact.name), false);
                    }
                    Action::Changed(before) => {
                        let had = before.and_then(|before| before.next_step_task);
                        if let Some(num) = contact.next_step_task.filter(|num| Some(*num) != had) {
                            self.notice(messages::crm_task_created(num), false);
                        }
                    }
                    Action::Logged(_) => {}
                }
            }
            _ => crm.busy = false,
        }
    }

    /// Whether the message is shown where the write was made.
    pub fn crm_failed(&mut self, action: &Action, message: &str) -> bool {
        let crm = &mut self.projects.crm;
        crm.flying = false;
        crm.busy = false;
        match action {
            Action::Changed(before) => {
                let Some(before) = before else { return false };
                crm.store(before);
                if let Some(form) = crm.open.as_mut().filter(|open| open.id == before.id).and_then(|open| open.form.as_mut()) {
                    form.unsent();
                }
                false
            }
            Action::Created => match &mut crm.create {
                Some(form) => {
                    form.error = Some(message.to_owned());
                    true
                }
                None => false,
            },
            _ => false,
        }
    }

    pub fn crm_new(&mut self, tx: &mut Tx) {
        self.projects.crm.create = Some(Form::of(&Contact::default()));
        tx.focus("crm-field-name", true);
    }

    pub fn crm_create(&mut self, tx: &mut Tx) {
        let Some((project, owner)) = self.model.current_project().map(|p| p.slug.clone()).zip(self.model.data.as_ref().map(|d| d.me.handle.clone())) else { return };
        if self.projects.crm.busy {
            return;
        }
        let Some(form) = &mut self.projects.crm.create else { return };
        form.error = None;
        if form.text(Field::Name).is_empty() {
            form.error = Some(messages::desktop_crm_name_required().into());
            return tx.focus("crm-field-name", true);
        }
        if form.problem(Field::Value).is_some() {
            return tx.focus("crm-field-value", true);
        }
        if self.crm_waits(DaySlot::New, Wait::Create) {
            return;
        }
        let Some(form) = &mut self.projects.crm.create else { return };
        if matches!(form.day.read, Read::Bad(_)) {
            return tx.focus("crm-field-when", true);
        }
        form.unsent();
        let fields = ContactPatch { stage: Some(form.stage), ..form.patch(None) };
        self.crm_enqueue(CrmEdit::Create(NewContact { project, owner, fields }), Action::Created, tx);
    }

    /// Adds, logs or archives: these wait for their answer.
    fn crm_enqueue(&mut self, edit: CrmEdit, action: Action, tx: &mut Tx) {
        self.projects.crm.busy = true;
        self.projects.crm.queue.push_back((edit, action));
        self.crm_send(tx);
    }

    pub fn crm_dismiss_new(&mut self, tx: &mut Tx) {
        if !self.projects.crm.create.as_ref().is_some_and(Form::dirty) {
            self.projects.crm.create = None;
        }
        tx.blur();
    }

    pub fn crm_open(&mut self, id: &str, tx: &mut Tx) {
        self.crm_leave_contact();
        let crm = &mut self.projects.crm;
        let form = crm.contact(id).map(Form::of);
        let log = crm.logs.remove(id).unwrap_or_default();
        crm.open = Some(Open { id: id.into(), dossier: None, form, log });
        self.load(Page::Crm(CrmPage::Contact(id.into())));
        tx.focus("crm-close", false);
    }

    /// Closes the contact: its changes are sent, an entry begun is kept.
    pub fn crm_leave_contact(&mut self) {
        self.crm_store_fields(None);
        let crm = &mut self.projects.crm;
        crm.wait = None;
        let Some(open) = crm.open.take() else { return };
        if let Some(Read::Asked(text)) = open.form.map(|form| form.day.read) {
            crm.late = Some((open.id.clone(), text));
        }
        if open.log.has_text() {
            crm.logs.insert(open.id, open.log);
        }
    }

    pub fn crm_close(&mut self, tx: &mut Tx) {
        let row = self.projects.crm.open.as_ref().map(|open| row_key(&open.id));
        self.crm_leave_contact();
        match row {
            Some(row) => tx.focus_when_shown(row, false),
            None => tx.blur(),
        }
    }

    pub fn crm_archive(&mut self, id: &str, archived: bool, tx: &mut Tx) {
        if !self.projects.crm.busy {
            self.crm_enqueue(CrmEdit::Archive { id: id.into(), archived }, Action::Archived, tx);
        }
    }

    pub fn crm_log(&mut self, tx: &mut Tx) {
        let ready = self.projects.crm.open.as_ref().is_some_and(Open::can_log);
        if !ready || self.projects.crm.busy || self.crm_waits(DaySlot::Due, Wait::Log) {
            return;
        }
        let Some(open) = self.projects.crm.open.as_ref().filter(|open| open.can_log()) else { return };
        let log = &open.log;
        let text = |edit: &TextEdit| edit.text.trim().to_owned();
        let entry = LogEntry {
            contact_id: open.id.clone(),
            kind: log.kind,
            title: text(&log.title),
            summary: Some(text(&log.summary)).filter(|t| !t.is_empty()),
            meeting_id: log.meeting.as_ref().filter(|_| log.kind == Kind::Meeting).map(|m| m.id.clone()),
            next_step: Some(text(&log.step)).filter(|t| !t.is_empty()),
            next_step_on: log.due.day().map(Into::into),
        };
        let action = Action::Logged(open.id.clone());
        self.crm_enqueue(CrmEdit::Log(entry), action, tx);
    }

    /// Makes a next step typed before steps were tasks one, by saving it again.
    pub fn crm_task(&mut self, id: &str, tx: &mut Tx) {
        if let Some(step) = self.projects.crm.contact(id).and_then(|c| c.next_step.clone()) {
            self.crm_change(id, ContactPatch { next_step: Some(Some(step)), ..ContactPatch::default() });
            self.crm_send(tx);
        }
    }

    /// The contact a task is the next step of, in its project.
    pub fn crm_show(&mut self, contact: &ContactRef, tx: &mut Tx) {
        self.show_project(&contact.project, tx);
        self.show_project_tab(projects::Tab::Crm, tx);
        self.crm_open(&contact.id, tx);
    }

    pub fn crm_open_task(&mut self, num: u32, tx: &mut Tx) {
        self.crm_leave_contact();
        self.open_task(num, tx);
    }

    pub fn crm_pick(&mut self, pick: Pick, value: Option<String>, tx: &mut Tx) {
        let stage = value.as_deref().and_then(|n| n.parse::<usize>().ok()).and_then(|n| Stage::ALL.get(n)).copied();
        match (pick, stage) {
            (Pick::Stage(id), Some(stage)) => {
                if self.projects.crm.contact(&id).is_some_and(|contact| contact.stage != stage) {
                    self.crm_change(&id, ContactPatch { stage: Some(stage), ..ContactPatch::default() });
                    self.crm_send(tx);
                }
            }
            (Pick::NewStage, Some(stage)) => {
                if let Some(form) = &mut self.projects.crm.create {
                    form.stage = stage;
                }
            }
            (Pick::Meeting, _) => {
                let meeting = self.projects.crm.meetings().iter().find(|m| Some(&m.id) == value.as_ref()).cloned();
                if let Some(open) = &mut self.projects.crm.open {
                    open.log.meeting = meeting;
                }
            }
            _ => {}
        }
    }
}

fn row_key(id: &str) -> String {
    format!("crm-row-{id}")
}

/// "Fr, 9. Jan.", with the year only when it is another one.
pub fn day_text(day: &str) -> String {
    let Ok(date) = NaiveDate::parse_from_str(day, "%Y-%m-%d") else { return day.to_owned() };
    let (weekday, month) = (i18n::short_weekday(date.weekday().num_days_from_monday() as usize), i18n::short_month(date.month()));
    if date.year() == today_date().year() {
        messages::desktop_crm_day(date.day(), month, weekday)
    } else {
        messages::desktop_crm_day_year(date.day(), month, weekday, date.year())
    }
}

/// "24.500 €": whole euros without the cents.
pub fn money(cents: i64) -> String {
    let text = crate::api::time::format_money(cents, None);
    if cents % 100 == 0 { text.replacen(",00", "", 1).trim_end_matches(".00").to_owned() } else { text }
}

/// One quiet dot per stage: hollow for a lead, grey once in touch, Strom while it is moving,
/// Minze when won, faint when lost. The name carries the meaning, the dot helps scanning.
pub fn stage_dot(stage: Stage) -> El {
    let dot = el().size(8.0, 8.0).radius(4.0);
    match stage {
        Stage::Lead | Stage::Unknown => dot.border(1.5, text_3()),
        Stage::Contacted => dot.fill(text_3()),
        Stage::Meeting => dot.fill(strom().alpha(0.65)),
        Stage::Proposal => dot.fill(strom()),
        Stage::Won => dot.fill(minze()),
        Stage::Lost => dot.fill(text_3().alpha(0.3)),
    }
}

/// The stage as a button that opens the app's picker: a control in a form, plain text in a row.
pub fn stage_button(key: &str, stage: Stage, caption: &str, pick: Pick, plain: bool) -> El {
    let selected = Stage::ALL.iter().position(|s| *s == stage).unwrap_or(0);
    let button = row()
        .key(key)
        .role("button")
        .label(format!("{caption}: {}", stage.label()))
        .focusable(true)
        .press_on_return()
        .gap(7.0)
        .center_y()
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, _| s.picker = Some(Picker { pick: crate::Pick::Crm(pick.clone()), selected }))
        .child(stage_dot(stage))
        .child(label(stage.label(), if plain { META } else { META_STRONG }, text_1()));
    let down = icon(&icons::CHEVRON, 10.0, text_2()).rotate(std::f32::consts::FRAC_PI_2);
    if plain {
        // The chevron says it can be changed once the row is under the pointer.
        button.h(26.0).px(8.0).mx(-8.0).radius(8.0).hover_fill(fill_2()).child(down.group_opacity(0.0, 1.0))
    } else {
        button.h(bar::CONTROL).px(13.0).radius(999.0).apply(theme::capsule).press_scale(0.965).motion(rune::tok::motion::SNAPPY).child(down)
    }
}

/// The one chrome button of a surface, with a glyph and a width of its own.
pub fn chrome_button(state: &State, key: &str, caption: &str, glyph: Option<&'static Icon>, enabled: bool, press: fn(&mut State, &mut Tx)) -> El {
    let width = rune::text::measure(caption, &[], META_STRONG, None).0.ceil() + if glyph.is_some() { 53.0 } else { 32.0 };
    let mut button = theme::chrome_face(state.art.as_ref(), width, bar::CONTROL)
        .key(key)
        .role("button")
        .label(caption)
        .child(row().gap(7.0).center_y().children(glyph.map(|g| icon(g, 14.0, on_chrome()))).child(label(caption, META_STRONG, on_chrome())));
    if enabled {
        button = button.focusable(true).press_on_return().press_scale(0.965).motion(rune::tok::motion::SNAPPY)
            .focus_ring(2.0, 3.0, strom().alpha(0.8)).on_press_tx(press);
    } else {
        button = button.disabled(true).opacity(0.45);
    }
    button
}

/// Fewer contacts than this are read faster than searched, as on the web.
const SEARCH_FROM: usize = 8;

/// One row: the stage to look at, what all of it is worth, a search once there is enough to
/// search in, and the way to add someone.
fn toolbar(state: &State) -> El {
    let crm = &state.projects.crm;
    let caption = crm.stage.map_or(messages::desktop_crm_all(), Stage::label);
    let stages = bar::menu("crm-stages", caption, crm.stage.is_some(), crm.stage.map(stage_dot), |state| {
        let crm = &state.projects.crm;
        let count = |stage: Stage| crm.contacts().iter().filter(|c| c.stage == stage).count();
        std::iter::once(
            Item::new(messages::desktop_crm_all(), |s, _| s.projects.crm.stage = None)
                .checked(crm.stage.is_none())
                .detail(crm.contacts().len().to_string()),
        )
        .chain(Stage::ALL.into_iter().filter(|stage| crm.stage == Some(*stage) || count(*stage) > 0).map(|stage| {
            Item::new(stage.label(), move |s, _| s.projects.crm.stage = Some(stage))
                .checked(crm.stage == Some(stage))
                .mark(move || stage_dot(stage))
                .detail(count(stage).to_string())
        }))
        .collect()
    });
    // The total of all contacts; beside a filter it would read as theirs.
    let narrowed = crm.stage.is_some() || !crm.search.text.trim().is_empty();
    let total: i64 = crm.contacts().iter().filter_map(|c| c.value_cents).sum();
    let searching = crm.contacts().len() >= SEARCH_FROM || !crm.search.text.is_empty();
    bar::toolbar("crm-tools").child(stages)
        .children((total > 0 && !narrowed).then(|| row().key("crm-pipeline").px(4.0).gap(6.0).center_y()
            .child(label(messages::desktop_crm_pipeline(), META, text_2()))
            .child(label(money(total), META_STRONG, text_1()))))
        .children(searching.then(|| bar::search(&crm.search, "crm-search", messages::desktop_crm_search(), 220.0)
            .on_edit(|s: &mut State| &mut s.projects.crm.search)
            .on_input_key(|s: &mut State, event, _| {
                let clear = event.key == rune::Key::Escape && !s.projects.crm.search.text.is_empty();
                if clear {
                    s.projects.crm.search.clear();
                }
                clear
            })))
        .child(el().grow(1.0))
        .child(chrome_button(state, "crm-new", messages::desktop_crm_add(), Some(&icons::PLUS), true, State::crm_new))
}

/// What can be done with a contact from its row, by right-click or the menu key.
fn row_actions(id: &str) -> Actions {
    let id = id.to_owned();
    Actions::new(move |state| {
        let Some(contact) = state.projects.crm.contact(&id) else { return vec![] };
        let archived = contact.archived_at.is_some();
        let own = || id.clone();
        let open = own();
        let mut items = vec![Item::new(messages::desktop_crm_open(), move |s, tx| s.crm_open(&open, tx)).shortcut("list.open")];
        if let Some(num) = contact.next_step_task {
            items.push(Item::new(messages::desktop_crm_open_task(num), move |s, tx| s.crm_open_task(num, tx)));
        } else if !archived && contact.next_step.is_some() {
            let id = own();
            items.push(Item::new(messages::desktop_crm_step_task(), move |s, tx| s.crm_task(&id, tx)));
        }
        for (value, caption, copied) in [
            (&contact.email, messages::desktop_crm_copy_email(), messages::desktop_crm_email_copied as fn() -> &'static str),
            (&contact.phone, messages::desktop_crm_copy_phone(), messages::desktop_crm_phone_copied),
        ] {
            if let Some(value) = value.clone() {
                items.push(Item::new(caption, move |s, tx| {
                    tx.copy(value.clone());
                    s.notice(copied(), false);
                }));
            }
        }
        let id = own();
        items.push(Item::new(if archived { messages::desktop_crm_restore() } else { messages::desktop_crm_archive() }, move |s, tx| {
            s.crm_archive(&id, !archived, tx);
        }).disabled(state.projects.crm.busy));
        items
    })
}

fn overdue(contact: &Contact) -> bool {
    !contact.stage.closed() && contact.next_step_on.as_deref().is_some_and(|day| day < today_date().to_string().as_str())
}

fn when(contact: &Contact) -> Option<El> {
    contact.next_step_on.as_deref().map(|day| label(day_text(day), META, if overdue(contact) { glut_ink() } else { text_2() }))
}

/// When something last happened with them, what it was on hover, and how many meetings.
fn last(contact: &Contact) -> (Option<El>, Option<El>) {
    let at = super::ago(contact.last_interaction_at.as_deref()).map(|text| {
        let at = label(text, META, text_2()).truncate();
        match &contact.last_interaction_title {
            Some(title) => at.help(title),
            None => at,
        }
    });
    let meetings = (contact.meeting_count > 0).then(|| label(messages::desktop_crm_meetings(i64::from(contact.meeting_count)), META, text_3()).truncate());
    (at, meetings)
}

fn contact_row(state: &State, contact: &Contact, table: bool, neighbours: [Option<String>; 2]) -> El {
    let id = contact.id.clone();
    let stage = stage_button(&format!("crm-row-stage-{id}"), contact.stage, &messages::desktop_crm_stage_of(&contact.name), Pick::Stage(id.clone()), true);
    let value = contact.value_cents.map(|cents| label(money(cents), META, text_1()));
    let base = |e: El| {
        let opened = id.clone();
        e.key(row_key(&id))
            .role("button")
            .label(&contact.name)
            .focusable(true)
            .press_on_return()
            .w_full()
            .hover_group()
            .py(theme::roomy(11.0))
            .radius(12.0)
            .hover_fill(fill_1())
            .focus_ring(2.0, -1.0, strom().alpha(0.7))
            .on_press_tx(move |s: &mut State, tx| s.crm_open(&opened, tx))
            .on_key(move |_: &mut State, event, tx| {
                let next = match event.key {
                    rune::Key::Up => &neighbours[0],
                    rune::Key::Down => &neighbours[1],
                    _ => return false,
                };
                if let Some(next) = next {
                    tx.focus(next.clone(), true);
                    tx.scroll_into_view(next.clone());
                }
                true
            })
    };
    let (last_at, meetings) = last(contact);
    let archived = || contact.archived_at.as_ref().map(|_| label(messages::desktop_crm_archived_mark(), META, text_3()));
    let item = if table {
        // The role is in the open contact; here the company says who it is.
        let sub = contact.company.as_ref().or(contact.role.as_ref());
        // Your own contacts need no face beside them.
        let owner = contact.owner.as_ref().and_then(|o| {
            let data = state.model.data.as_ref()?;
            data.actor(None, o.handle.as_deref()).filter(|owner| owner.id != data.me.id)
        });
        let mut next = col().grow(1.7).w(0.0).min_w(0.0).gap(1.0);
        if let Some(step) = &contact.next_step {
            next = next.child(label(step, META, text_1()).wrap().max_lines(2));
        }
        base(row().gap(16.0).items_start())
            .child(col().grow(1.3).w(0.0).min_w(0.0).gap(1.0)
                .child(row().w_full().gap(8.0).center_y()
                    .child(label(&contact.name, STRONG, text_1()).truncate().shrink().min_w(0.0))
                    .children(archived()))
                .children(sub.map(|sub| label(sub, META, text_2()).truncate())))
            .child(row().w(STAGE_W).child(stage))
            .child(next.children(when(contact)))
            .child(col().w(LAST_W).gap(1.0)
                .child(last_at.unwrap_or_else(|| label("–", META, text_3())))
                .children(meetings))
            .child(col().w(VALUE_W).items_end().gap(4.0).children(value)
                .children(owner.map(|owner| avatar(Some(owner), 18.0).help(owner.display()))))
    } else {
        let mut head = row().grow(1.0).w(0.0).min_w(0.0).gap(8.0).center_y()
            .child(label(&contact.name, STRONG, text_1()).truncate().shrink().min_w(80.0));
        if let Some(company) = &contact.company {
            head = head.child(label(company, META, text_2()).truncate().shrink().min_w(0.0));
        }
        head = head.children(archived());
        let mut item = base(col().gap(5.0))
            .child(row().w_full().gap(10.0).center_y().child(head).child(stage).children(value));
        if contact.next_step.is_some() || contact.next_step_on.is_some() {
            item = item.child(row().w_full().gap(12.0).items_start()
                .child(label(contact.next_step.as_deref().unwrap_or_default(), META, text_1()).grow(1.0).w(0.0).min_w(0.0).wrap().max_lines(2))
                .children(when(contact)));
        }
        if last_at.is_some() {
            item = item.child(row().w_full().gap(12.0).justify_end().children(meetings).children(last_at));
        }
        item
    };
    row_actions(&contact.id).menu(item)
}

const STAGE_W: f32 = 104.0;
const LAST_W: f32 = 98.0;
const VALUE_W: f32 = 84.0;

/// The CRM tab of a project's page; `width` is what the page's column leaves it.
pub fn view(state: &State, width: f32) -> El {
    let crm = &state.projects.crm;
    let page = col().key("crm").w_full();
    let contacts = match &crm.list {
        None => return page.child(label(messages::desktop_crm_loading(), BODY, text_2()).role("status").py(24.0)),
        Some(Err(error)) => {
            return page.child(col().key("crm-error").w_full().py(48.0).gap(12.0).items_center()
                .child(label(messages::desktop_crm_load_failed(), LEDE, text_1()).role("alert"))
                .child(label(error.one_line(), META, text_2()).wrap())
                .child(ghost("crm-retry", messages::desktop_crm_retry(), None, |s, _| {
                    s.projects.crm.list = None;
                    s.load_crm();
                })));
        }
        Some(Ok(contacts)) => contacts,
    };
    if contacts.is_empty() && !crm.archived {
        let name = state.model.current_project().map_or("", |p| p.name.as_str());
        return page.child(col().key("crm-empty").w_full().py(48.0).gap(18.0).items_center()
            .child(col().max_w(480.0).gap(4.0).items_center()
                .child(label(messages::desktop_crm_empty(name), LEDE, text_1()).wrap().align(rune::Align::Center))
                .child(label(messages::desktop_crm_empty_hint(), BODY, text_2()).wrap().align(rune::Align::Center)))
            .child(chrome_button(state, "crm-new", messages::desktop_crm_add_first(), Some(&icons::PLUS), true, State::crm_new)))
            .child(row().justify_center().child(archived_button(crm)));
    }
    let table = width >= TABLE_MIN;
    let rows = crm.rows();
    let mut list = col().key("crm-list").w_full();
    if table && !rows.is_empty() {
        let head = |text: &str| label(text, EYEBROW, text_3());
        list = list.child(row().w_full().pb(8.0).gap(16.0)
            .child(head(messages::desktop_crm_person()).grow(1.3).w(0.0))
            .child(head(messages::desktop_crm_stage()).w(STAGE_W))
            .child(head(messages::desktop_crm_next()).grow(1.7).w(0.0))
            .child(head(messages::desktop_crm_last()).w(LAST_W))
            .child(row().w(VALUE_W).justify_end().child(head(messages::desktop_crm_value()))));
    }
    for (index, contact) in rows.iter().enumerate() {
        if index > 0 || table {
            list = list.child(el().w_full().h(1.0).fill(line()));
        }
        let key = |at: Option<usize>| at.and_then(|at| rows.get(at)).map(|c| row_key(&c.id));
        list = list.child(contact_row(state, contact, table, [key(index.checked_sub(1)), key(Some(index + 1))]));
    }
    if rows.is_empty() {
        let filtered = crm.stage.is_some() || !crm.search.text.trim().is_empty();
        list = list.child(col().key("crm-no-match").w_full().py(40.0).gap(12.0).items_center()
            .child(label(messages::desktop_crm_no_match(), LEDE, text_2()))
            .children(filtered.then(|| ghost("crm-clear", messages::desktop_crm_clear_filter(), None, |s, _| {
                s.projects.crm.stage = None;
                s.projects.crm.search.clear();
            }))));
    }
    page.child(toolbar(state)).child(list).child(archive_toggle(crm))
}

fn archive_toggle(crm: &Crm) -> El {
    col().w_full().child(el().w_full().h(1.0).fill(line())).child(row().pt(10.0).child(archived_button(crm)))
}

fn archived_button(crm: &Crm) -> El {
    let caption = if crm.archived { messages::desktop_crm_hide_archived() } else { messages::desktop_crm_show_archived() };
    ghost("crm-archived", caption, None, |s, _| {
        s.projects.crm.archived = !s.projects.crm.archived;
        s.load_crm();
    })
}

pub mod scenes {
    use super::*;

    fn show(state: &mut State) {
        let tx = &mut Tx::default();
        state.show_project("farnquadrat", tx);
        state.show_project_tab(projects::Tab::Crm, tx);
    }

    pub fn list(state: &mut State) {
        show(state);
    }

    pub fn contact(state: &mut State) {
        show(state);
        state.crm_open("crm-1", &mut Tx::default());
    }

    pub fn archived(state: &mut State) {
        show(state);
        state.projects.crm.archived = true;
        state.load_crm();
    }

    /// A call and what comes next, about to be logged.
    pub fn log(state: &mut State) {
        contact(state);
        if let Some(open) = &mut state.projects.crm.open {
            open.log.kind = Kind::Call;
            open.log.title.replace_text(messages::desktop_mock_crm_log_call());
            open.log.step.replace_text(messages::desktop_mock_crm_step_documents());
        }
    }

    pub fn new(state: &mut State) {
        show(state);
        state.crm_new(&mut Tx::default());
    }

    pub fn empty(state: &mut State) {
        if let Some(mock) = &mut state.mock {
            mock.crm.clear();
        }
        show(state);
    }

    pub fn error(state: &mut State) {
        if let Some(mock) = &mut state.mock {
            mock.crm.offline = true;
        }
        show(state);
    }

    pub fn loading(state: &mut State) {
        show(state);
        state.projects.crm.list = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Api;

    fn crm_state() -> (State, Tx) {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        state.model.data = mock.snapshot().ok();
        state.mock = Some(mock);
        scenes::list(&mut state);
        (state, Tx::default())
    }

    fn server(state: &mut State, id: &str) -> Dossier {
        let page = Page::Crm(CrmPage::Contact(id.into()));
        match state.mock.as_mut().unwrap().load(&page) {
            Ok(Loaded::Crm(CrmData::Contact(dossier))) => *dossier,
            other => panic!("{other:?}"),
        }
    }

    fn type_into(state: &mut State, field: Field, text: &str) {
        let form = state.projects.crm.open.as_mut().unwrap().form.as_mut().unwrap();
        form.texts[field as usize].replace_text(text);
    }

    fn type_day(state: &mut State, slot: DaySlot, text: &str, tx: &mut Tx) {
        state.projects.crm.day_edit(slot).replace_text(text);
        state.crm_day_typed(slot, tx);
    }

    #[test]
    fn a_field_typed_back_while_its_write_is_on_the_way_keeps_the_newer_text() {
        let (mut state, _) = crm_state();
        let id = state.projects.crm.rows()[0].id.clone();
        let mut contact = server(&mut state, &id).contact;
        let mut form = Form::of(&contact);
        let before = form.text(Field::Company).to_owned();
        form.texts[Field::Company as usize].replace_text("Neue Firma");
        assert_eq!(form.patch(None).company, Some(Some("Neue Firma".into())));
        form.texts[Field::Company as usize].replace_text(&before);
        // Closed before the first write came back: the newer text is sent as well.
        assert_eq!(form.patch(None).company, Some(Some(before.clone())));
        contact.company = Some("Neue Firma".into());
        form.refresh(&contact);
        contact.company = Some(before.clone()).filter(|c| !c.is_empty());
        form.refresh(&contact);
        assert_eq!(form.text(Field::Company), before);

        // Typed back but not sent yet when the first write returns: it stays, and goes out next.
        form.texts[Field::Company as usize].replace_text("Neue Firma");
        form.patch(None);
        form.texts[Field::Company as usize].replace_text(&before);
        contact.company = Some("Neue Firma".into());
        form.refresh(&contact);
        assert_eq!(form.text(Field::Company), before);
        assert_eq!(form.patch(None).company, Some(Some(before)));
    }

    #[test]
    fn the_list_puts_the_next_date_first_and_narrows_by_stage_and_words() {
        let (mut state, _) = crm_state();
        let names = |state: &State| state.projects.crm.rows().iter().map(|c| c.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&state), ["Henrik Aumann", "Marlene Voss", "Aylin Demir", "Paul Reinders", "Sofia Lenz", "Timo Kessler"]);
        state.projects.crm.search.replace_text("bühne  PAUL");
        assert_eq!(names(&state), ["Paul Reinders"]);
        state.projects.crm.search.clear();
        state.projects.crm.stage = Some(Stage::Lead);
        assert_eq!(names(&state), ["Aylin Demir"]);
        state.projects.crm.stage = None;
        state.projects.crm.archived = true;
        state.load_crm();
        assert_eq!(names(&state).last().map(String::as_str), Some("Ruth Albers"));
    }

    #[test]
    fn a_contact_carries_its_last_activity_from_the_server_into_the_list() {
        // As `/api/v1/crm/contacts` answers (packages/core/src/crm.ts).
        let row = |at: &str| serde_json::from_str::<Contact>(&format!(
            r#"{{"id":"c","name":"Ida Holm","stage":"lead","lastInteractionAt":{at},"lastInteractionTitle":null,"meetingCount":2}}"#
        )).unwrap();
        let day = (chrono::Utc::now() - chrono::TimeDelta::days(3)).to_rfc3339();
        let contact = row(&format!("\"{day}\""));
        assert_eq!((contact.last_interaction_at.as_deref(), contact.meeting_count), (Some(day.as_str()), 2));
        assert_eq!(super::ago(row("null").last_interaction_at.as_deref()), None);

        // Something logged just now is the last activity, in the list behind the contact too.
        let (mut state, mut tx) = crm_state();
        let listed = |state: &State| state.projects.crm.contacts().iter().find(|c| c.id == "crm-3").unwrap().clone();
        assert!(listed(&state).last_interaction_at.is_none());
        state.crm_open("crm-3", &mut tx);
        state.projects.crm.open.as_mut().unwrap().log.title.replace_text("Erstes Treffen");
        state.crm_log(&mut tx);
        assert!(listed(&state).last_interaction_at.is_some());
        assert_eq!(listed(&state).meeting_count, 1);
    }

    #[test]
    fn a_stage_change_shows_at_once_and_goes_back_when_refused() {
        let (mut state, mut tx) = crm_state();
        let stage = |state: &State| state.projects.crm.contact("crm-3").unwrap().stage;
        state.crm_pick(Pick::Stage("crm-3".into()), Some("3".into()), &mut tx);
        assert_eq!(stage(&state), Stage::Proposal);
        assert_eq!(server(&mut state, "crm-3").contact.stage, Stage::Proposal);

        state.mock.as_mut().unwrap().crm.offline = true;
        state.crm_change("crm-3", ContactPatch { stage: Some(Stage::Won), ..ContactPatch::default() });
        assert_eq!(stage(&state), Stage::Won, "shown before the server answers");
        state.crm_send(&mut tx);
        assert_eq!(stage(&state), Stage::Proposal);
        assert!(state.error.is_some());
    }

    #[test]
    fn fields_are_stored_when_left_and_unreadable_ones_stay_here() {
        let (mut state, mut tx) = crm_state();
        state.crm_open("crm-1", &mut tx);
        type_into(&mut state, Field::Value, "20k");
        type_into(&mut state, Field::Phone, "");
        type_into(&mut state, Field::Name, "  ");
        type_day(&mut state, DaySlot::Step, "morgen", &mut tx);
        state.crm_field_left();
        state.poll_crm(1.0, &mut tx);
        state.poll_crm(2.0, &mut tx);
        let stored = server(&mut state, "crm-1").contact;
        let tomorrow = (today_date() + chrono::Days::new(1)).to_string();
        assert_eq!((stored.value_cents, stored.phone, stored.next_step_on), (Some(2_000_000), None, Some(tomorrow)));
        assert_eq!(stored.name, "Marlene Voss", "an empty name is not sent");
        let form = state.projects.crm.open.as_ref().unwrap().form.as_ref().unwrap();
        assert_eq!(form.text(Field::Value), "20.000\u{a0}€");
        assert!(form.problem(Field::Name).is_some());

        // Closing stores what was typed last, also a day nobody had read yet.
        type_into(&mut state, Field::Notes, "Neue Notiz");
        type_day(&mut state, DaySlot::Step, "übermorgen", &mut tx);
        state.crm_close(&mut tx);
        state.poll_crm(3.0, &mut tx);
        let stored = server(&mut state, "crm-1").contact;
        assert_eq!(stored.notes.as_deref(), Some("Neue Notiz"));
        assert_eq!(stored.next_step_on, Some((today_date() + chrono::Days::new(2)).to_string()));
        assert!(!state.projects.crm.unsaved());
    }

    #[test]
    fn a_reload_keeps_what_is_being_typed() {
        let (mut state, mut tx) = crm_state();
        state.crm_open("crm-1", &mut tx);
        type_into(&mut state, Field::Step, "Halb getippt");
        let patch = ContactPatch { next_step: Some(Some("Von anderswo".into())), company: Some(Some("Neue Firma".into())), ..ContactPatch::default() };
        state.mock.as_mut().unwrap().edit(Edit::Crm(CrmEdit::Update { id: "crm-1".into(), patch })).unwrap();
        state.load_crm();
        let form = state.projects.crm.open.as_ref().unwrap().form.as_ref().unwrap();
        assert_eq!((form.text(Field::Step), form.text(Field::Company)), ("Halb getippt", "Neue Firma"));
    }

    fn task(state: &State, num: u32) -> crate::api::Task {
        state.model.data.as_ref().unwrap().tasks.iter().find(|t| t.num == num).unwrap().clone()
    }

    #[test]
    fn the_next_step_is_one_task_that_both_sides_edit() {
        let (mut state, mut tx) = crm_state();
        // Typed before steps were tasks: text until somebody saves it.
        assert_eq!(server(&mut state, "crm-3").contact.next_step_task, None);
        state.crm_task("crm-3", &mut tx);
        let made = server(&mut state, "crm-3").contact;
        let first = task(&state, made.next_step_task.unwrap());
        assert_eq!((Some(&first.title), &first.due_on), (made.next_step.as_ref(), &made.next_step_on));
        assert_eq!(first.project.as_deref(), Some("farnquadrat"));

        state.crm_open("crm-3", &mut tx);
        type_into(&mut state, Field::Step, "Vertrag schicken");
        type_day(&mut state, DaySlot::Step, "morgen", &mut tx);
        state.crm_field_left();
        state.poll_crm(1.0, &mut tx);
        let changed = task(&state, first.num);
        let tomorrow = (today_date() + chrono::Days::new(1)).to_string();
        assert_eq!((changed.title.as_str(), changed.due_on.as_deref()), ("Vertrag schicken", Some(tomorrow.as_str())));
        assert_eq!(server(&mut state, "crm-3").contact.next_step_task, Some(first.num));

        // From the contact to its task and back.
        state.crm_open_task(first.num, &mut tx);
        let contact = state.panel.as_ref().unwrap().task.contact.clone().unwrap();
        assert_eq!((contact.id.as_str(), contact.name.as_str()), ("crm-3", "Aylin Demir"));
        state.crm_show(&contact, &mut tx);
        assert!(state.panel.is_none() && state.projects.crm.open.as_ref().is_some_and(|open| open.id == "crm-3"));

        state.task_status(changed, crate::api::Status::Done, &mut tx);
        let done = server(&mut state, "crm-3").contact;
        assert_eq!((done.next_step, done.next_step_on, done.next_step_task), (None, None, None));
    }

    #[test]
    fn a_logged_meeting_moves_the_stage_and_replaces_the_next_step() {
        let (mut state, mut tx) = crm_state();
        state.crm_task("crm-3", &mut tx);
        let old = server(&mut state, "crm-3").contact.next_step_task.unwrap();
        state.crm_open("crm-4", &mut tx);
        state.projects.crm.open.as_mut().unwrap().log.title.replace_text("Erstes Treffen");
        type_day(&mut state, DaySlot::Due, "2030-01-15", &mut tx);
        state.crm_log(&mut tx);
        assert!(server(&mut state, "crm-4").interactions.is_empty(), "a day needs its step");

        state.crm_open("crm-3", &mut tx);
        let log = &mut state.projects.crm.open.as_mut().unwrap().log;
        log.title.replace_text("Erstes Treffen");
        log.step.replace_text("Muster schicken");
        type_day(&mut state, DaySlot::Due, "2030-01-15", &mut tx);
        state.crm_log(&mut tx);
        let dossier = server(&mut state, "crm-3");
        assert_eq!((dossier.contact.stage, dossier.interactions[0].title.as_str()), (Stage::Meeting, "Erstes Treffen"));
        assert_eq!(dossier.contact.next_step.as_deref(), Some("Muster schicken"));
        assert_eq!(dossier.contact.next_step_task, dossier.interactions[0].task_num);
        let new = task(&state, dossier.contact.next_step_task.unwrap());
        assert_eq!((new.title.as_str(), new.due_on.as_deref()), ("Muster schicken", Some("2030-01-15")));
        assert!(new.num != old && state.model.data.as_ref().unwrap().tasks.iter().all(|t| t.num != old), "the old one is off every list");
        assert!(state.projects.crm.open.as_ref().unwrap().log.title.text.is_empty());
    }

    #[test]
    fn a_contact_is_added_archived_and_restored() {
        let (mut state, mut tx) = crm_state();
        state.crm_new(&mut tx);
        state.crm_create(&mut tx);
        assert!(state.projects.crm.create.as_ref().is_some_and(|form| form.error.is_some()), "a contact needs a name");
        let form = state.projects.crm.create.as_mut().unwrap();
        form.texts[Field::Name as usize].replace_text("Ida Holm");
        form.texts[Field::Value as usize].replace_text("1.200,50");
        form.stage = Stage::Contacted;
        type_day(&mut state, DaySlot::New, "irgendwann", &mut tx);
        state.crm_create(&mut tx);
        assert!(state.projects.crm.create.is_some(), "a day nobody can read is not dropped");
        type_day(&mut state, DaySlot::New, "heute", &mut tx);
        state.crm_create(&mut tx);
        assert!(state.projects.crm.create.is_none());
        let added = state.projects.crm.contacts().iter().find(|c| c.name == "Ida Holm").unwrap().clone();
        assert_eq!((added.stage, added.value_cents, added.next_step_on), (Stage::Contacted, Some(120_050), Some(today_date().to_string())));

        state.crm_open(&added.id, &mut tx);
        state.crm_archive(&added.id, true, &mut tx);
        assert!(state.projects.crm.open.is_none() && state.projects.crm.contact(&added.id).is_none());
        state.projects.crm.archived = true;
        state.load_crm();
        state.crm_archive(&added.id, false, &mut tx);
        assert!(server(&mut state, &added.id).contact.archived_at.is_none());
    }

    #[test]
    fn an_entry_begun_is_there_when_the_contact_opens_again() {
        let (mut state, mut tx) = crm_state();
        state.crm_open("crm-1", &mut tx);
        state.projects.crm.open.as_mut().unwrap().log.title.replace_text("Angefangen");
        state.crm_close(&mut tx);
        state.crm_open("crm-2", &mut tx);
        assert!(state.projects.crm.open.as_ref().unwrap().log.title.text.is_empty());
        state.crm_open("crm-1", &mut tx);
        assert_eq!(state.projects.crm.open.as_ref().unwrap().log.title.text, "Angefangen");
    }
}
