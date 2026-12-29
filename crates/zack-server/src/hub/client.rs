//! One conversation with a service. Whatever comes out of here is searched for the token first.
use super::{Server, SignsIn, Trouble, account, catalog::Found};
use crate::{App, google};
use rmcp::{
    model::{
        CallToolRequestParams, ClientCapabilities, ClientConfig, ContentBlock, Implementation,
        ProtocolVersion, ResourceContents, Tool,
    },
    service::{
        ClientInitializeError, ClientLifecycleMode, ClientServiceExt, RoleClient, RunningService,
        ServiceError,
    },
    transport::{
        StreamableHttpClientTransport,
        streamable_http_client::{StreamableHttpClientTransportConfig, StreamableHttpError},
    },
};
use serde_json::{Map, Value};
use std::{sync::Arc, time::Duration};
use tokio::time::timeout;
use zack_proto::{Id, KeyUse, Place, scrub::Scrubber};
use zeroize::Zeroizing;

/// The largest answer of a service, in bytes.
pub const LARGEST: usize = 4 * 1024 * 1024;
/// The start of a conversation and a list of tools take no longer.
const START: Duration = Duration::from_secs(20);
/// Nobody has more, and every one takes a row.
const TOOLS: usize = 1_000;

pub struct Link {
    talk: RunningService<RoleClient, ClientConfig>,
    token: Option<Zeroizing<String>>,
}

