//! `GET /api/v1/pulse`: what others finished or unblocked for the person in the last 24 hours.
use super::*;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Pulse {
    pub completed_by_agents: Vec<PulseTask>,
    /// Tasks the person created and a colleague finished.
    pub completed_by_people: Vec<PulseTask>,
    pub unblocked: Vec<PulseTask>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct PulseTask {
    pub num: u32,
    pub title: String,
    /// Who finished it or resolved its blocker; none on a task a finished one freed.
    pub by_handle: Option<String>,
    /// When it was finished or came free, as the group it is in names it.
    #[serde(alias = "doneAt", alias = "unblockedAt")]
    pub at: Option<String>,
}

impl Pulse {
    pub fn is_empty(&self) -> bool {
        self.done().next().is_none() && self.unblocked.is_empty()
    }

    /// Everything finished for the person: by colleagues, then by agents.
    pub fn done(&self) -> impl Iterator<Item = &PulseTask> {
        self.completed_by_people.iter().chain(&self.completed_by_agents)
    }

    /// The newest moment in it: a hidden pulse stays hidden until something newer.
    pub fn newest(&self) -> Option<DateTime<Utc>> {
        self.done().chain(&self.unblocked).filter_map(|task| parse_time(task.at.as_deref()?)).max()
    }
}

impl Http {
    pub(super) fn load_pulse(&self) -> Result<Pulse> {
        let reply = self
            .client
            .get(format!("{}/api/v1/pulse", self.config.url))
            .bearer_auth(&self.config.token)
            .send()
            .map_err(|_| ApiError::offline())?;
        Self::read_reply("pulse", reply).map(|(pulse, _)| pulse)
    }
}

#[cfg(test)]
#[test]
fn a_pulse_reads_as_the_server_sends_it() {
    let pulse: Pulse = serde_json::from_value(json!({
        "since": "2026-12-20T10:00:00.000Z",
        "completedByAgents": [
            { "ref": "Z-7", "num": 7, "title": "Seven", "project": "wiki", "byHandle": "helper", "byName": "Helper", "doneAt": "2026-12-21T08:00:00.000Z" },
        ],
        "unblocked": [
            { "ref": "Z-9", "num": 9, "title": "Nine", "project": null, "unblockedAt": "2026-12-21T09:30:00.000Z" },
        ],
        "waitingOnYou": 3,
        "projectHealth": { "onTrack": 1, "atRisk": 0, "offTrack": 0 },
    }))
    .unwrap();
    assert!(!pulse.is_empty());
    assert_eq!(pulse.completed_by_agents[0].by_handle.as_deref(), Some("helper"));
    assert_eq!(pulse.unblocked[0].num, 9);
    assert_eq!(pulse.newest(), parse_time("2026-12-21T09:30:00Z"));
    // What a colleague finished for the person, and whose blocker they resolved, name them.
    let shared: Pulse = serde_json::from_value(json!({
        "completedByAgents": [],
        "completedByPeople": [{ "num": 4, "title": "Four", "byHandle": "toni", "doneAt": "2026-12-21T10:00:00.000Z" }],
        "unblocked": [{ "num": 5, "title": "Five", "byHandle": "toni", "unblockedAt": "2026-12-21T09:00:00.000Z" }],
    }))
    .unwrap();
    assert_eq!(shared.done().map(|task| task.num).collect::<Vec<_>>(), [4]);
    assert_eq!(shared.unblocked[0].by_handle.as_deref(), Some("toni"));
    assert_eq!(shared.newest(), parse_time("2026-12-21T10:00:00Z"));
    let quiet: Pulse = serde_json::from_value(json!({ "completedByAgents": [], "unblocked": [], "waitingOnYou": 4 })).unwrap();
    assert!(quiet.is_empty() && quiet.newest().is_none());
}
