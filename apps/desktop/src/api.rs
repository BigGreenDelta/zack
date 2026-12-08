use crate::config::Config;
use chrono::{DateTime, Utc};
use reqwest::blocking::Client;
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::time::Duration;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Draft,
    Backlog,
    #[default]
    Todo,
    Doing,
    Review,
    Done,
    Trash,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    Low,
    #[default]
    Mid,
    High,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Actor {
    pub id: String,
    pub handle: String,
    pub name: String,
    #[serde(default)]
    pub kind: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub id: String,
    pub num: u32,
    pub title: String,
    pub body: Option<String>,
    pub preview: Option<String>,
    pub status: Status,
    pub priority: Priority,
    pub assignee_id: Option<String>,
    pub assignee: Option<String>,
    pub assignee_kind: Option<String>,
    pub creator_id: Option<String>,
    pub creator: Option<String>,
    pub creator_kind: Option<String>,
    pub project_id: Option<String>,
    pub project: Option<String>,
    pub side: Option<String>,
    pub weight: Option<String>,
    pub blocker: Option<String>,
    pub due_on: Option<String>,
    pub updated_at: Option<String>,
    #[serde(default, deserialize_with = "timestamp")]
    pub expires_at: Option<DateTime<Utc>>,
    pub options: Option<Vec<String>>,
}

