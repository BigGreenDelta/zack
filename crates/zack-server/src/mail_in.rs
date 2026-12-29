//! Mail that arrives for the address of the team: a webhook of Resend, or a raw mail that one's own
//! mail server hands over. Both are proven to be what they say, read into the few things core needs
//! and filed by the same function. See docs/mail-in.md.
//!
//! Nothing of a mail reaches a log, and whoever sent one hears nothing back.

use crate::{App, AppRef, Problem, json, open_body, text, webhooks::status};
use axum::{
    Router,
    extract::{Query, Request, State},
    response::Response,
    routing,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use mail_auth::{
    AuthenticatedMessage, DkimResult, DnsCache, MessageAuthenticator, NoCache, Parameters,
    ResolverCache, TxtRecord, dkim::DomainKey, dns::TxtRecordParser,
};
use mail_parser::{AddressList, MessageParser, PartKind};
use ring::hmac;
use serde::Deserialize;
use std::{
    borrow::Borrow,
    collections::HashMap,
    hash::Hash,
    sync::{Arc, OnceLock},
    time::{Duration, Instant},
};
use zack_core::crm::mail::{self, Inside, Landed, Mail, Person};
use zack_proto::{ErrorCode, Id};

/// A mail handed over whole, attachments and all.
const RAW_LIMIT: usize = 25 * 1024 * 1024;
/// What Resend tells about one mail, without the attachments.
const READ_LIMIT: usize = 10 * 1024 * 1024;
/// How old a signed delivery of Resend may be.
const FRESH: i64 = 300;
const RESEND: &str = "https://api.resend.com";

pub fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/hooks/mail", routing::post(raw))
        .route("/hooks/mail/resend", routing::post(resend))
}

/// The domain that mail arrives at, when at least one of the two ways to receive it is set up.
pub fn domain(config: &crate::ServerConfig) -> Option<String> {
    let by_resend = config.mail_webhook_secret.is_some() && config.resend_api_key.is_some();
    let domain = config.mail_domain.as_deref()?.trim().to_lowercase();
    (by_resend || config.mail_secret.is_some()).then_some(domain)
}

fn unconfigured() -> Problem {
    Problem::new(ErrorCode::Unavailable, "This server does not receive mail.")
}
fn unsigned() -> Problem {
    Problem::new(
        ErrorCode::Unauthenticated,
        "The webhook signature does not match.",
    )
}
fn landed(outcome: Landed) -> Response {
    status(match outcome {
        Landed::Filed => "filed",
        Landed::Again => "duplicate",
        Landed::Dropped => "ignored",
    })
}

/// The address of the team, when the server receives mail.
async fn box_of(app: &App) -> Result<Option<(Id, String)>, ErrorCode> {
    let Some(workspace) = app.home().await? else {
        return Ok(None);
    };
    let address = mail::address(&app.core, workspace).await?;
    Ok(address.map(|address| (workspace, address)))
}

async fn file(app: &App, workspace: Id, letter: Letter) -> Result<Response, Problem> {
    let outcome = mail::land(&app.core, workspace, letter.read()).await;
    match outcome {
        Ok(outcome) => Ok(landed(outcome)),
        Err(code) => {
            tracing::error!(?code, "a mail was not filed");
            // Whoever delivers tries again.
            Err(ErrorCode::Unavailable.into())
        }
    }
}

// Resend

#[derive(Deserialize)]
struct Event {
    r#type: String,
    data: Option<Delivery>,
}
#[derive(Deserialize)]
struct Delivery {
    email_id: String,
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Vec<String>,
    #[serde(default)]
    bcc: Vec<String>,
    #[serde(default)]
    received_for: Vec<String>,
}
#[derive(Deserialize)]
struct Received {
    from: String,
    #[serde(default)]
    to: Vec<String>,
    #[serde(default)]
    cc: Option<Vec<String>>,
    #[serde(default)]
    subject: Option<String>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    html: Option<String>,
    #[serde(default)]
    headers: Option<HashMap<String, serde_json::Value>>,
    #[serde(default)]
    message_id: Option<String>,
    #[serde(default)]
    authentication: Option<Verdict>,
    #[serde(default)]
    attachments: Vec<Attached>,
}
#[derive(Deserialize)]
struct Verdict {
    #[serde(default)]
    dkim: String,
    #[serde(default)]
    dmarc: String,
}
#[derive(Deserialize)]
struct Attached {
    filename: Option<String>,
    content_disposition: Option<String>,
}

