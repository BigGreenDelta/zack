use crate::i18n::messages;
use super::pages::{page, scroller};
use super::*;
use super::context::Item;
use crate::{
    Submitted,
    api::{
        Edit, HistoryEvent, Page, Priority, Snapshot, Status, Task,
        history::{HistoryFilter, HistoryPage, HistoryQuery},
        weight_label,
    },
    desktop,
};
use serde_json::Value;
use std::collections::HashSet;


/// One German sentence per change, as the web's history/describe.ts writes them.
/// What an audit entry says after the actor's name, one quiet line of context and the task it leads to.
/// Mirrors `apps/web/src/history/describe.ts`: it reads the op and the before/after snapshots, whose
/// references are ids (`assigneeId`, `taskId`, `projectId`) resolved against the loaded snapshot.
struct Described {
    text: String,
    detail: Option<String>,
    num: Option<u32>,
}

/// What an entity is called after "changed", as the web's `entityKey`. `None` is bookkeeping:
/// it means nothing to a person and stays out of the list.
fn noun(entity: &str) -> Option<&'static str> {
    Some(match entity {
        "task" => messages::desktop_history_a_task(),
        "comment" => messages::desktop_history_a_comment(),
        "project" => messages::desktop_history_a_project(),
        "doc" => messages::desktop_history_a_document(),
        "timeline" => messages::desktop_history_a_timeline_entry(),
        "actor" => messages::desktop_history_a_profile(),
        "source" => messages::desktop_history_a_source(),
        "task_link" => messages::desktop_history_a_link(),
        "api_token" => messages::desktop_history_a_token(),
        "agent_run" => messages::web_history_entity_agent_run(),
        "file" => messages::desktop_history_a_file(),
        "idea" => messages::web_history_entity_idea(),
        "assumption" => messages::web_history_entity_assumption(),
        "experiment" => messages::web_history_entity_experiment(),
        "evidence" => messages::web_history_entity_evidence(),
        "playbook" => messages::web_history_entity_playbook(),
        "idea_vote" => messages::web_history_entity_idea_vote(),
        "idea_rating" => messages::web_history_entity_idea_rating(),
        "idea_round" => messages::web_history_entity_idea_round(),
        "idea_round_vote" => messages::web_history_entity_idea_round_vote(),
        "idea_comment" => messages::web_history_entity_idea_comment(),
        "asset" => messages::web_history_entity_asset(),
        "asset_metric" => messages::web_history_entity_asset_metric(),
        "portfolio_link" => messages::web_history_entity_portfolio_link(),
        "portfolio_suggestion" => messages::web_history_entity_portfolio_suggestion(),
        "win" => messages::web_history_entity_win(),
        "routine" => messages::web_history_entity_routine(),
        "routine_run" => messages::web_history_entity_routine_run(),
        "invitation" => messages::web_history_entity_invitation(),
        "meeting" => messages::web_history_entity_meeting(),
        "meeting_proposal" => messages::web_history_entity_meeting_proposal(),
        "meeting_series" => messages::web_history_entity_meeting_series(),
        "meeting_connection" => messages::web_history_entity_meeting_connection(),
        "meeting_setting" => messages::web_history_entity_meeting_setting(),
        "client" => messages::web_history_entity_client(),
        "time_entry" => messages::web_history_entity_time_entry(),
        "time_week" => messages::web_history_entity_time_week(),
        "time_settings" => messages::web_history_entity_time_settings(),
        "time_preference" => messages::web_history_entity_time_preference(),
        "time_favourite" => messages::web_history_entity_time_favourite(),
        "time_absence" => messages::web_history_entity_time_absence(),
        "worker" => messages::web_history_entity_worker(),
        "request" => messages::web_history_entity_request(),
        "request_secret" => messages::web_history_entity_request_secret(),
        "doc_entry" => messages::web_history_entity_doc_entry(),
        "doc_suggestion" => messages::web_history_entity_doc_suggestion(),
        "memory_settings" => messages::web_history_entity_memory_settings(),
        "memory_import" => messages::web_history_entity_memory_import(),
        "workspace_area" | "workspace_settings" => messages::web_history_entity_settings(),
        "workspace_setting" | "ai_tier" => messages::web_history_entity_ai_settings(),
        "agent_connection" => messages::web_history_entity_agent_connection(),
        "push_subscription" => messages::web_history_entity_push_device(),
        "removed_login" => messages::web_history_entity_login(),
        "key_access" | "key_version" | "key_group" | "key_bundle" | "key_lease" | "ssh_registration" => messages::web_history_key_akey(),
        // Added on the server since this app was built: say the least that is true.
        entity if !matches!(entity, "time_runaway_alert" | "time_suggestion_dismissal" | "doc_link" | "doc_pin" | "memory_digest" | "memory_upkeep_run" | "inbox_item") => messages::web_history_entity_settings(),
        _ => return None,
    })
}

/// Whether an event tells a person anything (the web's `worthShowing`).
fn worth_showing(event: &HistoryEvent) -> bool {
    if event.keys.is_some() || matches!(event.op.as_str(), "inbox.clear" | "doc.pin") {
        return true;
    }
    match event.op.as_str() {
        // Cards and alerts the nightly sweep moves along with its tasks.
        "sweep" => event.entity == "task",
        // Reading a source is one entry: that it was added, not each step after.
        "source.ingest" | "source.voice" => event.entity != "source" || !event.before.is_object(),
        _ => noun(&event.entity).is_some(),
    }
}

