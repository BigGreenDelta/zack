use crate::{
    State, Submitted,
    api::{self, Edit, HistoryEvent, Page, Task, TaskHit},
};
use rune::{TextEdit, Tx, WakeKey};
use serde::Deserialize;
use serde_json::{Value, json};

const RUN_WAKE: WakeKey = WakeKey::new(5);

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum TextField {
    Title,
    Body,
}

impl TextField {
    pub fn key(self) -> &'static str {
        match self {
            Self::Title => "task-title-input",
            Self::Body => "task-body-input",
        }
    }
}

pub struct Inline {
    pub field: TextField,
    pub value: TextEdit,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Extra {
    pub inline: Option<Inline>,
    pub menu: bool,
    pub answers: Option<Vec<TextEdit>>,
    pub due: Option<TextEdit>,
    pub link: Option<LinkSearch>,
    pub author: Option<String>,
    pub history: Option<api::Result<Vec<HistoryEvent>>>,
    pub runs: Option<api::Result<Vec<Run>>>,
    pub detail_error: Option<String>,
}

#[derive(Default)]
pub struct LinkSearch {
    pub input: TextEdit,
    pub query: String,
    pub results: Vec<TaskHit>,
    pub error: Option<String>,
    pub blocks: bool,
}

#[derive(Clone, Debug)]
pub enum Write {
    Update(u32, Value),
    Link {
        task: u32,
        other: u32,
        kind: String,
        remove: bool,
    },
    CancelRun(String),
    Revert(String),
}

impl Write {
    pub fn payload(self) -> (&'static str, Value) {
        match self {
            Self::Update(num, mut patch) => {
                patch["id"] = json!(num);
                ("task.update", patch)
            }
            Self::Link {
                task,
                other,
                kind,
                remove,
            } => (
                if remove { "task.unlink" } else { "task.link" },
                json!({ "id": task, "to": other, "kind": kind }),
            ),
            Self::CancelRun(id) => ("run.cancel", json!({ "id": id })),
            Self::Revert(id) => ("history.revert", json!({ "id": id })),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    pub id: String,
    pub task: u32,
    pub title: String,
    pub handle: String,
    pub executor: String,
    pub state: String,
    pub active: bool,
    pub started_at: String,
    pub cancel_requested_at: Option<String>,
    pub evidence: Option<String>,
    pub url: Option<String>,
}

impl State {
    pub fn edit_inline(&mut self, field: TextField, tx: &mut Tx) {
        let Some(panel) = &mut self.panel else { return };
        if self.pending.is_some() {
            return;
        }
        let current = match field {
            TextField::Title => panel.task.title.as_str(),
            TextField::Body => panel.task.body.as_deref().unwrap_or_default(),
        };
        let mut value = TextEdit::default();
        value.replace_text(current);
        panel.extra.inline = Some(Inline {
            field,
            value,
            error: None,
        });
        tx.focus(field.key(), true);
    }

    pub fn save_inline(&mut self, tx: &mut Tx) {
        let Some(panel) = &mut self.panel else { return };
        let Some(inline) = &mut panel.extra.inline else {
            return;
        };
        if self.pending.is_some() {
            return;
        }
        let value = inline.value.text.trim();
        let patch = match inline.field {
            TextField::Title if value.is_empty() => {
                inline.error = Some("Gib einen Titel ein.".into());
                return;
            }
            TextField::Title if value == panel.task.title => None,
            TextField::Title => Some(json!({ "title": value })),
            TextField::Body if value == panel.task.body.as_deref().unwrap_or_default() => None,
            TextField::Body => Some(json!({ "body": (!value.is_empty()).then_some(value) })),
        };
        let num = panel.task.num;
        if let Some(patch) = patch {
            inline.error = None;
            self.submit(
                Edit::Panel(Write::Update(num, patch)),
                Submitted::PanelInline(num),
                tx,
            );
        } else {
            panel.extra.inline = None;
        }
    }

    pub fn panel_date(&mut self, tx: &mut Tx) {
        let Some(panel) = &self.panel else { return };
        let Some(field) = &panel.extra.due else {
            return;
        };
        let date = field.text.trim();
        let value = if date.is_empty() {
            None
        } else if let Ok(date) = chrono::NaiveDate::parse_from_str(date, "%Y-%m-%d") {
            Some(date.to_string())
        } else {
            self.error = Some("Gib ein gültiges Datum ein (JJJJ-MM-TT).".into());
            return;
        };
        let num = panel.task.num;
        self.submit(
            Edit::Panel(Write::Update(num, json!({ "dueOn": value }))),
            Submitted::PanelForm(num),
            tx,
        );
    }

    pub fn panel_answers(&mut self, tx: &mut Tx) {
        let Some(panel) = &self.panel else { return };
        let Some(fields) = &panel.extra.answers else {
            return;
        };
        let choices: Vec<_> = fields
            .iter()
            .map(|field| field.text.trim())
            .filter(|choice| !choice.is_empty())
            .collect();
        if choices.len() == 1 {
            self.error = Some("Mindestens zwei Antwortoptionen, oder keine.".into());
            return;
        }
        let num = panel.task.num;
        let options = (!choices.is_empty()).then_some(choices);
        self.submit(
            Edit::Panel(Write::Update(num, json!({ "options": options }))),
            Submitted::PanelForm(num),
            tx,
        );
    }

    pub fn link_task(&mut self, other: u32, tx: &mut Tx) {
        let Some(panel) = &self.panel else { return };
        let Some(search) = &panel.extra.link else {
            return;
        };
        let num = panel.task.num;
        let kind = if search.blocks { "blocks" } else { "relates" };
        self.submit(
            Edit::Panel(Write::Link {
                task: num,
                other,
                kind: kind.into(),
                remove: false,
            }),
            Submitted::PanelForm(num),
            tx,
        );
    }

    pub fn poll_task_detail(&mut self, clock: f64, tx: &mut Tx) -> bool {
        let mut changed = false;
        if let Some(panel) = &mut self.panel {
            let num = panel.task.num;
            if let Some(search) = &mut panel.extra.link {
                let query = search.input.text.trim();
                if query != search.query {
                    search.query = query.into();
                    search.results.clear();
                    search.error = None;
                    if !query.is_empty() {
                        let page = Page::LinkSearch(num, search.query.clone());
                        self.load(page);
                    }
                    changed = true;
                }
            }
        }
        let target = self
            .panel
            .as_ref()
            .map(|panel| Some(panel.task.num))
            .or_else(|| (self.model.screen == crate::Screen::Team).then_some(None));
        if let Some(task) = target {
            if clock >= self.next_runs || Some(task) != self.run_target {
                self.next_runs = clock + 30.0;
                self.run_target = Some(task);
                self.load(Page::Runs(task));
                changed = true;
            }
            tx.wake_at_key(RUN_WAKE, self.next_runs);
        } else {
            self.run_target = None;
        }
        changed
    }

    pub fn refresh_task_log(&mut self) {
        if let Some((num, history)) = self
            .panel
            .as_ref()
            .map(|panel| (panel.task.num, panel.extra.history.is_some()))
        {
            if history {
                self.load(Page::TaskHistory(num));
            }
        }
    }

    pub fn finish_panel_write(&mut self, submitted: Submitted, suggested: bool, tx: &mut Tx) {
        match submitted {
            Submitted::PanelInline(num) => {
                if let Some(panel) = self.panel.as_mut().filter(|panel| panel.task.num == num) {
                    panel.extra.inline = None;
                }
                if suggested {
                    self.error = Some("Änderung vorgeschlagen.".into());
                }
            }
            Submitted::PanelForm(num) => {
                if let Some(panel) = self.panel.as_mut().filter(|panel| panel.task.num == num) {
                    panel.extra.answers = None;
                    panel.extra.due = None;
                    panel.extra.link = None;
                }
                tx.blur();
            }
            Submitted::PanelRun => {
                self.run_target = None;
                self.next_runs = 0.0;
            }
            Submitted::PanelRevert => {
                self.error = Some("Rückgängig gemacht.".into());
            }
            _ => {}
        }
        self.refresh_task_log();
    }

    pub fn pick_panel_field(&mut self, task: Task, key: &str, value: Option<String>, tx: &mut Tx) {
        if key == "dueOn" && value.as_deref() == Some("__custom") {
            if let Some(panel) = &mut self.panel {
                let mut field = TextEdit::default();
                field.replace_text(task.due_on.as_deref().unwrap_or_default());
                panel.extra.due = Some(field);
                tx.focus("panel-due-input", true);
            }
            return;
        }
        self.submit(
            Edit::Panel(Write::Update(task.num, json!({ (key): value }))),
            Submitted::None,
            tx,
        );
    }
}
