//! Earlier records that have a different home in the wiki and the review queue.
use super::{Mapper, archive, cut, derived, key, object, slug, text, unique, uuid};
use serde_json::{Value, json};
use std::collections::HashMap;
use zack_proto::Id;

impl Mapper<'_> {
    /// Shared pages imported from outside the wiki. Actual pages and aliases have first choice of name.
    fn shared_page(&mut self, source: &'static str, from: &Value, id: Id, mut row: Value) {
        row["id"] = json!(id);
        let name = slug(row["slug"].as_str().unwrap_or_default(), true, 120);
        row["slug"] = unique(&mut self.pages, name, 120).into();
        row["scope"] = "workspace".into();
        row["rev"] = 1.into();
        let version = derived(self.workspace, "page-version", &id.to_string());
        let current = json!({"id":version,"page_id":id,"rev":1,"created_at":row["updated_at"],
            "title":row["title"],"slug":row["slug"],"markdown":row["markdown"],"author_id":row["author_id"]});
        self.push(
            source,
            from,
            uuid(from, "id").unwrap_or(id),
            "pages",
            object("page", id),
            row,
        );
        self.push(
            "import#current",
            from,
            version,
            "page_versions",
            object("page", id),
            current,
        );
    }

    pub(super) fn procedures(&mut self) -> Result<(), String> {
        for book in self.source.rows("playbook") {
            let original = key(book)?;
            if !book["archived_at"].is_null() {
                self.report
                    .skip("playbook", "archived procedures kept in history");
                continue;
            }
            let mut clean = book.clone();
            archive::scrub(&mut clean);
            let id = derived(self.workspace, "playbook", &original.to_string());
            let author = uuid(book, "creator_id")
                .filter(|a| self.owners.contains_key(a))
                .unwrap_or(self.lead);
            let owner = self.human(Some(author)).unwrap_or(self.lead);
            let title = text(&clean, "name")
                .or_else(|| text(&clean, "slug"))
                .unwrap_or("Procedure");
            let mut parts = vec![];
            for (field, heading) in [
                ("when_to_use", "When to use"),
                ("hypothesis_template", "Hypothesis"),
                ("metric", "Metric"),
                ("default_threshold", "Default threshold"),
                ("duration_label", "Duration"),
                ("notice", "Notice"),
            ] {
                if let Some(value) = text(&clean, field) {
                    parts.push(format!("## {heading}\n\n{value}"));
                }
            }
            if let Some(days) = clean["typical_duration_days"].as_i64() {
                parts.push(format!("Typical duration in days: {days}"));
            }
            for (n, step) in clean["steps"].as_array().into_iter().flatten().enumerate() {
                let name = text(step, "title").unwrap_or("Step");
                parts.push(format!("## {}. {name}", n + 1));
                if let Some(body) = text(step, "body") {
                    parts.push(body.to_owned());
                }
                let mut detail = vec![];
                if let Some(day) = step["dayOffset"].as_i64() {
                    detail.push(format!("Day {day}"));
                }
                for field in ["defaultAssignee", "weight"] {
                    if let Some(value) = text(step, field) {
                        detail.push(value.to_owned());
                    }
                }
                if !detail.is_empty() {
                    parts.push(detail.join(" / "));
                }
            }
            let markdown = parts.join("\n\n");
            if markdown.len() > 256 * 1024 {
                self.report
                    .skip("playbook", "procedures too long for a page");
                continue;
            }
            self.shared_page(
                "playbook",
                book,
                id,
                json!({"slug":clean["slug"],"title":cut(title,180),
                "markdown":markdown,"owner_id":owner,"author_id":author,"purpose":"procedure",
                "created_at":book["created_at"],"updated_at":book["updated_at"]}),
            );
        }
        Ok(())
    }
}

/// Never put one draft's number into another draft's publishable text.
#[derive(Default)]
pub(super) struct Relations {
    pub issues: Vec<String>,
    pub drafts: Vec<String>,
}

impl Mapper<'_> {
    pub(super) fn draft_reviewer(&self, task: &Value) -> Option<Id> {
        ["assignee_id", "creator_id"]
            .into_iter()
            .filter_map(|field| self.human(uuid(task, field)))
            .find(|id| self.enabled.contains(id))
    }

    pub(super) fn draft_relations(&self) -> HashMap<Id, Relations> {
        let tasks: HashMap<_, _> = self
            .source
            .rows("task")
            .iter()
            .filter_map(|t| Some((uuid(t, "id")?, t)))
            .collect();
        let mut relations = HashMap::<Id, Relations>::new();
        for link in self.source.rows("task_link") {
            for (here, there, blocks) in [
                ("from_id", "to_id", "Blocks"),
                ("to_id", "from_id", "Blocked by"),
            ] {
                let (Some(id), Some(other)) = (uuid(link, here), uuid(link, there)) else {
                    continue;
                };
                let (Some(task), Some(target)) = (tasks.get(&id), tasks.get(&other)) else {
                    continue;
                };
                if task["status"] != "draft" || target["status"] == "trash" {
                    continue;
                }
                let relation = if link["kind"] == "relates" {
                    "Related to"
                } else {
                    blocks
                };
                let line = format!("{relation} [[Z-{}]]", target["num"]);
                let lines = relations.entry(id).or_default();
                if target["status"] != "draft" {
                    lines.issues.push(line);
                } else if let Some(person) = self.draft_reviewer(task)
                    && Some(person) == self.draft_reviewer(target)
                {
                    lines.drafts.push(line);
                }
            }
        }
        relations
    }
}

