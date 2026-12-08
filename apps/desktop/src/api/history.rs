use super::*;

pub const PAGE_SIZE: usize = 100;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryFilter {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    pub agents_only: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryQuery {
    pub filter: HistoryFilter,
    pub before: Option<String>,
    pub pages: usize,
}

impl Http {
    pub(super) fn load_history(&self, query: &HistoryQuery) -> Result<Vec<HistoryEvent>> {
        let mut events = Vec::new();
        let mut before = query.before.clone();
        let mut body = json!(query.filter);
        body["limit"] = json!(PAGE_SIZE);
        for _ in 0..query.pages {
            if let Some(cursor) = &before {
                body["before"] = json!(cursor);
            }
            let page: Vec<HistoryEvent> = self.call("history.list", &body)?;
            let full = page.len() == PAGE_SIZE;
            before = page.last().map(|event| event.id.clone());
            events.extend(page);
            if !full {
                break;
            }
        }
        Ok(events)
    }

    pub(super) fn load_history_index(&self) -> Result<Vec<Task>> {
        self.call(
            "task.list",
            json!({
                "statuses": ["draft", "backlog", "todo", "doing", "review", "done", "trash"],
                "limit": 500
            }),
        )
    }

    pub(super) fn revert_event(&mut self, id: &str) -> Result<()> {
        self.write("history.revert", json!({ "id": id }))
            .map_err(revert_error)?;
        self.me = None;
        Ok(())
    }
}

pub(super) fn revert_error(mut error: ApiError) -> ApiError {
    for (prefix, translation) in [
        (
            "This record changed after the event",
            "Das wurde danach noch einmal geändert. Erst die neueren Änderungen rückgängig machen.",
        ),
        (
            "This event has already been reverted",
            "Das ist schon rückgängig gemacht.",
        ),
        (
            "Agents may only revert",
            "Agents dürfen nur Änderungen von Agents rückgängig machen.",
        ),
    ] {
        if error.message.starts_with(prefix) {
            error.message = translation.into();
            error.hint = None;
            break;
        }
    }
    error
}