/// Svix signs `id.timestamp.body` with the bytes behind `whsec_`, and names several signatures
/// while a secret is being replaced.
fn signed(secret: &str, id: &str, at: &str, body: &[u8], signatures: &str, now: i64) -> bool {
    let fresh = at
        .parse::<i64>()
        .is_ok_and(|at| now.saturating_sub(at).saturating_abs() <= FRESH);
    let Ok(secret) = STANDARD.decode(secret.strip_prefix("whsec_").unwrap_or(secret)) else {
        return false;
    };
    let key = hmac::Key::new(hmac::HMAC_SHA256, &secret);
    let content = [id.as_bytes(), b".", at.as_bytes(), b".", body].concat();
    fresh
        && signatures
            .split(' ')
            .filter_map(|s| s.strip_prefix("v1,"))
            .filter_map(|s| STANDARD.decode(s).ok())
            .any(|tag| hmac::verify(&key, &content, &tag).is_ok())
}

async fn resend(State(app): AppRef, request: Request) -> Result<Response, Problem> {
    let config = &app.config;
    let (Some(secret), Some(api_key), Some(_)) = (
        &config.mail_webhook_secret,
        &config.resend_api_key,
        domain(config),
    ) else {
        return Err(unconfigured());
    };
    let Some((parts, body)) =
        open_body(request, crate::BODY_LIMIT, Duration::from_secs(20)).await?
    else {
        return Err(ErrorCode::TooLarge.into());
    };
    let header = |name| text(&parts.headers, name).unwrap_or_default();
    let now = chrono::Utc::now().timestamp();
    let (id, at) = (header("svix-id"), header("svix-timestamp"));
    if !signed(secret, id, at, &body, header("svix-signature"), now) {
        return Err(unsigned());
    }
    let event: Event = serde_json::from_slice(&body)
        .map_err(|_| Problem::new(ErrorCode::InvalidInput, "The payload is not an event."))?;
    let Some(delivery) = event.data.filter(|_| event.r#type == "email.received") else {
        return Ok(status("ignored"));
    };
    let Some((workspace, address)) = box_of(&app).await? else {
        return Ok(status("ignored"));
    };
    let ours = [
        &delivery.to,
        &delivery.cc,
        &delivery.bcc,
        &delivery.received_for,
    ]
    .into_iter()
    .flatten()
    .any(|to| addresses(to).iter().any(|p| p.address == address));
    let Ok(email) = delivery.email_id.parse::<Id>() else {
        return Ok(status("ignored"));
    };
    if !ours {
        return Ok(status("ignored"));
    }
    let base = config.mail_api_url.as_deref().unwrap_or(RESEND);
    let received = fetch(base, api_key, email).await?;
    // The receiving server computed this, not a header of the mail. DKIM passes only for the domain
    // in From, and DMARC only with SPF or DKIM for that domain.
    let proven = received
        .authentication
        .as_ref()
        .is_some_and(|a| a.dkim == "pass" || a.dmarc == "pass");
    let Some(letter) = proven
        .then(|| Letter::from_resend(received, email))
        .flatten()
    else {
        return Ok(status("ignored"));
    };
    file(&app, workspace, letter).await
}

/// Reads one received mail with the key of the server.
async fn fetch(base: &str, key: &str, email: Id) -> Result<Received, Problem> {
    let asked = async {
        let mut reply = zack_proto::http::builder()
            .timeout(Duration::from_secs(12))
            .build()?
            .get(format!("{base}/emails/receiving/{email}?html_format=cid"))
            .bearer_auth(key)
            .send()
            .await?
            .error_for_status()?;
        let mut body = Vec::new();
        while let Some(piece) = reply.chunk().await? {
            body.extend_from_slice(&piece);
            if body.len() > READ_LIMIT {
                return Ok::<_, reqwest::Error>(None);
            }
        }
        Ok(Some(body))
    };
    match asked.await {
        Ok(Some(body)) => serde_json::from_slice(&body).map_err(|_| {
            tracing::error!("Resend answered something that is not a mail");
            ErrorCode::Unavailable.into()
        }),
        Ok(None) => Err(ErrorCode::TooLarge.into()),
        Err(error) => {
            let error = error.without_url();
            tracing::error!(%error, "a received mail could not be read");
            Err(ErrorCode::Unavailable.into())
        }
    }
}

// A raw mail

#[derive(Deserialize)]
struct Envelope {
    /// Whom the mail server got it for. A blind copy stands in no header.
    to: Option<String>,
}