fn describe(
    event: &HistoryEvent,
    data: Option<&crate::api::Snapshot>,
    index: &[Task],
) -> Described {
    if let Some(keys) = &event.keys {
        use crate::i18n::messages;
        let field = |key| keys.get(key).and_then(Value::as_str);
        if let (Some(agent), Some(end)) = (field("handle"), field("until")) {
            let named = keys.get("named").and_then(Value::as_bool) == Some(true);
            let machine = match field("machine").map(|name| if named { name.to_owned() } else { super::connection_name(name) }) {
                Some(machine) if keys.get("installation").and_then(Value::as_bool) == Some(false) => messages::key_extensions_reported_machine(machine),
                Some(machine) => machine,
                None => messages::key_extensions_any_machine().into(),
            };
            let until = super::keys::until(end);
            let text = if let Some(origin) = field("originId") {
                messages::key_extensions_history_extended(agent, machine, origin, until)
            } else {
                let names: Vec<_> = keys.get("names").and_then(Value::as_array).into_iter().flatten()
                    .filter_map(Value::as_str).collect();
                messages::key_extensions_history_released(names.join(", "), messages::key_extensions_history_target(agent, machine), until)
            };
            return Described { text, detail: None, num: None };
        }
    }
    if let Some(chore) = &event.chore {
        return describe_chore(chore);
    }
    let row = match (&event.after, &event.before) {
        (Value::Object(_), _) => &event.after,
        (_, before) => before,
    };
    let get = |key: &str| {
        row.get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
    };
    let after = |key: &str| {
        event
            .after
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let changed = |key: &str| {
        event.before.is_object()
            && event.after.is_object()
            && event.before.get(key) != event.after.get(key)
    };
    let actor_name = |id: Option<String>| {
        data.and_then(|d| d.actor(id.as_deref(), id.as_deref()))
            .map(|a| a.display().to_string())
    };
    let task_by_id = |id: Option<String>| {
        let id = id?;
        let d = data?;
        d.tasks
            .iter()
            .chain(d.done.iter())
            .chain(index)
            .find(|t| t.id == id)
            .map(|t| (t.num, t.title.clone()))
    };
    let project_name = |id: Option<String>| {
        let id = id?;
        data?
            .projects
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
    };
    let own_num = row.get("num").and_then(Value::as_u64).map(|n| n as u32);
    let reference = own_num
        .map(|n| format!("Z-{n}"))
        .unwrap_or_else(|| messages::desktop_history_a_task().into());
    let title = get("title");
    let quoted = messages::desktop_history_quote(title.as_deref().unwrap_or_default());
    let task = |text: String| Described {
        text,
        detail: title.clone(),
        num: own_num,
    };
    let via_task = |text: &dyn Fn(&str) -> String, detail: Option<String>| {
        // A comment row names its task by id; `suggestion.apply` audits the task row itself.
        let linked = task_by_id(get("taskId"))
            .or_else(|| own_num.map(|n| (n, title.clone().unwrap_or_default())));
        Described {
            text: text(
                &linked
                    .as_ref()
                    .map(|(n, _)| format!("Z-{n}"))
                    .unwrap_or_else(|| messages::desktop_history_a_task_indirect().into()),
            ),
            detail: detail.or_else(|| linked.as_ref().map(|(_, t)| t.clone())),
            num: linked.map(|(n, _)| n),
        }
    };
    let plain = |text: String| Described {
        text,
        detail: None,
        num: None,
    };
    if let Some(never) = row.get("tasksNeverExpire").filter(|_| event.entity == "workspace_settings") {
        return plain(if never == &Value::Bool(true) {
            messages::task_expiry_history_off().into()
        } else {
            messages::task_expiry_history_on().into()
        });
    }
    if event.entity == "workspace_settings" {
        return plain(messages::desktop_history_workspace_language_changed().into());
    }
    if event.entity == "workspace_area" {
        let area = get("area").and_then(|id| {
            data?.areas.iter().find(|area| area.id == id)
        });
        let name = area.map_or(messages::desktop_history_an_area(), |area| super::areas::area_copy(area).0);
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or_default();
        return plain(if enabled {
            messages::desktop_history_enabled_area(name)
        } else {
            messages::desktop_history_disabled_area(name)
        });
    }
    if event.entity == "agent_connection" {
        if let Some(name) = after("signInName") {
            return plain(messages::web_history_sign_in_renamed(name));
        }
    }
    let r = &reference;
    let mut description = match event.op.as_str() {
        "task.stand" if event.for_owner_id.is_some() => {
            task(crate::i18n::messages::task_handover_updated_stand().into())
        }
        "task.create" if get("status").as_deref() == Some("draft") => {
            task(messages::desktop_history_proposed_draft(r))
        }
        "task.create" => task(messages::desktop_history_created_task(r)),
        "task.status" => {
            let state = after("status");
            task(messages::desktop_history_task_status(state.as_deref().unwrap_or_default(), r))
        }
        "task.claim" => task(messages::desktop_history_claimed_task(r)),
        "sweep" => task(match after("status").as_deref() {
            Some("backlog") => messages::desktop_history_swept_to_backlog(r),
            Some("todo") => messages::desktop_history_swept_to_today(r),
            Some("trash") => messages::desktop_history_swept_to_trash(r),
            _ => messages::desktop_history_swept_task(r),
        }),
        "task.update" if event.entity == "comment" => {
            via_task(&|t| messages::desktop_history_suggested_task_change(t), None)
        }
        "task.update" => task(if changed("priority") {
            let label = match after("priority").as_deref() {
                Some("high") => messages::labels_priority_high(),
                Some("mid") => messages::labels_priority_mid(),
                Some("low") => messages::labels_priority_low(),
                _ => "–",
            };
            messages::desktop_history_changed_priority(label, r)
        } else if changed("weight") {
            messages::desktop_history_changed_weight(r, crate::api::weight_label(after("weight").as_deref()))
        } else if changed("title") {
            messages::desktop_history_renamed_task(r)
        } else if changed("body") {
            messages::desktop_history_changed_description(r)
        } else if changed("projectId") {
            messages::desktop_history_moved_task(r)
        } else if changed("dueOn") {
            messages::desktop_history_changed_due(r)
        } else if changed("options") {
            messages::desktop_history_changed_options(r)
        } else {
            messages::desktop_history_edited_task(r)
        }),
        "task.assign" => task(match actor_name(after("assigneeId")) {
            Some(who) => messages::desktop_history_assigned_task(who, r),
            None => messages::desktop_history_unassigned_task(r),
        }),
        "task.release" => task(messages::desktop_history_released_task(r)),
        "task.block" => Described {
            detail: after("blocker").or(title.clone()),
            ..task(messages::desktop_history_blocked_task(r))
        },
        "task.unblock" => task(messages::desktop_history_cleared_blocker(r)),
        "task.answer" => Described {
            detail: after("answer").or(title.clone()),
            ..task(messages::desktop_history_answered_task(r))
        },
        "task.approve" if event.before.get("status").and_then(Value::as_str) == Some("backlog") => {
            task(messages::web_history_task_accepted(r))
        }
        "task.approve" => task(messages::desktop_history_approved_task(r)),
        "task.reject" if event.before.get("status").and_then(Value::as_str) == Some("draft") => {
            task(messages::desktop_history_discarded_draft(r))
        }
        "task.reject" | "task.decline" => task(messages::desktop_history_handed_back_task(r)),
        "task.extend" => task(messages::desktop_history_extended_task(r)),
        "task.restore" => task(messages::desktop_history_restored_task(r)),
        "task.link" | "task.unlink" => {
            let from = task_by_id(get("fromId"));
            let to = task_by_id(get("toId"));
            let a = from
                .as_ref()
                .map(|(n, _)| format!("Z-{n}"))
                .unwrap_or_else(|| messages::desktop_history_a_task().into());
            let b = to
                .as_ref()
                .map(|(n, _)| format!("Z-{n}"))
                .unwrap_or_else(|| messages::desktop_history_another_task().into());
            let removed = event.op == "task.unlink";
            let text = match (get("kind").as_deref() == Some("blocks"), removed) {
                (true, true) => messages::desktop_history_removed_dependency(a, b),
                (true, false) => messages::desktop_history_added_dependency(a, b),
                (false, true) => messages::desktop_history_unlinked_tasks(a, b),
                (false, false) => messages::desktop_history_linked_tasks(a, b),
            };
            let detail = match (&from, &to) {
                (Some((_, x)), Some((_, y))) => Some(format!("{x} · {y}")),
                _ => None,
            };
            Described {
                text,
                detail,
                num: from.map(|(n, _)| n),
            }
        }
        "comment.add" => via_task(&|t| messages::desktop_history_commented(t), get("body")),
        "suggestion.apply" => via_task(&|t| messages::desktop_history_applied_suggestion(t), None),
        "suggestion.dismiss" => {
            via_task(&|t| messages::desktop_history_dismissed_suggestion(t), None)
        }
        "inbox.clear" => via_task(&|t| messages::desktop_history_inbox_cleared(t), None),
        "run.start" | "run.heartbeat" | "run.finish" | "run.cancel" => via_task(
            &|reference| match event.op.as_str() {
                "run.start" => messages::desktop_history_run_started(reference),
                "run.heartbeat" => messages::desktop_history_run_continued(reference),
                "run.finish" => messages::desktop_history_run_finished(reference),
                _ => messages::desktop_history_run_cancelled(reference),
            },
            None,
        ),
        "push.subscribe" => plain(messages::desktop_history_notifications_enabled().into()),
        "push.unsubscribe" => plain(messages::desktop_history_notifications_disabled().into()),
        "project.create" | "project.update" | "project.status" | "project.archive" => {
            let name = get("name").unwrap_or_else(|| messages::desktop_history_a_project().into());
            match event.op.as_str() {
                "project.create" => plain(messages::desktop_history_created_project(name)),
                "project.archive" => plain(messages::desktop_history_archived_project(name)),
                "project.update" if changed("focus") => plain(match after("focus").as_deref() {
                    Some("sales") => messages::desktop_history_focus_sales(name),
                    Some("produkt") => messages::desktop_history_focus_product(name),
                    _ => messages::desktop_history_focus_cleared(name),
                }),
                "project.status" => Described {
                    detail: after("statusText").filter(|s| !s.is_empty()),
                    ..plain(messages::desktop_history_project_status_changed(name))
                },
                _ if changed("name") => plain(messages::desktop_history_renamed_project(name, event
                        .before
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or(messages::desktop_history_a_project()))),
                _ => plain(messages::desktop_history_updated_project(name)),
            }
        }
        "timeline.add" if get("kind").as_deref() == Some("feedback") => Described {
            text: format!("{} · {quoted}", messages::labels_feedback()),
            detail: get("body"),
            num: None,
        },
        "timeline.add" | "timeline.remove" => {
            let of = project_name(get("projectId"))
                .map(|n| messages::desktop_history_timeline_scope(n))
                .unwrap_or_default();
            plain(if event.op == "timeline.add" {
                messages::desktop_history_added_timeline_entry(of, quoted)
            } else {
                messages::desktop_history_removed_timeline_entry(of, quoted)
            })
        }
        "doc.create" => plain(messages::desktop_history_created_doc(quoted)),
        "doc.update" | "doc.edit" => plain(messages::desktop_history_edited_doc(quoted)),
        "doc.move" => plain(messages::desktop_history_moved_doc(quoted)),
        "doc.archive" => plain(messages::desktop_history_archived_doc(quoted)),
        "doc.restore" => plain(messages::desktop_history_restored_doc_version(quoted)),
        "source.ingest" if event.entity == "task" => task(messages::desktop_history_created_task(r)),
        "source.ingest" => plain(messages::desktop_history_filed_source(quoted)),
        "source.retry" => plain(messages::desktop_history_retried_source(quoted)),
        "actor.provision" => plain(messages::desktop_history_joined().into()),
        "actor.mentions" => plain(messages::web_agents_mentions_history(get("handle").unwrap_or_default())),
        "actor.update" => plain(messages::desktop_history_updated_profile(get("name").or_else(|| get("handle")).unwrap_or_default())),
        "agent.create" => plain(messages::desktop_history_created_agent(get("handle").unwrap_or_default())),
        "token.create" => plain(match actor_name(get("actorId")) {
            Some(owner) => messages::desktop_history_created_token_for(owner),
            None => messages::desktop_history_created_token().into(),
        }),
        "token.revoke" => plain(messages::desktop_history_revoked_token(get("name").unwrap_or_default())),
        "history.revert" => plain(messages::desktop_history_undid_change().into()),
        "task.stand" => task(messages::web_history_task_stand(r)),
        "language.set" => plain(messages::web_history_language_changed().into()),
        "time.start" | "time.stop" => Described {
            text: messages::web_history_timer(event.op.trim_start_matches("time.")),
            ..via_task(&|_| String::new(), get("description"))
        },
        "time.submit" | "time.approve" | "time.reject" | "time.reopen" => Described {
            detail: actor_name(get("actorId")),
            ..plain(messages::web_history_time_week(
                event.op.trim_start_matches("time."),
                get("week").and_then(|day| chrono::NaiveDate::parse_from_str(&day, "%Y-%m-%d").ok()).map(long_date).unwrap_or_default(),
            ))
        },
        _ if event.entity == "task" && event.before.is_object() && event.after.is_object() => {
            task(messages::desktop_history_edited_task(r))
        }
        _ => {
            let what = noun(&event.entity).unwrap_or(messages::web_history_entity_settings());
            let text = if !event.before.is_object() {
                messages::web_history_entity_created(what)
            } else if !event.after.is_object() {
                messages::web_history_entity_removed(what)
            } else {
                messages::desktop_history_changed(what)
            };
            let name = ["title", "name", "label", "handle", "sentence", "text", "body", "description", "note"]
                .into_iter().find_map(get);
            let linked = task_by_id(get("taskId"));
            let detail: Vec<_> = [name, linked.as_ref().map(|(num, title)| format!("Z-{num} {title}")), project_name(get("projectId"))]
                .into_iter().flatten().collect();
            Described {
                text,
                detail: (!detail.is_empty()).then(|| detail.join(" · ")),
                num: linked.map(|(num, _)| num),
            }
        }
    };
    if let Some(owner_id) = &event.for_owner_id {
        let delegation = match actor_name(Some(owner_id.clone())) {
            Some(owner) => crate::i18n::messages::task_handover_for_owner(&owner),
            None => crate::i18n::messages::task_handover_for_own_person().into(),
        };
        description.text.push_str(" · ");
        description.text.push_str(&delegation);
    }
    description
}

/// How a background chore ended, as the web's `ChoreResult` shows it.
fn describe_chore(chore: &Value) -> Described {
    let field = |key: &str| chore[key].as_str().map(str::to_owned);
    let failed = chore["failed"].as_bool() == Some(true);
    let job = field("job").map(|job| super::agents_runner::ai_job_label(&job).map_or(job, str::to_owned));
    let reason = failed.then(|| match chore["reason"].as_str() {
        Some("format") => messages::web_agents_chore_format(),
        Some("program") => messages::web_agents_chore_program(),
        Some("timeout") => messages::web_agents_chore_timeout(),
        Some("access") => messages::web_agents_chore_access_lost(),
        _ => messages::web_agents_chore_failed(),
    }.to_owned());
    let tries = match chore["tries"].as_i64() {
        None | Some(1) => messages::web_agents_chore_one_try().to_owned(),
        Some(count) => messages::web_agents_chore_tries(count),
    };
    let pages = chore["pages"].as_array().into_iter().flatten()
        .filter_map(|page| page["title"].as_str()).map(str::to_owned);
    Described {
        text: if failed { messages::web_history_chore_tried() } else { messages::web_history_chore_done() }.into(),
        detail: Some([job, field("title"), reason, Some(tries)].into_iter().flatten().chain(pages).collect::<Vec<_>>().join(" · ")),
        num: None,
    }
}

pub(super) fn event_text(
    event: &HistoryEvent,
    data: Option<&crate::api::Snapshot>,
    index: &[Task],
) -> String {
    describe(event, data, index).text
}

#[derive(Default)]
pub struct History {
    pub filter: HistoryFilter,
    events: Vec<HistoryEvent>,
    query: Option<HistoryQuery>,
    refresh_pending: bool,
    next: Option<String>,
    error: Option<String>,
    expanded: HashSet<String>,
    /// Narrows the loaded rows by their words, as you type.
    search: TextEdit,
    revert: Option<(String, String, crate::DraftId)>,
    revert_error: Option<String>,
    index: Vec<Task>,
}

impl State {
    /// The palette's "Verlauf: …" entry: the Verlauf for a range of days.
    pub fn show_history_range(&mut self, from: String, to: String, tx: &mut Tx) {
        self.history.filter.from = Some(from);
        self.history.filter.to = Some(to);
        if self.model.screen == Screen::Verlauf {
            self.load_history();
        } else {
            self.show(Screen::Verlauf, tx);
        }
    }

    pub fn load_history(&mut self) {
        self.history.events.clear();
        self.history.refresh_pending = false;
        self.history.next = None;
        self.history.error = None;
        self.history.expanded.clear();
        self.history_query(None, None);
        self.load(Page::HistoryIndex);
    }

    pub fn refresh_history(&mut self) {
        if self.history.query.is_some() {
            self.history.refresh_pending = true;
        } else {
            let through = self.history.events.last().map(|event| event.id.clone());
            self.history_query(None, through);
        }
    }

    fn history_query(&mut self, before: Option<String>, through: Option<String>) {
        let query = HistoryQuery {
            filter: self.history.filter.clone(),
            before,
            through,
        };
        self.history.query = Some(query.clone());
        self.load(Page::History(query));
    }

    pub fn history_loaded(&mut self, query: HistoryQuery, result: crate::api::Result<HistoryPage>) {
        if self.history.query.as_ref() != Some(&query) {
            return;
        }
        self.history.query = None;
        match result {
            Ok(HistoryPage { events, next }) => {
                self.history.error = None;
                self.history.next = next;
                if query.before.is_none() {
                    self.history.events = events;
                } else {
                    self.history.events.extend(events);
                }
            }
            Err(error) => self.history.error = Some(error.one_line()),
        }
        if std::mem::take(&mut self.history.refresh_pending) && self.model.screen == Screen::Verlauf
        {
            self.refresh_history();
        }
    }

    /// Verlauf narrowed to one person or agent.
    pub fn history_of(&mut self, handle: &str) {
        self.history.filter = HistoryFilter { actor: Some(handle.into()), ..Default::default() };
        self.load_history();
    }

    pub fn history_index(&mut self, tasks: Vec<Task>) {
        self.history.index = tasks;
    }

    pub fn history_index_tasks(&self) -> &[Task] {
        &self.history.index
    }

    pub fn history_revert_open(&self) -> bool {
        self.history.revert.is_some()
    }

    pub fn close_history_revert(&mut self, tx: &mut Tx) -> bool {
        let Some((id, _, _)) = self.history.revert.take() else {
            return false;
        };
        self.history.revert_error = None;
        tx.focus(format!("history-revert-{id}"), true);
        true
    }

    pub fn history_revert_failed(&mut self, id: crate::DraftId, message: &str) -> bool {
        if self.history.revert.as_ref().is_some_and(|(_, _, dialog)| *dialog == id) {
            self.history.revert_error = Some(message.to_owned());
            return true;
        }
        false
    }

    fn history_revert(&mut self, tx: &mut Tx) {
        let Some((id, _, dialog)) = &self.history.revert else {
            return;
        };
        self.submit(
            Edit::RevertHistory(id.clone()),
            Submitted::HistoryRevert(id.clone(), *dialog),
            tx,
        );
    }
}

fn via(value: Option<&str>) -> Option<&'static str> {
    match value {
        Some("cli") => Some(messages::desktop_history_via_cli()),
        Some("mcp") => Some(messages::desktop_history_via_mcp()),
        Some("api") => Some(messages::desktop_history_via_api()),
        Some("slack") => Some(messages::desktop_history_via_slack()),
        Some("system") => Some(messages::web_history_via_system()),
        _ => None,
    }
}

