//! The dialog for documents on their way into the wiki, and the places that take them.
use super::overlays::{dialog, foot, leave};
use super::widgets::*;
use crate::icons;
use crate::papers;
use crate::state::adding::{Add, Item, Stage};
use crate::state::voice::{Speech, Voice, mb};
use crate::state::{Act, State};
use crate::theme::Tokens;
use rune::{El, col, el, row};
use std::path::PathBuf;

fn act(a: Add) -> Act {
    Act::Adding(a)
}

/// Lets documents be dropped on `e`, for the wiki or this project. While they are over it, it says
/// what will happen.
pub fn target(s: &State, e: El, project: Option<&str>) -> El {
    let t = &s.t;
    let to = project.map(str::to_owned);
    let e = e
        .on_drop_files(move |s: &mut State, files: &[PathBuf], tx| {
            tx.instant();
            s.pointer = true;
            s.run(act(Add::Files(files.to_vec(), to.clone())), tx);
        })
        .on_drop_hover(|s: &mut State, over, tx| {
            tx.instant();
            s.adding.over = over;
        });
    if !s.adding.over || s.ov.is_some() {
        return e;
    }
    let place = match project.and_then(|p| s.db.project(p)) {
        Some(p) => t!("voice.add_to", name = p.name),
        None => t!("voice.add_to_the_wiki").into(),
    };
    drop_here(t, e, &icons::PAGE, place)
}
/// While files are over `e`, it says what will happen to them.
pub fn drop_here(t: &Tokens, e: El, icon: &'static rune::Icon, place: String) -> El {
    let note = overlay(
        t,
        row()
            .px(14.0)
            .h(40.0)
            .gap(8.0)
            .items_center()
            .child(ic(icon, 16.0, t.ink2))
            .child(cut(place, MEDIUM, t.ink)),
    );
    // Drawn inside the edge, so nothing moves while a file is over it.
    let ring = el()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .key("drop-here")
        .outline(2.0, -6.0, t.accent.mark)
        .radius(12.0);
    let note = row()
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .items_center()
        .justify_center()
        .child(note.role("status"));
    e.child(ring).child(note)
}

fn item(s: &State, i: &Item) -> El {
    let t = &s.t;
    let (name, about, warns) = match &i.stage {
        Stage::Reading => (&i.name, t!("voice.reading").to_owned(), false),
        Stage::Waits(_) => (&i.name, t!("voice.waits").to_owned(), false),
        Stage::Hearing(x) => {
            let far = (x * 100.0) as u32;
            (&i.name, t!("voice.writing_it_down", far = far), false)
        }
        Stage::Going(to, p) => {
            let about = match to.private {
                true => t!("voice.adding_private"),
                false => t!("voice.adding_team"),
            };
            (&p.title, about.to_owned(), false)
        }
        Stage::Failed(why, _) => (&i.name, why.clone(), true),
        Stage::Ready(p) => {
            let size = p.bytes.as_ref().map(|b| papers::size(b.len() as u64));
            let kept = [Some(p.name.clone()), size, p.missing()];
            let kept: Vec<_> = kept.into_iter().flatten().collect();
            // The sound of a meeting stays where it is, and the page has its words alone.
            let kept = match p.bytes {
                Some(_) => kept.join(" · "),
                None => t!("voice.written_down").into(),
            };
            (&p.title, kept, false)
        }
    };
    let icon = if warns { &icons::WARN } else { &icons::PAGE };
    let ink = if warns { t.needs.ink } else { t.ink3 };
    let words = col()
        .grow(1.0)
        .min_w(0.0)
        .child(cut(name.clone(), MEDIUM, t.ink).help_when_truncated(name.clone()))
        .child(para(about, META, if warns { t.needs.ink } else { t.ink2 }).role("status"));
    let mut e = row()
        .key(format!("paper-{}", i.id))
        .py(8.0)
        .gap(10.0)
        .items_start()
        .child(ic(icon, 16.0, ink).mt(2.0))
        .child(words);
    if !matches!(i.stage, Stage::Going(..)) {
        let away = act(Add::Leave(i.id));
        e = e.child(icon_button(
            t,
            &icons::X,
            &t!("voice.leave_out", name = i.name),
            away,
        ));
    }
    e
}

