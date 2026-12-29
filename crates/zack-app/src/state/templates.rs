//! Templates of issues and projects. A template is a page of the wiki below `templates/issues` or
//! `templates/projects`, so everybody edits it like any page and sees who may read it. Its words are the
//! description. What a page has no words for stands in one comment at its end.
use super::*;

const MARK: &str = "<!-- zack ";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Of {
    Issue,
    Project,
}
impl Of {
    fn folder(self) -> &'static str {
        match self {
            Self::Issue => "templates/issues",
            Self::Project => "templates/projects",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Do {
    /// Which one fills the open form.
    Choose(Of),
    /// The page, by its lasting key.
    Use(Of, String),
    /// Leave out what the template would add besides the form.
    Only,
    SaveIssue(String),
    SaveProject(String),
}

/// What comes with a new issue or project besides its form.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct More {
    /// Titles of sub-issues.
    pub subs: Vec<String>,
    /// Milestones with their day, counted from the first.
    pub stones: Vec<(String, Option<i64>)>,
}
impl More {
    pub fn is_empty(&self) -> bool {
        self.subs.is_empty() && self.stones.is_empty()
    }
    pub(super) fn value(&self) -> Value {
        json!({"subs": self.subs, "milestones": self.stones})
    }
    pub(super) fn read(v: &Value) -> Self {
        let list = |k: &str| v[k].clone();
        Self {
            subs: serde_json::from_value(list("subs")).unwrap_or_default(),
            stones: serde_json::from_value(list("milestones")).unwrap_or_default(),
        }
    }
    /// "Adds 3 sub-issues".
    pub fn says(&self) -> String {
        match (self.subs.len(), self.stones.len()) {
            (0, m) => tn!("linear-edit.adds_milestones", m),
            (s, _) => tn!("linear-edit.adds_sub_issues", s),
        }
    }
}

/// The words of a template, and what its last comment holds.
fn parts(md: &str) -> (String, Value) {
    let whole = || (md.trim().to_string(), Value::Null);
    let Some((words, rest)) = md.rsplit_once(MARK) else {
        return whole();
    };
    let Some((held, after)) = rest.split_once("-->") else {
        return whole();
    };
    match serde_json::from_str(held.trim()) {
        Ok(v) if after.trim().is_empty() => (words.trim().to_string(), v),
        // Somebody wrote into it. Then it is text like any other.
        _ => whole(),
    }
}
fn page_of(words: &str, held: &Value) -> String {
    // Two dashes and a bracket in a name would end the comment.
    let held = held.to_string().replace('>', "\\u003e");
    format!("{}\n\n{MARK}{held} -->\n", words.trim())
        .trim_start()
        .into()
}

impl State {
    /// The templates there are, by name.
    pub fn templates(&self, of: Of) -> Vec<&Page> {
        let below = |p: &&Page| {
            let rest = p.id.strip_prefix(of.folder());
            rest.is_some_and(|r| r.starts_with('/'))
        };
        self.db.pages.iter().map(|p| &**p).filter(below).collect()
    }

    pub(super) fn template(&mut self, act: Do) {
        match act {
            Do::Choose(of) => {
                let one = |p: &&Page| MenuItem {
                    glyph: Glyph::Icon(&icons::PAGE),
                    text: p.name.clone(),
                    on: false,
                    act: Act::Template(Do::Use(of, p.key().into())),
                };
                let items = self.templates(of).iter().map(one).collect();
                self.menu(
                    About::Nothing,
                    t!("linear-edit.template"),
                    "new-template",
                    items,
                );
            }
            Do::Use(of, key) => {
                let found = self.templates(of).into_iter().find(|p| p.key() == key);
                let Some((name, md)) = found.map(|p| (p.name.clone(), p.md.clone())) else {
                    return self.warn("This template is no longer there.", ToastAct::None);
                };
                self.use_template(of, name, &md);
            }
            Do::Only => self.draft.more = More::default(),
            Do::SaveIssue(id) => self.save_issue_template(&id),
            Do::SaveProject(id) => self.save_project_template(&id),
        }
    }
    fn use_template(&mut self, of: Of, name: String, md: &str) {
        let (words, held) = parts(md);
        let d = &mut self.draft;
        // What somebody typed already is never replaced.
        if of == Of::Issue && !typed(&d.title) {
            d.title = TextEdit::new(name);
        }
        if !typed(&d.desc) {
            d.desc = TextEdit::new(words);
        }
        d.more = More::read(&held);
        match of {
            Of::Issue => {
                if let Some(p) = held["priority"].as_str()
                    && let Some(at) = PRIORITY_WIRE.iter().position(|w| *w == p)
                {
                    d.prio = at as u8;
                }
                let labels: Vec<String> =
                    serde_json::from_value(held["labels"].clone()).unwrap_or_default();
                // One that is gone since is left out, or the server would refuse the whole issue.
                let there = |l: &String| self.db.labels.iter().any(|x| x.id == *l);
                self.draft.labels = labels.into_iter().filter(there).collect();
                let project = held["project"].as_str().unwrap_or_default();
                if self.draft.project.is_empty()
                    && let Some(p) = self.db.project(project)
                {
                    self.draft.project.clone_from(&p.id);
                }
            }
            Of::Project => {
                if let Some(kind) = held["kind"].as_str() {
                    d.kind = kind.into();
                }
            }
        }
    }

