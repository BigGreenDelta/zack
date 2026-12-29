//! What was said about a project somewhere else, on its page: Slack, mail, calls, documents.
use super::widgets::*;
use crate::icons;
use crate::marks;
use crate::model::{Heard, Project};
use crate::state::{Act, State};
use crate::theme::Tokens;
use rune::{El, col, row};
use zack_i18n::worded;
use zack_proto::{SourceKind, SourceOf, mark};

/// So many stand there before somebody asks for the rest.
const FEW: usize = 5;

fn place(source: SourceOf) -> &'static str {
    match source {
        SourceOf::Slack => "Slack",
        SourceOf::Google => "Google",
        SourceOf::Mail => t!("slack.mail"),
        SourceOf::Recording => t!("slack.recording"),
    }
}
fn kind(kind: SourceKind) -> Option<&'static str> {
    Some(match kind {
        SourceKind::Huddle => t!("slack.huddle"),
        SourceKind::File => t!("slack.file"),
        SourceKind::Call => t!("slack.call"),
        SourceKind::Message | SourceKind::Mail | SourceKind::Page => return None,
    })
}

fn sign(t: &Tokens, x: &Heard) -> El {
    let name = place(x.source);
    match x.source {
        SourceOf::Mail => ic(&icons::INBOX, 14.0, t.ink2),
        SourceOf::Recording => ic(&icons::CLOCK, 14.0, t.ink2),
        _ if mark::of(name).is_some() => marks::one(&[name], 14.0, t.ink2),
        _ => ic(&icons::PAGE, 14.0, t.ink2),
    }
}
fn line(s: &State, x: &Heard) -> El {
    let t = &s.t;
    let act = match &x.link {
        Some(link) if link.starts_with("https://") => Some(Act::OpenUrl(link.clone())),
        Some(link) => link
            .strip_prefix("wiki/")
            .and_then(|p| s.db.page(p))
            .map(|p| Act::OpenPage(p.id.clone())),
        None => None,
    };
    let at = worded(&x.at);
    let label = format!("{}, {}, {}, {at}", x.title, x.author, place(x.source));
    let e = row()
        .key(format!("heard-{}", x.id))
        .h(32.0)
        .mx(-8.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .child(sign(t, x))
        .child(cut(&x.title, BODY, t.ink))
        .children(kind(x.kind).map(|k| low(txt(k, META, t.ink3))))
        .child(gap())
        .child(cut(&x.author, META, t.ink3).max_w(160.0))
        .child(
            row()
                .w(34.0)
                .justify_end()
                .child(txt(at.clone(), num(META), t.ink3)),
        );
    match act {
        Some(act) => focusable(
            e.role("link")
                .label(label)
                .hover_fill(t.hover)
                .held(t.pressed)
                .on_press(on(act)),
            t,
        ),
        None => e.role("listitem").label(label),
    }
}

/// Nothing at all while there is nothing: most projects have no such place.
pub fn section(s: &State, p: &Project) -> Option<El> {
    let t = &s.t;
    let said = s.heard.as_ref().filter(|h| h.of(p))?;
    let head = txt(t!("slack.elsewhere"), BOLD, t.ink).mb(4.0);
    let e = col()
        .mt(24.0)
        .key("heard")
        .role("group")
        .label(t!("slack.elsewhere"));
    let Some((lines, total)) = &said.lines else {
        return said.failed.then(|| {
            e.child(head)
                .child(para(t!("slack.cannot_be_loaded"), BODY, t.ink2))
        });
    };
    if lines.is_empty() {
        return None;
    }
    let shown = if said.all { lines.len() } else { FEW };
    let more = *total as usize > lines.len();
    let rest = row().h(32.0).gap(12.0).items_center();
    let rest = match (lines.len() > FEW, said.all) {
        (false, _) => None,
        (true, false) => {
            let label = match more {
                true => t!("slack.show_newest", shown = lines.len(), count = total),
                false => t!("slack.show_all", count = lines.len()),
            };
            Some(rest.child(link(t, &label, t.ink2, Act::AllHeard(true))))
        }
        (true, true) => {
            let newest = more.then(|| {
                txt(
                    t!("slack.newest", shown = lines.len(), count = total),
                    META,
                    t.ink3,
                )
            });
            let older = more.then(|| link(t, t!("slack.show_older"), t.ink2, Act::OlderHeard));
            let fewer = link(t, t!("slack.show_fewer"), t.ink2, Act::AllHeard(false));
            Some(rest.children(older).child(fewer).children(newest))
        }
    };
    let lines = lines.iter().take(shown).map(|x| line(s, x));
    Some(e.child(head).children(lines).children(rest))
}