/// What recordings need before anybody can write them down, and how large that is.
fn models(s: &State) -> El {
    let t = &s.t;
    let act = |v| Act::Voice(v);
    let (words, key) = match &s.speech.fetching {
        Some(f) => {
            let words = t!("voice.are_here", have = mb(f.have), all = mb(f.all));
            let stop = act(Voice::StopFetch);
            (
                words,
                button(t, Kind::Secondary, None, t!("voice.stop"), "", stop),
            )
        }
        None => {
            let size = Speech::size(&s.speech.missing(true));
            let words = t!("voice.recordings_need_models", keys = cmd_k());
            let label = t!("voice.download", size = size);
            let fetch = act(Voice::Fetch(true));
            let e = button(
                t,
                Kind::Secondary,
                Some(&icons::ARROWDOWN),
                &label,
                "",
                fetch,
            );
            (words, e)
        }
    };
    row()
        .key("models")
        .mt(8.0)
        .px(12.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .radius(8.0)
        .fill(t.plate)
        .child(
            para(words, META, t.ink2)
                .grow(1.0)
                .w(0.0)
                .min_w(0.0)
                .role("status"),
        )
        .child(key)
}
fn cmd_k() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd K"
    } else {
        "Ctrl K"
    }
}

/// The dialog itself takes more files as well.
pub fn view(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let a = &s.adding;
    let project = a.project.as_deref();
    let title = match project.and_then(|p| s.db.project(p)) {
        Some(p) => t!("voice.add_documents_to", name = p.name),
        None => t!("voice.add_documents_to_the_wiki").into(),
    };
    let mut body = col()
        .px(20.0)
        .pt(18.0)
        .pb(14.0)
        .child(para(title, SECTION, t.ink).role("heading"));
    let choose = |label| {
        button(
            t,
            Kind::Secondary,
            Some(&icons::FOLDER),
            label,
            "",
            act(Add::Choose),
        )
    };
    if a.items.is_empty() {
        let hole = col()
            .mt(14.0)
            .py(28.0)
            .px(16.0)
            .gap(12.0)
            .items_center()
            .radius(8.0)
            .border(1.0, if a.over { t.accent.mark } else { t.line2 })
            .child(txt(t!("voice.drop_files_here"), MEDIUM, t.ink))
            .child(choose(t!("voice.choose_files")).autofocus())
            .child(txt(t!("voice.kinds"), META, t.ink3));
        body = body.child(hole);
    } else {
        body = body
            .child(col().mt(8.0).children(a.items.iter().map(|i| item(s, i))))
            .children(a.waits().then(|| models(s)))
            .child(row().mt(8.0).child(choose(t!("voice.more_files"))));
    }
    let note = t!("voice.read_here");
    let body = body.child(para(note, META, t.ink3).mt(14.0));
    let n = a.ready();
    let label = match n {
        0 | 1 => t!("voice.add").to_owned(),
        n => t!("voice.add_n", n = n),
    };
    // Nothing to press before something can be added.
    let add = (n > 0).then(|| button(t, Kind::Primary, None, &label, "cmd ret", act(Add::Save)));
    let who = private(t, a.private, act(Add::Private));
    let bar = foot(s)
        .child(who)
        .child(gap())
        .child(leave(t))
        .children(add);
    let body = pane("adding").child(body);
    let all = col().min_h(0.0).child(body).child(bar);
    let to = a.project.clone();
    let all = all
        .on_drop_files(move |s: &mut State, files: &[PathBuf], tx| {
            tx.instant();
            s.run(act(Add::Files(files.to_vec(), to.clone())), tx);
        })
        .on_drop_hover(|s: &mut State, over, tx| {
            tx.instant();
            s.adding.over = over;
        });
    dialog(s, size, t!("voice.add_documents"), 520.0, all)
}