pub(super) fn change(event: &HistoryEvent, data: &Snapshot) -> Option<(String, String, bool)> {
    if event.entity != "task" || !event.before.is_object() || !event.after.is_object() {
        return None;
    }
    let different = |field: &str| event.before.get(field) != event.after.get(field);
    let field = match event.op.as_str() {
        "task.update" => ["priority", "weight", "title", "body", "projectId", "dueOn"]
            .into_iter()
            .find(|field| different(field))?,
        "task.status" | "task.claim" | "task.approve" | "task.reject" | "task.restore"
        | "sweep" => "status",
        "todo.plan" => "plannedOn",
        "task.assign" | "task.decline" => "assigneeId",
        "task.block" | "task.unblock" => "blocker",
        _ => return None,
    };
    if !different(field) {
        return None;
    }
    let show = |row: &Value| {
        let value = &row[field];
        let text = value.as_str().filter(|s| !s.trim().is_empty());
        match field {
            "status" => serde_json::from_value::<Status>(value.clone())
                .ok()
                .map(|status| status.label())
                .unwrap_or("–")
                .into(),
            "priority" => serde_json::from_value::<Priority>(value.clone())
                .ok()
                .map(|p| p.label())
                .unwrap_or("–")
                .into(),
            "weight" => text
                .map(|weight| weight_label(Some(weight)))
                .unwrap_or("–")
                .into(),
            "assigneeId" => data
                .actor(text, None)
                .map(|a| a.display())
                .unwrap_or(messages::desktop_history_nobody())
                .into(),
            "projectId" => data
                .projects
                .iter()
                .find(|project| Some(project.id.as_str()) == text)
                .map(|project| project.name.as_str())
                .unwrap_or(messages::desktop_history_no_project())
                .into(),
            "dueOn" => text
                .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                .map(long_date)
                .unwrap_or_else(|| messages::desktop_history_no_date().into()),
            "plannedOn" => text
                .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                .map(|date| messages::desktop_dates_named_date(date.day(), i18n::month_name(date.month()), date.year()))
                .unwrap_or_else(|| messages::web_history_field_no_day().into()),
            "body" => text.map(str::trim).unwrap_or(messages::desktop_history_no_description()).into(),
            "blocker" => text.unwrap_or(messages::desktop_history_no_blocker()).into(),
            _ => text.unwrap_or("–").into(),
        }
    };
    Some((show(&event.before), show(&event.after), field == "body"))
}

