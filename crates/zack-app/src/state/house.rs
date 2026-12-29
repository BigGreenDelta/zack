//! "How we work": the team's house rules and your own, as two plain texts with a budget. They are wiki
//! pages at the addresses of [`zack_proto::House`], and saving one is an ordinary page save.
use super::{State, ToastAct, caret};
use crate::model::{Page, Remote};
use crate::sync::{PageCmd, Text};
use rune::TextEdit;
use serde_json::{Value, json};
use std::sync::Arc;
use zack_proto::{House, Id, OWN_BYTES, TEAM_BYTES};

/// Offered under the boxes. A press writes it in.
pub const EXAMPLES: [&str; 3] = [
    "Roll out without asking.",
    "Look for access before you ask me.",
    "Only plan, let subagents build.",
];
/// What the row and the screen are called.
pub const TITLE: &str = House::Team.title();

/// One text and what the server had of it when the box was filled.
#[derive(Default)]
pub struct Rules {
    pub text: TextEdit,
    filled: String,
    /// The refused edit whose words stand in the box.
    refused: Option<String>,
}
impl Rules {
    /// Whether what stands here is not saved.
    pub fn changed(&self) -> bool {
        self.text.text != self.filled || self.refused.is_some()
    }
    /// One more line, unless it is there already.
    fn add(&mut self, line: &str) {
        if line.is_empty() || self.text.text.lines().any(|l| l.trim() == line) {
            return;
        }
        let mut text = self.text.text.trim_end().to_string();
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str(line);
        caret::put(&mut self.text, &text);
    }
}