    /// A page for it, below the two pages that hold all templates.
    fn keep_template(&mut self, of: Of, name: &str, private: bool, md: String) {
        for (at, title) in [
            ("templates", t!("linear-edit.templates")),
            (
                of.folder(),
                match of {
                    Of::Issue => t!("state.issues"),
                    Of::Project => t!("actions.projects"),
                },
            ),
        ] {
            if self.db.page(at).is_none() {
                let above = at.rsplit_once('/').map(|x| x.0);
                // Looked for by its address, which is the same in every language.
                self.page_at(
                    (zack_proto::Id::new_v4(), at.into()),
                    above,
                    title,
                    String::new(),
                    false,
                    None,
                );
            }
        }
        self.new_page(Some(of.folder()), name, md, private);
        self.say(
            t!("linear-edit.saved_as_a_template", name = name),
            ToastAct::None,
        );
    }
    fn save_issue_template(&mut self, id: &str) {
        let Some(i) = self.db.issue(id) else { return };
        // The page of a shared issue is for everybody, and what is private below it stays out.
        let subs = i.subs.iter().filter_map(|x| self.db.issue(x));
        let subs = subs.filter(|x| i.private || !x.private);
        let label = |l: &&Label| i.labels.contains(&l.name);
        let labels = self.db.labels.iter().filter(label);
        let held = json!({
            "priority": PRIORITY_WIRE[i.prio as usize],
            "labels": labels.map(|l| l.id.clone()).collect::<Vec<_>>(),
            "project": self.db.lasting_project(&i.project),
            "subs": subs.map(|x| x.title.clone()).collect::<Vec<_>>(),
        });
        // What only I see gives a template that only I see.
        let (name, private) = (i.title.clone(), i.private);
        let md = page_of(&i.desc, &held);
        self.keep_template(Of::Issue, &name, private, md);
    }
    fn save_project_template(&mut self, id: &str) {
        let Some(p) = self.db.project(id) else { return };
        let first = p.ms.iter().map(|m| m.day).min();
        let days = p.ms.iter().map(|m| {
            let day = first.map(|f| i64::from(m.day - f));
            (m.name.clone(), day)
        });
        let undated = p.undated.iter().map(|m| (m.name.clone(), None));
        let held = json!({
            "kind": p.tier,
            "milestones": days.chain(undated).collect::<Vec<_>>(),
        });
        let (name, md) = (p.name.clone(), page_of(&p.goal, &held));
        self.keep_template(Of::Project, &name, false, md);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_template_reads_what_was_saved_and_leaves_other_words_alone() {
        let held = json!({"priority": "high", "subs": ["Ask --> twice", "Send"]});
        let md = page_of("Say what broke.\n\n- step", &held);
        assert_eq!(parts(&md), ("Say what broke.\n\n- step".into(), held));
        // Nothing but a comment is a template as well.
        assert_eq!(parts(&page_of("", &json!({}))), (String::new(), json!({})));
        for plain in [
            "Only words",
            "<!-- zack not json -->",
            "<!-- zack {} --> and more",
        ] {
            assert_eq!(parts(plain), (plain.into(), Value::Null));
        }
    }
}
