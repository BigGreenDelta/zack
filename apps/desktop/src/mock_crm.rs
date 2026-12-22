//! The demo's contacts: invented people around the project Farnquadrat, in every stage, with
//! the history of one of them, and the server's rules for writes.

use super::*;
use crate::api::crm::*;
use chrono::{Days, Local};

pub struct MockCrm {
    /// Each contact with the slug of its project.
    contacts: Vec<(String, Dossier)>,
    meetings: Vec<MeetingRef>,
    /// Every request fails, as without a connection.
    pub offline: bool,
}

fn person(handle: &str, name: &str) -> Option<Person> {
    Some(Person { handle: Some(handle.into()), name: Some(name.into()) })
}

fn on(days: i64) -> Option<String> {
    let today = Local::now().date_naive();
    let day = if days < 0 { today - Days::new(days.unsigned_abs()) } else { today + Days::new(days.unsigned_abs()) };
    Some(day.to_string())
}

impl MockCrm {
    pub fn seed() -> Self {
        let text = |value: &str| Some(value.to_owned()).filter(|v| !v.is_empty());
        let contact = |id: &str, name: &str, company: &str, role: &str, stage, euros: i64, step: &str, step_on, owner| Contact {
            id: id.into(),
            name: name.into(),
            company: text(company),
            role: text(role),
            stage,
            value_cents: (euros > 0).then_some(euros * 100),
            next_step: text(step),
            next_step_on: step_on,
            owner,
            ..Contact::default()
        };
        let (toni, mara) = (person("toni", "Toni Hartwig"), person("mara", "Mara Lindqvist")); // i18n-ignore: fictional names
        let mut marlene = contact("crm-1", "Marlene Voss", messages::desktop_mock_crm_company_stage(), messages::desktop_mock_crm_role_technical(), // i18n-ignore: fictional names
            Stage::Proposal, 18_500, messages::desktop_mock_crm_step_proposal(), on(2), toni.clone());
        marlene.email = text("marlene.voss@example.test");
        marlene.phone = text("+49 30 5550 142");
        marlene.notes = text(messages::desktop_mock_crm_notes_proposal());
        marlene.last_interaction_title = text(messages::desktop_mock_crm_log_sent());
        marlene.last_interaction_at = Some((Utc::now() - TimeDelta::days(1)).to_rfc3339());
        marlene.meeting_count = 1;
        let mut archived = contact("crm-7", "Ruth Albers", "Lichtverleih Nordhang", "", Stage::Contacted, 0, "", None, mara.clone()); // i18n-ignore: fictional names
        archived.archived_at = Some(Utc::now().to_rfc3339());
        let entry = |id: &str, days: i64, kind, title: &str, author: &Option<Person>| Interaction {
            id: id.into(),
            kind,
            title: title.into(),
            occurred_at: (Utc::now() - TimeDelta::days(days)).to_rfc3339(),
            author: author.clone(),
            ..Interaction::default()
        };
        let mut trial = entry("log-2", 6, Kind::Meeting, messages::desktop_mock_crm_log_trial(), &toni);
        trial.summary = text(messages::desktop_mock_crm_log_trial_summary());
        trial.meeting_title = text(messages::desktop_mock_crm_meeting_title());
        let history = vec![
            entry("log-1", 1, Kind::Email, messages::desktop_mock_crm_log_sent(), &toni),
            trial,
            entry("log-3", 13, Kind::Call, messages::desktop_mock_crm_log_call(), &mara),
            entry("log-4", 41, Kind::Note, messages::desktop_mock_crm_log_first(), &toni),
        ];
        let mut contacts = vec![
            contact("crm-2", "Henrik Aumann", messages::desktop_mock_crm_company_house(), messages::desktop_mock_crm_role_events(), // i18n-ignore: fictional names
                Stage::Meeting, 9_600, messages::desktop_mock_crm_step_rehearsal(), on(-1), mara.clone()),
            contact("crm-3", "Aylin Demir", "Studio Zwielicht", messages::desktop_mock_crm_role_light(), // i18n-ignore: fictional names
                Stage::Lead, 0, messages::desktop_mock_crm_step_documents(), on(6), toni.clone()),
            contact("crm-4", "Paul Reinders", messages::desktop_mock_crm_company_free(), "", Stage::Contacted, 4_200, "", None, toni.clone()), // i18n-ignore: fictional names
            contact("crm-5", "Sofia Lenz", messages::desktop_mock_crm_company_festival(), messages::desktop_mock_crm_role_purchasing(), // i18n-ignore: fictional names
                Stage::Won, 32_000, messages::desktop_mock_crm_step_handover(), on(24), mara),
            contact("crm-6", "Timo Kessler", "Halbmond Eventtechnik", messages::desktop_mock_crm_role_manager(), Stage::Lost, 7_800, "", None, toni), // i18n-ignore: fictional names
            archived,
        ];
        // Henrik and Sofia: what the list says about them, without a history of their own.
        for (at, days, meetings) in [(0, 9, 3), (3, 75, 0)] {
            contacts[at].last_interaction_at = Some((Utc::now() - TimeDelta::days(days)).to_rfc3339());
            contacts[at].meeting_count = meetings;
        }
        let project = || "farnquadrat".to_owned();
        Self {
            contacts: std::iter::once((project(), Dossier { contact: marlene, interactions: history, meetings: Vec::new() }))
                .chain(contacts.into_iter().map(|contact| (project(), Dossier { contact, ..Dossier::default() })))
                .collect(),
            meetings: vec![MeetingRef {
                id: "m-lichtprobe".into(),
                title: messages::desktop_mock_crm_meeting_title().into(),
                started_at: Some((Utc::now() - TimeDelta::days(6)).to_rfc3339()),
            }],
            offline: false,
        }
    }

