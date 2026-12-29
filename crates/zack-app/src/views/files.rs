//! Pictures and files of the open issue: small in the panel and in a comment, one of them large.
use super::inspector::section;
use super::overlays::layer;
use super::widgets::*;
use crate::icons;
use crate::state::files::{Do, Item, in_text, on_disk, pasted, size};
use crate::state::{Act, State};
use rune::{El, SurfaceFit, col, el, row};

const SMALL: f32 = 96.0;
const HIGH: f32 = 72.0;

/// Takes files that are dropped on it. `comment`: they go with the comment being written.
pub fn takes(e: El, comment: bool) -> El {
    e.on_drop_files(move |s: &mut State, files, tx| {
        s.run(Act::Files(Do::Add(on_disk(files), comment)), tx);
    })
    .on_drop_hover(|s: &mut State, over, _| s.files.over = over)
}
/// A paste of a picture or of files. False leaves the text to the field.
pub fn paste(s: &mut State, c: &rune::ClipboardContent, tx: &mut rune::Tx, comment: bool) -> bool {
    let new = pasted(c);
    let some = !new.is_empty();
    if some {
        s.run(Act::Files(Do::Add(new, comment)), tx);
    }
    some
}

fn thumb(s: &State, x: &Item, place: &str) -> El {
    let t = &s.t;
    let f = &x.file;
    let key = format!("{place}-{}", f.id);
    let small = s.picture(f.id);
    let e = match small {
        // Its real shape, so nothing of it is cut off before somebody looks at it.
        Some(p) => el()
            .size(SMALL, HIGH)
            .pixels_fit(&p.pixels, SurfaceFit::Fill)
            .clip_rounded(6.0),
        None => col()
            .size(SMALL, HIGH)
            .px(8.0)
            .py(8.0)
            .child(ic(&icons::PAGE, 14.0, t.ink3))
            .child(gap())
            .child(cut(&f.name, META, t.ink2)),
    };
    let e = e.radius(6.0).border(1.0, t.line).key(key).label(&*f.name);
    let about = match (x.sending, f.size) {
        (true, _) => format!("{}, on its way", f.name),
        (_, 0) => f.name.clone(),
        (_, n) => format!("{}, {}", f.name, size(n)),
    };
    let e = e.help(about);
    if x.sending {
        return e.opacity(0.5).role("image");
    }
    let act = match small {
        Some(_) => Act::Files(Do::Show(f.id)),
        None => Act::SaveFile(f.id),
    };
    focusable(e.role("button").on_press(on(act)), t)
}
fn grid<'a>(s: &State, items: impl Iterator<Item = &'a Item>, place: &str) -> El {
    let all: Vec<El> = items.map(|x| thumb(s, x, place)).collect();
    row().flex_wrap().gap(8.0).children(all)
}

/// All files of the issue. Nothing without one, but while something is held over the panel it says
/// what happens.
pub fn files(s: &State) -> Option<El> {
    let t = &s.t;
    let list = s.files();
    if s.files.over {
        let hint = row()
            .h(HIGH)
            .items_center()
            .justify_center()
            .radius(8.0)
            .border(1.0, t.idle)
            .border_dash(3.0, 3.0)
            .child(txt(t!("linear-edit.drop_to_add"), BODY, t.ink2));
        return Some(
            section(s, t!("linear-edit.files_2"), "")
                .key("files")
                .child(hint),
        );
    }
    let failed = s.files.failed && list.is_empty();
    if failed {
        let words = t!("linear-edit.the_files_cannot_be_loaded_right");
        let e = section(s, t!("linear-edit.files_2"), "").key("files");
        return Some(e.child(para(words, BODY, t.ink3)));
    }
    if list.is_empty() {
        return None;
    }
    let note = list.len().to_string();
    let e = section(s, t!("linear-edit.files_2"), &note).key("files");
    Some(e.child(grid(s, list.iter(), "file")))
}

