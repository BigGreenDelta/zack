//! The mails of Zack in one frame: the code, the invitation and the morning mail.
//!
//! The frame follows the templates of React Email by Plus Five Five, Inc. (MIT), ported to plain HTML
//! with inline styles, because mail programs read little else. A program that drops the style block
//! still shows the light version, which is complete by itself.
use crate::{App, html::esc};
use std::time::Duration;
use zack_proto::Id;

/// One line of a list: what it is, what is said about it, and where it leads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Item {
    pub text: String,
    pub note: String,
    pub path: String,
}
/// What stands between the first sentence and the button.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Body<'a> {
    Nothing,
    /// To type somewhere else.
    Code(&'a str),
    /// Lists with a heading each.
    Lists(Vec<(&'a str, Vec<Item>)>),
}
/// The plain text beside it says the same.
pub(crate) struct Mail<'a> {
    pub subject: &'a str,
    pub title: &'a str,
    pub line: &'a str,
    pub body: Body<'a>,
    pub button: &'a str,
    pub link: &'a str,
    /// Why it came and what to do if it should not have.
    pub foot: &'a str,
}
pub(crate) fn ready(app: &App) -> bool {
    app.config.resend_api_key.is_some() && app.config.mail_from.is_some()
}
/// A mail as it goes out.
#[doc(hidden)]
#[derive(Debug)]
pub struct Ready {
    pub to: String,
    pub subject: String,
    pub text: String,
    pub html: String,
}
impl Ready {
    pub(crate) fn new(origin: &str, to: &str, mail: &Mail<'_>) -> Self {
        Self {
            to: to.into(),
            subject: mail.subject.into(),
            text: text(origin, mail),
            html: html(origin, mail),
        }
    }
}
pub(crate) fn send(app: &App, id: Id, to: &str, mail: &Mail<'_>) {
    post(app, id, &Ready::new(&app.core.public_origin, to, mail));
}
/// Sends in the background. Waiting here would reveal who is a member.
pub(crate) fn post(app: &App, id: Id, ready: &Ready) {
    let config = &app.config;
    let (Some(key), Some(from)) = (config.resend_api_key.clone(), &config.mail_from) else {
        return;
    };
    let body = serde_json::json!({
        "from": from, "to": [ready.to], "subject": ready.subject,
        "text": ready.text, "html": ready.html,
    });
    tokio::spawn(async move {
        let sent = async {
            zack_proto::http::builder()
                .timeout(Duration::from_secs(15))
                .build()?
                .post("https://api.resend.com/emails")
                .bearer_auth(key)
                .header("Idempotency-Key", id.to_string())
                .json(&body)
                .send()
                .await?
                .error_for_status()
        };
        if let Err(error) = sent.await {
            let error = error.without_url();
            tracing::error!(%error, mail = %id, "mail failed");
        }
    });
}

fn text(origin: &str, mail: &Mail<'_>) -> String {
    let mut out = format!("{}\n\n{}\n", mail.title, mail.line);
    match &mail.body {
        Body::Nothing => {}
        Body::Code(code) => out += &format!("\n{code}\n"),
        Body::Lists(lists) => {
            for (name, items) in lists {
                out += &format!("\n{name}\n");
                for Item { text, note, path } in items {
                    out += &format!("- {text} ({note})\n  {origin}{path}\n");
                }
            }
        }
    }
    out + &format!("\n{}:\n{}\n\n{}", mail.button, mail.link, mail.foot)
}
fn html(origin: &str, mail: &Mail<'_>) -> String {
    let body = match &mail.body {
        Body::Nothing => String::new(),
        Body::Code(code) => format!(
            "<p class=\"plate\" style=\"margin:24px 0 0;padding:16px 0;border-radius:10px;background:#f1f2f4;color:#111215;font-family:ui-monospace,SFMono-Regular,Menlo,Consolas,monospace;font-size:32px;line-height:40px;font-weight:600;letter-spacing:.18em;text-indent:.18em;text-align:center\">{}</p>",
            esc(code)
        ),
        Body::Lists(lists) => lists
            .iter()
            .map(|(name, items)| list(origin, name, items))
            .collect(),
    };
    format!(
        include_str!("mail.html"),
        lang = zack_i18n::tag(),
        origin = esc(origin),
        title = esc(mail.title),
        preview = esc(mail.line),
        line = esc(mail.line),
        body = body,
        button = esc(mail.button),
        link = esc(mail.link),
        foot = esc(mail.foot)
    )
}
fn list(origin: &str, name: &str, items: &[Item]) -> String {
    let rows: String = items
        .iter()
        .map(|item| {
            format!(
                "<tr><td class=\"line\" style=\"padding:12px 0;border-top:1px solid #e4e5e9\"><a class=\"ink\" href=\"{}{}\" style=\"display:block;color:#111215;font-size:15px;line-height:22px;font-weight:500;text-decoration:none\">{}<span class=\"fine\" style=\"display:block;color:#5c606a;font-size:13px;line-height:20px;font-weight:400\">{}</span></a></td></tr>",
                esc(origin),
                esc(&item.path),
                esc(&item.text),
                esc(&item.note)
            )
        })
        .collect();
    format!(
        "<h2 class=\"ink\" style=\"margin:28px 0 8px;color:#111215;font-size:13px;line-height:20px;font-weight:600\">{}</h2><table role=\"presentation\" width=\"100%\" cellpadding=\"0\" cellspacing=\"0\" border=\"0\">{rows}</table>",
        esc(name)
    )
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    const ORIGIN: &str = "https://zack.example";
    /// One of each kind, with the longest things that can stand in them.
    fn samples() -> Vec<(&'static str, String)> {
        let item = |text: &str, note: &str| Item {
            text: text.into(),
            note: note.into(),
            path: "/approve/1".into(),
        };
        let code = Mail {
            subject: "",
            title: "Your code for Zack",
            line: "Type it on the page that asked for it, or press the button on this device.",
            body: Body::Code("204817"),
            button: "Sign in",
            link: ORIGIN,
            foot: "The code works once, for 10 minutes. You did not ask for it? Then ignore this mail.",
        };
        let invitation = Mail {
            title: "<b>Mara</b> invited you",
            line: "Zack is where your team and its agents work on the same issues.",
            body: Body::Nothing,
            button: "Join Zack",
            link: "https://zack.example/join/\"x",
            foot: "This link is only for you. It works once, for 7 days.",
            ..code
        };
        let digest = Mail {
            title: "Good morning, Mara",
            line: "3 things need you, and 1 is due.",
            body: Body::Lists(vec![
                (
                    "Needs you",
                    vec![
                        item(
                            "Hand Stripe webhooks to Codex?",
                            "Claude Code asks for a key",
                        ),
                        item(
                            "Invoice PDFs are empty in Safari for customers with a very long company name",
                            "ZACK-118, ready for your review",
                        ),
                    ],
                ),
                (
                    "Due",
                    vec![item("Renew the certificate", "ZACK-97, since Friday")],
                ),
            ]),
            button: "Open Zack",
            link: ORIGIN,
            foot: "You switched this mail on. You can turn it off in the Settings of Zack.",
            ..invitation
        };
        [
            ("code", code),
            ("invitation", invitation),
            ("digest", digest),
        ]
        .map(|(name, mail)| (name, html(ORIGIN, &mail)))
        .into()
    }

    #[test]
    fn a_name_in_a_mail_is_only_text() {
        for (name, html) in samples() {
            assert!(!html.contains("<b>"), "{name}");
            assert!(!html.contains("{title}") && !html.contains("{{"), "{name}");
            // Gmail cuts a longer one off.
            assert!(html.len() < 100_000, "{name}");
        }
        let (_, invitation) = &samples()[1];
        assert!(invitation.contains("&lt;b&gt;Mara&lt;/b&gt; invited you"));
        assert!(invitation.contains("href=\"https://zack.example/join/&quot;x\""));
    }

    /// Writes the mails into the folder in `ZACK_MAILS`, to look at them in a browser.
    #[test]
    fn every_mail_can_be_looked_at() {
        let Some(dir) = std::env::var_os("ZACK_MAILS") else {
            return;
        };
        for (name, html) in samples() {
            let file = std::path::Path::new(&dir).join(format!("{name}.html"));
            std::fs::write(file, html).unwrap();
        }
    }
}