/// One line of what somebody did, for the pane beside the list.
pub(super) fn brief(state: &State, event: &HistoryEvent) -> Option<El> {
    if !worth_showing(event) {
        return None;
    }
    let data = state.model.data.as_ref()?;
    let description = describe(event, Some(data), state.history_index_tasks());
    let text = match &description.detail {
        Some(detail) if !detail.is_empty() => format!("{} · {detail}", description.text),
        _ => description.text.clone(),
    };
    let target = target(event, &description, data);
    let mut line = row().key(format!("lately-{}", event.id)).w_full().py(6.0).px(8.0).mx(-8.0).gap(12.0).radius(10.0)
        .child(label(ago(Some(&event.at)).unwrap_or_default(), META, text_2()).w(104.0).min_w(104.0).truncate())
        .child(label(&text, BODY.lh(20.0), text_1()).wrap().max_lines(2).grow(1.0).w(0.0).min_w(0.0));
    if let Some(target) = target {
        line = line.role("button").label(&text).focusable(true).press_on_return().hover_fill(fill_1())
            .focus_ring(2.0, 0.0, strom().alpha(0.7))
            .on_press_tx(move |state: &mut State, tx| state.go_to(target.clone(), tx));
    }
    Some(line)
}

fn target(
    event: &HistoryEvent,
    description: &Described,
    data: &Snapshot,
) -> Option<desktop::Target> {
    if let Some(num) = description.num {
        return Some(desktop::Target::Task(num));
    }
    if let Some(chore) = &event.chore {
        let page = chore["pages"][0]["slug"].as_str().map(|slug| desktop::Target::Doc(slug.into()));
        // Without a page it leads to the chat itself.
        let chat = || event.entity_id.clone().filter(|_| event.entity == "source" && chore["title"].is_string());
        return page.or_else(|| chat().map(desktop::Target::Saved));
    }
    let row = if event.after.is_object() {
        &event.after
    } else {
        &event.before
    };
    match event.entity.as_str() {
        "project" => row["slug"]
            .as_str()
            .map(|slug| desktop::Target::Project(slug.into())),
        "timeline" => data
            .projects
            .iter()
            .find(|p| Some(p.id.as_str()) == row["projectId"].as_str())
            .map(|project| desktop::Target::Project(project.slug.clone())),
        "doc" if event.op != "doc.archive" => row["slug"]
            .as_str()
            .map(|slug| desktop::Target::Doc(slug.into())),
        "source" if event.after.is_object() => event.entity_id.clone().map(desktop::Target::Saved),
        _ => None,
    }
}

