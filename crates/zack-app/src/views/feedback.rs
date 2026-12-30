//! The dialog for a word about Zack: the kind, the text, and everything that goes along with it.
use super::overlays::{dialog, discard, foot, leave};
use super::widgets::*;
use crate::state::State;
use crate::state::feedback::{Do, KINDS, No};
use rune::{El, col, row, text_input};
use zack_i18n::worded;
use zack_proto::FeedbackKind;

pub fn sheet(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let f = &s.feedback;
    let kinds = KINDS.map(|kind| {
        let name = match kind {
            FeedbackKind::Bug => t!("feedback.bug"),
            FeedbackKind::Idea => t!("feedback.idea"),
            FeedbackKind::Other => t!("feedback.other"),
        };
        (
            None,
            name.to_string(),
            kind == f.kind,
            Do::Kind(kind).into(),
        )
    });
    let ask = match f.kind {
        FeedbackKind::Bug => t!("feedback.what_happened"),
        FeedbackKind::Idea => t!("feedback.what_would_help"),
        FeedbackKind::Other => t!("feedback.what_to_say"),
    };
    let input = text_input(&f.text, BODY.lh(20.0))
        .key("feedback-text")
        .label(ask)
        .placeholder(ask, t.ink3)
        .color(t.ink)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.feedback.text)
        .on_submit(on(Do::Send.into()));
    let input = lines(input, 160.0).min_h(80.0).grow(1.0).min_w(0.0);
    let text = field(t, input, f.text.focused).py(8.0).items_start();
    let title = para(t!("feedback.give"), SECTION, t.ink).role("heading");
    let mut body = pane("feedback")
        .shrink()
        .px(20.0)
        .pt(18.0)
        .pb(16.0)
        .gap(12.0)
        .child(title.mr(28.0))
        .child(row().child(segments_by_tab(t, t!("feedback.kind"), kinds.into())))
        .child(text)
        .child(para(t!("feedback.taken_out"), META, t.ink3));
    if let Some(clean) = f.cleaned() {
        let clean = para(clean, BODY, t.ink2).wrap_anywhere();
        body = body.child(shown(
            s,
            "feedback-clean",
            t!("feedback.goes_out_as"),
            clean,
        ));
    }
    if let Some(details) = f.details() {
        let line = |l: &str| para(l, MONO, t.ink2).wrap_anywhere();
        let all = col().children(details.lines().map(line));
        body = body.child(shown(s, "feedback-details", t!("feedback.goes_along"), all));
    }
    let info = f.goes_to();
    let to = match (info, &f.failed) {
        (_, Some(No::Older)) => t!("feedback.older").to_string(),
        (_, Some(No::Said(why) | No::Moved(why))) => worded(why).into(),
        (None, None) => t!("feedback.asks_the_server").to_string(),
        (Some(i), None) if i.you => t!("feedback.goes_to_you").to_string(),
        (Some(i), None) => t!("feedback.goes_to", name = i.name),
    };
    let ink = if f.failed.is_some() { t.ink } else { t.ink2 };
    body = body.child(para(to, BODY, ink).key("feedback-to"));
    let send = match (info, &f.failed) {
        (_, Some(No::Older)) => None,
        (None, Some(No::Said(_))) => Some(button(
            t,
            Kind::Secondary,
            None,
            t!("mod.try_again"),
            "",
            Do::Look.into(),
        )),
        _ => {
            let name = match f.sending {
                true => t!("feedback.sending"),
                false => t!("overlays.send"),
            };
            Some(button(t, Kind::Primary, None, name, "cmd ret", Do::Send.into()).key("send"))
        }
    };
    let bar = (send.is_some() || s.brought)
        .then(|| foot(s).children(discard(s)).child(gap()).children(send));
    dialog(
        s,
        size,
        t!("feedback.give"),
        560.0,
        col().child(body).children(bar).child(leave(t)),
    )
}
/// Something that goes out, word for word.
fn shown(s: &State, key: &str, name: &str, what: El) -> El {
    let t = &s.t;
    col().gap(6.0).child(txt(name, META, t.ink3)).child(
        col()
            .key(key)
            .px(12.0)
            .py(10.0)
            .radius(8.0)
            .border(1.0, t.line2)
            .child(what),
    )
}