/// Above the field: what goes with the comment.
pub fn with_comment(s: &State) -> Option<El> {
    let t = &s.t;
    let list = s.files_with();
    if list.is_empty() {
        return None;
    }
    let all = list.into_iter().map(|x| {
        let id = x.file.id;
        row()
            .h(24.0)
            .pl(8.0)
            .pr(2.0)
            .gap(4.0)
            .items_center()
            .radius(6.0)
            .max_w(200.0)
            .border(1.0, t.line)
            .child(cut(
                &x.file.name,
                META,
                if x.sending { t.ink3 } else { t.ink },
            ))
            .child(
                icon_button(
                    t,
                    &icons::X,
                    &t!("linear-edit.leave_out_of_the_comment", a = x.file.name),
                    Act::Files(Do::Without(id)),
                )
                .size(20.0, 20.0),
            )
            .key(format!("with-{id}"))
    });
    Some(row().flex_wrap().gap(6.0).mb(8.0).children(all))
}

/// A comment: its words, and below them the files it names.
pub fn said(s: &State, text: &str) -> El {
    let t = &s.t;
    let (words, ids) = in_text(text);
    let mut e = col();
    if !words.is_empty() {
        e = e.child(super::wiki::written(s, &words).selectable(true));
    }
    if ids.is_empty() {
        return e;
    }
    let found: Vec<&Item> = ids.iter().filter_map(|id| s.file(*id)).collect();
    // One that was taken away since leaves a word, or the comment would make no sense.
    let gone = ids.len() - found.len();
    let gone = (gone > 0).then(|| {
        let words = match (s.files_known(), gone) {
            (false, 1) => t!("linear-edit.one_file").to_string(),
            (false, n) => t!("linear-edit.files", n = n),
            (_, 1) => t!("linear-edit.one_file_was_removed").into(),
            (_, n) => t!("linear-edit.files_were_removed", n = n),
        };
        txt(words, META, t.ink3)
    });
    e.child(grid(s, found.into_iter(), &format!("said-{}", ids[0])).mt(6.0))
        .children(gone)
}

/// One picture, as large as the window lets it be.
pub fn large(s: &State, room: (f32, f32), id: zack_proto::Id) -> Option<El> {
    let t = &s.t;
    let x = s.file(id)?;
    let p = s.picture(id)?;
    let (w, h) = (p.size[0] as f32, p.size[1] as f32);
    let most = (room.0 - 96.0, room.1 - 136.0);
    // Never larger than it is: a small picture blown up shows nothing more.
    let share = (most.0 / w).min(most.1 / h).min(1.0);
    let (w, h) = ((w * share).round(), (h * share).round());
    let sure = s.files.sure == Some(id);
    let remove = s.removes(x).then(|| {
        let word = if sure {
            t!("linear-edit.remove_for_good")
        } else {
            t!("contacts.remove")
        };
        ghost(
            t,
            word,
            if sure { t.needs.ink } else { t.ink2 },
            Act::Files(Do::Remove(id)),
        )
        .key("file-remove")
    });
    let bar = row()
        .h(44.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(cut(&x.file.name, MEDIUM, t.ink).grow(1.0))
        .child(txt(size(x.file.size), num(META), t.ink3))
        .children(remove)
        .child(ghost(t, t!("phone.save"), t.ink2, Act::SaveFile(id)).key("file-save"))
        .child(icon_button(
            t,
            &icons::X,
            t!("contacts.close_esc"),
            Act::CloseOverlay,
        ));
    let picture = el()
        .size(w, h)
        .pixels_fit(&p.pixels, SurfaceFit::Fit)
        .role("image")
        .label(&*x.file.name);
    let body = col()
        .key("file-large")
        .min_w(360.0)
        .role("dialog")
        .label(&*x.file.name)
        .child(bar)
        .child(row().justify_center().px(16.0).py(16.0).child(picture))
        .modal_tx(true, |s: &mut State, tx| s.run(Act::CloseOverlay, tx));
    let scrim = col()
        .absolute(0.0, 0.0)
        .size(room.0, room.1)
        .items_center()
        .justify_center()
        .fill(t.scrim)
        .child(overlay(t, body));
    Some(layer(room, scrim))
}
