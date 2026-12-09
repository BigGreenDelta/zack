use super::*;
use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct CapabilityProfile {
    pub description: String,
    pub tags: Vec<String>,
    pub allowed: Vec<String>,
}

pub const AUTONOMY: [(&str, &str); 3] = [
    ("self", "Alles selbst"),
    ("safe", "Selbst, außer Geld bewegen und endgültig löschen"),
    ("approval", "Alles mit Freigabe"),
];

pub const ACTION_KINDS: [(&str, &str); 5] = [
    ("move-money", "Geld bewegen"),
    ("send-external", "Extern senden"),
    ("delete", "Löschen"),
    ("other", "Sonstige irreversible Schritte"),
    ("run-task", "Aufgaben per Runner starten"),
];

pub fn action_mode<'a>(actor: &'a Actor, preset: &str, action: &str) -> &'a str {
    let saved = actor.action_policy.as_ref().and_then(|policy| policy.get(action)).map(String::as_str);
    if saved == Some("never") {
        "never"
    } else if preset == "approval" {
        "approval"
    } else {
        saved.unwrap_or(match (preset, action) {
            ("self", _) => "self",
            (_, "move-money") => "never",
            (_, "delete") => "approval",
            _ => "self",
        })
    }
}

pub const HANDLE_RULE: &str =
    "Nur Kleinbuchstaben, Ziffern und Bindestriche, ohne Bindestrich am Anfang.";

pub fn valid_handle(handle: &str) -> bool {
    !handle.is_empty()
        && handle.len() <= 80
        && handle.as_bytes()[0].is_ascii_alphanumeric()
        && handle
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
}

pub fn typed_handle(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| if c.is_whitespace() { '-' } else { c })
        .collect()
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Token {
    pub id: String,
    pub name: String,
    pub prefix: String,
    pub last_used_at: Option<String>,
}

/// What an agent connection may do (`packages/core/src/access.ts`), lowest first.
pub const ACCESS_LEVELS: [&str; 3] = ["read", "work", "admin"];

/// (title, detail, short) per level, worded as on the web's Agents page.
pub fn access_label(level: &str) -> (&'static str, &'static str, &'static str) {
    match level {
        "read" => ("Nur lesen", "Sieht Aufgaben, Wiki und Zeiten. Ändert nichts.", "Lesen"),
        "admin" => (
            "Alles, auch Löschen",
            "Zusätzlich Papierkorb, archivieren, entfernen und Änderungen zurücknehmen.",
            "Alles",
        ),
        _ => (
            "Mitarbeiten",
            "Schreibt Entwürfe, Kommentare, Status, Wiki und Zeiten. Löscht nichts.",
            "Mitarbeiten",
        ),
    }
}

/// How long a copied connect prompt holds (`packages/core/src/pairing.ts`).
pub const PAIRING_MINUTES: u32 = 10;

/// The text a person pastes into an agent, byte for byte the web's
/// `pairingPrompt` (`packages/core/src/pairing.ts`). Used only when the
/// server sends no prompt of its own.
pub fn pairing_prompt(origin: &str, code: &str) -> String {
    format!(
        "Verbinde dich mit Zack: Lies {origin}/a/pair und führ die Anleitung dort genau aus. Dein Verbindungscode: {code} (gilt einmal, {PAIRING_MINUTES} Minuten). Frag mich nach nichts, ich habe dich mit diesem Prompt schon freigegeben.\nAuf meinem Rechner richtest du dabei auch den Runner ein, damit Aufgaben, die ich dir in Zack zuweise, von selbst starten (ohne: --no-runner).\nDanach beginnt jede deiner Sitzungen hier mit dem Zack-Handbuch: Du arbeitest aus Zack heraus und trägst ein, was das Team wissen muss. Was davon schon in deinen lokalen Notizen steht, bringst du jetzt mit; Privates und Schlüssel bleiben hier. Sag mir zum Schluss in einem Satz, was eingerichtet und mitgebracht wurde und was nicht (dafür keine Aufgabe in Zack)."
    )
}

/// A fresh single-use prompt (`connection.pair`); copying it is the approval.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Paired {
    pub id: String,
    pub code: String,
    pub prompt: Option<String>,
    pub expires_at: String,
}

/// An agent of mine an approval may reconnect instead of making a new one.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct RequestAgent {
    pub handle: String,
    #[serde(default)]
    pub name: String,
}