/// A neutral dropdown trigger of the filter bar.
fn filters(state: &State, data: &Snapshot) -> El {
    let history = &state.history;
    let project = history
        .filter
        .project
        .as_ref()
        .and_then(|slug| data.projects.iter().find(|p| &p.slug == slug));
    let project_name = project
        .map(|project| project.name.as_str())
        .unwrap_or(messages::desktop_history_all_projects());
    let person = history.filter.actor.as_deref().and_then(|handle| data.actor(None, Some(handle)));
    let person_name = person.map_or(messages::desktop_time_all_people(), |actor| actor.display());
    let scope = super::bar::segments(vec![
        super::bar::segment(
            "history-all",
            messages::nav_all(),
            messages::nav_history_hint(),
            history.filter.actor.is_none() && !history.filter.agents_only,
            |s, _| {
                s.history.filter.actor = None;
                s.history.filter.agents_only = false;
                s.load_history();
            },
        ),
        super::bar::segment(
            "history-agents",
            messages::desktop_history_agents_only(),
            messages::desktop_history_agents_only(),
            history.filter.agents_only,
            |s, _| {
                let next = !s.history.filter.agents_only;
                if next
                    && s.model
                        .data
                        .as_ref()
                        .and_then(|d| d.actor(None, s.history.filter.actor.as_deref()))
                        .is_some_and(|actor| !actor.agent())
                {
                    s.history.filter.actor = None;
                }
                s.history.filter.agents_only = next;
                s.load_history();
            },
        ),
    ]);
    let search = super::bar::search(&history.search, "history-search", crate::i18n::messages::shell_search(), 180.0)
        .on_edit(|s: &mut State| &mut s.history.search);
    let slugs: Vec<_> = data.projects.iter().map(|p| (p.slug.clone(), p.name.clone())).collect();
    let agents_only = history.filter.agents_only;
    let mut people: Vec<_> = data.actors.iter()
        .filter(|actor| actor.disabled_at.is_none() && (!agents_only || actor.agent()))
        .map(|actor| (actor.agent(), actor.handle.clone(), actor.display().to_owned()))
        .collect();
    people.sort();
    let bar = super::bar::toolbar("history-filters")
        .flex_wrap()
        .px(16.0)
        .child(scope)
        .child(super::bar::menu("history-projects", project_name, project.is_some(), None, move |state| {
            let current = state.history.filter.project.clone();
            let pick = |slug: Option<String>| move |s: &mut State, _: &mut Tx| {
                s.history.filter.project = slug.clone();
                s.load_history();
            };
            std::iter::once(Item::new(messages::desktop_history_all_projects(), pick(None)).checked(current.is_none()))
                .chain(slugs.iter().map(|(slug, name)| Item::new(name, pick(Some(slug.clone()))).checked(current.as_ref() == Some(slug))))
                .collect()
        }))
        .child(super::bar::menu("history-people", person_name, person.is_some(), None, move |state| {
            let current = state.history.filter.actor.clone();
            let pick = |handle: Option<String>| move |s: &mut State, _: &mut Tx| {
                s.history.filter.actor = handle.clone();
                s.load_history();
            };
            std::iter::once(Item::new(messages::desktop_time_all_people(), pick(None)).checked(current.is_none()))
                .chain(people.iter().map(|(_, handle, name)| Item::new(name, pick(Some(handle.clone()))).checked(current.as_ref() == Some(handle))))
                .collect()
        }))
        .children(history.filter.from.as_deref().zip(history.filter.to.as_deref()).map(|(from, to)| {
            let from_label = crate::api::ideas::format_short_date(from);
            let range = if from == to {
                from_label
            } else {
                let to_label = crate::api::ideas::format_short_date(to);
                format!("{from_label} – {to_label}")
            };
            ghost("history-range", &range, Some(&icons::CALENDAR), |s, _| {
                s.history.filter.from = None;
                s.history.filter.to = None;
                s.load_history();
            })
            .child(icon(&icons::CLOSE, 11.0, text_2()))
        }))
        .child(el().grow(1.0))
        .child(search);
    bar
}

