//! The toasts: at the right edge above whatever can be typed in there, else beside it.
use super::*;
use crate::state::wiki::{Do, field_key};
use crate::state::{Overlay, Toast, ToastAct};
use rune_headless::toast::{ToastEntry, VISIBLE};

/// Everything a person types into, and the bar of a selection. No toast lies over them. A test walks
/// through the app and fails if a field is missing here.
pub const KEEP_FREE: [&str; 23] = [
    "wiki-title",
    "issue-title",
    "issue-desc",
    "comment",
    "reply",
    "contact-add",
    "contact-name",
    "contact-company",
    "contact-email",
    "contact-phone",
    "contact-step",
    "contact-fix",
    "contact-with",
    "contact-note",
    "palette-input",
    "new-title",
    "newp-title",
    "new-details",
    "proof-source",
    "proof-note",
    "question-input",
    "server",
    "capsule",
];
const EDGE: f32 = 20.0;
const WIDTH: f32 = 520.0;

/// Where the toasts stand: at the right or the left edge, this far above the lower one. `free` are
/// `[x, y, w, h]` nothing may cover.
fn place(
    [w, h]: [f32; 2],
    left: f32,
    window: (f32, f32),
    free: &[[f32; 4]],
) -> Option<(bool, f32)> {
    [true, false].into_iter().find_map(|right| {
        let x = if right { window.0 - EDGE - w } else { left };
        let mut lift = EDGE;
        // Each round goes over one more field, so this ends.
        for _ in 0..=free.len() {
            let y = window.1 - lift - h;
            let hit = free
                .iter()
                .filter(|f| f[0] < x + w && x < f[0] + f[2] && f[1] < y + h && y < f[1] + f[3])
                .map(|f| f[1])
                .reduce(f32::min);
            match hit {
                Some(top) => lift = window.1 - top + 12.0,
                None => return (y >= EDGE && x >= 0.0).then_some((right, lift)),
            }
        }
        None
    })
}

/// `side` is how wide the sidebar is.
pub fn view(s: &State, cx: &mut Cx<State>, size: (f32, f32), side: f32) -> Option<El> {
    let all = s.toast.entries();
    if all.is_empty() {
        return None;
    }
    let t = &s.t;
    let more = all.len().saturating_sub(VISIBLE);
    // A page is one field after the other. The one with the cursor stays free.
    let block = s.wiki.ed.focus.filter(|_| s.screen == Screen::Wiki);
    let block = block.map(field_key);
    let free = KEEP_FREE.into_iter().chain(block.as_deref());
    let free: Vec<_> = free.filter_map(|k| cx.window_layout(k)).collect();
    let own = cx.layout_size("toasts").unwrap_or([
        WIDTH.min(size.0 - 2.0 * EDGE),
        52.0 * all.len().min(VISIBLE + 1) as f32,
    ]);
    let left = side + EDGE;
    let (right, lift) = place(own, left, size, &free).unwrap_or((true, size.1 - EDGE - own[1]));
    let rest = (more > 0).then(|| {
        let text = format!("{more} more");
        overlay(t, row())
            .px(10.0)
            .py(4.0)
            .child(txt(text, num(META), t.ink2))
            .key("toasts-more")
    });
    let e = col()
        .key("toasts")
        .max_w(WIDTH.min(size.0 - 2.0 * EDGE))
        .gap(8.0)
        .children(rest)
        .children(all[more..].iter().map(|x| card(s, x)))
        .on_hover_change(|s: &mut State, over, tx| {
            tx.instant();
            s.over_toasts(over, tx);
        })
        .paint_order(40);
    Some(if right {
        e.items_end().pin(None, None, Some(EDGE), Some(lift))
    } else {
        e.items_start().pin(Some(left), None, None, Some(lift))
    })
}

fn card(s: &State, x: &ToastEntry<Toast>) -> El {
    let t = &s.t;
    let Toast {
        id,
        text,
        act,
        problem,
    } = &x.options;
    let small = |label: &str, act| micro(t, label, label.into(), act).ml(2.0).mr(5.0);
    let quiet = |label: &str, keys: &str, act| button(t, Kind::Quiet, None, label, keys, act);
    let action = match act {
        ToastAct::None => None,
        ToastAct::Undo => Some(quiet("Undo", "Z", Act::Undo { sure: true })),
        ToastAct::Vault => Some(small("Open Vault", Act::OpenVault)),
        ToastAct::Page(p) => Some(small("Open page", Act::OpenPage(p.clone()))),
        ToastAct::Lost(p) => Some(small("Show my text", Act::Wiki(Do::Lost(p.clone())))),
        ToastAct::Comment(id) => Some(quiet("Edit", "", Act::EditComment(id.clone()))),
        // The draft is open already.
        ToastAct::Draft if matches!(s.ov, Some(Overlay::NewIssue)) => None,
        ToastAct::Draft => Some(quiet("Edit", "", Act::New(String::new()))),
        ToastAct::Retry(k) => Some(quiet("Retry", "", Act::Retry(k.clone()))),
    };
    let e = row()
        .min_h(44.0)
        .pl(14.0)
        .pr(if action.is_some() || *problem {
            6.0
        } else {
            14.0
        })
        .gap(10.0)
        .items_center();
    // What it says is said once, so it wraps and is never cut.
    let words = para(&**text, MEDIUM, t.ink).min_w(0.0).shrink().py(6.0);
    let e = e.py(6.0);
    let e = if *problem {
        e.child(ic(&icons::BLOCK, 16.0, t.blocked.ink))
            .child(words)
            .children(action)
            .child(icon_button(t, &icons::X, "Dismiss", Act::DropToast(x.id)))
            .key(format!("problem-{}", x.id))
            .role("alert")
    } else {
        e.child(words).children(action).key("toast").role("status")
    };
    // The shell has a name of its own, or the next toast would grow out of this one.
    overlay(t, col().child(motion::rise(s.pointer, e.label(&**text)))).key(format!("toast-{id}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_toast_goes_over_what_is_in_its_way() {
        let (toast, window) = ([400.0, 44.0], (1440.0, 900.0));
        let at = |free: &[[f32; 4]]| place(toast, 240.0, window, free);
        assert_eq!(at(&[]), Some((true, 20.0)));
        assert_eq!(at(&[[300.0, 850.0, 400.0, 40.0]]), Some((true, 20.0)));
        // A comment, and a second field right above it.
        let comment = [1000.0, 840.0, 400.0, 40.0];
        assert_eq!(at(&[comment]), Some((true, 72.0)));
        let above = [1000.0, 760.0, 400.0, 60.0];
        assert_eq!(at(&[comment, above]), Some((true, 152.0)));
        // The whole right side is one field.
        let page = [900.0, 0.0, 540.0, 900.0];
        assert_eq!(at(&[page]), Some((false, 20.0)));
        assert_eq!(at(&[[0.0, 0.0, 1440.0, 900.0]]), None);
    }
}