/// What an agent asks for (`connection.request`), with the approval page's preselection.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectRequest {
    pub client_name: Option<String>,
    pub verified_host: Option<String>,
    pub requested_at: Option<String>,
    pub ip: Option<String>,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub suggested_name: String,
    #[serde(default)]
    pub agents: Vec<RequestAgent>,
    pub current_agent: Option<String>,
    #[serde(default)]
    pub access: String,
    pub days: Option<u32>,
}

/// The approval page's durations, worded as on the web.
pub const SPANS: [(Option<u32>, &str); 4] = [
    (Some(1), "1 Tag"),
    (Some(30), "30 Tage"),
    (Some(90), "90 Tage"),
    (None, "Ohne Ende"),
];

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Decided {
    pub decision: String,
    pub agent: Option<RequestAgent>,
}

/// What an agents write hands back beyond "done".
#[derive(Clone, Debug)]
pub enum AgentsReply {
    Paired(Paired),
    Decided(Decided),
}

/// Suggestions for what an agent can do from one machine (free text otherwise).
pub const SUGGESTED_CAPABILITIES: [&str; 5] = [
    "Shell",
    "Browser mit deinen Logins",
    "Computer bedienen",
    "E-Mails senden",
    "Code schreiben und testen",
];
pub const CAPABILITY_ITEMS: usize = 12;
pub const CAPABILITY_LENGTH: usize = 80;

/// One agent connection (`connection.list`): who, from where, since when, what it may do.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Connection {
    pub id: String,
    pub agent: String,
    #[serde(default)]
    pub agent_name: String,
    #[serde(default)]
    pub owner: String,
    pub client: Option<String>,
    pub verified_host: Option<String>,
    pub access: Option<String>,
    pub created_at: String,
    pub last_used_at: Option<String>,
    pub expires_at: Option<String>,
    #[serde(default)]
    pub capabilities: Vec<String>,
    #[serde(default = "anyone")]
    pub work_from: String,
    #[serde(default)]
    pub pairing: Option<String>,
    /// Per harness whether it runs Zack's hooks: "ready", "review" or "unknown", in the
    /// order the web shows them (the column is `jsonb`, which orders keys by length, then bytes).
    #[serde(default, deserialize_with = "ordered")]
    pub hooks: Vec<(String, String)>,
}

/// A JSON object's entries as sent, so lines appear in the web's order.
fn ordered<'de, D: serde::Deserializer<'de>>(from: D) -> std::result::Result<Vec<(String, String)>, D::Error> {
    struct Entries;
    impl<'de> serde::de::Visitor<'de> for Entries {
        type Value = Vec<(String, String)>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("an object of strings")
        }
        fn visit_unit<E: serde::de::Error>(self) -> std::result::Result<Self::Value, E> {
            Ok(Vec::new())
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> std::result::Result<Self::Value, M::Error> {
            let mut entries = Vec::new();
            while let Some((key, value)) = map.next_entry::<String, Option<String>>()? {
                if let Some(value) = value {
                    entries.push((key, value));
                }
            }
            entries.sort_by(|(a, _), (b, _)| (a.len(), a).cmp(&(b.len(), b)));
            Ok(entries)
        }
    }
    from.deserialize_any(Entries)
}

/// The harness names behind `hooks`, as `hookHarnesses` in packages/core/src/access.ts.
pub fn hook_harness(id: &str) -> &str {
    match id {
        "claude-code" => "Claude Code",
        "codex" => "Codex",
        "cursor" => "Cursor",
        "gemini" => "Gemini CLI",
        "antigravity" => "Antigravity",
        other => other,
    }
}

/// What a harness that does not run Zack's hooks yet needs from the person, as on the web.
pub fn hook_note(state: &str) -> Option<&'static str> {
    match state {
        "review" => Some("Hooks noch nicht freigegeben. Wähle dort „Trust all and continue“ oder tippe /hooks und drück t."),
        "unknown" => Some("Ob die Hooks laufen, ließ sich nicht prüfen. Sieh dort unter /hooks nach."),
        _ => None,
    }
}

fn anyone() -> String {
    "anyone".into()
}

/// A machine a runner works on (`worker.list`).
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Worker {
    pub id: String,
    #[serde(default)]
    pub agent_id: String,
    #[serde(default)]
    pub handle: String,
    #[serde(default)]
    pub machine: String,
    #[serde(default)]
    pub platform: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub harnesses: Vec<String>,
    #[serde(default)]
    pub capabilities: BTreeMap<String, Vec<String>>,
    #[serde(default)]
    pub update_problems: Vec<String>,
    #[serde(default)]
    pub concurrency: i64,
    #[serde(default)]
    pub daily_cap: i64,
    #[serde(default)]
    pub allowed_directories: i64,
    #[serde(default)]
    pub online_since: String,
    #[serde(default)]
    pub last_seen: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub online: bool,
    #[serde(default)]
    pub controls: bool,
    #[serde(default)]
    pub tasks: Vec<u32>,
}