async fn raw(
    State(app): AppRef,
    Query(envelope): Query<Envelope>,
    request: Request,
) -> Result<Response, Problem> {
    let (Some(secret), Some(_)) = (&app.config.mail_secret, domain(&app.config)) else {
        return Err(unconfigured());
    };
    // Before a byte of the mail is taken in.
    let given = text(request.headers(), "authorization")
        .and_then(|a| a.strip_prefix("Bearer "))
        .unwrap_or_default();
    let key = hmac::Key::new(hmac::HMAC_SHA256, secret.as_bytes());
    let tag = hmac::sign(&key, secret.as_bytes());
    if hmac::verify(&key, given.as_bytes(), tag.as_ref()).is_err() {
        return Err(Problem::new(
            ErrorCode::Unauthenticated,
            "The secret of the mail hook does not match.",
        ));
    }
    let Some((_, body)) = open_body(request, RAW_LIMIT, Duration::from_secs(60)).await? else {
        return Ok(json(413, r#"{"status":"too large"}"#));
    };
    let Some((workspace, address)) = box_of(&app).await? else {
        return Ok(status("ignored"));
    };
    let Some(letter) = Letter::from_raw(&body, envelope.to.as_deref(), &address) else {
        return Ok(status("ignored"));
    };
    match signed_by_sender(&app, &body, &letter.from.address).await {
        Some(true) => file(&app, workspace, letter).await,
        Some(false) => Ok(status("ignored")),
        // The name service did not answer: the mail server keeps it and tries again.
        None => Err(ErrorCode::Unavailable.into()),
    }
}

/// TXT records that stand in for the name service, in tests.
struct Records(HashMap<Box<str>, TxtRecord>);
impl ResolverCache<Box<str>, TxtRecord> for Records {
    fn get<Q>(&self, name: &Q) -> Option<TxtRecord>
    where
        Box<str>: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        self.0.get(name).cloned()
    }
    fn remove<Q>(&self, _: &Q) -> Option<TxtRecord>
    where
        Box<str>: Borrow<Q>,
        Q: Hash + Eq + ?Sized,
    {
        None
    }
    fn insert(&self, _: Box<str>, _: TxtRecord, _: Instant) {}
}
impl DnsCache for Records {
    type Txt = Records;
    type Mx = NoCache;
    type Ipv4 = NoCache;
    type Ipv6 = NoCache;
    type Ptr = NoCache;
    fn txt(&self) -> Option<&Self::Txt> {
        Some(self)
    }
    fn mx(&self) -> Option<&Self::Mx> {
        None
    }
    fn ipv4(&self) -> Option<&Self::Ipv4> {
        None
    }
    fn ipv6(&self) -> Option<&Self::Ipv6> {
        None
    }
    fn ptr(&self) -> Option<&Self::Ptr> {
        None
    }
}

/// Whether a valid DKIM signature of the domain in From covers this mail. None when the name
/// service could not be asked.
async fn signed_by_sender(app: &App, raw: &[u8], from: &str) -> Option<bool> {
    static SYSTEM: OnceLock<Option<MessageAuthenticator>> = OnceLock::new();
    let authenticator = SYSTEM
        .get_or_init(|| MessageAuthenticator::new_system_conf().ok())
        .as_ref()?;
    // Strict: a signature that covers only the start of a body counts for nothing.
    let Some(message) = AuthenticatedMessage::parse(raw) else {
        return Some(false);
    };
    let records = app.config.mail_txt.as_ref().map(|records| {
        let parsed = records.iter().filter_map(|(name, record)| {
            let key = DomainKey::parse(record.as_bytes()).ok()?;
            Some((name.as_str().into(), TxtRecord::from(key)))
        });
        Records(parsed.collect())
    });
    let results = match &records {
        None => authenticator.verify_dkim(&message).await,
        Some(records) => {
            let asked = Parameters::new(&message).with_cache(records);
            authenticator.verify_dkim(asked).await
        }
    };
    let (_, domain) = from.rsplit_once('@')?;
    let aligned = |signer: &str| {
        let signer = signer.to_lowercase();
        signer.contains('.') && (domain == signer || domain.ends_with(&format!(".{signer}")))
    };
    let passed = results.iter().any(|r| {
        matches!(r.result(), DkimResult::Pass) && r.signature().is_some_and(|s| aligned(&s.d))
    });
    let unasked = results
        .iter()
        .any(|r| matches!(r.result(), DkimResult::TempError(_)));
    (passed || !unasked).then_some(passed)
}

// Reading

/// One mail as it arrived, either way.
struct Letter {
    id: String,
    from: Person,
    to: Vec<Person>,
    subject: String,
    plain: Option<String>,
    html: Option<String>,
    files: Vec<String>,
}

/// The addresses of a header such as `Ada <ada@example.com>, bo@example.com`, in lower case.
fn addresses(header: &str) -> Vec<Person> {
    let one_line: String = header
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let raw = format!("To: {one_line}\r\n\r\n");
    let parsed = MessageParser::new().parse(&raw);
    people(parsed.as_ref().and_then(|m| m.to()))
}
fn people(list: Option<AddressList<'_>>) -> Vec<Person> {
    list.into_iter()
        .flat_map(|list| list.mailboxes())
        .filter_map(|a| {
            Some(Person {
                name: a.name().map(str::to_owned),
                address: a.address()?.trim().to_lowercase(),
            })
        })
        .collect()
}

impl Letter {
    /// None without a sender.
    fn from_resend(mail: Received, email: Id) -> Option<Self> {
        let header = |name: &str| {
            mail.headers
                .iter()
                .flatten()
                .find(|(k, _)| k.eq_ignore_ascii_case(name))
                .and_then(|(_, v)| v.as_str())
                .unwrap_or_default()
        };
        // Who it is from is what Resend says and checked. The headers only add the names.
        let mut from = addresses(&mail.from).into_iter().next()?;
        from.name = from.name.or_else(|| {
            let named = addresses(header("from"));
            let same = named.into_iter().find(|p| p.address == from.address);
            same.and_then(|p| p.name)
        });
        let mut to = addresses(header("to"));
        to.extend(addresses(header("cc")));
        for listed in mail.to.iter().chain(mail.cc.iter().flatten()) {
            for person in addresses(listed) {
                if !to.iter().any(|p| p.address == person.address) {
                    to.push(person);
                }
            }
        }
        Some(Self {
            id: mail
                .message_id
                .filter(|id| !id.trim().is_empty())
                .unwrap_or_else(|| email.to_string()),
            from,
            to,
            subject: mail.subject.unwrap_or_default(),
            plain: mail.text,
            html: mail.html,
            files: mail
                .attachments
                .into_iter()
                .filter(|a| a.content_disposition.as_deref() != Some("inline"))
                .filter_map(|a| a.filename)
                .collect(),
        })
    }

    /// None when it was not meant for `address`, or names no single sender.
    fn from_raw(raw: &[u8], envelope: Option<&str>, address: &str) -> Option<Self> {
        let message = MessageParser::new().parse(raw)?;
        let named = |name: &'static str| {
            message
                .headers()
                .iter()
                .filter(move |h| h.name().as_str().eq_ignore_ascii_case(name))
        };
        // Two From headers, or two names in one, leave open who wrote it.
        let froms = named("from").count();
        let mut from = people(message.from());
        if froms != 1 || from.len() != 1 {
            return None;
        }
        let mut to = people(message.to());
        to.extend(people(message.cc()));
        let delivered = named("delivered-to")
            .chain(named("x-original-to"))
            .flat_map(|h| addresses(&String::from_utf8_lossy(h.raw_value())));
        let ours = envelope
            .map(addresses)
            .unwrap_or_default()
            .into_iter()
            .chain(delivered)
            .chain(to.iter().cloned())
            .any(|p| p.address == address);
        if !ours {
            return None;
        }
        let id = message
            .message_id()
            .map(str::to_owned)
            .unwrap_or_else(|| hex::encode(ring::digest::digest(&ring::digest::SHA256, raw)));
        let plain = message
            .text_body()
            .find(|p| matches!(p.kind(), PartKind::Text))
            .and_then(|p| p.text())
            .map(|t| t.into_owned());
        Some(Self {
            id,
            from: from.pop()?,
            to,
            subject: message.subject().unwrap_or_default().to_owned(),
            plain,
            html: message.body_html(0).map(|h| h.into_owned()),
            files: message
                .attachments()
                .filter(|a| {
                    let shown = a.content_disposition();
                    shown.is_none_or(|d| !d.ctype().eq_ignore_ascii_case("inline"))
                })
                .filter_map(|a| a.attachment_name().map(str::to_owned))
                .collect(),
        })
    }

    /// What core files: the text without history and signature, and the mail inside it.
    fn read(self) -> Mail {
        let whole = match self.plain.filter(|t| !t.trim().is_empty()) {
            Some(plain) => plain,
            None => self
                .html
                .map(|h| mail_parser::html_to_text(&h))
                .unwrap_or_default(),
        };
        let whole = whole.replace("\r\n", "\n");
        let (inside, text) = read::sort(&self.subject, &whole);
        let files = read::files(&self.files);
        let inside = match inside {
            Inside::Forwarded(mut original) => {
                original.text = read::join(&original.text, &files);
                Inside::Forwarded(original)
            }
            other => other,
        };
        Mail {
            id: self.id,
            from: self.from,
            to: self.to,
            subject: self.subject,
            text: read::join(&text, &files),
            inside,
        }
    }
}

mod read;
