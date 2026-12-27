//! Ours: the section "Saved" of the wiki and the page of one saved chat, as on the web
//! (`apps/web/src/wiki/saved`). The entries are the stored sources (`source.list` with
//! `saved`, `source.get`); nothing is copied, and nothing here writes.

use super::api::{self, Backend};
use super::memory::View;
use super::Reply as WikiReply;
use crate::State;
use crate::api::Result;
use crate::i18n::messages;
use rune::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use std::rc::Rc;

/// One read of the list, as on the web.
const PAGE: usize = 50;
/// Longer pieces are cut, so one endless message never costs a whole frame.
const LONGEST: usize = 4_000;

/// Where a saved chat stands (`packages/core/src/chores/saved.ts`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filing {
    pub state: String,
    pub urgent: bool,
    pub held: bool,
    pub note: Option<String>,
}

impl Filing {
    pub fn sorted(&self) -> bool {
        self.state == "sorted"
    }

    pub fn state_label(&self) -> &'static str {
        if self.held {
            return messages::saved_held();
        }
        match self.state.as_str() {
            "sorting" => messages::saved_sorting(),
            "sorted" => messages::saved_sorted(),
            "failed" => messages::saved_failed(),
            _ => messages::saved_waiting(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Row {
    pub id: String,
    pub title: String,
    pub occurred_at: String,
    pub saved: Option<Filing>,
}

impl Row {
    pub fn sorted(&self) -> bool {
        self.saved.as_ref().is_some_and(Filing::sorted)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct PageRef {
    pub slug: String,
    pub title: String,
    #[serde(default)]
    pub draft: bool,
}

/// `source.get` without its text.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Chat {
    pub id: String,
    pub title: String,
    pub occurred_at: String,
    pub meta: Value,
    pub saved: Option<Filing>,
    pub pages: Vec<PageRef>,
}

impl Chat {
    /// Changes only when a secret was taken out of the stored text.
    fn version(&self) -> i64 {
        self.meta["secretsRemoved"].as_i64().unwrap_or(0)
    }
}

/// The section and the open chat (on `memory::Views`).
#[derive(Default)]
pub struct Saved {
    pub rows: Option<Vec<Row>>,
    pub more: bool,
    /// The id of the chat `View::Chat` shows.
    pub open: Option<String>,
    pub chat: Option<Result<Chat>>,
    /// The open chat's text in pieces, and the version they were read at.
    pub text: Option<(i64, Rc<Vec<String>>)>,
}

impl Saved {
    pub fn waiting(&self) -> usize {
        self.rows.iter().flatten().filter(|row| !row.sorted()).count()
    }
}

impl super::memory::Views {
    /// The web address of what is shown, for "open in the browser".
    pub fn saved_path(&self) -> Option<String> {
        match self.open? {
            View::Saved => Some("/wiki?view=saved".into()),
            View::Chat => self.saved.open.as_ref().map(|id| format!("/wiki/saved/{id}")),
            _ => None,
        }
    }
}

pub enum Reply {
    List { offset: usize, result: Result<Vec<Row>> },
    Chat { id: String, result: Box<Result<Chat>> },
    Text { id: String, version: i64, result: Result<Vec<String>> },
}

/// `## User, 2026-03-04 10:00`: how a save script heads each turn.
fn turn(line: &str) -> bool {
    line.strip_prefix("## ").and_then(|rest| rest.rsplit_once(", ")).is_some_and(|(_, at)| {
        at.len() == 16 && at.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            10 => b == b' ',
            13 => b == b':',
            _ => b.is_ascii_digit(),
        })
    })
}

/// The whole text in readable pieces; joined they are the text again. A piece starts at each
/// turn, and a long one is cut at an empty line outside a code block where there is one.
pub fn pieces(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut piece = String::new();
    // The last place in `piece` an empty line outside a code block ended.
    let mut gap = 0;
    let mut fenced = false;
    for line in text.split_inclusive('\n') {
        let bare = line.trim_end_matches(['\n', '\r']);
        if turn(bare) {
            if !piece.is_empty() {
                out.push(std::mem::take(&mut piece));
            }
            (gap, fenced) = (0, false);
        }
        if super::model::fence_marker(bare).is_some() {
            fenced = !fenced;
        }
        if !piece.is_empty() && piece.len() + line.len() > LONGEST {
            let rest = if gap > 0 { piece.split_off(gap) } else { String::new() };
            out.push(std::mem::replace(&mut piece, rest));
            gap = 0;
        }
        piece.push_str(line);
        while piece.len() > LONGEST * 2 {
            let mut at = LONGEST;
            while !piece.is_char_boundary(at) {
                at -= 1;
            }
            if let Some(space) = piece[..at].rfind(' ') {
                at = space + 1;
            }
            let rest = piece.split_off(at);
            out.push(std::mem::replace(&mut piece, rest));
            gap = 0;
        }
        if bare.trim().is_empty() && !fenced {
            gap = piece.len();
        }
    }
    if !piece.is_empty() {
        out.push(piece);
    }
    out
}

impl State {
    /// Opens the page of one saved chat (`/wiki/saved/<id>` on the web).
    pub fn open_saved(&mut self, id: &str, tx: &mut Tx) {
        if !self.area_on("wiki") {
            return;
        }
        let saved = &mut self.wiki.views.saved;
        if saved.open.as_deref() != Some(id) {
            saved.open = Some(id.to_string());
            saved.chat = None;
            saved.text = None;
        }
        self.memory_show(View::Chat, tx);
    }

    /// The list always (the link counts what waits), the open chat while its page is shown.
    pub fn saved_reload(&mut self, tx: &mut Tx) {
        let shown = self.wiki.views.saved.rows.as_ref().map_or(PAGE, |rows| rows.len().next_multiple_of(PAGE).clamp(PAGE, 200));
        self.saved_list(0, shown, tx);
        if self.wiki.views.open != Some(View::Chat) {
            return;
        }
        let Some(id) = self.wiki.views.saved.open.clone() else { return };
        self.wiki_run(
            Box::new(move |api: &mut dyn Backend| {
                let result = Box::new(api::call(api, "source.get", json!({ "id": id })));
                WikiReply::Memory(super::memory::Reply::Saved(Reply::Chat { id, result }))
            }),
            tx,
        );
    }

    pub fn saved_more(&mut self, tx: &mut Tx) {
        let offset = self.wiki.views.saved.rows.as_ref().map_or(0, Vec::len);
        self.saved_list(offset, PAGE, tx);
    }

    fn saved_list(&mut self, offset: usize, limit: usize, tx: &mut Tx) {
        self.wiki_run(
            Box::new(move |api: &mut dyn Backend| {
                let result = api::call(api, "source.list", json!({ "saved": true, "offset": offset, "limit": limit }));
                WikiReply::Memory(super::memory::Reply::Saved(Reply::List { offset, result }))
            }),
            tx,
        );
    }

    pub(super) fn saved_reply(&mut self, reply: Reply, tx: &mut Tx) {
        let shown = self.wiki.views.open;
        let saved = &mut self.wiki.views.saved;
        match reply {
            Reply::List { offset, result: Ok(rows) } => {
                saved.more = !rows.is_empty() && rows.len().is_multiple_of(PAGE);
                let list = saved.rows.get_or_insert_default();
                list.truncate(offset);
                for row in rows {
                    if !list.iter().any(|known| known.id == row.id) {
                        list.push(row);
                    }
                }
            }
            Reply::List { result: Err(error), .. } => {
                if shown == Some(View::Saved) {
                    self.error = Some(error.one_line());
                }
            }
            Reply::Chat { id, result } if saved.open.as_ref() == Some(&id) => {
                let version = result.as_ref().as_ref().ok().map(Chat::version);
                saved.chat = Some(*result);
                if let Some(version) = version.filter(|v| saved.text.as_ref().is_none_or(|(read, _)| read != v)) {
                    self.wiki_run(
                        Box::new(move |api: &mut dyn Backend| {
                            #[derive(Deserialize)]
                            struct Text {
                                text: Option<String>,
                            }
                            let result = api::call::<Text>(api, "source.get", json!({ "id": id, "text": true }))
                                .map(|source| pieces(&source.text.unwrap_or_default()));
                            WikiReply::Memory(super::memory::Reply::Saved(Reply::Text { id, version, result }))
                        }),
                        tx,
                    );
                }
            }
            Reply::Text { id, version, result } if saved.open.as_ref() == Some(&id) => match result {
                Ok(pieces) => saved.text = Some((version, Rc::new(pieces))),
                Err(error) => self.error = Some(error.one_line()),
            },
            Reply::Chat { .. } | Reply::Text { .. } => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wiki::tests::{held, mock, settle};

    #[test]
    fn a_long_text_comes_in_pieces_and_loses_nothing() {
        let code = format!("```\n{}```\n", "let glaze = 1;\n\n".repeat(150));
        let text = format!(
            "Note\n\n---\n\n## User, 2026-03-04 10:00\n\nHi\n\n## Assistant, 2026-03-04 10:01\n\n{}{code}\n{}",
            "Kiln 😀 text.\n\n".repeat(600),
            "ü".repeat(20_000),
        );
        let parts = pieces(&text);
        assert_eq!(parts.concat(), text);
        assert!(parts.iter().all(|part| part.len() <= LONGEST * 2), "{:?}", parts.iter().map(String::len).collect::<Vec<_>>());
        assert_eq!(parts.iter().filter(|part| part.starts_with("## ")).count(), 2);
        assert!(parts.iter().any(|part| part.contains(&code)), "a code block that fits stays whole");
        assert!(pieces("").is_empty());
    }

    #[test]
    fn a_later_part_of_a_chat_says_what_it_waits_for() {
        let filing = |held: bool| -> Filing { serde_json::from_value(json!({"state": "waiting", "urgent": false, "note": null, "held": held})).unwrap() };
        assert_eq!(filing(false).state_label(), messages::saved_waiting());
        assert_eq!(filing(true).state_label(), messages::saved_held());
    }

    #[test]
    fn the_section_lists_waiting_chats_first_and_opens_one_with_its_text() {
        let mut state = held();
        state.memory_show(View::Saved, &mut Tx::default());
        settle(&mut state);
        let rows = state.wiki.views.saved.rows.clone().unwrap();
        assert_eq!(rows.iter().map(|r| r.sorted()).collect::<Vec<_>>(), [false, false, true]);
        assert!(rows[0].saved.as_ref().unwrap().urgent);
        assert_eq!(state.wiki.views.saved.waiting(), 2);

        state.open_saved(&rows[2].id, &mut Tx::default());
        settle(&mut state);
        let saved = &state.wiki.views.saved;
        let chat = saved.chat.as_ref().unwrap().as_ref().unwrap();
        assert_eq!((chat.title.as_str(), chat.pages.len()), (rows[2].title.as_str(), 1));
        assert!(chat.pages[0].draft);
        assert!(saved.text.as_ref().unwrap().1.concat().contains("## User, "));

        // A refresh reads the state again, not the text.
        state.memory_reload_views(&mut Tx::default());
        settle(&mut state);
        let texts = mock(&mut state).calls.iter().filter(|(op, body)| op == "source.get" && body["text"] == true).count();
        assert_eq!(texts, 1);

        state.open_saved("00000000-0000-4000-8000-000000000000", &mut Tx::default());
        settle(&mut state);
        assert!(state.wiki.views.saved.chat.as_ref().unwrap().is_err());
    }
}