/// Which agent, machine and harness runs a task (`worker.defaults`, a task's `runPreference`).
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunPreference {
    pub agent_id: String,
    pub worker_id: Option<String>,
    pub harness: String,
    pub model: Option<String>,
    pub effort: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct WorkerDefaults {
    pub personal: Option<RunPreference>,
    pub workspace: Option<RunPreference>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Delivery {
    pub mode: String,
    pub destination: Option<String>,
    pub slack_user: Option<String>,
}

/// An agent's delivery (`worker.delivery-settings`): none means the runner.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct DeliverySetting {
    pub agent: String,
    pub delivery: Option<Delivery>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiTier {
    pub tier: String,
    pub label: String,
    pub name: String,
    #[serde(rename = "override")]
    pub pinned: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiJob {
    pub job: String,
    pub label: String,
    #[serde(default)]
    pub calls: i64,
    #[serde(default)]
    pub spent_usd: f64,
}

/// The owner's background AI (`ai.settings`): this month's spend, models, problem, budget.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AiSettings {
    pub budget_usd: f64,
    pub spent_usd: f64,
    #[serde(default)]
    pub state: String,
    pub problem: Option<String>,
    #[serde(default)]
    pub tiers: Vec<AiTier>,
    #[serde(default)]
    pub jobs: Vec<AiJob>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Invitation {
    pub id: String,
    pub email: String,
    pub invited_by: Option<String>,
    pub issued_at: String,
    #[serde(default)]
    pub delivery: String,
    #[serde(default)]
    pub expired: bool,
}

/// Open invitations and the language new ones default to (`invite.list`, owner only).
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Invitations {
    #[serde(default)]
    pub language: String,
    #[serde(default)]
    pub invitations: Vec<Invitation>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentsPage {
    Prompt,
    Setup,
    Recent,
    Tokens(Option<String>),
    Connections,
    Workers,
    Defaults,
    Delivery,
    Ai,
    Invitations,
    /// `connection.request` for a code an agent showed.
    Request(String),
    /// `connection.request` for a browser authorization's signed query: shown, decided in the browser.
    Authorization(String),
    /// `run.output`: what a run retained.
    RunOutput(String),
}

#[derive(Clone, Debug)]
pub enum AgentsData {
    Prompt(String),
    Setup(String),
    Recent(Vec<HistoryEvent>),
    Tokens(Vec<Token>),
    Connections(Vec<Connection>),
    Workers(Vec<Worker>),
    Defaults(WorkerDefaults),
    Delivery(Vec<DeliverySetting>),
    Ai(AiSettings),
    Invitations(Invitations),
    Request(ConnectRequest),
    RunOutput(String),
}

#[derive(Clone, Debug)]
pub enum AgentsEdit {
    Autonomy(&'static str),
    ActionPolicy { agent: String, kind: &'static str, mode: &'static str },
    Capability { agent: String, profile: CapabilityProfile },
    Create { handle: String, name: String },
    Token { actor: Option<String>, name: String },
    Revoke { id: String },
    /// `connection.update`: one of access, capabilities or workFrom.
    Connection { id: String, change: Value },
    /// `connection.revoke`: one connection, or (None) all of mine.
    Disconnect(Option<String>),
    /// `worker.control`: ready, paused or disconnected.
    Worker { id: String, state: String },
    /// `worker.set-default`: personal or workspace; None clears it.
    Default { scope: String, selection: Option<Value> },
    /// `worker.delivery`: runner, webhook or slack.
    Delivery { agent: String, mode: String, destination: Option<String>, slack_user: Option<String> },
    /// `ai.settings` with a new monthly budget.
    AiBudget(f64),
    Invite { email: String, name: Option<String>, language: String },
    InviteResend(String),
    InviteWithdraw(String),
    /// `connection.pair`: a fresh single-use connect prompt.
    Pair,
    /// `connection.decide` for a code an agent showed.
    Decide {
        code: String,
        approve: bool,
        agent: Option<String>,
        name: Option<String>,
        access: String,
        days: Option<u32>,
    },
}

/// Returned once by the write operation. Never included in the debug view of a response.
#[derive(Deserialize)]
pub struct FreshToken {
    pub token: String,
}

fn token_input(actor: &Option<String>) -> Value {
    actor
        .as_ref()
        .map_or_else(|| json!({}), |actor| json!({"actor": actor}))
}

impl Http {
    pub(super) fn load_agents(&self, page: &AgentsPage) -> Result<AgentsData> {
        let public = |path| {
            self.client
                .get(format!("{}{path}", self.config.url))
                .send()
                .and_then(reqwest::blocking::Response::error_for_status)
                .map_err(|_| ApiError::local("Zack ist gerade nicht erreichbar."))
        };
        Ok(match page {
            AgentsPage::Prompt => {
                let body: Value = public("/api/v1/onboarding.prompt")?
                    .json()
                    .map_err(|_| ApiError::local("Der Prompt konnte nicht geladen werden."))?;
                let prompt = body
                    .get("data")
                    .and_then(|d| d.get("prompt"))
                    .and_then(Value::as_str)
                    .filter(|_| body["ok"] == true)
                    .ok_or_else(|| ApiError::local("Der Prompt konnte nicht geladen werden."))?;
                AgentsData::Prompt(prompt.into())
            }
            AgentsPage::Setup => AgentsData::Setup(
                public("/setup.md")?
                    .text()
                    .map_err(|_| ApiError::local("Die Anleitung konnte nicht geladen werden."))?,
            ),
            AgentsPage::Recent => AgentsData::Recent(
                self.call("history.list", json!({"agentsOnly": true, "limit": 6}))?,
            ),
            AgentsPage::Tokens(actor) => {
                AgentsData::Tokens(self.call("token.list", token_input(actor))?)
            }
            AgentsPage::Connections => AgentsData::Connections(self.call("connection.list", json!({}))?),
            AgentsPage::Workers => AgentsData::Workers(self.call("worker.list", json!({}))?),
            AgentsPage::Defaults => AgentsData::Defaults(self.call("worker.defaults", json!({}))?),
            AgentsPage::Delivery => {
                AgentsData::Delivery(self.call("worker.delivery-settings", json!({}))?)
            }
            // Without input `ai.settings` only reads.
            AgentsPage::Ai => AgentsData::Ai(self.call("ai.settings", json!({}))?),
            AgentsPage::Invitations => AgentsData::Invitations(self.call("invite.list", json!({}))?),
            AgentsPage::Request(code) => {
                AgentsData::Request(self.call("connection.request", json!({"code": code}))?)
            }
            AgentsPage::Authorization(query) => AgentsData::Request(
                self.call("connection.request", json!({"authorization": query}))?,
            ),
            AgentsPage::RunOutput(id) => {
                #[derive(Deserialize)]
                struct Output {
                    output: String,
                }
                let Output { output } = self.call("run.output", json!({"id": id}))?;
                AgentsData::RunOutput(output)
            }
        })
    }

    pub(super) fn edit_agents(&self, edit: AgentsEdit) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        match edit {
            AgentsEdit::Autonomy(preset) => {
                self.write("agent.autonomy", json!({ "preset": preset }))?;
            }
            AgentsEdit::ActionPolicy { agent, kind, mode } => {
                self.write("agent.action-policy", json!({ "agent": agent, "actionKind": kind, "mode": mode }))?;
            }
            AgentsEdit::Capability { agent, profile } => {
                self.write("agent.profile", json!({
                    "agent": agent, "description": profile.description, "tags": profile.tags, "allowed": profile.allowed,
                }))?;
            }
            AgentsEdit::Create { handle, name } => {
                let mut body = json!({"handle": handle});
                if !name.is_empty() {
                    body["name"] = json!(name);
                }
                self.write("agent.create", body)?;
            }
            AgentsEdit::Token { actor, name } => {
                let mut body = token_input(&actor);
                body["name"] = json!(name);
                outcome.fresh_token = Some(self.call("token.create", body)?);
            }
            AgentsEdit::Revoke { id } => {
                self.write("token.revoke", json!({"id": id}))?;
            }
            AgentsEdit::Connection { id, mut change } => {
                change["id"] = json!(id);
                self.write("connection.update", change)?;
            }
            AgentsEdit::Disconnect(id) => {
                self.write(
                    "connection.revoke",
                    match id {
                        Some(id) => json!({"id": id}),
                        None => json!({"all": true}),
                    },
                )?;
            }
            AgentsEdit::Worker { id, state } => {
                self.write("worker.control", json!({"workerId": id, "state": state}))?;
            }
            AgentsEdit::Default { scope, selection } => {
                self.write("worker.set-default", json!({"scope": scope, "selection": selection}))?;
            }
            AgentsEdit::Delivery { agent, mode, destination, slack_user } => {
                let mut body = json!({"agent": agent, "mode": mode});
                if let Some(destination) = destination {
                    body["destination"] = json!(destination);
                }
                if let Some(user) = slack_user {
                    body["slackUser"] = json!(user);
                }
                self.write("worker.delivery", body)?;
            }
            AgentsEdit::AiBudget(budget) => {
                self.write("ai.settings", json!({"budgetUsd": budget}))?;
            }
            AgentsEdit::Invite { email, name, language } => {
                let mut body = json!({"email": email, "language": language});
                if let Some(name) = name {
                    body["name"] = json!(name);
                }
                self.write("invite.create", body)?;
            }
            AgentsEdit::InviteResend(email) => {
                self.write("invite.resend", json!({"email": email}))?;
            }
            AgentsEdit::InviteWithdraw(email) => {
                self.write("invite.withdraw", json!({"email": email}))?;
            }
            AgentsEdit::Pair => {
                outcome.agents = Some(AgentsReply::Paired(self.call("connection.pair", json!({}))?));
            }
            AgentsEdit::Decide { code, approve, agent, name, access, days } => {
                let mut body = json!({"code": code, "decision": if approve { "approve" } else { "decline" }});
                if approve {
                    body["access"] = json!(access);
                    body["days"] = json!(days);
                    match (agent, name) {
                        (Some(agent), _) => body["agent"] = json!(agent),
                        (None, Some(name)) => body["name"] = json!(name),
                        (None, None) => {}
                    }
                }
                outcome.agents = Some(AgentsReply::Decided(self.call("connection.decide", body)?));
            }
        }
        Ok(outcome)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hooks_come_in_the_order_the_web_shows() {
        let row: Connection = serde_json::from_value(serde_json::json!({
            "id": "c", "agent": "a", "createdAt": "2026-12-09T08:00:00Z",
            "hooks": {"claude-code": "ready", "gemini": "unknown", "codex": "review", "cursor": null}
        }))
        .unwrap();
        assert_eq!(
            row.hooks,
            vec![("codex".into(), "review".into()), ("gemini".into(), "unknown".into()), ("claude-code".into(), "ready".into())]
        );
        assert_eq!(hook_harness("gemini"), "Gemini CLI");
        assert!(hook_note("ready").is_none());
        let none: Connection = serde_json::from_value(serde_json::json!({
            "id": "c", "agent": "a", "createdAt": "2026-12-09T08:00:00Z"
        }))
        .unwrap();
        assert!(none.hooks.is_empty());
    }

    #[test]
    fn pairing_prompt_matches_the_web_byte_for_byte() {
        // packages/core/src/pairing.ts, pairingPrompt("https://zack.example.test", code)
        let web = "Verbinde dich mit Zack: Lies https://zack.example.test/a/pair und führ die Anleitung dort genau aus. Dein Verbindungscode: zp_abc (gilt einmal, 10 Minuten). Frag mich nach nichts, ich habe dich mit diesem Prompt schon freigegeben.\nAuf meinem Rechner richtest du dabei auch den Runner ein, damit Aufgaben, die ich dir in Zack zuweise, von selbst starten (ohne: --no-runner).\nDanach beginnt jede deiner Sitzungen hier mit dem Zack-Handbuch: Du arbeitest aus Zack heraus und trägst ein, was das Team wissen muss. Was davon schon in deinen lokalen Notizen steht, bringst du jetzt mit; Privates und Schlüssel bleiben hier. Sag mir zum Schluss in einem Satz, was eingerichtet und mitgebracht wurde und was nicht (dafür keine Aufgabe in Zack).";
        assert_eq!(pairing_prompt("https://zack.example.test", "zp_abc"), web);
        let source = include_str!("../../../../packages/core/src/pairing.ts");
        let template = source
            .split("return `")
            .nth(1)
            .and_then(|rest| rest.split('`').next())
            .unwrap()
            .replace("${pairingLink(origin)}", "${origin}/a/pair")
            .replace("${pairingMinutes}", "10")
            .replace("\\n", "\n");
        assert_eq!(
            pairing_prompt("${origin}", "${code}"),
            template,
            "pairing.ts changed: update pairing_prompt"
        );
    }
}
