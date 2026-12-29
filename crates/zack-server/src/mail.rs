//! The two mails of Zack, the code and the invitation, in one frame.
use crate::{App, html::esc};
use std::{sync::Arc, time::Duration};
use zack_proto::Id;

mod smtp;

/// One sentence and one button. The plain text beside it says the same.
pub(crate) struct Mail<'a> {
    pub subject: &'a str,
    pub title: &'a str,
    pub line: &'a str,
    pub button: &'a str,
    pub link: &'a str,
}

#[derive(Clone)]
pub struct Mailer(Arc<Transport>);

enum Transport {
    Resend { key: String, from: String },
    Smtp(smtp::Relay),
}

impl Mailer {
    /// A delivery check from the server machine. No account, code or invitation.
    pub async fn test(&self, to: &str) -> Result<(), &'static str> {
        let to = to.trim();
        if crate::auth::address(to).is_err() || to.parse::<lettre::Address>().is_err() {
            return Err("give one email address, like ben@example.com");
        }
        let text = "This is a test email from your Zack server.";
        self.deliver(
            Id::new_v4(),
            to,
            "Test email from Zack",
            text.to_owned(),
            format!("<p>{text}</p>"),
        )
        .await
    }

    pub(crate) fn settings(
        get: impl Fn(&str) -> Option<String>,
    ) -> Result<Option<Self>, &'static str> {
        let transport = if let Some(relay) = smtp::settings(&get)? {
            Transport::Smtp(relay)
        } else {
            match (get("RESEND_API_KEY"), get("RESEND_FROM")) {
                (None, None) => return Ok(None),
                (Some(key), Some(from)) => Transport::Resend { key, from },
                _ => return Err("set both RESEND_API_KEY and RESEND_FROM"),
            }
        };
        Ok(Some(Self(Arc::new(transport))))
    }

    async fn deliver(
        &self,
        id: Id,
        to: &str,
        subject: &str,
        text: String,
        html: String,
    ) -> Result<(), &'static str> {
        match self.0.as_ref() {
            Transport::Smtp(relay) => relay.send(id, to, subject, text, html).await,
            Transport::Resend { key, from } => {
                let body = serde_json::json!({
                    "from": from, "to": [to], "subject": subject, "text": text, "html": html,
                });
                let response = reqwest::Client::builder()
                    .timeout(Duration::from_secs(15))
                    .build()
                    .map_err(|_| "could not start the Resend client")?
                    .post("https://api.resend.com/emails")
                    .bearer_auth(key)
                    .header("Idempotency-Key", id.to_string())
                    .json(&body)
                    .send()
                    .await
                    .map_err(|_| "could not reach Resend")?;
                if !response.status().is_success() {
                    return Err("Resend refused the mail. Check RESEND_API_KEY and RESEND_FROM");
                }
                Ok(())
            }
        }
    }
}

pub(crate) fn ready(app: &App) -> bool {
    app.config.mail.is_some()
}
/// Sends in the background. Waiting here would reveal who is a member.
pub(crate) fn send(app: &App, id: Id, to: &str, mail: &Mail<'_>) {
    let Some(mailer) = app.config.mail.clone() else {
        return;
    };
    let to = to.to_owned();
    let subject = mail.subject.to_owned();
    let text = format!(
        "{}\n\n{}\n\n{}:\n{}",
        mail.title, mail.line, mail.button, mail.link
    );
    let html = html(&app.core.public_origin, mail);
    tokio::spawn(async move {
        if let Err(error) = mailer.deliver(id, &to, &subject, text, html).await {
            tracing::error!(%error, mail = %id, "mail failed");
        }
    });
}
/// Without a colour for text and paper a mail program picks both, so it reads well in the dark.
fn html(origin: &str, mail: &Mail<'_>) -> String {
    format!(
        include_str!("mail.html"),
        origin = esc(origin),
        title = esc(mail.title),
        line = esc(mail.line),
        button = esc(mail.button),
        link = esc(mail.link)
    )
}

#[cfg(test)]
mod tests {
    use super::{Mailer, Transport};

    #[test]
    fn mail_is_optional_and_smtp_never_falls_back_to_resend() {
        let mut settings = std::collections::HashMap::new();
        let read = |settings: &std::collections::HashMap<&str, &str>| {
            Mailer::settings(|key| settings.get(key).map(|s| s.to_string()))
        };
        assert!(read(&settings).unwrap().is_none());
        settings.insert("RESEND_API_KEY", "example");
        assert!(read(&settings).is_err());
        settings.insert("RESEND_FROM", "team@example.test");
        let mailer = read(&settings).unwrap().unwrap();
        assert!(matches!(*mailer.0, Transport::Resend { .. }));
        settings.insert("SMTP_FROM", "Zack <team@example.test>");
        assert!(read(&settings).is_err());
        settings.insert("SMTP_HOST", "smtp.example.test");
        let mailer = read(&settings).unwrap().unwrap();
        assert!(matches!(*mailer.0, Transport::Smtp(_)));
        for (key, value) in [
            ("SMTP_FROM", "bad address"),
            ("SMTP_PORT", "0"),
            ("SMTP_PORT", "65536"),
            ("SMTP_SECURITY", "plain"),
            ("SMTP_USER", "team"),
            ("SMTP_PASSWORD", "example"),
        ] {
            let mut broken = settings.clone();
            broken.insert(key, value);
            assert!(read(&broken).is_err(), "{key}");
        }
    }

    #[test]
    fn a_name_in_a_mail_is_only_text() {
        let mail = super::Mail {
            subject: "",
            title: "<b>Mara</b> invited you",
            line: "It works once.",
            button: "Join Zack",
            link: "https://zack.example/join/\"x",
        };
        let html = super::html("https://zack.example", &mail);
        assert!(html.contains("&lt;b&gt;Mara&lt;/b&gt; invited you"));
        assert!(html.contains("href=\"https://zack.example/join/&quot;x\""));
        assert!(!html.contains("<b>") && !html.contains('{'));
    }
}
