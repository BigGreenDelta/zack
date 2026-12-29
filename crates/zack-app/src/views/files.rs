//! Only a local file id can ask for a preview. Keep normal text fields unchanged
//! until they contain a file, and keep the source editable in that case too.
use super::widgets::*;
use crate::icons;
use crate::state::{State, ToastAct};
use rune::{El, FileDialogOptions, TextStyle, Tx, col, el, row, text_input};
use rune_markdown::{Event, Options, Parser, Tag};
use std::ops::Range;
use zack_proto::Id;

struct Link {
    id: Id,
    range: Range<usize>,
    label: String,
    width: Option<u16>,
}

fn links(text: &str) -> impl Iterator<Item = Link> + '_ {
    Parser::new_ext(text, Options::empty())
        .into_offset_iter()
        .filter_map(move |(event, range)| {
            let (url, title) = match event {
                Event::Start(
                    Tag::Image {
                        dest_url, title, ..
                    }
                    | Tag::Link {
                        dest_url, title, ..
                    },
                ) => (dest_url, title),
                _ => return None,
            };
            let raw = url.strip_prefix("/api/v1/files/")?;
            let id = Id::parse_str(raw).ok()?;
            if raw != id.to_string() {
                return None;
            }
            let width = title
                .strip_prefix('=')
                .filter(|n| (2..=4).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|n| n.parse().ok())
                .filter(|n| *n > 0);
            let label = text[range.clone()]
                .trim_start_matches('!')
                .strip_prefix('[')?
                .split_once("](")?
                .0
                .trim();
            let label = if label.is_empty() { "Picture" } else { label }.to_owned();
            Some(Link {
                id,
                range,
                label,
                width,
            })
        })
}

pub(super) fn plain(s: &State, text: &str, style: TextStyle, place: &str) -> Option<El> {
    body(s, text, place, |t| {
        para(t, style, s.t.ink).wrap_anywhere().selectable(true)
    })
}

pub(super) fn body(s: &State, text: &str, place: &str, draw: impl Fn(&str) -> El) -> Option<El> {
    if !text.contains("/api/v1/files/") {
        return None;
    }
    let words = |t: &str| draw(t.trim_matches('\n'));
    let mut out = col().gap(8.0).min_w(0.0);
    let mut start = 0;
    for link in links(text) {
        if link.range.start < start {
            continue;
        }
        let before = &text[start..link.range.start];
        if !before.trim().is_empty() {
            out = out.child(words(before));
        }
        start = link.range.end;
        let id = link.id;
        let key = format!("file-{place}-{id}-{start}");
        let gone = key.clone();
        out = out.child(
            col()
                .key(key.clone())
                .on_visible(move |s: &mut State, on, tx| {
                    // Keep the measured height until unmount. Expanding a placeholder
                    // can itself move half of the picture below the viewport.
                    if on {
                        s.files.visible(&key, id, true);
                    }
                    tx.live_only();
                })
                .on_unmount(move |s: &mut State, tx| {
                    s.files.visible(&gone, id, false);
                    tx.live_only();
                })
                .child(file(s, link)),
        );
    }
    if start == 0 {
        return None;
    }
    if !text[start..].trim().is_empty() {
        out = out.child(words(&text[start..]));
    }
    Some(out)
}

fn size(n: u32) -> String {
    match n {
        0..1024 => format!("{n} B"),
        1024..1048576 => format!("{:.1} KB", n as f32 / 1024.0),
        _ => format!("{:.1} MB", n as f32 / 1048576.0),
    }
}

fn save(s: &State, id: Id, tx: &mut Tx) {
    let Some(file) = s.files.previews.get(&id) else {
        return;
    };
    // Neither the Markdown nor a server name selects a path.
    let name = file.name.replace(['/', '\\', ':'], "_");
    let options = FileDialogOptions {
        title: "Save a copy".into(),
        file_name: (!name.is_empty() && name != "." && name != "..").then_some(name),
        ..Default::default()
    };
    tx.save_file(options, move |s: &mut State, path, _| match path {
        Ok(Some(path)) if s.files.previews.contains_key(&id) => {
            s.files.save = Some((id, path));
            crate::app::wake();
        }
        Ok(Some(_)) => s.warn("File not saved. It is no longer available.", ToastAct::None),
        Err(_) => s.warn("Could not open the save dialog.", ToastAct::None),
        Ok(None) => {}
    });
}

