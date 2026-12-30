//! Mail that arrives for the address of the team, by a webhook of Resend. It is proven to be what it
//! says, read into the few things core needs and filed by core. See docs/mail-in.md.
//!
//! Nothing of a mail reaches a log, and whoever sent one hears nothing back.

use crate::{App, AppRef, Problem, open_body, text, webhooks::status};
use axum::{
    Router,
    extract::{Request, State},
    response::Response,
    routing,
};
use base64::{Engine, engine::general_purpose::STANDARD};
use chrono::{DateTime, FixedOffset, Utc};
use mail_parser::MessageParser;
use ring::hmac;
use serde::Deserialize;
use std::{collections::HashMap, sync::Arc, time::Duration};
use zack_core::crm::mail::{self, Inside, Landed, Mail, Person};
use zack_proto::{ErrorCode, Id};

use slim::Slim;

/// The most that is read of what Resend tells about one mail, without the attachments. It takes in
/// mails of 40 MB, and writes one byte as six at worst.
const READ_LIMIT: usize = 256 * 1024 * 1024;
/// How old a signed delivery of Resend may be.
const FRESH: i64 = 300;
const RESEND: &str = "https://api.resend.com";

pub fn routes() -> Router<Arc<App>> {
    Router::new().route("/hooks/mail/resend", routing::post(resend))
}

/// The domain that mail arrives at, when everything that receiving it needs is set up.
pub fn domain(config: &crate::ServerConfig) -> Option<String> {
    let domain = config.mail_domain.as_deref()?.trim().to_lowercase();
    (config.mail_webhook_secret.is_some() && config.resend_api_key.is_some()).then_some(domain)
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
        Err(code @ (ErrorCode::Unavailable | ErrorCode::RateLimited)) => {
            tracing::error!(?code, "a mail was not filed yet");
            // Resend tries again.
            Err(ErrorCode::Unavailable.into())
        }
        // Another try would end the same way.
        Err(code) => {
            tracing::error!(?code, "a mail cannot be filed");
            Ok(status("ignored"))
        }
    }
}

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
    created_at: Option<String>,
    #[serde(default)]
    message_id: Option<String>,
    #[serde(default)]
    authentication: Option<Verdict>,
    #[serde(default)]
    attachments: Vec<Attached>,
    /// Whether it was too long to read all of it.
    #[serde(skip)]
    cut: bool,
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
    let Some(received) = fetch(base, api_key, email).await? else {
        return Ok(status("ignored"));
    };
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

/// Reads one received mail with the key of the server. A text or a page that is too long is cut.
/// None for one that is too long even so, which it still is the next time: nobody could tell who
/// sent it.
async fn fetch(base: &str, key: &str, email: Id) -> Result<Option<Received>, Problem> {
    let asked = async {
        let mut reply = zack_proto::http::builder()
            .timeout(Duration::from_secs(12))
            .build()?
            .get(format!("{base}/emails/receiving/{email}?html_format=cid"))
            .bearer_auth(key)
            .send()
            .await?
            .error_for_status()?;
        let (mut body, mut read) = (Slim::default(), 0);
        while let Some(piece) = reply.chunk().await? {
            read += piece.len();
            if !body.push(&piece) || read > READ_LIMIT {
                return Ok::<_, reqwest::Error>(None);
            }
        }
        Ok(Some(body))
    };
    match asked.await {
        Ok(Some(body)) => match serde_json::from_slice::<Received>(&body.kept) {
            Ok(mail) => Ok(Some(Received {
                cut: body.cut,
                ..mail
            })),
            Err(_) => {
                tracing::error!("Resend answered something that is not a mail");
                Err(ErrorCode::Unavailable.into())
            }
        },
        Ok(None) => {
            tracing::error!("a received mail is too long");
            Ok(None)
        }
        Err(error) => {
            let error = error.without_url();
            tracing::error!(%error, "a received mail could not be read");
            Err(ErrorCode::Unavailable.into())
        }
    }
}

/// One mail as it arrived.
struct Letter {
    id: String,
    from: Person,
    to: Vec<Person>,
    /// With the time zone of its sender.
    at: Option<DateTime<FixedOffset>>,
    subject: String,
    plain: Option<String>,
    html: Option<String>,
    files: Vec<String>,
    cut: bool,
}

/// The addresses of a header such as `Ada <ada@example.com>, bo@example.com`, in lower case.
fn addresses(header: &str) -> Vec<Person> {
    let one_line: String = header
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let raw = format!("To: {one_line}\r\n\r\n");
    let parsed = MessageParser::new().parse(&raw);
    let list = parsed.as_ref().and_then(|m| m.to());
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
        // The Date header, or when Resend got it.
        let at = DateTime::parse_from_rfc2822(header("date").trim()).ok();
        let got = || mail.created_at.as_deref()?.parse().ok();
        let at = at.or_else(got);
        Some(Self {
            id: mail
                .message_id
                .filter(|id| !id.trim().is_empty())
                .unwrap_or_else(|| email.to_string()),
            from,
            to,
            at,
            subject: mail.subject.unwrap_or_default(),
            plain: mail.text,
            html: mail.html,
            cut: mail.cut,
            files: mail
                .attachments
                .into_iter()
                .filter(|a| a.content_disposition.as_deref() != Some("inline"))
                .filter_map(|a| a.filename)
                .collect(),
        })
    }

    /// What core files: the text without history and signature, and the mail inside it.
    fn read(self) -> Mail {
        let plain = self.plain.filter(|t| !t.trim().is_empty());
        // A plain text that was cut is far too long for a note anyway, and ends like one.
        let too_long = self.cut && plain.is_none();
        let whole = match plain {
            Some(plain) => plain,
            None => self
                .html
                .map(|h| mail_parser::html_to_text(&h))
                .unwrap_or_default(),
        };
        let whole = whole.replace("\r\n", "\n");
        let now = Utc::now();
        // Nobody sent it later than now, whatever a clock says.
        let at = self.at.filter(|at| *at <= now).unwrap_or(now.into());
        let (inside, text) = read::sort(&self.subject, &whole, at);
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
            at: Some(at.to_utc()),
            subject: self.subject,
            text: read::join(&text, &files),
            inside,
            too_long,
        }
    }
}

mod read;
mod slim;
