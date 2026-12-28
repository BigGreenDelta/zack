//! Editing a wiki page on a phone: one part of a long text at a time. What somebody else
//! wrote in the meantime stays, and so does what was typed here.
use super::{form::*, home::*, lists::*, long::*, write::too_long, *};
use zack_proto::{Page, PageSaveInput};

pub(super) fn routes() -> Router<Arc<App>> {
    // By id. A name may end in anything, also in `edit`.
    Router::new().route("/pages/{id}/edit", routing::get(edit).post(save))
}

/// The parts of a text as a field shows them.
fn pieces(text: &str) -> Vec<std::ops::Range<usize>> {
    parts(text, |piece| typed(piece).len())
}
/// The part to edit that holds this place of the text.
pub(super) fn part_at(text: &str, at: usize) -> usize {
    let parts = pieces(text);
    parts.iter().position(|p| at < p.end).unwrap_or(0) + 1
}
async fn load(app: &App, caller: &Caller, id: Id, rev: Option<Rev>) -> Result<Page, ErrorCode> {
    let input = PageGetInput {
        r#ref: Ref::Object {
            kind: "page".into(),
            id,
        },
        version: rev,
    };
    let page = fetch(app, caller, Input::PageGet(Box::new(input))).await?;
    serde_json::from_value(page).map_err(|_| ErrorCode::Unavailable)
}

