//! One address per mail. The relay must prove its name before it gets a login or a message.
use lettre::{
    Address, AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, MultiPart},
    transport::smtp::{Error, authentication::Credentials},
};
use std::{error::Error as _, io, time::Duration};
use zack_proto::Id;

pub(super) struct Relay {
    client: AsyncSmtpTransport<Tokio1Executor>,
    from: Mailbox,
}

pub(super) fn settings(
    get: impl Fn(&str) -> Option<String>,
) -> Result<Option<Relay>, &'static str> {
    let Some(host) = get("SMTP_HOST") else {
        for name in [
            "SMTP_PORT",
            "SMTP_SECURITY",
            "SMTP_FROM",
            "SMTP_USER",
            "SMTP_PASSWORD",
        ] {
            if get(name).is_some() {
                return Err("missing SMTP_HOST");
            }
        }
        return Ok(None);
    };
    let from = get("SMTP_FROM")
        .ok_or("missing SMTP_FROM")?
        .parse()
        .map_err(|_| "SMTP_FROM must be a sender like Zack <zack@example.com>")?;
    let port = get("SMTP_PORT")
        .map_or(Ok(587), |p| p.parse::<u16>())
        .ok()
        .filter(|p| *p > 0)
        .ok_or("SMTP_PORT must be a number from 1 to 65535")?;
    let security = get("SMTP_SECURITY");
    let default = if port == 465 { "tls" } else { "starttls" };
    let mut client = match security.as_deref().unwrap_or(default) {
        "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&host),
        "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&host),
        _ => return Err("SMTP_SECURITY must be tls or starttls"),
    }
    .map_err(|_| "could not set up TLS for SMTP_HOST")?
    .port(port);
    match (get("SMTP_USER"), get("SMTP_PASSWORD")) {
        (None, None) => {}
        (Some(user), Some(password)) => {
            client = client.credentials(Credentials::new(user, password));
        }
        _ => return Err("set both SMTP_USER and SMTP_PASSWORD or leave both empty"),
    }
    Ok(Some(Relay {
        client: client.build(),
        from,
    }))
}

impl Relay {
    pub(super) async fn send(
        &self,
        id: Id,
        to: &str,
        subject: &str,
        text: String,
        html: String,
    ) -> Result<(), &'static str> {
        // A login names a bare address. Never interpret a display name as another destination.
        let address: Address = to.parse().map_err(|_| "invalid recipient address")?;
        let mail = Message::builder()
            .from(self.from.clone())
            .to(Mailbox::new(None, address))
            .message_id(Some(format!("<{id}@{}>", self.from.email.domain())))
            .subject(subject.replace(['\r', '\n'], " "))
            .multipart(MultiPart::alternative_plain_html(text, html))
            .map_err(|_| "could not prepare the mail")?;
        tokio::time::timeout(Duration::from_secs(15), self.client.send(mail))
            .await
            .map_err(|_| "no answer from the SMTP server within 15 seconds")?
            .map_err(reason)?;
        Ok(())
    }
}

// A relay can echo a password, a code or a private link in its answer. Never print it.
fn reason(error: Error) -> &'static str {
    // The async TLS handshake reports a bad certificate as an I/O error.
    let invalid = std::iter::successors(error.source(), |&cause| cause.source())
        .filter_map(|cause| cause.downcast_ref::<io::Error>())
        .any(|cause| cause.kind() == io::ErrorKind::InvalidData);
    if error.is_tls() || invalid {
        "SMTP could not start TLS. Check SMTP_HOST, SMTP_SECURITY and the certificate"
    } else if let Some(code) = error.status() {
        match u16::from(code) {
            530 | 534 | 535 => "SMTP login failed. Check SMTP_USER and SMTP_PASSWORD",
            400..=499 => "the SMTP server could not accept mail now. Try again later",
            _ => "the SMTP server refused the mail. Check SMTP_FROM and the recipient",
        }
    } else if error.is_client() {
        "the SMTP server needs to support STARTTLS and a compatible login"
    } else {
        "could not reach the SMTP server. Check SMTP_HOST and SMTP_PORT"
    }
}
