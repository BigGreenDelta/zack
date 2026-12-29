//! "How we work": the team's house rules and your own, as two plain texts with a budget. They are wiki
//! pages at the addresses of [`zack_proto::House`], and saving one is an ordinary page save.
use super::{State, ToastAct, caret};
use crate::document::edit::{Editor, Pick};
use crate::model::{Page, Remote};
use crate::sync::{Kept, PageCmd, Text, united};
use rune::TextEdit;
use serde_json::{Value, json};
use std::sync::Arc;
use zack_i18n::{t, worded};
use zack_proto::{House, Id, OWN_BYTES, TEAM_BYTES};

/// Offered under the boxes. A press writes it in.
pub const EXAMPLES: [&str; 3] = [
    "Roll out without asking.",
    "Look for access before you ask me.",
    "Only plan, let subagents build.",
];

/// Why an edit waits when somebody else saved the same place.
const CHANGED: &str = "Somebody else changed it meanwhile";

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
    /// The words of a refused edit stand here from now on, together with what was typed after it was
    /// sent. They are put together as in a wiki page.
    fn take_up(&mut self, k: &Kept) {
        let text = |md: &str| Text {
            title: k.mine.title.clone(),
            md: md.into(),
        };
        let all = united(&text(&self.filled), &text(&self.text.text), k).md;
        self.put(&all);
        (self.filled, self.refused) = (k.base.md.clone(), Some(k.key.clone()));
    }
    /// What is saved by now comes into the box. Where both changed the same place, nothing moves until
    /// somebody has chosen.
    fn follow(&mut self, saved: Option<&str>) {
        let untouched = self.text.text == self.filled;
        let Some(saved) = saved else {
            // No page: none was saved yet, or it never got to the server. The words stay.
            if untouched {
                self.filled.clear();
            }
            return;
        };
        let all = if untouched {
            Some(saved.into())
        } else if self.text.text.trim_end() == saved || self.filled == saved {
            Some(self.text.text.clone())
        } else {
            merged(&self.filled, &self.text.text, saved, None)
        };
        if let Some(all) = all {
            self.put(&all);
            self.filled = saved.into();
        }
    }
    fn put(&mut self, text: &str) {
        if self.text.text != text {
            caret::put(&mut self.text, text);
        }
    }
}

/// `mine` with what somebody else made of `base` in it, merged as a wiki page is. `pick` decides the
/// places both changed; without it they are a question, and there is no text yet.
fn merged(base: &str, mine: &str, theirs: &str, pick: Option<Pick>) -> Option<String> {
    let mut page = Editor::open(mine);
    page.merge(base, theirs);
    while !page.disputes.is_empty() {
        page.settle(0, pick?);
    }
    Some(page.doc.markdown())
}

