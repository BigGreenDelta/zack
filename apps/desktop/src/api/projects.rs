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
    Details { slug: String, patch: ProjectPatch },
    Archive(String),
    Restore {
        id: String,
        archived_at: String,
    },
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProjectPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus: Option<Option<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub parent: Option<Option<String>>,
}

impl ProjectPatch {
    pub fn is_empty(&self) -> bool {
        self.name.is_none() && self.tier.is_none() && self.color.is_none()
            && self.focus.is_none() && self.parent.is_none()
    }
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
            ProjectEdit::Details { slug, patch } => {
                let mut fields = json!(patch);
                fields["slug"] = json!(slug);
                return self.admin_audited("project.update", fields);
            }
            ProjectEdit::Restore { id, archived_at } => {
                let timestamp = parse_time(&archived_at)
                    .ok_or_else(|| ApiError::local("Ungültiges Archivdatum."))?;
                let mut before: Option<String> = None;
                loop {
                    let mut query = json!({"entity": "project", "entityId": id, "limit": 100});
                    if let Some(cursor) = &before { query["before"] = json!(cursor); }
                    let entries: Vec<HistoryEvent> = self.call("history.list", query)?;
                    if let Some(archive) = entries.iter().find(|event| {
                        event.before.is_object()
                            && event.before["archivedAt"].is_null()
                            && event.after["archivedAt"].as_str().and_then(parse_time)
                                == Some(timestamp)
                    }) {
                        self.write("history.revert", json!({"id": archive.id}))
                            .map_err(super::history::revert_error)?;
                        break;
                    }
                    if entries.len() < 100 { return Err(ApiError::local("Kein passender Archiveintrag im Verlauf.")); }
                    before = entries.last().map(|event| event.id.clone());
                }
            }
            ProjectEdit::Archive(slug) => {
                return self.admin_audited("project.archive", json!({"slug": slug}));
            }
        }
        Ok(Outcome::default())
    }

    pub(super) fn archived_projects(&self) -> Result<Vec<Project>> {
        let mut projects: Vec<Project> = self.call("project.list", json!({"archived": true, "limit": 500}))?;
        projects.retain(|project| project.archived_at.is_some());
        Ok(projects)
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


#[cfg(test)]
#[test]
fn project_patch_distinguishes_unchanged_from_cleared() {
    let patch = ProjectPatch {
        name: Some("Neuer Name".into()),
        focus: Some(None),
        ..ProjectPatch::default()
    };
    assert_eq!(json!(patch), json!({"name": "Neuer Name", "focus": null}));
}
