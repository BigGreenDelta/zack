//! Restore destinations from the source snapshot, before building the search index.
use super::{Mapper, compile, text, uuid};
use serde_json::Value;
use std::collections::{BTreeSet, HashMap, HashSet};
use zack_proto::{Id, original};

fn append(body: &mut String, addition: &str, limit: usize) {
    let fence = zack_memory::pages::closing_fence(body);
    if body.len() + fence.len() + addition.len() <= limit {
        body.push_str(&fence);
        body.push_str(addition);
    }
}

impl Mapper<'_> {
    pub(super) fn page_links(&mut self, names: &HashMap<Id, String>) {
        let active = |row: &&Value| row["archived_at"].is_null();
        let docs: HashMap<_, _> = self
            .source
            .rows("doc")
            .iter()
            .filter(active)
            .filter_map(|d| Some((uuid(d, "id")?, d)))
            .collect();
        let projects: HashMap<_, _> = self
            .source
            .rows("project")
            .iter()
            .filter(active)
            .filter_map(|p| Some((uuid(p, "id")?, text(p, "slug")?)))
            .collect();
        let issues: HashMap<_, _> = self
            .source
            .rows("task")
            .iter()
            .filter(|t| t["status"] != "draft" && t["status"] != "trash")
            .filter_map(|t| Some((uuid(t, "id")?, t["num"].as_i64()?)))
            .collect();
        for link in self.source.rows("doc_link") {
            let Some(from) = uuid(link, "from_doc_id") else {
                continue;
            };
            let Some(doc) = docs.get(&from) else { continue };
            let destination = match text(link, "target_kind") {
                Some("doc") => uuid(link, "target_doc_id").and_then(|id| {
                    let target = docs.get(&id)?;
                    if target["draft"] == true {
                        let owner =
                            |d: &Value| self.human(uuid(d, "owner_id").or(uuid(d, "created_by")));
                        if doc["draft"] != true || owner(doc) != owner(target) {
                            return None;
                        }
                    }
                    names.get(&id).cloned()
                }),
                Some("project") => uuid(link, "target_project_id")
                    .and_then(|id| projects.get(&id))
                    .map(|name| format!("project:{name}")),
                Some("task") => uuid(link, "target_task_id")
                    .and_then(|id| issues.get(&id))
                    .map(|number| format!("Z-{number}")),
                _ => None,
            };
            let Some(name) = destination else {
                self.report
                    .note("unresolved or restricted wiki links kept in history");
                continue;
            };
            let label =
                text(link, "label").filter(|s| !s.contains(['[', ']', '\n', '\r', '|', '/', '`']));
            self.links
                .entry(from)
                .or_default()
                .entry(name)
                .or_insert_with(|| label.map(str::to_owned));
        }
        // Only restore what the current page lacks. A suggestion can deliberately
        // remove anything already there, or supply a missing link itself.
        for (id, doc) in docs {
            let links = self.links.get_mut(&id);
            let files = self.attachments.get_mut(&("doc", id));
            if links.is_none() && files.is_none() {
                continue;
            }
            let body = compile(doc);
            if let Some(links) = links {
                links.retain(|name, _| !zack_memory::pages::mentions(&body, name));
            }
            if let Some(files) = files {
                files.retain(|file| !body.contains(&original::old_path(*file)));
            }
        }
        // v1 also collected page links from accepted facts.
        for entry in self.source.rows("doc_entry") {
            if entry["review_state"] == "accepted"
                && let Some(id) = uuid(entry, "doc_id")
                && let Some(links) = self.links.get_mut(&id)
                && let Some(body) = text(entry, "text")
            {
                links.retain(|name, _| !zack_memory::pages::mentions(body, name));
            }
        }
    }

    pub(super) fn page_text(&self, doc: &Value, id: Id) -> String {
        let mut body = compile(doc);
        let mut extra = vec![];
        if let Some(links) = self.links.get(&id) {
            for (name, label) in links {
                if !zack_memory::pages::mentions(&body, name) {
                    let suffix = label.as_ref().map(|s| format!("|{s}")).unwrap_or_default();
                    extra.push(format!("[[{name}{suffix}]]"));
                }
            }
        }
        if !extra.is_empty() {
            let appendix = format!("\n\n## Links from v1\n\n{}", extra.join("\n\n"));
            append(&mut body, &appendix, 256 * 1024);
        }
        self.with_files("doc", id, body)
    }

    /// A reference in a field that did not survive as Markdown can still supply a link.
    /// Never follow event copies, drafts of edits, or private extraction evidence here.
    pub(super) fn file_references(&mut self) {
        let files: HashSet<_> = self
            .source
            .rows("file")
            .iter()
            .filter(|f| f["deleted_at"].is_null())
            .filter_map(|f| uuid(f, "id"))
            .collect();
        let entries: HashMap<_, _> = self
            .source
            .rows("doc_entry")
            .iter()
            .filter(|e| e["review_state"] == "accepted" && self.chats.citation(e).is_none())
            .filter_map(|e| Some((uuid(e, "id")?, uuid(e, "doc_id")?)))
            .collect();
        for r in self.source.rows("ours_file_ref") {
            let (Some(file), Some(row)) = (
                uuid(r, "file_id").filter(|f| files.contains(f)),
                uuid(r, "row_id"),
            ) else {
                continue;
            };
            let parent = match text(r, "source") {
                Some("doc") => ("doc", row),
                Some("task") => ("task", row),
                Some("comment") => ("comment", row),
                Some("doc_entry") if entries.contains_key(&row) => ("doc", entries[&row]),
                _ => continue,
            };
            self.attachments.entry(parent).or_default().insert(file);
        }
    }

    pub(super) fn with_files(&self, table: &'static str, id: Id, mut body: String) -> String {
        let Some(files) = self.attachments.get(&(table, id)) else {
            return body;
        };
        for &file in files {
            let path = original::old_path(file);
            if !body.contains(&path) {
                let link = format!("\n\n[Attachment from v1]({path})");
                let limit = match table {
                    "doc" => 256 * 1024,
                    "comment" => 20_000,
                    _ => usize::MAX,
                };
                append(&mut body, &link, limit);
            }
        }
        body
    }

    pub(super) fn linked_files(&self) -> HashMap<Id, BTreeSet<String>> {
        let mut links: HashMap<Id, BTreeSet<String>> = HashMap::new();
        let mut history = vec![];
        let owners: HashMap<_, _> = self
            .items
            .iter()
            .filter(|i| i.table == "pages")
            .filter_map(|i| Some((uuid(&i.row, "id")?, uuid(&i.row, "owner_id")?)))
            .collect();
        for item in &self.items {
            let row = &item.row;
            let body = match item.table {
                "pages" => row["markdown"].as_str().unwrap_or_default().to_owned(),
                "issues" => format!("{} {}", row["body"], row["stand"]),
                "comments" => row["body"].as_str().unwrap_or_default().to_owned(),
                "proposals" if row["kind"] == "draft" => row["frozen_input"]["fields"]["body"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                "page_versions" if item.source == "doc_version" => {
                    row["markdown"].as_str().unwrap_or_default().to_owned()
                }
                _ => continue,
            };
            for tail in body.to_ascii_lowercase().split("/api/v1/files/").skip(1) {
                if let Some(id) = tail.get(..36).and_then(|s| s.parse::<Id>().ok()) {
                    if item.table == "page_versions" {
                        if let Some(owner) = uuid(row, "page_id").and_then(|p| owners.get(&p)) {
                            history.push((id, format!("version:{}:{owner}", item.id)));
                        }
                        continue;
                    }
                    let parents = links.entry(id).or_default();
                    parents.insert(item.target.to_string());
                    if row["scope"] == "private"
                        && let Some(owner) = uuid(row, "owner_id")
                    {
                        parents.insert(format!("private:{owner}"));
                    }
                }
            }
        }
        // Only files with no current parent can open through history. Removing a live link
        // later must still revoke it, even if an older version contains the same address.
        let live: HashSet<_> = links.keys().copied().collect();
        for (id, version) in history {
            if !live.contains(&id) {
                links.entry(id).or_default().insert(version);
            }
        }
        links
    }
}