/// A small neutral mark for who changed something: an initial in a ring for a person, the
/// spark in a rounded square for an agent. The log stays monochrome.
/// Whether `text` names `reference` as a whole ref: `Z-5` is not found in `Z-53`.
fn mentions_ref(text: &str, reference: &str) -> bool {
    text.match_indices(reference).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let after = text[at + reference.len()..].chars().next();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '-')
            && !after.is_some_and(|c| c.is_ascii_digit())
    })
}

fn quiet_avatar(actor: Option<&crate::api::Actor>, agent: bool) -> El {
    let mark = el().size(20.0, 20.0).center().fill(fill_2()).border(1.0, line());
    if agent {
        return mark.radius(6.0).child(icon(&icons::BOT, 11.0, text_2()));
    }
    let initial: String = actor
        .and_then(|actor| actor.name.chars().next())
        .unwrap_or('?')
        .to_uppercase()
        .collect();
    mark.radius(999.0).child(label(initial, rune::TextStyle::new(10.5, 650.0).lh(12.0), text_1()))
}

pub fn verlauf(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else {
        return el();
    };
    let history = &state.history;
    let reverted: HashSet<_> = history
        .events
        .iter()
        .filter_map(|event| event.reverts_id.as_deref())
        .collect();
    let query = history.search.text.trim().to_lowercase();
    let mut list = scroller("verlauf-list").px(16.0);
    if history.events.is_empty() && history.query.is_none() && history.error.is_none() {
        list = list.child(empty(
            if history.filter.agents_only {
                messages::desktop_history_agents_empty()
            } else {
                messages::desktop_history_nothing_yet()
            },
            "history-empty",
        ));
    }
    let mut day = None;
    let mut first_day = true;
    let today = today_date();
    // i18n-ignore: OpenType tabular numerals feature
    let tnum = META.features("'tnum' 1");
    for event in history.events.iter().filter(|event| worth_showing(event)) {
        let at = crate::api::parse_time(&event.at).map(|time| time.with_timezone(&chrono::Local));
        let actor = data.actor(event.actor_id.as_deref(), event.actor.as_deref());
        let mut description = describe(event, Some(data), &history.index);
        let original = event
            .reverts_id
            .as_ref()
            .and_then(|id| history.events.iter().find(|original| &original.id == id));
        if let Some(original) = original {
            let previous = describe(original, Some(data), &history.index);
            description.detail = Some(
                previous
                    .text
                    .strip_prefix("hat ") // i18n-ignore: German auxiliary removed when showing an undone event
                    .unwrap_or(&previous.text)
                    .to_owned(),
            );
            description.num = previous.num;
        }
        let name = actor
            .map(|a| a.display())
            .or(event.actor.as_deref())
            .unwrap_or(messages::desktop_history_somebody());
        let named = event.op != "sweep";
        let text = if named {
            format!("{name} {}", description.text)
        } else {
            description.text.clone()
        };
        let undone = event.reverted || reverted.contains(event.id.as_str());
        let mut details = vec![];
        if undone {
            details.push(messages::desktop_history_undone());
        }
        if let Some(detail) = &description.detail {
            details.push(detail);
        }
        // An automatic entry says so itself.
        if let Some(via) = via(event.via.as_deref()).filter(|_| named) {
            details.push(via);
        }
        let detail = details.join(" · ");
        if !query.is_empty() && !format!("{text} {detail}").to_lowercase().contains(&query) {
            continue;
        }
        let date = at.map(|time| time.date_naive());
        if let Some(date) = date.filter(|date| Some(*date) != day) {
            day = Some(date);
            let heading = if date == today {
                messages::nav_today().into()
            } else if (today - date).num_days() == 1 {
                messages::dates_yesterday().into()
            } else {
                long_date(date)
            };
            list = list.child(
                row()
                    .key(format!("history-day-{date}"))
                    .w_full()
                    // The first heading sits close under the filter bar; later ones leave air.
                    .pt(if std::mem::take(&mut first_day) { 6.0 } else { 18.0 })
                    .pb(6.0)
                    .gap(10.0)
                    .center_y()
                    .child(label(heading, META_STRONG, text_1()))
                    .child(el().grow(1.0).h(1.0).fill(line())),
            );
        }
        let agent = event.actor_kind.as_deref() == Some("agent") || actor.is_some_and(|a| a.agent());
        let diff = change(event, data);
        let expanded = history.expanded.contains(&event.id);
        let mut summary = row()
            .key(format!("event-{}", event.id))
            .grow(1.0)
            .min_w(0.0)
            .h(theme::roomy(36.0))
            .gap(10.0)
            .radius(8.0)
            .center_y()
            .child(label(at.map(|time| time.format("%H:%M").to_string()).unwrap_or_default(), tnum, text_2()).w(38.0))
            .child(quiet_avatar(actor, agent));
        if named {
            // Agent names are mono and never look like people's. The detail gives way first,
            // then the sentence; the name last.
            let style = if agent { MONO.lh(18.0) } else { META_STRONG };
            summary = summary.child(label(name, style, if undone { text_2() } else { text_1() }).truncate().max_w(170.0).shrink_by(0.15));
        }
        summary = summary
            .child(label(&description.text, META, if undone { text_2() } else { text_1() }).truncate().min_w(0.0).shrink())
            .children((!detail.is_empty()).then(|| label(format!("· {detail}"), META, text_2()).truncate().min_w(0.0).shrink_by(400.0)))
            .child(el().grow(1.0));
        let target_event = original.unwrap_or(event);
        let menu_target = target(target_event, &description, data);
        let timeline = target_event.entity == "timeline";
        if let Some(target) = menu_target.clone() {
            summary = summary
                .role("button")
                .label(&text)
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 1.0, strom().alpha(0.7))
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| {
                    s.go_to(target.clone(), tx);
                    if timeline {
                        s.show_project_tab(super::projects::Tab::Timeline, tx);
                    }
                });
        }
        let mut controls = row().gap(2.0).center_y();
        let shown_ref = description.num.map(|num| format!("Z-{num}")).filter(|reference| {
            // The sentence already names the task (`… Z-53 …`): a second badge would only squeeze it.
            !mentions_ref(&description.text, reference) && !mentions_ref(&detail, reference)
        });
        if let (Some(reference), Some(target)) = (shown_ref, menu_target.clone()) {
            controls = controls.child(
                row()
                    .key(format!("history-ref-{}", event.id))
                    .role("button")
                    .label(&reference)
                    .help(messages::desktop_history_open())
                    .focusable(true)
                    .press_on_return()
                    .h(24.0)
                    .px(6.0)
                    .center_y()
                    .radius(6.0)
                    .hover_fill(fill_2())
                    .focus_ring(2.0, 1.0, strom().alpha(0.7))
                    .on_press_tx(move |s: &mut State, tx| s.go_to(target.clone(), tx))
                    .child(label(reference, MONO, text_2())),
            );
        }
        if diff.is_none() {
            // Keep the column of refs and undo buttons aligned when a row has no change to show.
            controls = controls.child(el().size(28.0, 28.0));
        } else {
            let id = event.id.clone();
            controls = controls.child(
                round(
                    &format!("history-diff-{id}"),
                    if expanded {
                        messages::desktop_history_hide_change()
                    } else {
                        messages::desktop_history_show_change()
                    },
                    &icons::CHEVRON,
                    move |s, _| {
                        if !s.history.expanded.remove(&id) {
                            s.history.expanded.insert(id.clone());
                        }
                    },
                )
                .size(28.0, 28.0),
            );
        }
        let may_revert = !undone && event.op != "actor.provision" && event.entity != "push_subscription"
            // A chore that filed nothing leaves nothing to undo.
            && (event.chore.is_none() || event.undoable == Some(true));
        let event_text = text.clone();
        if may_revert {
            let id = event.id.clone();
            controls = controls.child(
                round(
                    &format!("history-revert-{id}"),
                    messages::desktop_history_undo(),
                    &icons::HISTORY,
                    move |s, tx| {
                        s.history.revert = Some((id.clone(), text.clone(), crate::DraftId::default()));
                        s.history.revert_error = None;
                        tx.focus("history-revert-cancel", true);
                    },
                )
                .size(28.0, 28.0),
            );
        }
        let mut entry = col()
            .key(format!("history-row-{}", event.id))
            .w_full()
            .child(row().w_full().gap(6.0).center_y().child(summary).child(controls));
        let has_diff = diff.is_some();
        if let Some((before, after, long)) = diff.filter(|_| expanded) {
            entry = entry.child(
                col()
                    .w_full()
                    .ml(60.0)
                    .mb(8.0)
                    .pl(12.0)
                    .py(2.0)
                    .gap(4.0)
                    .border_sides([0.0, 0.0, 0.0, 1.0], line_strong())
                    .child(
                        label(messages::desktop_history_before(before), META, text_2())
                            .wrap()
                            .max_lines(if long { 4 } else { 6 }),
                    )
                    .child(
                        label(messages::desktop_history_after(after), META, text_1())
                            .wrap()
                            .max_lines(if long { 4 } else { 6 }),
                    ),
            );
        }
        let id = event.id.clone();
        let path = event.actor.as_ref().map_or_else(
            || "/verlauf".to_owned(),
            |actor| format!("/verlauf?von={actor}"),
        );
        let live_id = id.clone();
        list = list.child(super::context::with_checked_menu(
            entry.focusable(true).label(&event_text),
            move |s| s.history.events.iter().any(|event| event.id == live_id),
            move |state| {
                use super::context::{Item, references};
                let mut items = Vec::new();
                if let Some(target) = menu_target.clone() {
                    items.push(Item::new(messages::desktop_history_open(), move |s, tx| {
                        s.go_to(target.clone(), tx);
                        if timeline {
                            s.show_project_tab(super::projects::Tab::Timeline, tx);
                        }
                    }));
                }
                if has_diff {
                    let id = id.clone();
                    items.push(Item::new(
                        if expanded {
                            messages::desktop_history_hide_change()
                        } else {
                            messages::desktop_history_show_change()
                        },
                        move |s, _| {
                            if !s.history.expanded.remove(&id) {
                                s.history.expanded.insert(id.clone());
                            }
                        },
                    ));
                }
                items.extend(references(id.clone(), path.clone()));
                if may_revert && state.pending.is_none() {
                    let id = id.clone();
                    let text = event_text.clone();
                    items.push(
                        Item::new(messages::desktop_history_undo_action(), move |s, tx| {
                            if s.history
                                .events
                                .iter()
                                .any(|event| event.reverts_id.as_deref() == Some(id.as_str()))
                            {
                                return;
                            }
                            s.history.revert =
                                Some((id.clone(), text.clone(), crate::DraftId::default()));
                            s.history.revert_error = None;
                            tx.focus("history-revert-cancel", true);
                        })
                        .danger(),
                    );
                }
                items
            },
        ));
    }
    if let Some(error) = &history.error {
        list = list.child(label(error, META, glut_ink()).wrap().role("status").pt(12.0));
    }
    if history.query.is_some() {
        list = list.child(label(messages::desktop_history_loading(), META, text_2()).padding(14.0));
    } else if let Some(cursor) = &history.next {
        let cursor = cursor.clone();
        list = list.child(row().w_full().pt(12.0).justify_center().child(ghost(
            "history-older",
            messages::desktop_history_load_older(),
            None,
            move |s, _| s.history_query(Some(cursor.clone()), None),
        )));
    }
    page(
        look,
        "verlauf",
        column() + 32.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(if theme::is_classic() {
                classic::team::team_head(Screen::Verlauf, messages::web_routes_history_meta().into(), None)
            } else {
                el().h(12.0)
            })
            .child(filters(state, data))
            .child(list),
    )
}