    pub fn clear(&mut self) {
        self.contacts.clear();
    }

    fn answer(&self) -> Result<()> {
        if self.offline { Err(ApiError::local(messages::desktop_mock_crm_unavailable())) } else { Ok(()) }
    }

    fn find(&mut self, id: &str) -> Result<&mut (String, Dossier)> {
        self.contacts.iter_mut().find(|(_, d)| d.contact.id == id).ok_or_else(|| ApiError::local(messages::desktop_mock_crm_missing()))
    }
}

impl Mock {
    pub(super) fn load_crm(&mut self, page: &CrmPage) -> Result<CrmData> {
        self.crm.answer()?;
        Ok(match page {
            CrmPage::Contacts { project, archived } => CrmData::Contacts(
                self.crm.contacts.iter()
                    .filter(|(slug, d)| slug == project && (*archived || d.contact.archived_at.is_none()))
                    .map(|(_, d)| d.contact.clone())
                    .collect(),
            ),
            CrmPage::Contact(id) => {
                let meetings = self.crm.meetings.clone();
                CrmData::Contact(Box::new(Dossier { meetings, ..self.crm.find(id)?.1.clone() }))
            }
            CrmPage::Day(_, text) => CrmData::Day(date_words(text).and_then(|found| found.date)),
        })
    }

    pub(super) fn edit_crm(&mut self, edit: CrmEdit) -> Result<Outcome> {
        self.crm.answer()?;
        let saved = match edit {
            CrmEdit::Create(new) => {
                let mut contact = Contact { id: format!("crm-{}", self.crm.contacts.len() + 1), ..Contact::default() };
                new.fields.apply(&mut contact);
                contact.owner = self.data.actor(None, Some(&new.owner)).and_then(|a| person(&a.handle, &a.name));
                self.crm.contacts.push((new.project, Dossier { contact: contact.clone(), ..Dossier::default() }));
                Saved::Contact(Box::new(contact))
            }
            CrmEdit::Update { id, patch } => {
                let contact = &mut self.crm.find(&id)?.1.contact;
                patch.apply(contact);
                Saved::Contact(Box::new(contact.clone()))
            }
            CrmEdit::Archive { id, archived } => {
                let contact = &mut self.crm.find(&id)?.1.contact;
                contact.archived_at = archived.then(|| Utc::now().to_rfc3339());
                Saved::Contact(Box::new(contact.clone()))
            }
            CrmEdit::Log(entry) => {
                let project = {
                    let (project, dossier) = self.crm.find(&entry.contact_id)?;
                    if dossier.contact.archived_at.is_some() {
                        return Err(ApiError::local(messages::desktop_mock_crm_restore_first()));
                    }
                    project.clone()
                };
                let task = match entry.create_follow_up_task {
                    Some(follow) => {
                        let num = self.next;
                        self.edit(Edit::Create(NewTask { title: follow.title, project: Some(project), due_on: follow.due_on, ..NewTask::default() }))?;
                        Some(num)
                    }
                    None => None,
                };
                let me = person(&self.data.me.handle, &self.data.me.name);
                let meeting_title = entry.meeting_id.and_then(|id| self.crm.meetings.iter().find(|m| m.id == id).map(|m| m.title.clone()));
                let dossier = &mut self.crm.find(&entry.contact_id)?.1;
                if entry.kind == Kind::Meeting && matches!(dossier.contact.stage, Stage::Lead | Stage::Contacted) {
                    dossier.contact.stage = Stage::Meeting;
                }
                dossier.contact.last_interaction_title = Some(entry.title.clone());
                dossier.contact.last_interaction_at = Some(Utc::now().to_rfc3339());
                dossier.contact.meeting_count += u32::from(entry.kind == Kind::Meeting);
                dossier.interactions.insert(0, Interaction {
                    id: format!("log-new-{}", dossier.interactions.len()),
                    kind: entry.kind,
                    title: entry.title,
                    summary: entry.summary,
                    occurred_at: Utc::now().to_rfc3339(),
                    meeting_title,
                    task_num: task,
                    author: me,
                });
                Saved::Logged { task }
            }
        };
        Ok(Outcome { crm: Some(saved), ..Outcome::default() })
    }
}