impl Mapper<'_> {
    fn timeline_page(&mut self, project: Option<&Value>, at: &Value) -> Id {
        let id = project.and_then(|p| uuid(p, "id"));
        let name = id.map_or_else(|| "workspace".to_string(), |id| id.to_string());
        let page = derived(self.workspace, "timeline", &name);
        let slug = project.and_then(|p| text(p, "slug")).unwrap_or("workspace");
        let title = project.and_then(|p| text(p, "name")).unwrap_or("Workspace");
        let from = json!({"project":id});
        let row = json!({
            "title":cut(&format!("Timeline - {title}"),180),"slug":format!("timeline/{slug}"),
            "purpose":"knowledge","owner_id":self.lead,"author_id":self.lead,
            "markdown":"","project_id":id,"created_at":at,"updated_at":at
        });
        self.shared_page("timeline#page", &from, page, row);
        page
    }

    /// A project roadmap has milestones. Other dated events belong in the wiki's timeline.
    pub(super) fn timelines(&mut self) -> Result<(), String> {
        let mut pages = HashMap::new();
        let projects: HashMap<_, _> = self
            .source
            .rows("project")
            .iter()
            .filter(|p| p["archived_at"].is_null())
            .filter_map(|p| Some((uuid(p, "id")?, p)))
            .collect();
        let issues: HashMap<_, _> = self
            .source
            .rows("task")
            .iter()
            .filter(|t| {
                t["status"] != "draft"
                    && t["status"] != "trash"
                    && self.chats.intake_chat(t).is_none()
                    && self.chats.citation(t).is_none()
            })
            .filter_map(|t| Some((uuid(t, "id")?, t["num"].as_i64()?)))
            .collect();
        // A named recording must be provably shared. A missing meeting, a private
        // recording or a saved chat cannot lend its title to a shared timeline.
        let shared: std::collections::HashSet<_> = self
            .source
            .rows("source")
            .iter()
            .filter(|s| s["meeting"] == true || s["kind"] != "transcript")
            .filter_map(|s| uuid(s, "id"))
            .filter(|id| !self.source.private.contains_key(id))
            .collect();
        for entry in self.source.rows("timeline_entry") {
            let id = key(entry)?;
            let project = uuid(entry, "project_id");
            let task = uuid(entry, "task_id");
            let source = uuid(entry, "source_id");
            let author = uuid(entry, "actor_id").filter(|a| self.owners.contains_key(a));
            if project.is_some_and(|p| !projects.contains_key(&p))
                || task.is_some_and(|t| !issues.contains_key(&t))
                || source.is_some_and(|s| !shared.contains(&s))
                || self.chats.citation(entry).is_some()
                || author.is_none()
            {
                self.report.skip(
                    "timeline_entry",
                    "restricted or incomplete timeline entries kept in history",
                );
                continue;
            }
            let mut clean = entry.clone();
            archive::scrub(&mut clean);
            let Some(title) = text(&clean, "title") else {
                continue;
            };
            let Some(at) = super::time(entry, "at") else {
                continue;
            };
            if entry["kind"] == "milestone" && project.is_some() {
                let row = json!({"id":id,"project_id":project,"name":cut(title,180),"due_on":at.date_naive(),
                    "created_at":entry["created_at"],"updated_at":entry["created_at"]});
                self.push(
                    "timeline_entry",
                    entry,
                    id,
                    "milestones",
                    object("milestone", id),
                    row,
                );
                if text(&clean, "body").is_none() {
                    continue;
                }
            }
            let page = *pages.entry(project).or_insert_with(|| {
                self.timeline_page(project.map(|id| projects[&id]), &entry["created_at"])
            });
            let mut body = title.to_owned();
            if let Some(detail) = text(&clean, "body") {
                body.push_str(&format!("\n\n{detail}"));
            }
            if let Some(task) = task {
                body.push_str(&format!("\n\n[[Z-{}]]", issues[&task]));
            }
            let kind = text(&clean, "kind").unwrap_or("note");
            let row = json!({"id":id,"page_id":page,"created_at":entry["created_at"],"updated_at":entry["created_at"],
                "author_id":author,"text":body,"kind":if kind=="decision" {"decision"} else {"note"},
                "source":format!("Timeline - {kind}"),"source_ref":object("page",page),"valid_from":at});
            let source = if kind == "milestone" && project.is_some() {
                "timeline#details"
            } else {
                "timeline_entry"
            };
            self.push(source, entry, id, "memory_facts", object("fact", id), row);
        }
        Ok(())
    }
}