/// `person` is whose sign-in counts where everybody has their own. Without one it goes there without
/// a sign-in, which is enough for a list of tools. `rejected` is a token that the service refused a
/// moment ago.
pub async fn connect(
    app: &Arc<App>,
    workspace: Id,
    server: &Server,
    person: Option<Id>,
    rejected: Option<&Zeroizing<String>>,
) -> Result<Link, Trouble> {
    let token = match (server.signs_in, person) {
        (SignsIn::Shared(_) | SignsIn::Key, _) => {
            Some(account::token(app, workspace, server, rejected).await?)
        }
        (SignsIn::Each(purpose), Some(person)) => {
            Some(google::token(app, workspace, person, purpose, rejected).await?)
        }
        (SignsIn::Nobody | SignsIn::Each(_), _) => None,
    };
    let mut config = StreamableHttpClientTransportConfig::with_uri(server.url.as_str())
        // A second try on its own could do the same thing twice.
        .reinit_on_expired_session(false)
        .max_json_response_size(LARGEST)
        .max_sse_event_size(LARGEST);
    if let Some(token) = &token {
        config = config.auth_header(token.as_str());
    }
    let transport = StreamableHttpClientTransport::with_client(app.hub.http.clone(), config);
    // It can ask nobody here anything, so it is offered nothing.
    let me = ClientConfig::new(
        ClientCapabilities::default(),
        Implementation::new("zack", crate::VERSION),
    );
    let mode = ClientLifecycleMode::Auto {
        preferred_versions: vec![ProtocolVersion::LATEST],
        legacy_version: Some(ProtocolVersion::LATEST_WITH_INITIALIZE),
    };
    match timeout(START, me.serve_with_lifecycle(transport, mode)).await {
        Ok(Ok(talk)) => Ok(Link { talk, token }),
        Ok(Err(error)) if error.is_authorization_required() => Err(turned_away(token)),
        Ok(Err(error)) => Err(unreachable(&error)),
        Err(_) => Err(Trouble::Away),
    }
}
fn turned_away(token: Option<Zeroizing<String>>) -> Trouble {
    token.map_or(Trouble::SignIn, Trouble::Rejected)
}
fn unreachable(error: &ClientInitializeError) -> Trouble {
    match closed(error) {
        true => Trouble::Barred,
        false => Trouble::Away,
    }
}
/// Whether the address is not public. The client leaves its own cause out of `source`, so it is taken out
/// by hand.
fn closed(error: &ClientInitializeError) -> bool {
    match error {
        ClientInitializeError::TransportError { error, .. } => {
            let whole: &(dyn std::error::Error + 'static) = error.error.as_ref();
            std::iter::successors(Some(whole), |error| error.source()).any(|error| {
                match error.downcast_ref::<StreamableHttpError<reqwest::Error>>() {
                    Some(StreamableHttpError::Client(cause)) => account::barred(cause),
                    _ => account::barred(error),
                }
            })
        }
        ClientInitializeError::LegacyFallbackFailed { discover, fallback } => {
            closed(discover) || closed(fallback)
        }
        _ => false,
    }
}

impl Link {
    fn trouble(&self, error: &ServiceError) -> Trouble {
        if error.is_authorization_required() {
            return turned_away(self.token.clone());
        }
        let whole: &(dyn std::error::Error + 'static) = error;
        let large = |error: &(dyn std::error::Error + 'static)| {
            let error = error.downcast_ref::<StreamableHttpError<reqwest::Error>>();
            matches!(
                error,
                Some(StreamableHttpError::ResponseBodyTooLarge { .. })
            )
        };
        match std::iter::successors(Some(whole), |error| error.source()).any(large) {
            true => Trouble::TooLarge,
            false => Trouble::Unknown,
        }
    }
    /// Takes the token out, in every form in which a service may repeat it.
    fn scrubber(&self) -> Scrubber {
        let sent = KeyUse {
            host: "token.invalid".parse().expect("a host"),
            place: Place::Bearer,
        };
        let forms = self.token.as_ref().map(|token| sent.forms(token));
        Scrubber::any_case(forms.unwrap_or_default())
    }
    pub async fn tools(&self) -> Result<Vec<Found>, Trouble> {
        let tools = timeout(START, self.talk.list_all_tools()).await;
        let tools =
            tools
                .map_err(|_| Trouble::Away)?
                .map_err(|error| match self.trouble(&error) {
                    Trouble::Unknown => Trouble::Away,
                    trouble => trouble,
                })?;
        let mut scrubber = self.scrubber();
        let found = tools.into_iter().take(TOOLS);
        Ok(found
            .filter_map(|tool: Tool| {
                let text = serde_json::to_vec(&tool).ok()?;
                Found::new(&serde_json::from_str(&scrubber.text(&text)).ok()?)
            })
            .collect())
    }
    /// Whether it failed, and what the service said.
    pub async fn call(
        &self,
        tool: &str,
        arguments: Map<String, Value>,
    ) -> Result<(bool, Value), Trouble> {
        let request = CallToolRequestParams::new(tool.to_owned()).with_arguments(arguments);
        let mut scrubber = self.scrubber();
        // Not through `talk`, which would answer questions of the service on its own.
        let (failed, content) = match self.talk.peer().call_tool(request).await {
            Ok(answer) => {
                let failed = answer.is_error == Some(true);
                let text: Vec<String> = answer.content.into_iter().map(plain).collect();
                match (text.is_empty(), answer.structured_content) {
                    (true, Some(value)) => (failed, value),
                    _ => (failed, Value::String(text.join("\n"))),
                }
            }
            Err(ServiceError::McpError(error)) => (true, Value::String(error.message.into())),
            Err(error) => return Err(self.trouble(&error)),
        };
        let clean = match content {
            Value::String(text) => Value::String(scrubber.text(text.as_bytes())),
            value => serde_json::from_str(&scrubber.text(value.to_string().as_bytes()))
                .map_err(|_| Trouble::Unknown)?,
        };
        Ok((failed, clean))
    }
}
/// What of a block is text. The rest is named, so nobody takes a part for the whole.
fn plain(block: ContentBlock) -> String {
    let left_out = |what: &str| format!("[{what}, left out by Zack]");
    match block {
        ContentBlock::Text(text) => text.text,
        ContentBlock::Image(_) => left_out("a picture"),
        ContentBlock::Audio(_) => left_out("a sound"),
        ContentBlock::Resource(file) => match file.resource {
            ResourceContents::TextResourceContents { text, .. } => text,
            _ => left_out("a file"),
        },
        ContentBlock::ResourceLink(link) => link.uri,
        _ => left_out("something unknown"),
    }
}