impl Task {
    pub fn reference(&self) -> String {
        format!("Z-{}", self.num)
    }
    pub fn row_key(&self) -> String {
        format!("task-{}", self.id)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InboxKind {
    Assigned,
    Draft,
    Expiry,
    Answer,
    Approval,
    Suggestion,
    Mention,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InboxItem {
    pub id: String,
    pub kind: InboxKind,
    pub task: Option<Task>,
    pub comment_id: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Comment {
    pub author_id: Option<String>,
    pub author: Option<String>,
    pub actor_kind: Option<String>,
    pub body: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub slug: String,
}

#[derive(Clone, Debug, Default)]
pub struct Snapshot {
    pub me: Actor,
    pub tasks: Vec<Task>,
    pub inbox: Vec<InboxItem>,
    pub actors: Vec<Actor>,
    pub projects: Vec<Project>,
}

#[derive(Debug, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub hint: Option<String>,
}

impl ApiError {
    pub fn local(message: impl Into<String>) -> Self {
        Self {
            code: "desktop".into(),
            message: message.into(),
            hint: None,
        }
    }

    pub fn one_line(&self) -> String {
        let message = if self.code == "unauthorized" {
            "Die Geräteanmeldung ist abgelaufen. Melde dich erneut an."
        } else {
            &self.message
        };
        let hint = self.hint.as_deref().filter(|hint| !message.contains(hint));
        std::iter::once(message)
            .chain(hint)
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

pub type Result<T> = std::result::Result<T, ApiError>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct NewTask {
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub priority: Option<Priority>,
    pub status: Status,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InboxAction {
    Accept,
    Later,
    Drop,
    Answer(usize),
}

#[derive(Clone, Debug)]
pub enum Edit {
    Status(Task, Status),
    Approve(Task),
    Reject(Task),
    Create(NewTask),
    Comment(Task, String),
    Inbox(InboxItem, InboxAction),
    Undo(Undo),
}

#[derive(Clone, Debug)]
pub enum Undo {
    Remote {
        events: Vec<String>,
        inverse: Option<(Task, Status)>,
    },
    Mock,
}

#[derive(Default)]
pub struct Outcome {
    pub undo: Option<Undo>,
    pub warning: Option<ApiError>,
}

pub trait Api {
    fn snapshot(&mut self) -> Result<Snapshot>;
    fn task(&mut self, task: &Task) -> Result<Task>;
    fn comments(&mut self, task: &Task) -> Result<Vec<Comment>>;
    fn edit(&mut self, edit: Edit) -> Result<Outcome>;
}

pub struct Http {
    client: Client,
    config: Config,
    // Preserve the receipt when the task write succeeds but clearing the card fails.
    partial_inbox: Option<PartialInbox>,
    me: Option<Actor>,
}

impl Http {
    pub fn new(config: Config) -> Result<Self> {
        Ok(Self {
            client: client_builder()
                .timeout(Duration::from_secs(8))
                .build()
                .map_err(|_| ApiError::local("HTTP-Client konnte nicht gestartet werden."))?,
            config,
            partial_inbox: None,
            me: None,
        })
    }

    fn call<T: DeserializeOwned>(&self, op: &str, body: impl Serialize) -> Result<T> {
        #[derive(Deserialize)]
        struct Response<T> {
            ok: bool,
            data: Option<T>,
            error: Option<ApiError>,
        }
        let response = self
            .client
            .post(format!("{}/api/v1/op/{op}", self.config.url))
            .bearer_auth(&self.config.token)
            .json(&body)
            .send()
            .map_err(|_| ApiError::local("Zack ist gerade nicht erreichbar."))?;
        let status = response.status();
        let reply = response.json::<Response<T>>().map_err(|_| {
            ApiError::local(format!("Ungültige Zack-Antwort ({op}, HTTP {status})."))
        })?;
        if reply.ok {
            reply
                .data
                .ok_or_else(|| ApiError::local(format!("Zack lieferte keine Daten für {op}.")))
        } else {
            Err(reply
                .error
                .unwrap_or_else(|| ApiError::local(format!("Zack meldet HTTP {status}."))))
        }
    }

    fn write(&self, op: &str, body: Value) -> Result<Value> {
        self.call(op, body)
    }
}

pub fn client_builder() -> reqwest::blocking::ClientBuilder {
    Client::builder()
        .connect_timeout(Duration::from_secs(4))
        .redirect(reqwest::redirect::Policy::none())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InboxRow {
    id: String,
    kind: InboxKind,
    task_id: Option<String>,
    task: Option<u32>,
    title: Option<String>,
    options: Option<Vec<String>>,
    comment_id: Option<String>,
}

#[derive(Deserialize)]
struct Event {
    id: String,
    op: String,
    after: Option<Value>,
}

struct PartialInbox {
    id: String,
    action: String,
    events: Vec<String>,
    inverse: Option<(Task, Status)>,
}

impl Api for Http {
    fn snapshot(&mut self) -> Result<Snapshot> {
        if self.me.is_none() {
            self.me = Some(self.call("me", json!({}))?);
        }
        let me = self.me.clone().unwrap();
        let mut tasks: Vec<Task> = self.call(
            "task.list",
            json!({
                "mine": true, "statuses": ["todo", "doing", "draft", "backlog"], "limit": 500
            }),
        )?;
        let rows: Vec<InboxRow> = self.call("inbox.list", json!({ "limit": 500 }))?;
        let mut inbox: Vec<_> = rows
            .into_iter()
            .map(|row| {
                let task = row.task_id.zip(row.task).map(|(id, num)| {
                    let mut task =
                        tasks
                            .iter()
                            .find(|t| t.id == id)
                            .cloned()
                            .unwrap_or_else(|| Task {
                                id,
                                num,
                                title: row.title.unwrap_or_default(),
                                ..Task::default()
                            });
                    task.options = row.options;
                    task
                });
                InboxItem {
                    id: row.id,
                    kind: row.kind,
                    task,
                    comment_id: row.comment_id,
                }
            })
            .collect();

        // The list payload is compact. Only the visible inbox card needs its full task.
        if let Some(task) = inbox.first_mut().and_then(|item| item.task.as_mut()) {
            if let Ok(detail) = self.task(task) {
                if let Some(row) = tasks.iter_mut().find(|row| row.id == detail.id) {
                    row.body.clone_from(&detail.body);
                }
                *task = detail;
            }
        }
        let actors = self
            .call("actor.list", json!({ "disabled": true }))
            .unwrap_or_default();
        let projects = self
            .call("project.list", json!({ "archived": true, "limit": 500 }))
            .unwrap_or_default();
        Ok(Snapshot {
            me,
            tasks,
            inbox,
            actors,
            projects,
        })
    }

    fn task(&mut self, task: &Task) -> Result<Task> {
        self.call("task.get", json!({ "id": task.num }))
    }

    fn comments(&mut self, task: &Task) -> Result<Vec<Comment>> {
        self.call("comment.list", json!({ "id": task.num }))
    }

    fn edit(&mut self, edit: Edit) -> Result<Outcome> {
        match edit {
            Edit::Status(task, status) => {
                self.write("task.status", json!({ "id": task.num, "status": status }))?;
            }
            Edit::Approve(task) => {
                self.write("task.approve", json!({ "id": task.num }))?;
            }
            Edit::Reject(task) => {
                self.write("task.reject", json!({ "id": task.num }))?;
            }
            Edit::Create(task) => {
                self.call::<Task>("task.create", task)?;
            }
            Edit::Comment(task, text) => {
                self.write("comment.add", json!({ "id": task.num, "text": text }))?;
            }
            Edit::Inbox(item, action) => return self.clear_card(item, action),
            Edit::Undo(Undo::Remote { events, inverse }) => return self.undo_card(events, inverse),
            Edit::Undo(Undo::Mock) => return Err(ApiError::local("Rückgängig nicht verfügbar.")),
        };
        Ok(Outcome::default())
    }
}

impl Http {
    fn event_for(&self, op: &str, change: &Value) -> Option<String> {
        let id = change.get("id")?.as_str()?;
        let actor = &self.me.as_ref()?.handle;
        let events: Vec<Event> = self
            .call(
                "history.list",
                json!({ "actor": actor, "entityId": id, "limit": 12 }),
            )
            .ok()?;
        events
            .into_iter()
            .find(|event| event.op == op && event.after.as_ref() == Some(change))
            .map(|event| event.id)
    }

    fn clear_card(&mut self, item: InboxItem, action: InboxAction) -> Result<Outcome> {
        let action_name = match action {
            InboxAction::Accept => "desktop.accept",
            InboxAction::Later => "desktop.later",
            InboxAction::Drop => "desktop.drop",
            InboxAction::Answer(_) => "desktop.answer",
        };
        let receipt = self
            .partial_inbox
            .take()
            .filter(|receipt| receipt.id == item.id);
        if receipt
            .as_ref()
            .is_some_and(|receipt| receipt.action != action_name)
        {
            self.partial_inbox = receipt;
            return Err(ApiError::local(
                "Die Aufgabe wurde aktualisiert. Wiederhole die letzte Aktion, um die Karte zu schließen.",
            ));
        }
        let mut receipt = match receipt {
            Some(receipt) => receipt,
            None => self.apply_card(&item, action, action_name)?,
        };
        let change = match self.write(
            "inbox.clear",
            json!({ "id": receipt.id, "action": receipt.action }),
        ) {
            Ok(change) => change,
            Err(error) => {
                self.partial_inbox = Some(receipt);
                return Err(error);
            }
        };
        if change.get("action").and_then(Value::as_str) == Some(&receipt.action) {
            if let Some(event) = self.event_for("inbox.clear", &change) {
                receipt.events.insert(0, event);
            }
        }
        Ok(Outcome {
            undo: (!receipt.events.is_empty() || receipt.inverse.is_some()).then_some(
                Undo::Remote {
                    events: receipt.events,
                    inverse: receipt.inverse,
                },
            ),
            warning: None,
        })
    }

    fn apply_card(
        &self,
        item: &InboxItem,
        action: InboxAction,
        action_name: &str,
    ) -> Result<PartialInbox> {
        use InboxAction::{Accept, Answer, Drop, Later};
        use InboxKind::{Approval, Assigned, Draft, Expiry, Suggestion};
        let mut receipt = PartialInbox {
            id: item.id.clone(),
            action: action_name.into(),
            events: vec![],
            inverse: None,
        };
        let Some(task) = &item.task else {
            return Ok(receipt);
        };
        let task_ref = json!({ "id": task.num });
        let (op, body) = match (item.kind, action) {
            (Assigned, Accept | Later | Drop) | (Expiry, Drop) => {
                let status = crate::state::inbox_status(item.kind, action).unwrap();
                if task.status == status {
                    return Ok(receipt);
                }
                receipt.inverse = Some((task.clone(), status));
                ("task.status", json!({ "id": task.num, "status": status }))
            }
            (Draft | Approval, Accept) => ("task.approve", task_ref),
            (Draft | Approval, Drop) => ("task.reject", task_ref),
            (Expiry, Accept) => ("task.extend", task_ref),
            (_, Answer(index)) => {
                let answer = task
                    .options
                    .as_ref()
                    .and_then(|options| options.get(index))
                    .ok_or_else(|| ApiError::local("Diese Antwort ist nicht mehr verfügbar."))?;
                ("task.answer", json!({ "id": task.num, "answer": answer }))
            }
            (Suggestion, Accept | Drop) => {
                let id = item
                    .comment_id
                    .as_ref()
                    .ok_or_else(|| ApiError::local("Vorschlag nicht gefunden."))?;
                let op = if action == Accept {
                    "suggestion.apply"
                } else {
                    "suggestion.dismiss"
                };
                (op, json!({ "id": id }))
            }
            _ => return Ok(receipt),
        };
        let change = self.write(op, body)?;
        let primary = if op == "suggestion.apply" {
            // Applying a suggestion audits the task first, then the comment and inbox item.
            let mut raw: Value = self
                .call("task.get", task_ref_for(task))
                .unwrap_or(Value::Null);
            if let Some(fields) = raw.as_object_mut() {
                for key in ["assignee", "creator", "project", "links"] {
                    fields.remove(key);
                }
            }
            raw
        } else {
            change
        };
        if let Some(event) = self.event_for(op, &primary) {
            receipt.events.push(event);
            receipt.inverse = None;
        }
        Ok(receipt)
    }

    fn undo_card(&self, events: Vec<String>, inverse: Option<(Task, Status)>) -> Result<Outcome> {
        for (index, id) in events.iter().enumerate() {
            if let Err(error) = self.write("history.revert", json!({ "id": id })) {
                if index == 0 {
                    return Err(error);
                }
                return Ok(Outcome {
                    undo: Some(Undo::Remote {
                        events: events[index..].to_vec(),
                        inverse,
                    }),
                    warning: Some(error),
                });
            }
        }
        if let Some((task, status)) = inverse {
            if self.call::<Task>("task.get", task_ref_for(&task))?.status != status {
                return Err(ApiError::local("Die Aufgabe wurde inzwischen geändert."));
            }
            if status == Status::Trash
                && matches!(task.status, Status::Todo | Status::Backlog | Status::Doing)
            {
                let restored = if task.status == Status::Doing {
                    Status::Todo
                } else {
                    task.status
                };
                self.write("task.restore", json!({ "id": task.num, "status": restored, "reason": "Inbox-Aktion rückgängig gemacht." }))?;
                if task.status == Status::Doing {
                    self.write(
                        "task.status",
                        json!({ "id": task.num, "status": task.status }),
                    )?;
                }
            } else {
                self.write(
                    "task.status",
                    json!({ "id": task.num, "status": task.status }),
                )?;
            }
            return Ok(Outcome {
                undo: None,
                warning: events.is_empty().then(|| {
                    ApiError::local("Aufgabe wiederhergestellt. Der Inbox-Eintrag bleibt gelesen.")
                }),
            });
        }
        Ok(Outcome::default())
    }
}

fn task_ref_for(task: &Task) -> Value {
    json!({ "id": task.num })
}

fn timestamp<'de, D: serde::Deserializer<'de>>(
    input: D,
) -> std::result::Result<Option<DateTime<Utc>>, D::Error> {
    Option::<String>::deserialize(input)?
        .map(|value| {
            DateTime::parse_from_rfc3339(&value)
                .or_else(|_| DateTime::parse_from_str(&value, "%Y-%m-%d %H:%M:%S%.f%#z"))
                .map(|date| date.with_timezone(&Utc))
                .map_err(serde::de::Error::custom)
        })
        .transpose()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_postgres_and_rfc3339_timestamps() {
        for expiry in ["2026-12-14 17:09:00.744+00", "2026-12-14T17:09:00.744Z"] {
            let item: Task = serde_json::from_value(json!({
                "id": "test", "num": 8, "title": "Frist", "status": "backlog", "priority": "mid",
                "expiresAt": expiry,
            }))
            .unwrap();
            assert_eq!(item.expires_at.unwrap().timestamp_millis(), 1797268140744);
        }
    }
}
