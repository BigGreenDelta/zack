use super::*;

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

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AgentsPage {
    Prompt,
    Setup,
    Recent,
    Tokens(Option<String>),
}

#[derive(Clone, Debug)]
pub enum AgentsData {
    Prompt(String),
    Setup(String),
    Recent(Vec<HistoryEvent>),
    Tokens(Vec<Token>),
}

#[derive(Clone, Debug)]
pub enum AgentsEdit {
    Create { handle: String, name: String },
    Token { actor: Option<String>, name: String },
    Revoke { id: String },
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
        })
    }

    pub(super) fn edit_agents(&self, edit: AgentsEdit) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        match edit {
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
        }
        Ok(outcome)
    }
}
