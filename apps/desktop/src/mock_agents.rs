use super::*;
use crate::api::agents::*;

pub(super) fn seed_tokens() -> Vec<(Option<String>, Token)> {
    vec![(
        None,
        Token {
            id: "demo-token".into(),
            name: "Desktop · Laptop".into(),
            prefix: "demo_desktop".into(),
            last_used_at: Some(Utc::now().to_rfc3339()),
        },
    )]
}

impl Mock {
    pub(super) fn load_agents(&self, page: &AgentsPage) -> Result<AgentsData> {
        Ok(match page {
            AgentsPage::Prompt => AgentsData::Prompt(
                "Lies https://zack.example.test/setup.md und richte Zack ein.\nFrag mich nach einem Zack-Token. Ich gebe ihn selbst ein.".into(),
            ),
            AgentsPage::Setup => AgentsData::Setup(
                "`https://zack.example.test/mcp`\n`https://zack.example.test/mcp/readonly`\n`curl -fsSL https://zack.example.test/install.sh | sh`\n`irm https://zack.example.test/install.ps1 | iex`".into(),
            ),
            AgentsPage::Recent => AgentsData::Recent(self.history.iter()
                .filter(|event| event.actor_kind.as_deref() == Some("agent")).take(6).cloned().collect()),
            AgentsPage::Tokens(actor) => AgentsData::Tokens(self.agent_tokens.iter()
                .filter(|(owner, _)| owner == actor).map(|(_, token)| token.clone()).collect()),
        })
    }

    pub(super) fn edit_agents(&mut self, edit: AgentsEdit) -> Result<Outcome> {
        let mut outcome = Outcome::default();
        match edit {
            AgentsEdit::Create { handle, name } => {
                if self.data.actors.iter().any(|actor| actor.handle == handle) {
                    return Err(ApiError::local("Dieses Kürzel ist bereits vergeben."));
                }
                self.data.actors.push(Actor {
                    id: handle.clone(),
                    name: if name.is_empty() {
                        handle.clone()
                    } else {
                        name
                    },
                    handle,
                    kind: "agent".into(),
                    owner_id: Some(self.data.me.id.clone()),
                    ..Actor::default()
                });
            }
            AgentsEdit::Token { actor, name } => {
                self.next += 1;
                self.agent_tokens.push((
                    actor,
                    Token {
                        id: format!("demo-token-{}", self.next),
                        name,
                        prefix: "demo_new".into(),
                        last_used_at: None,
                    },
                ));
                outcome.fresh_token = Some(FreshToken {
                    token: "DEMO · Kein Zugangsschlüssel".into(),
                });
            }
            AgentsEdit::Revoke { id } => self.agent_tokens.retain(|(_, token)| token.id != id),
        }
        Ok(outcome)
    }
}
