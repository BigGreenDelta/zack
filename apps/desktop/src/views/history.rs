use super::pages::{page, scroller};
use super::*;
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

fn describe(
    event: &HistoryEvent,
    data: Option<&crate::api::Snapshot>,
    index: &[Task],
) -> Described {
    if let Some(keys) = &event.keys {
        use crate::i18n::messages;
        let field = |key| keys.get(key).and_then(Value::as_str);
        if let (Some(agent), Some(end)) = (field("handle"), field("until")) {
            let machine = match field("machine") {
                Some(machine) if keys.get("installation").and_then(Value::as_bool) == Some(false) => messages::key_extensions_reported_machine(machine),
                Some(machine) => machine.into(),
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
        .unwrap_or_else(|| "eine Aufgabe".into());
    let title = get("title");
    let quoted = format!("„{}“", title.clone().unwrap_or_default());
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
                    .unwrap_or_else(|| "einer Aufgabe".into()),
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
    if event.entity == "workspace_settings" {
        return plain("hat die Sprache des Workspaces geändert".into());
    }
    if event.entity == "workspace_area" {
        let area = get("area").and_then(|id| {
            data?.areas.iter().find(|area| area.id == id)
        });
        let name = area.map_or("einen Bereich", |area| area.name.as_str());
        let enabled = row.get("enabled").and_then(Value::as_bool).unwrap_or_default();
        let change = if enabled { "eingeschaltet" } else { "ausgeschaltet" };
        return plain(format!("hat {name} {change}"));
    }
    let r = &reference;
    let mut description = match event.op.as_str() {
        "task.stand" if event.for_owner_id.is_some() => {
            task(crate::i18n::messages::task_handover_updated_stand().into())
        }
        "task.create" if get("status").as_deref() == Some("draft") => {
            task(format!("hat {r} als Entwurf vorgeschlagen"))
        }
        "task.create" => task(format!("hat {r} angelegt")),
        "task.status" => {
            let verb = match after("status").as_deref() {
                Some("done") => "erledigt",
                Some("doing") => "gestartet",
                Some("todo") => "auf Offen gesetzt",
                Some("backlog") => "in den Backlog gelegt",
                Some("review") => "zur Freigabe geschickt",
                Some("trash") => "in den Papierkorb gelegt",
                Some("draft") => "zum Entwurf gemacht",
                _ => "geändert",
            };
            task(format!("hat {r} {verb}"))
        }
        "task.claim" => task(format!("hat {r} übernommen")),
        "sweep" => task(match after("status").as_deref() {
            Some("backlog") => format!("{r} ist von selbst in den Backlog gerutscht"),
            Some("todo") => format!("{r} ist wieder fällig und zurück in Heute"),
            Some("trash") => format!("{r} ist von selbst im Papierkorb gelandet"),
            _ => format!("{r} wurde aufgeräumt"),
        }),
        "task.update" if event.entity == "comment" => {
            via_task(&|t| format!("hat eine Änderung an {t} vorgeschlagen"), None)
        }
        "task.update" => task(if changed("priority") {
            let label = match after("priority").as_deref() {
                Some("high") => "Hoch",
                Some("mid") => "Mittel",
                Some("low") => "Niedrig",
                _ => "–",
            };
            format!("hat die Priorität von {r} auf {label} gesetzt")
        } else if changed("weight") {
            format!(
                "hat das Gewicht von {r} auf {} gesetzt",
                crate::api::weight_label(after("weight").as_deref())
            )
        } else if changed("title") {
            format!("hat {r} umbenannt")
        } else if changed("body") {
            format!("hat die Beschreibung von {r} geändert")
        } else if changed("projectId") {
            format!("hat {r} in ein anderes Projekt verschoben")
        } else if changed("dueOn") {
            format!("hat die Fälligkeit von {r} geändert")
        } else if changed("options") {
            format!("hat die Antwortoptionen von {r} geändert")
        } else {
            format!("hat {r} bearbeitet")
        }),
        "task.assign" => task(match actor_name(after("assigneeId")) {
            Some(who) => format!("hat {r} an {who} gegeben"),
            None => format!("hat die Zuweisung von {r} entfernt"),
        }),
        "task.release" => task(format!("hat {r} abgegeben")),
        "task.block" => Described {
            detail: after("blocker").or(title.clone()),
            ..task(format!("hat {r} blockiert"))
        },
        "task.unblock" => task(format!("hat den Blocker von {r} aufgehoben")),
        "task.answer" => Described {
            detail: after("answer").or(title.clone()),
            ..task(format!("hat {r} beantwortet"))
        },
        "task.approve" => task(format!("hat {r} freigegeben")),
        "task.reject" if event.before.get("status").and_then(Value::as_str) == Some("draft") => {
            task(format!("hat den Entwurf {r} verworfen"))
        }
        "task.reject" | "task.decline" => task(format!("hat {r} zurückgegeben")),
        "task.extend" => task(format!("hat {r} um 7 Tage verlängert")),
        "task.restore" => task(format!("hat {r} aus dem Papierkorb geholt")),
        "task.link" | "task.unlink" => {
            let from = task_by_id(get("fromId"));
            let to = task_by_id(get("toId"));
            let a = from
                .as_ref()
                .map(|(n, _)| format!("Z-{n}"))
                .unwrap_or_else(|| "eine Aufgabe".into());
            let b = to
                .as_ref()
                .map(|(n, _)| format!("Z-{n}"))
                .unwrap_or_else(|| "eine andere".into());
            let removed = event.op == "task.unlink";
            let text = match (get("kind").as_deref() == Some("blocks"), removed) {
                (true, true) => format!("hat aufgehoben, dass {a} {b} blockiert"),
                (true, false) => format!("hat festgehalten, dass {a} {b} blockiert"),
                (false, true) => format!("hat die Verknüpfung von {a} und {b} entfernt"),
                (false, false) => format!("hat {a} mit {b} verknüpft"),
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
        "comment.add" => via_task(&|t| format!("hat {t} kommentiert"), get("body")),
        "suggestion.apply" => via_task(&|t| format!("hat einen Vorschlag zu {t} übernommen"), None),
        "suggestion.dismiss" => {
            via_task(&|t| format!("hat einen Vorschlag zu {t} verworfen"), None)
        }
        "inbox.clear" => via_task(&|t| format!("hat {t} in der Inbox erledigt"), None),
        "run.start" | "run.heartbeat" | "run.finish" | "run.cancel" => via_task(
            &|reference| match event.op.as_str() {
                "run.start" => format!("hat die Arbeit an {reference} begonnen"),
                "run.heartbeat" => format!("arbeitet weiter an {reference}"),
                "run.finish" => format!("hat die Arbeit an {reference} beendet"),
                _ => format!("hat den Abbruch der Arbeit an {reference} angefordert"),
            },
            None,
        ),
        "push.subscribe" => plain("hat Benachrichtigungen für ein Gerät aktiviert".into()),
        "push.unsubscribe" => plain("hat Benachrichtigungen für ein Gerät ausgeschaltet".into()),
        "project.create" | "project.update" | "project.status" | "project.archive" => {
            let name = get("name").unwrap_or_else(|| "ein Projekt".into());
            match event.op.as_str() {
                "project.create" => plain(format!("hat das Projekt {name} angelegt")),
                "project.archive" => plain(format!("hat das Projekt {name} archiviert")),
                "project.update" if changed("focus") => plain(match after("focus").as_deref() {
                    Some("sales") => format!("hat den Fokus von {name} auf Sales gesetzt"),
                    Some("produkt") => format!("hat den Fokus von {name} auf Produkt gesetzt"),
                    _ => format!("hat den Fokus von {name} aufgehoben"),
                }),
                "project.status" => Described {
                    detail: after("statusText").filter(|s| !s.is_empty()),
                    ..plain(format!("hat den Stand von {name} aktualisiert"))
                },
                _ if changed("name") => plain(format!(
                    "hat {} in {name} umbenannt",
                    event
                        .before
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("ein Projekt")
                )),
                _ => plain(format!("hat das Projekt {name} geändert")),
            }
        }
        "timeline.add" | "timeline.remove" => {
            let of = project_name(get("projectId"))
                .map(|n| format!(" von {n}"))
                .unwrap_or_default();
            plain(if event.op == "timeline.add" {
                format!("hat {quoted} in die Timeline{of} eingetragen")
            } else {
                format!("hat {quoted} aus der Timeline{of} entfernt")
            })
        }
        "doc.create" => plain(format!("hat das Dokument {quoted} angelegt")),
        "doc.update" | "doc.edit" => plain(format!("hat {quoted} bearbeitet")),
        "doc.move" => plain(format!("hat {quoted} verschoben")),
        "doc.archive" => plain(format!("hat {quoted} archiviert")),
        "doc.restore" => plain(format!(
            "hat eine frühere Fassung von {quoted} wiederhergestellt"
        )),
        "source.ingest" => plain(format!("hat {quoted} als Quelle erfasst")),
        "source.retry" => plain(format!("hat {quoted} noch einmal auswerten lassen")),
        "actor.provision" => plain("ist dazugekommen".into()),
        "actor.update" => plain(format!(
            "hat das Profil von {} geändert",
            get("name").or_else(|| get("handle")).unwrap_or_default()
        )),
        "agent.create" => plain(format!(
            "hat den Agent {} angelegt",
            get("handle").unwrap_or_default()
        )),
        "token.create" => plain(match actor_name(get("actorId")) {
            Some(owner) => format!("hat einen Token für {owner} erstellt"),
            None => "hat einen Token erstellt".into(),
        }),
        "token.revoke" => plain(format!(
            "hat den Token „{}“ widerrufen",
            get("name").unwrap_or_default()
        )),
        "history.revert" => plain("hat eine Änderung rückgängig gemacht".into()),
        _ => {
            let what = match event.entity.as_str() {
                "task" => "eine Aufgabe",
                "comment" => "einen Kommentar",
                "project" => "ein Projekt",
                "doc" => "ein Dokument",
                "timeline" => "einen Timeline-Eintrag",
                "actor" => "ein Profil",
                "source" => "eine Quelle",
                "task_link" => "eine Verknüpfung",
                "inbox_item" => "einen Inbox-Eintrag",
                "api_token" => "einen Token",
                "file" => "eine Datei",
                _ => "etwas",
            };
            Described {
                text: format!("hat {what} geändert"),
                detail: None,
                num: own_num,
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
    projects_open: bool,
    revert: Option<(String, String, crate::DraftId)>,
    revert_error: Option<String>,
    index: Vec<Task>,
}

impl State {
    /// The palette's "Verlauf: …" entry: the Verlauf for a range of days.
    pub fn show_history_range(&mut self, from: String, to: String, label: String, tx: &mut Tx) {
        self.history.filter.from = Some(from);
        self.history.filter.to = Some(to);
        self.history.filter.range_label = Some(label);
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
        self.history.projects_open = false;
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
        Some("cli") => Some("über die CLI"),
        Some("mcp") => Some("über MCP"),
        Some("api") => Some("über die API"),
        Some("slack") => Some("über Slack"),
        Some("system") => Some("automatisch"),
        _ => None,
    }
}

fn change(event: &HistoryEvent, data: &Snapshot) -> Option<(String, String, bool)> {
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
                .unwrap_or("Niemand")
                .into(),
            "projectId" => data
                .projects
                .iter()
                .find(|project| Some(project.id.as_str()) == text)
                .map(|project| project.name.as_str())
                .unwrap_or("Kein Projekt")
                .into(),
            "dueOn" => text
                .and_then(|date| NaiveDate::parse_from_str(date, "%Y-%m-%d").ok())
                .map(long_date)
                .unwrap_or_else(|| "Kein Datum".into()),
            "body" => text.map(str::trim).unwrap_or("Keine Beschreibung").into(),
            "blocker" => text.unwrap_or("Kein Blocker").into(),
            _ => text.unwrap_or("–").into(),
        }
    };
    Some((show(&event.before), show(&event.after), field == "body"))
}

fn target(
    event: &HistoryEvent,
    description: &Described,
    data: &Snapshot,
) -> Option<desktop::Target> {
    if let Some(num) = description.num {
        return Some(desktop::Target::Task(num));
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
        _ => None,
    }
}

fn history_chip(
    key: &str,
    title: &str,
    selected: bool,
    action: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    ghost(key, title, None, action)
        .a11y_selected(selected)
        .fill(if selected {
            strom().alpha(0.16)
        } else {
            fill_1()
        })
        .border(
            1.0,
            if selected {
                strom().alpha(0.55)
            } else {
                line()
            },
        )
}

fn filters(state: &State, data: &Snapshot) -> El {
    let history = &state.history;
    let project = history
        .filter
        .project
        .as_ref()
        .and_then(|slug| data.projects.iter().find(|p| &p.slug == slug));
    let name = project
        .map(|project| project.name.as_str())
        .unwrap_or("Alle Projekte");
    let mut bar = col()
        .w_full()
        .gap(8.0)
        .px(12.0)
        .pb(8.0)
        .child(row().child(ghost(
            "history-projects",
            name,
            Some(&icons::FOLDER),
            |s, _| s.history.projects_open = !s.history.projects_open,
        )));
    if history.projects_open {
        let mut options = tile(
            col()
                .key("history-project-options")
                .max_h(180.0)
                .gap(4.0)
                .padding(10.0)
                .radius(14.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                }),
        )
        .child(row().child(ghost(
            "history-project-all",
            "Alle Projekte",
            None,
            |s, tx| {
                s.history.filter.project = None;
                s.load_history();
                tx.focus("history-projects", true);
            },
        )));
        for project in &data.projects {
            let slug = project.slug.clone();
            options = options.child(row().child(ghost(
                &format!("history-project-{}", slug),
                &project.name,
                None,
                move |s, tx| {
                    s.history.filter.project = Some(slug.clone());
                    s.load_history();
                    tx.focus("history-projects", true);
                },
            )));
        }
        bar = bar.child(options);
    }
    let mut actors = row()
        .w_full()
        .flex_wrap()
        .gap(6.0)
        .children(history.filter.range_label.clone().map(|range| {
            history_chip("history-range", &format!("{range} ✕"), true, |s, _| {
                s.history.filter.from = None;
                s.history.filter.to = None;
                s.history.filter.range_label = None;
                s.load_history();
            })
        }))
        .child(history_chip(
            "history-all",
            "Alle",
            history.filter.actor.is_none() && !history.filter.agents_only,
            |s, _| {
                s.history.filter.actor = None;
                s.history.filter.agents_only = false;
                s.load_history();
            },
        ))
        .child(history_chip(
            "history-agents",
            "Nur Agents",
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
        ));
    let mut people: Vec<_> = data
        .actors
        .iter()
        .filter(|actor| {
            actor.disabled_at.is_none() && (!history.filter.agents_only || actor.agent())
        })
        .collect();
    people.sort_by_key(|actor| (actor.agent(), &actor.handle));
    for actor in people {
        let id = actor.handle.clone();
        let selected = Some(&id) == history.filter.actor.as_ref();
        actors = actors.child(history_chip(
            &format!("history-actor-{id}"),
            actor.display(),
            selected,
            move |s, _| {
                s.history.filter.actor = (!selected).then(|| id.clone());
                s.load_history();
            },
        ));
    }
    bar.child(actors)
}

pub fn verlauf(state: &State, _look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else {
        return el();
    };
    let history = &state.history;
    let reverted: HashSet<_> = history
        .events
        .iter()
        .filter_map(|event| event.reverts_id.as_deref())
        .collect();
    let mut list = scroller("verlauf-list").gap(3.0);
    if history.events.is_empty() && history.query.is_none() && history.error.is_none() {
        list = list.child(empty(
            if history.filter.agents_only {
                "Keine Änderungen von Agents."
            } else {
                "Noch nichts passiert."
            },
            "history-empty",
        ));
    }
    let mut day = None;
    let today = today_date();
    for event in &history.events {
        let at = crate::api::parse_time(&event.at).map(|time| time.with_timezone(&chrono::Local));
        let date = at.map(|time| time.date_naive());
        if let Some(date) = date.filter(|date| Some(*date) != day) {
            day = Some(date);
            let heading = if date == today {
                "Heute".into()
            } else if (today - date).num_days() == 1 {
                "Gestern".into()
            } else {
                long_date(date)
            };
            list = list.child(
                label(heading, META_STRONG, text_2())
                    .key(format!("history-day-{date}"))
                    .pl(14.0)
                    .pt(14.0)
                    .pb(6.0),
            );
        }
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
                    .strip_prefix("hat ")
                    .unwrap_or(&previous.text)
                    .to_owned(),
            );
            description.num = previous.num;
        }
        let name = actor
            .map(|a| a.display())
            .or(event.actor.as_deref())
            .unwrap_or("Jemand");
        let text = if event.op == "sweep" {
            description.text.clone()
        } else {
            format!("{name} {}", description.text)
        };
        let undone = reverted.contains(event.id.as_str());
        let mut details = vec![];
        if undone {
            details.push("rückgängig gemacht");
        }
        if let Some(detail) = &description.detail {
            details.push(detail);
        }
        if let Some(via) = via(event.via.as_deref()) {
            details.push(via);
        }
        let diff = change(event, data);
        let expanded = history.expanded.contains(&event.id);
        let mut summary = row()
            .key(format!("event-{}", event.id))
            .grow(1.0)
            .min_w(0.0)
            .gap(8.0)
            .py(6.0)
            .radius(10.0)
            .center_y()
            .child(avatar(actor, 30.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(2.0)
                    .child(label(&text, BODY, if undone { text_2() } else { text_1() }).wrap())
                    .children(
                        (!details.is_empty())
                            .then(|| label(details.join(" · "), META, text_3()).truncate()),
                    ),
            );
        let target_event = original.unwrap_or(event);
        let menu_target = target(target_event, &description, data);
        let timeline = target_event.entity == "timeline";
        if let Some(target) = menu_target.clone() {
            summary = summary
                .role("button")
                .label(&text)
                .focusable(true)
                .press_on_return()
                .focus_ring(2.0, 2.0, strom().alpha(0.7))
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| {
                    s.go_to(target.clone(), tx);
                    if timeline {
                        s.show_project_tab(super::projects::Tab::Timeline, tx);
                    }
                });
        }
        let mut controls = row().gap(3.0).center_y().child(label(
            at.map(|time| time.format("%H:%M").to_string())
                .unwrap_or_default(),
            META,
            text_3(),
        ));
        if diff.is_some() {
            let id = event.id.clone();
            controls = controls.child(round(
                &format!("history-diff-{id}"),
                if expanded {
                    "Änderung ausblenden"
                } else {
                    "Änderung zeigen"
                },
                &icons::CHEVRON,
                move |s, _| {
                    if !s.history.expanded.remove(&id) {
                        s.history.expanded.insert(id.clone());
                    }
                },
            ));
        }
        let may_revert = !undone && event.op != "actor.provision" && event.entity != "push_subscription";
        let event_text = text.clone();
        if may_revert {
            let id = event.id.clone();
            controls = controls.child(round(
                &format!("history-revert-{id}"),
                "Rückgängig machen",
                &icons::HISTORY,
                move |s, tx| {
                    s.history.revert = Some((id.clone(), text.clone(), crate::DraftId::default()));
                    s.history.revert_error = None;
                    tx.focus("history-revert-cancel", true);
                },
            ));
        }
        let mut entry = col()
            .key(format!("history-row-{}", event.id))
            .w_full()
            .px(9.0)
            .radius(14.0)
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(summary)
                    .child(controls),
            );
        if event.actor_kind.as_deref() == Some("agent") {
            entry = entry.border_sides([0.0, 0.0, 0.0, 2.0], hex(SCHIMMER[1]));
        }
        let has_diff = diff.is_some();
        if let Some((before, after, long)) = diff.filter(|_| expanded) {
            entry = entry.child(
                tile(col().w_full().padding(10.0).ml(38.0).gap(4.0).radius(12.0))
                    .child(
                        label(format!("Vorher · {before}"), META, text_2())
                            .wrap()
                            .max_lines(if long { 4 } else { 6 }),
                    )
                    .child(
                        label(format!("Nachher · {after}"), META, text_1())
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
                    items.push(Item::new("Öffnen", move |s, tx| {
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
                            "Änderung ausblenden"
                        } else {
                            "Änderung zeigen"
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
                        Item::new("Rückgängig machen …", move |s, tx| {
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
        list = list.child(label(error, META, glut()).wrap().role("status"));
    }
    if history.query.is_some() {
        list = list.child(label("Lädt …", META, text_2()).padding(14.0));
    } else if let Some(cursor) = &history.next {
        let cursor = cursor.clone();
        list = list.child(row().w_full().justify_center().child(ghost(
            "history-older",
            "Ältere laden",
            None,
            move |s, _| s.history_query(Some(cursor.clone()), None),
        )));
    }
    page(
        "verlauf",
        COLUMN + 32.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header(
                "Verlauf",
                Some("Wer hat was geändert. Jede Änderung lässt sich rückgängig machen.".into()),
                Some(browser_button()),
            ))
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
            .label("Rückgängig machen?")
            .modal_tx(true, |s: &mut State, tx| {
                s.close_history_revert(tx);
            }),
    )
    .child(label("Rückgängig machen?", PANEL, text_1()))
    .child(label(summary, META_STRONG, text_1()).wrap())
    .child(
        label(
            "Der vorherige Zustand wird wiederhergestellt. Das steht danach selbst im Verlauf.",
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
                "Abbrechen",
                None,
                |s, tx| {
                    s.close_history_revert(tx);
                },
            ))
            .child(
                primary(
                    state,
                    "history-revert-confirm",
                    "Rückgängig machen",
                    176.0,
                    State::history_revert,
                )
                .disabled(state.pending.is_some()),
            ),
    );
    Some(
        super::sheets::scrim("history-revert-overlay").child(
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
            "hat eine Datei geändert"
        );
    }
}