fn file(s: &State, link: Link) -> El {
    let id = link.id;
    let t = &s.t;
    let preview = s.files.previews.get(&id);
    let name = preview.map_or(link.label.as_str(), |f| &f.name);
    if let Some(p) = preview.and_then(|f| f.picture.as_ref()) {
        let (w, h) = p.pixels.size();
        let cap = link.width.map_or(p.width, |n| p.width.min(u32::from(n)));
        let picture = el()
            .w_full()
            .max_w(cap as f32)
            .aspect_ratio(w as f32 / h as f32)
            .pixels(&p.pixels)
            .clip_rounded(6.0)
            .role("button")
            .label(format!("Enlarge {name}"))
            .on_press(move |s: &mut State, tx: &mut Tx| {
                tx.instant();
                if s.files.previews.contains_key(&id) {
                    s.files.large = Some(id);
                }
            });
        return col().items_start().child(focusable(picture, t));
    }
    let line = row()
        .items_center()
        .gap(8.0)
        .px(10.0)
        .h(34.0)
        .radius(6.0)
        .border(1.0, t.line)
        .child(ic(&icons::PAGE, 14.0, t.ink3))
        .child(cut(name, MEDIUM, if preview.is_some() { t.ink } else { t.ink3 }).grow(1.0));
    if let Some(f) = preview {
        let line = line
            .children(f.note.map(|note| txt(note, META, t.ink3)))
            .child(txt(size(f.size), META, t.ink3));
        if !f.can_save() {
            return line;
        }
        focusable(
            line.hover_fill(t.hover)
                .role("button")
                .label(format!("Save {name}"))
                .on_press(move |s: &mut State, tx: &mut Tx| save(s, id, tx)),
            t,
        )
    } else {
        line
    }
}

pub(super) fn large(s: &State, (w, h): (f32, f32)) -> Option<El> {
    let id = s.files.large?;
    let file = s.files.previews.get(&id)?;
    let p = &file.picture.as_ref()?.pixels;
    let (x, y) = p.size();
    let scale = ((w - 64.0) / x as f32).min((h - 100.0) / y as f32).min(1.0);
    let close = |s: &mut State, tx: &mut Tx| {
        tx.instant();
        s.files.large = None;
    };
    let bar = row()
        .items_center()
        .gap(8.0)
        .px(6.0)
        .py(6.0)
        .child(cut(&file.name, MEDIUM, s.t.ink).grow(1.0).ml(6.0))
        .child(button_press(
            &s.t,
            Kind::Quiet,
            None,
            "Save a copy",
            "",
            move |s, tx| save(s, id, tx),
        ))
        .child(icon_press(&s.t, &icons::X, "Close, Esc", close));
    let card = col()
        .key("picture")
        .role("dialog")
        .label(file.name.clone())
        .modal_tx(true, close)
        .fill(s.t.canvas)
        .radius(8.0)
        .items_center()
        .child(bar.w((x as f32 * scale).max(320.0)))
        .child(el().size(x as f32 * scale, y as f32 * scale).pixels(p));
    Some(
        col()
            .absolute(0.0, 0.0)
            .size(w, h)
            .raise()
            .items_center()
            .justify_center()
            .fill(s.t.scrim)
            .child(card),
    )
}

pub(super) use crate::files::Field;

pub(super) fn description(s: &State) -> El {
    let mut actions = row().gap(4.0).mt(4.0);
    let text = if !s.desc_edit.focused
        && let Some(preview) = plain(s, &s.desc_edit.text, CONTEXT, "details")
    {
        actions = actions.child(button_press(
            &s.t,
            Kind::Quiet,
            None,
            "Edit details",
            "",
            |s, tx| {
                s.desc_edit.focused = true;
                tx.focus_when_shown("issue-desc", false);
            },
        ));
        preview.on_drop_files(|s: &mut State, paths, _| s.drop_file(Field::Details, paths))
    } else {
        let input = text_input(&s.desc_edit, CONTEXT)
            .key("issue-desc")
            .label("Description")
            .placeholder("Add details", s.t.ink3)
            .color(s.t.ink)
            .wrap()
            .return_inserts_newline(true)
            .on_edit(|s: &mut State| &mut s.desc_edit);
        editor(input, Field::Details)
    };
    col()
        .child(text)
        .child(actions.child(attach(s, Field::Details)))
}

pub(super) fn editor(input: El, field: Field) -> El {
    input
        .on_drop_files(move |s: &mut State, paths, _| s.drop_file(field, paths))
        .on_input_paste(move |s: &mut State, content, _| s.paste_picture(field, content))
}

pub(super) fn attach(s: &State, field: Field) -> El {
    let t = &s.t;
    if let Some(n) = s.uploading(field) {
        return row()
            .items_center()
            .gap(4.0)
            .child(txt(format!("Uploading {n}%"), META, t.ink2).role("status"))
            .child(icon_press(t, &icons::X, "Cancel upload", |s, tx| {
                tx.instant();
                s.cancel_upload();
            }));
    }
    let pick = move |s: &mut State, tx: &mut Tx| s.pick_file(field, tx);
    let e = if field == Field::Comment {
        icon_press(t, &icons::PLUS, "Attach a file", pick)
    } else {
        button_press(
            t,
            Kind::Quiet,
            Some(&icons::PLUS),
            "Attach a file",
            "",
            pick,
        )
    };
    e.preserve_focus_on_press(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_files_keep_their_place_and_width() {
        let id = Id::nil();
        let md =
            format!("Before ![](/api/v1/files/{id} \"=480\") after [Report](/api/v1/files/{id})");
        let found = links(&md).collect::<Vec<_>>();
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].width, Some(480));
        assert_eq!(found[1].label, "Report");
        assert_eq!(&md[found[0].range.end..found[1].range.start], " after ");
        assert_eq!(links(&format!("![a](https://example.com/api/v1/files/{id}) `[b](/api/v1/files/{id})` ![c](/api/v1/files/{id}?x)")).count(),0);
    }
}