pub fn revert_dialog(state: &State, look: Look) -> Option<El> {
    let (_, summary, _) = state.history.revert.as_ref()?;
    let dialog = theme::overlay_sheet(
        col()
            .key("history-revert")
            .w_full()
            .max_w(440.0)
            .padding(18.0)
            .gap(12.0)
            .radius(22.0)
            .role("dialog")
            .label(messages::desktop_history_undo_confirmation()),
    )
    .child(label(messages::desktop_history_undo_confirmation(), PANEL, text_1()))
    .child(label(summary, META_STRONG, text_1()).wrap())
    .child(
        label(
            messages::desktop_history_undo_help(),
            META,
            text_2(),
        )
        .wrap(),
    )
    .children(
        state
            .history
            .revert_error
            .as_ref()
            .map(|e| label(e, META, glut()).role("status").wrap()),
    )
    .child(
        row()
            .w_full()
            .gap(8.0)
            .justify_end()
            .child(ghost(
                "history-revert-cancel",
                messages::desktop_history_cancel(),
                None,
                |s, tx| {
                    s.close_history_revert(tx);
                },
            ))
            .child(
                primary(
                    state,
                    "history-revert-confirm",
                    messages::desktop_history_undo(),
                    176.0,
                    State::history_revert,
                )
                .disabled(state.pending.is_some()),
            ),
    );
    Some(
        super::sheets::dismissible_scrim("history-revert-overlay", |s, tx| { s.close_history_revert(tx); }).child(
            col()
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .padding(16.0)
                .center()
                .child(super::sheets::rise(dialog, look, 16.0)),
        ),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Actor, Snapshot, Task};
    use serde_json::json;

    fn event(op: &str, entity: &str, after: Value) -> HistoryEvent {
        HistoryEvent {
            op: op.into(),
            entity: entity.into(),
            after,
            ..HistoryEvent::default()
        }
    }

    #[test]
    fn mentions_ref_matches_whole_refs_only() {
        assert!(mentions_ref("hat Z-53 erledigt", "Z-53"));
        assert!(mentions_ref("Z-53: Tonregler", "Z-53"));
        assert!(!mentions_ref("hat Z-530 erledigt", "Z-53"));
        assert!(!mentions_ref("hat AZ-53 erledigt", "Z-53"));
        assert!(!mentions_ref("hat Tonregler erledigt", "Z-53"));
    }

    #[test]
    fn delegated_summary_uses_the_viewer_language() {
        let mut entry = event("task.stand", "task", json!({ "num": 7 }));
        entry.for_owner_id = Some("owner".into());
        let expected = match crate::i18n::lang() {
            crate::i18n::Lang::En => "updated the summary · on behalf of their owner",
            crate::i18n::Lang::De => "hat den Stand aktualisiert · im Auftrag der eigenen Person",
        };
        assert_eq!(event_text(&entry, None, &[]), expected);
    }

    #[test]
    fn describe_resolves_ids_like_the_web() {
        let data = Snapshot {
            actors: vec![Actor {
                id: "a-1".into(),
                handle: "jonas".into(),
                name: "Jonas Weber".into(),
                kind: "human".into(),
                ..Actor::default()
            }],
            tasks: vec![Task {
                id: "t-7".into(),
                num: 7,
                title: "Angebot".into(),
                ..Task::default()
            }],
            ..Snapshot::default()
        };
        let assigned = describe(
            &event(
                "task.assign",
                "task",
                json!({ "num": 7, "title": "Angebot", "assigneeId": "a-1" }),
            ),
            Some(&data),
            &[],
        );
        assert_eq!(assigned.text, "hat Z-7 an Jonas Weber gegeben");
        let commented = describe(
            &event(
                "comment.add",
                "comment",
                json!({ "taskId": "t-7", "body": "Passt" }),
            ),
            Some(&data),
            &[],
        );
        assert_eq!(
            (
                commented.text.as_str(),
                commented.detail.as_deref(),
                commented.num
            ),
            ("hat Z-7 kommentiert", Some("Passt"), Some(7))
        );
        let token = describe(
            &event("token.create", "api_token", json!({ "actorId": "a-1" })),
            Some(&data),
            &[],
        );
        assert_eq!(token.text, "hat einen Token für Jonas Weber erstellt");
        assert_eq!(
            describe(&event("file.upload", "file", json!({})), None, &[]).text,
            "hat eine Datei angelegt"
        );
    }

    #[test]
    fn a_chore_says_how_it_ended_and_opens_its_page() {
        let mut entry = event("chore.failed", "source", json!({}));
        entry.chore = Some(json!({
            "job": "source.file", "failed": true, "reason": "program", "tries": 3, "title": "Kiln talk",
            "pages": [{ "slug": "kiln", "title": "Kiln" }], "retryId": null
        }));
        let said = describe(&entry, None, &[]);
        assert_eq!(said.text, messages::web_history_chore_tried());
        let detail = said.detail.clone().unwrap_or_default();
        for part in ["Kiln talk", messages::web_agents_chore_program(), &messages::web_agents_chore_tries(3), "Kiln"] {
            assert!(detail.contains(part), "{detail}");
        }
        assert!(matches!(target(&entry, &said, &Snapshot::default()), Some(desktop::Target::Doc(slug)) if slug == "kiln"));
        entry.entity_id = Some("s-1".into());
        if let Some(chore) = &mut entry.chore {
            chore["pages"] = json!([]);
        }
        assert!(matches!(target(&entry, &said, &Snapshot::default()), Some(desktop::Target::Saved(id)) if id == "s-1"));
    }

    #[test]
    fn rows_name_what_changed_and_leave_out_bookkeeping() {
        let mut client = event("client.create", "client", json!({ "name": "Töpferei Flockentakt" }));
        let say = |event: &HistoryEvent| { let said = describe(event, None, &[]); (said.text, said.detail) };
        assert_eq!(say(&client), (messages::web_history_entity_created(messages::web_history_entity_client()), Some("Töpferei Flockentakt".into())));
        client.before = std::mem::replace(&mut client.after, Value::Null);
        assert_eq!(say(&client).0, messages::web_history_entity_removed(messages::web_history_entity_client()));
        assert!(worth_showing(&client));
        for (op, entity) in [("sweep", "inbox_item"), ("sweep", "time_runaway_alert"), ("time.stop", "time_runaway_alert")] {
            assert!(!worth_showing(&event(op, entity, json!({}))), "{op} {entity}");
        }
        assert!(worth_showing(&event("sweep", "task", json!({ "num": 12 }))));
        assert!(worth_showing(&event("inbox.clear", "inbox_item", json!({}))));
    }
}