#[derive(Default)]
pub struct Form {
    pub team: Rules,
    pub own: Rules,
    /// Which box the examples go into.
    pub own_last: bool,
    /// Whether the server hands the rules to agents. None until it has said.
    pub handed_on: Option<bool>,
}
impl Form {
    /// What is typed and not saved, so a restart has it: the words it started from, what stands
    /// there, and the refused edit they are from.
    pub(super) fn unsaved(&self) -> Value {
        let both = [("team", &self.team), ("own", &self.own)].into_iter();
        let typed = both.filter(|(_, r)| r.changed() && !r.text.text.trim().is_empty());
        let typed = typed.map(|(k, r)| (k.into(), json!([r.filled, r.text.text, r.refused])));
        Value::Object(typed.collect())
    }
    pub(super) fn bring_back(&mut self, kept: &Value) {
        for (k, rules) in [("team", &mut self.team), ("own", &mut self.own)] {
            if let Some(words) = kept[k][1].as_str()
                && !rules.changed()
            {
                caret::put(&mut rules.text, words);
                rules.filled = kept[k][0].as_str().unwrap_or_default().into();
                rules.refused = kept[k][2].as_str().map(String::from);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    Save(bool),
    /// Drop what is written here and show what is saved.
    Revert(bool),
    Example(usize),
}

pub const fn budget(own: bool) -> usize {
    if own { OWN_BYTES } else { TEAM_BYTES }
}

impl State {
    /// The address of the team's rules, or of yours. None for yours when an agent is signed in.
    pub fn house_slug(&self, own: bool) -> Option<String> {
        if !own {
            return Some(House::Team.slug());
        }
        let me = self.db.person(&self.db.me).filter(|p| p.human)?;
        // The sample has no server ids, and one person to keep rules for.
        let id = me.remote.as_ref().and_then(|r| r.id.parse().ok());
        Some(House::Own(id.unwrap_or_else(Id::nil)).slug())
    }
    pub fn house_box(&self, own: bool) -> &Rules {
        if own {
            &self.house.own
        } else {
            &self.house.team
        }
    }
    fn house_box_mut(&mut self, own: bool) -> &mut Rules {
        if own {
            &mut self.house.own
        } else {
            &mut self.house.team
        }
    }
    /// Why the server did not take what was written, if it did not.
    pub fn house_refused(&self, own: bool) -> Option<&str> {
        let page = self.db.page(&self.house_slug(own)?)?;
        let kept = self.wiki.kept.get(page.key())?;
        Some(
            kept.why
                .as_deref()
                .unwrap_or("Somebody else changed it meanwhile"),
        )
    }
    /// Fill the boxes with what is saved, without touching what somebody is writing.
    pub(super) fn house_sync(&mut self) {
        if !House::reserved(&self.page) {
            return;
        }
        for own in [false, true] {
            let Some(page) = self.house_slug(own).map(|s| self.db.page(&s)) else {
                continue;
            };
            let md = page.map(|p| p.md.clone()).unwrap_or_default();
            let kept = page.and_then(|p| self.wiki.kept.get(p.key()));
            let kept = kept.map(|k| (k.key.clone(), k.mine.md.clone(), k.base.md.clone()));
            let rules = self.house_box_mut(own);
            match kept {
                Some((key, mine, base)) if rules.refused.as_ref() != Some(&key) => {
                    caret::put(&mut rules.text, &mine);
                    (rules.filled, rules.refused) = (base, Some(key));
                }
                Some(_) => {}
                None => {
                    rules.refused = None;
                    let untouched = rules.text.text == rules.filled;
                    if untouched && rules.text.text != md {
                        caret::put(&mut rules.text, &md);
                    }
                    if rules.text.text == md {
                        rules.filled = md;
                    }
                }
            }
        }
    }
    pub(super) fn house_do(&mut self, act: Do) {
        match act {
            Do::Save(own) => self.house_save(own),
            Do::Revert(own) => {
                if let Some(page) = self.house_slug(own).and_then(|s| self.db.page(&s)) {
                    let key = page.key().to_string();
                    if let Some(k) = self.wiki.kept.get(&key).cloned()
                        && let Some(live) = &mut self.live
                    {
                        live.page(PageCmd::Settle {
                            page: k.page,
                            key: k.key,
                        });
                    }
                    self.wiki_done_with(&key);
                }
                *self.house_box_mut(own) = Rules::default();
                self.house_sync();
            }
            Do::Example(n) => {
                let own = self.house.own_last && self.house_slug(true).is_some();
                let Some(words) = EXAMPLES.get(n) else { return };
                self.house_box_mut(own).add(words);
            }
        }
    }
    /// Why a person said no, as one more line for their own agents. It counts once they save it.
    pub(super) fn always(&mut self, words: &str) {
        self.house_sync();
        let line: Vec<&str> = words.split_whitespace().collect();
        self.house.own.add(&line.join(" "));
        self.house.own_last = true;
    }
    fn house_save(&mut self, own: bool) {
        // Only a person writes these, and an agent has no field for them.
        if self.needs_proof() {
            return;
        }
        let Some(slug) = self.house_slug(own) else {
            return;
        };
        let rules = self.house_box_mut(own);
        let md = rules.text.text.trim_end().to_string();
        let over = md.len().saturating_sub(budget(own));
        if over > 0 {
            let text = format!("Too long by {over}. Cut some and save again.");
            return self.warn(text, ToastAct::None);
        }
        if !rules.changed() {
            return;
        }
        // Where what somebody else wrote meanwhile has to be merged in, this is where we started. A
        // refused edit that is sent again stands on what is there now.
        let started = rules.filled.clone();
        let refused = rules.refused.take();
        if md != rules.text.text {
            caret::put(&mut rules.text, &md);
        }
        rules.filled = md.clone();
        let base = match self.db.page(&slug) {
            Some(p) => Text {
                title: p.name.clone(),
                md: if refused.is_some() {
                    p.md.clone()
                } else {
                    started
                },
            },
            None => {
                self.new_house_page(&slug);
                Text::default()
            }
        };
        if let Some(key) = self.db.page(&slug).map(|p| p.key().to_string())
            && refused.is_some()
        {
            self.wiki.kept.remove(&key);
            self.wiki.replaces = refused;
        }
        let title = self.db.page(&slug).map(|p| p.name.clone());
        let text = Text {
            title: title.unwrap_or_default(),
            md,
        };
        self.write_page(&slug, Some(&base), &text, None);
    }
    fn new_house_page(&mut self, slug: &str) {
        let remote = self.live.is_some().then(|| Remote {
            id: Id::new_v4().to_string(),
            rev: "0".into(),
        });
        self.db.pages.push(Arc::new(Page {
            id: slug.into(),
            name: House::of(slug).map_or(TITLE, House::title).into(),
            editor: "you, now".into(),
            remote,
            ..Page::default()
        }));
        self.db.sort_pages();
    }
}
