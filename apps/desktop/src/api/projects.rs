use super::*;

#[derive(Clone, Debug, Default, Deserialize)]
pub struct ProjectCounts {
    pub total: usize,
    pub sales: usize,
    pub produkt: usize,
}

#[derive(Clone, Debug)]
pub enum ProjectEdit {
    Create {
        slug: String,
        name: String,
        tier: String,
        parent: Option<String>,
    },
    Status {
        slug: String,
        text: String,
    },
    Focus {
        slug: String,
        focus: Option<String>,
    },
    Archive(String),
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TimelineEntry {
    pub id: String,
    pub at: String,
    pub kind: String,
    pub level: u8,
    pub title: String,
    pub body: Option<String>,
    pub project: Option<String>,
    pub task: Option<u32>,
    pub source_id: Option<String>,
    pub actor_id: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct NewTimelineEntry {
    pub title: String,
    pub kind: String,
    pub level: u8,
    pub at: String,
    pub project: String,
}

#[derive(Clone, Debug)]
pub enum ProjectUndo {
    Archive(Project),
    TimelineRemove(TimelineEntry),
}

impl Http {
    pub(super) fn edit_project(&self, edit: ProjectEdit) -> Result<Outcome> {
        match edit {
            ProjectEdit::Create {
                slug,
                name,
                tier,
                parent,
            } => {
                let mut body = json!({"slug": slug, "name": name, "tier": tier});
                if let Some(parent) = parent {
                    body["parent"] = json!(parent);
                }
                self.write("project.create", body)?;
            }
            ProjectEdit::Status { slug, text } => {
                self.write("project.status", json!({"slug": slug, "text": text}))?;
            }
            ProjectEdit::Focus { slug, focus } => {
                self.write("project.update", json!({"slug": slug, "focus": focus}))?;
            }
            ProjectEdit::Archive(slug) => {
                return self.admin_audited("project.archive", json!({"slug": slug}));
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn load_project_tasks(&self, slug: &str) -> Result<Vec<Task>> {
        self.call(
            "task.list",
            json!({"project": slug, "subprojects": true, "limit": 500}),
        )
    }

    pub(super) fn load_timeline(&self, projects: &[String]) -> Result<Vec<TimelineEntry>> {
        let mut entries = Vec::new();
        for project in projects {
            entries.extend(self.call::<Vec<TimelineEntry>>(
                "timeline.list",
                json!({"project": project, "limit":500}),
            )?);
        }
        sort_timeline(&mut entries);
        Ok(entries)
    }

    pub(super) fn load_source_title(&self, id: &str) -> Result<String> {
        #[derive(Deserialize)]
        struct SourceTitle {
            title: String,
        }
        Ok(self
            .call::<SourceTitle>("source.get", json!({"id": id}))?
            .title)
    }

    pub(super) fn add_timeline_entry(&self, entry: NewTimelineEntry) -> Result<Outcome> {
        self.call::<Value>("timeline.add", entry)?;
        Ok(Outcome::default())
    }

    pub(super) fn admin_audited(&self, op: &str, body: Value) -> Result<Outcome> {
        let events = self.audited(op, body)?;
        Ok(Outcome {
            undo: (!events.is_empty()).then_some(Undo::Remote {
                events,
                inverse: None,
            }),
            ..Outcome::default()
        })
    }
}

pub fn sort_timeline(entries: &mut [TimelineEntry]) {
    entries.sort_by_cached_key(|entry| std::cmp::Reverse(parse_time(&entry.at)));
}
