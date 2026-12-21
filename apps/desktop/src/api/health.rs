//! A project's health (on track, at risk, off track) as `project.list` returns it, and the
//! write that sets it by hand (`project.status`).
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Health {
    OnTrack,
    AtRisk,
    OffTrack,
    #[serde(other)]
    Unknown,
}

impl Health {
    pub const ALL: [Self; 3] = [Self::OnTrack, Self::AtRisk, Self::OffTrack];

    pub fn label(self) -> &'static str {
        match self {
            Self::OnTrack => messages::web_projects_health_on_track(),
            Self::AtRisk => messages::web_projects_health_at_risk(),
            Self::OffTrack => messages::web_projects_health_off_track(),
            Self::Unknown => messages::desktop_api_unknown(),
        }
    }
}

/// The health fields of a project. An older server sends none: then nothing is shown.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Standing {
    pub health: Option<Health>,
    /// "manual" when a person set it, "auto" when it follows the blocked and overdue tasks.
    pub health_source: String,
    pub blocked_count: usize,
    pub overdue_count: usize,
}

impl Standing {
    pub fn known(&self) -> Option<Health> {
        self.health.filter(|health| *health != Health::Unknown)
    }

    pub fn manual(&self) -> bool {
        self.health_source == "manual"
    }
}

/// `project.status` with a health, a line of status, or both in one write.
#[derive(Clone, Debug)]
pub struct HealthEdit {
    pub slug: String,
    /// `None` leaves the health alone (the line only), `Some(None)` hands it back to the
    /// automatic reading.
    pub health: Option<Option<Health>>,
    pub text: Option<String>,
}

impl HealthEdit {
    pub fn payload(&self) -> Value {
        let mut body = json!({ "slug": self.slug });
        if let Some(health) = self.health {
            body["health"] = json!(health);
        }
        if let Some(text) = &self.text {
            body["text"] = json!(text);
        }
        body
    }

    /// The same change on a project, shown before the server answers. Back to automatic keeps
    /// the health shown until the server has read it anew.
    pub fn apply(&self, project: &mut Project, by: &str) {
        if let Some(health) = self.health {
            project.standing.health_source = if health.is_some() { "manual" } else { "auto" }.into();
            if health.is_some() {
                project.standing.health = health;
            }
        }
        if let Some(text) = &self.text {
            project.status_text = Some(text.clone());
            project.status_at = Some(Utc::now().to_rfc3339());
            project.status_by = Some(by.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_alone_never_names_the_health_and_automatic_sends_null() {
        let edit = |health, text: Option<&str>| HealthEdit { slug: "wiki".into(), health, text: text.map(Into::into) }.payload();
        assert_eq!(edit(None, Some("Done")), json!({ "slug": "wiki", "text": "Done" }));
        assert_eq!(edit(Some(None), None), json!({ "slug": "wiki", "health": null }));
        assert_eq!(edit(Some(Some(Health::AtRisk)), None), json!({ "slug": "wiki", "health": "at_risk" }));
    }

    #[test]
    fn projects_read_with_a_new_health_or_none_at_all() {
        let read = |extra: Value| {
            let mut row = json!({ "id": "p", "name": "P", "slug": "p" });
            row.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
            serde_json::from_value::<Project>(row).unwrap().standing
        };
        let set = read(json!({ "health": "off_track", "healthSource": "manual", "blockedCount": 1, "overdueCount": 2 }));
        assert_eq!((set.known(), set.manual(), set.blocked_count, set.overdue_count), (Some(Health::OffTrack), true, 1, 2));
        assert_eq!(read(json!({})).known(), None);
        assert_eq!(read(json!({ "health": "paused" })).known(), None);
    }
}