/// The form for one part of `page`.
struct Sheet<'a> {
    page: &'a Page,
    /// The version and the place in it this form replaces.
    rev: i64,
    range: std::ops::Range<usize>,
    title: &'a str,
    text: &'a str,
    /// The form that came back, and why.
    back: Option<(&'a Entry, Why)>,
    /// What is stored now of title and text, where both sides changed it.
    theirs: [Option<&'a str>; 2],
    /// The place is gone, so what was typed can only be copied.
    lost: bool,
}
impl Sheet<'_> {
    fn show(self, app: &App, caller: &Caller) -> Response {
        let id = self.page.id;
        let path = format!("/pages/{id}/edit");
        let why = self.back.as_ref();
        let mut main = format!(
            "{}<div class=\"bar\"><p><a href=\"/wiki/{id}\">← Back to the page</a></p></div><article class=\"card\"><h1>Edit {}</h1>",
            why.map_or(String::new(), |(_, why)| why.note()),
            fit(&self.page.title, 300)
        );
        let copy = if self.lost { " readonly" } else { "" };
        let fields = format!(
            "<label class=\"f\">Title<small>Up to 180 characters</small><input class=\"t\" type=\"text\" name=\"title\" value=\"{}\"{copy}></label><label class=\"f\">Text<textarea class=\"t long\" name=\"text\" rows=\"12\"{copy}>\n{}</textarea></label>",
            exact(self.title),
            typed(self.text)
        );
        let of = pieces(&self.page.markdown).len();
        let number = part_at(&self.page.markdown, self.range.start);
        if self.lost {
            let _ = write!(
                main,
                "{fields}<p class=\"next\"><a href=\"{path}\">Open the page as it is now</a></p>"
            );
        } else {
            // Both sides first, the button that decides between them after that.
            let clash = self.theirs.iter().any(Option::is_some);
            if clash {
                main.push_str("<h2>Stored now</h2>");
                for (name, theirs) in ["Title", "Text"].into_iter().zip(self.theirs) {
                    let Some(theirs) = theirs else { continue };
                    let _ = write!(
                        main,
                        "<p class=\"fine\">{name}</p><pre class=\"wrap\">{}</pre>",
                        if theirs.trim().is_empty() {
                            "Nothing, it was removed".into()
                        } else {
                            fit(theirs, 6_000)
                        }
                    );
                    if !fits(theirs, 6_000) {
                        let _ = write!(
                            main,
                            "<p class=\"fine\">This is only the beginning. <a href=\"/wiki/{id}\">Read all of it</a> before you replace it.</p>"
                        );
                    }
                }
                main.push_str("<h2>Yours</h2>");
            }
            let sent = why.is_some_and(|(_, why)| why.sent);
            let _ = write!(
                main,
                "<form method=\"post\" action=\"{path}\" autocomplete=\"off\" data-keep=\"part {number}\"{}>{}{}{}{fields}<p class=\"fine\"># Heading, - list, **bold**, [[page-name]] links a page.</p><button class=\"p\">{}</button></form>",
                if why.is_some() { " data-sent" } else { "" },
                opening(
                    app,
                    caller,
                    &path,
                    why.and_then(|(entry, why)| why.once(entry))
                ),
                hidden("rev", &self.rev.to_string()),
                hidden("part", &format!("{}-{}", self.range.start, self.range.end)),
                match (sent, clash) {
                    (true, _) => "Send as another one",
                    (_, true) => "Replace theirs",
                    _ => "Save page",
                }
            );
            if clash {
                let _ = write!(
                    main,
                    "<p class=\"more\"><a href=\"/wiki/{id}\" data-drop>Keep what is stored</a></p>"
                );
            }
        }
        if why.is_none() {
            main.push_str(&turn(&path, number, of));
        }
        main.push_str("</article>");
        let status = self.back.map_or(200, |(_, why)| why.status);
        shell(status, "Edit page", Tab::Wiki, &main)
    }
}
async fn edit(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return missing();
    };
    signed(
        &app,
        request,
        &format!("/pages/{id}/edit"),
        async |caller, look| {
            let page = load(&app, &caller, id, None).await?;
            let parts = pieces(&page.markdown);
            let (_, range) = pick(&parts, &look.part);
            let sheet = Sheet {
                page: &page,
                rev: page.rev.get(),
                range: range.clone(),
                title: &page.title,
                text: &page.markdown[range],
                back: None,
                theirs: [None, None],
                lost: false,
            };
            Ok(sheet.show(&app, &caller))
        },
    )
    .await
}
/// The edit of a part ends like the part did, so the next one still starts on its own line.
fn closed(old: &str, mine: &str, last: bool) -> String {
    let mine = mine.trim_end_matches('\n');
    let tail = &old[old.trim_end_matches('\n').len()..];
    match (tail, last, mine.is_empty()) {
        (_, false, true) => String::new(),
        ("", false, _) if old.ends_with(' ') && !mine.ends_with(' ') => format!("{mine} "),
        _ => format!("{mine}{tail}"),
    }
}
/// Back to the page, at the place that was changed.
fn saved(id: Id, old: &str, new: &str) -> Response {
    let Some(at) = passage(old, new) else {
        return redirect(&format!("/wiki/{id}#saved"));
    };
    let parts = leaves(new);
    let part = parts.iter().position(|p| at < p.end);
    let part = part.unwrap_or(parts.len() - 1);
    let at = at.max(parts[part].start);
    redirect(&format!("/wiki/{id}?part={}&at={at}#saved", part + 1))
}
async fn save(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let Ok(id) = id.parse::<Id>() else {
        return missing();
    };
    let path = format!("/pages/{id}/edit");
    taken(&app, request, &path, &path, async |caller, entry| {
        let rev = entry.rev.parse().ok().and_then(|n| Rev::new(n).ok());
        let place = entry
            .part
            .split_once('-')
            .and_then(|(from, to)| Some(from.parse().ok()?..to.parse().ok()?));
        let (Some(rev), Some(place)) = (rev, place) else {
            return Err(ErrorCode::InvalidInput);
        };
        let title = tidy(&entry.title).replace('\n', " ");
        let title = title.trim();
        let mine = tidy(&entry.text);
        let key = entry.key(caller, &path);
        for _ in 0..3 {
            let now = load(&app, caller, id, None).await?;
            // A version from before the page was shared may be closed to this person.
            let base = if rev == now.rev {
                Some(now.clone())
            } else {
                match load(&app, caller, id, Some(rev)).await {
                    Ok(base) => Some(base),
                    Err(ErrorCode::NotFound) => None,
                    Err(code) => return Err(code),
                }
            };
            let base = base.filter(|b| b.markdown.get(place.clone()).is_some());
            // As it was sent, for the version it was opened on, so nothing moves.
            let again = |why| {
                let form = Sheet {
                    page: base.as_ref().unwrap_or(&now),
                    rev: rev.get(),
                    range: place.clone(),
                    title,
                    text: &mine,
                    back: Some((entry, why)),
                    theirs: [None, None],
                    lost: false,
                };
                form.show(&app, caller)
            };
            if let Some(why) = late(&app, caller, &path, entry) {
                return Ok(again(why));
            }
            if title.is_empty() {
                return Ok(again(Why::new(400, "Give the page a title.")));
            }
            if let Some(wrong) = too_long("title", title, 180) {
                return Ok(again(Why::new(400, wrong)));
            }
            let first = before(&app, caller, &key).await?;
            let lost = || {
                let why = "This page changed too much while you were writing, so nothing was saved. Copy your text, then open the page again.";
                let form = Sheet {
                    page: &now,
                    rev: now.rev.get(),
                    range: 0..0,
                    title,
                    text: &mine,
                    back: Some((entry, Why::new(409, why))),
                    theirs: [None, None],
                    lost: true,
                };
                form.show(&app, caller)
            };
            let Some(base) = &base else {
                return Ok(lost());
            };
            let old = &base.markdown[place.clone()];
            let whole = closed(old, &mine, place.end == base.markdown.len());
            // `here` is the place in the page as it is now, `text` what belongs there.
            let (here, text, clash) = if whole == old {
                let parts = pieces(&now.markdown);
                let here = parts[part_at(&now.markdown, place.start) - 1].clone();
                let text = now.markdown[here.clone()].to_owned();
                (here, text, false)
            } else {
                match merge(&base.markdown, &now.markdown, place.clone(), &whole) {
                    Merge::Clean(here) => (here, whole, false),
                    Merge::Clash(here) => (here, whole, true),
                    Merge::Lost => return Ok(lost()),
                }
            };
            // A new title of somebody else stays, unless this form changed it too.
            let (shown, stored) = (base.title.trim(), now.title.trim());
            let renamed = title != shown && title != stored;
            let both = renamed && stored != shown;
            let title = if renamed { title } else { &now.title };
            let markdown = [
                &now.markdown[..here.start],
                &text,
                &now.markdown[here.end..],
            ]
            .concat();
            if markdown == now.markdown && title == now.title {
                return Ok(saved(id, &base.markdown, &markdown));
            }
            let theirs = &now.markdown[here.clone()];
            // Now the difference is on the page, so the next answer is about what is stored now.
            let differs = |why, title_too: bool, text_too: bool| {
                let form = Sheet {
                    page: &now,
                    rev: now.rev.get(),
                    range: here.clone(),
                    title,
                    text: if text == theirs { &text } else { &mine },
                    back: Some((entry, why)),
                    theirs: [
                        title_too.then_some(now.title.as_str()),
                        text_too.then_some(theirs),
                    ],
                    lost: false,
                };
                form.show(&app, caller)
            };
            let sent = || Why::sent(format!("/wiki/{id}"), "Open the page");
            if first.is_some() {
                return Ok(differs(sent(), renamed, text != theirs));
            }
            if both || clash {
                let what = match (both, clash) {
                    (true, true) => "the title and this part of the page",
                    (true, false) => "the title",
                    _ => "this part of the page",
                };
                let message = format!(
                    "Somebody else changed {what} while you were writing. Nothing was saved. Compare both, then decide."
                );
                return Ok(differs(Why::new(409, message), both, clash));
            }
            let mut input = serde_json::json!({
                "id": id, "expected": now.rev, "slug": now.slug, "title": title,
                "markdown": markdown, "purpose": now.purpose, "scope": now.scope,
            });
            if let Some(project) = now.project {
                input["project"] = serde_json::json!(project);
            }
            let input: PageSaveInput =
                serde_json::from_value(input).map_err(|_| ErrorCode::InvalidInput)?;
            match send(&app, caller, Input::PageSave(Box::new(input)), key.clone()).await {
                Ok(_) => return Ok(saved(id, &now.markdown, &markdown)),
                Err(ErrorCode::IdempotencyConflict) => {
                    return Ok(differs(sent(), renamed, text != theirs));
                }
                Err(ErrorCode::StaleRevision) => {}
                Err(ErrorCode::NotFound) => return Err(ErrorCode::NotFound),
                Err(ErrorCode::TooLarge) => {
                    return Ok(again(Why::new(
                        413,
                        "The page is too long now. Move a part of it to a new page.",
                    )));
                }
                Err(code) => return Ok(again(Why::new(code.http_status(), LOST))),
            }
        }
        Err(ErrorCode::Unavailable)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_keeps_its_end() {
        assert_eq!(closed("a\n\n", "b", false), "b\n\n");
        assert_eq!(closed("a\n\n", "b\n\n\n", false), "b\n\n");
        assert_eq!(closed("a", "b\n", true), "b");
        assert_eq!(closed("words ", "more", false), "more ");
        assert_eq!(closed("a\n", "", false), "");
    }
    #[test]
    fn the_link_to_edit_opens_what_was_read() {
        let text = "# One\nSome text.\n\n".repeat(2_000);
        for (n, part) in pieces(&text).iter().enumerate() {
            assert_eq!(part_at(&text, part.start), n + 1);
        }
        assert_eq!(part_at("", 0), 1);
    }
}