#[derive(Default)]
pub struct Form {
    pub team: Rules,
    pub own: Rules,
    /// Which box the examples go into when neither has the caret.
    pub own_last: bool,
    /// Whether the server hands the rules to agents. None until it has said.
    pub handed_on: Option<bool>,
    /// A refused edit came in and the pages on screen are from before it. Nothing is compared with
    /// them until the next ones are here.
    pub(super) behind: bool,
}
impl Form {
    /// What is typed and not saved, so a restart has it: the words it started from, what stands
    /// there, and the refused edit they are from.
    pub(super) fn unsaved(&self) -> Value {
        let both = [("team", &self.team), ("own", &self.own)].into_iter();
        // A box somebody emptied is an edit like any other.
        let typed = both.filter(|(_, r)| r.changed());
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
    /// Both changed the same place. The number is the revision of theirs that was on screen.
    Choose(bool, Pick, u64),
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
        match &kept.why {
            Some(why) => Some(why),
            // Once their version is in the box, or a choice was made, that is told.
            None => {
                (self.house.behind || self.house_box(own).filled == kept.base.md).then_some(CHANGED)
            }
        }
    }
    /// What is saved, and its revision, when it changed the same place as what is written here.
    pub fn house_theirs(&self, own: bool) -> Option<(&str, u64)> {
        let page = self.db.page(&self.house_slug(own)?)?;
        let rules = self.house_box(own);
        let written = &rules.text.text;
        let open = !self.house.behind
            && rules.changed()
            && page.md != rules.filled
            && written.trim_end() != page.md
            && merged(&rules.filled, written, &page.md, None).is_none();
        let rev = page.remote.as_ref().and_then(|r| r.rev.parse().ok());
        open.then_some((&*page.md, rev.unwrap_or_default()))
    }
    /// Fill the boxes with what is saved, without losing what somebody is writing.
    pub(super) fn house_sync(&mut self) {
        // What was typed before a restart comes after the kept edits, and goes into the boxes first.
        if !House::reserved(&self.page) || self.live.is_some() && !self.drafts_known {
            return;
        }
        for own in [false, true] {
            let Some(slug) = self.house_slug(own) else {
                continue;
            };
            let page = self.db.page(&slug);
            let saved = page.map(|p| p.md.clone());
            let kept = page.and_then(|p| self.wiki.kept.get(p.key())).cloned();
            let behind = self.house.behind;
            let rules = self.house_box_mut(own);
            match kept {
                Some(k) if rules.refused.as_ref() != Some(&k.key) => rules.take_up(&k),
                Some(_) => {}
                None => rules.refused = None,
            }
            if !behind {
                rules.follow(saved.as_deref());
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
                let form = &self.house;
                let last = form.own_last && !form.team.text.focused;
                let own = (form.own.text.focused || last) && self.house_slug(true).is_some();
                let Some(words) = EXAMPLES.get(n).map(|words| worded(words)) else {
                    return;
                };
                let rules = self.house_box_mut(own);
                if !rules.text.text.contains(&*words) {
                    rules.add(&words);
                }
            }
            Do::Choose(own, pick, rev) => {
                let Some((theirs, now)) = self.house_theirs(own) else {
                    return;
                };
                if now != rev {
                    return;
                }
                let theirs = theirs.to_string();
                let rules = self.house_box_mut(own);
                let Some(all) = merged(&rules.filled, &rules.text.text, &theirs, Some(pick)) else {
                    return;
                };
                rules.put(&all);
                rules.filled = theirs;
                // Nothing of mine is left, so there is nothing to keep.
                if rules.text.text.trim_end() == rules.filled.trim_end() {
                    self.house_do(Do::Revert(own));
                }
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
        self.house_sync();
        if self.house.behind {
            return self.warn(t!("house.still_getting"), ToastAct::None);
        }
        if self.house_theirs(own).is_some() {
            return self.warn(t!("house.choose_first"), ToastAct::None);
        }
        let rules = self.house_box_mut(own);
        let md = rules.text.text.trim_end().to_string();
        let over = md.len().saturating_sub(budget(own));
        if over > 0 {
            let text = t!("house.too_long_save", n = over);
            return self.warn(text, ToastAct::None);
        }
        if !rules.changed() {
            return;
        }
        // What somebody else saved meanwhile is in the box by now, and this is it.
        let started = rules.filled.clone();
        let refused = rules.refused.take();
        if md != rules.text.text {
            caret::put(&mut rules.text, &md);
        }
        rules.filled = md.clone();
        let base = match self.db.page(&slug) {
            Some(p) => Text {
                title: p.name.clone(),
                md: started,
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
            name: House::of(slug).unwrap_or(House::Team).title().into(),
            editor: t!("wiki.you_now").into(),
            remote,
            ..Page::default()
        }));
        self.db.sort_pages();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::Act;
    use crate::theme::{Accent, Theme};

    #[test]
    fn an_emptied_rule_waits_over_a_restart() {
        for own in [false, true] {
            let mut s = State::new(crate::demo::db(), Theme::Dark, Accent::Steel);
            let slug = s.house_slug(own).unwrap();
            s.db.pages.push(Arc::new(Page {
                id: slug.clone(),
                md: "Friday".into(),
                ..Page::default()
            }));
            s.apply(Act::OpenPage(House::Team.slug()));
            s.house_sync();
            assert_eq!(s.house_box(own).text.text, "Friday");
            s.house_box_mut(own).text = TextEdit::new("");

            let mut next = State::new(s.db.clone(), Theme::Dark, Accent::Steel);
            next.page = House::Team.slug();
            next.house.bring_back(&s.house.unsaved());
            next.house_sync();
            let rules = next.house_box(own);
            assert_eq!(
                (&*rules.text.text, rules.changed()),
                ("", true),
                "own {own}"
            );
            next.house_do(Do::Revert(own));
            let rules = next.house_box(own);
            assert_eq!((&*rules.text.text, rules.changed()), ("Friday", false));
        }
    }
}
