//! Editing a wiki page on a phone: one part of a long text at a time. What somebody else
//! wrote in the meantime stays, and so does what was typed here.
use super::{home::*, lists::*, long::*, write::*, *};
use zack_proto::{Page, PageSaveInput};

pub(super) fn routes() -> Router<Arc<App>> {
    // By id. A name may end in anything, also in `edit`.
    Router::new().route("/pages/{id}/edit", routing::get(edit).post(save))
}

/// The parts of a text as a field shows them.
fn pieces(text: &str) -> Vec<std::ops::Range<usize>> {
    parts(text, |piece| exact(piece).len())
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
    /// Which part of how many, for the links.
    number: usize,
    of: usize,
    /// The place in the text this form replaces.
    range: std::ops::Range<usize>,
    title: &'a str,
    text: &'a str,
    status: u16,
    message: Option<&'a str>,
    /// What is stored there now, when both sides changed it.
    theirs: Option<&'a str>,
    /// The place is gone, so this text can only be copied.
    lost: bool,
}
impl Sheet<'_> {
    fn show(self, app: &App, caller: &Caller) -> Response {
        let id = self.page.id;
        let path = format!("/pages/{id}/edit");
        let mut main = format!(
            "{}<div class=\"bar\"><p><a href=\"/wiki/{id}\">← Back to the page</a></p></div><article class=\"card\"><h1>Edit {}</h1>",
            note(self.message),
            fit(&self.page.title, 300)
        );
        let field = format!(
            "<textarea class=\"t long\" name=\"text\" rows=\"12\"{}>\n{}</textarea>",
            if self.lost { " readonly" } else { "" },
            exact(self.text)
        );
        if self.lost {
            let _ = write!(
                main,
                "<label class=\"f\">Your text{field}</label></article>"
            );
            return shell(self.status, "Edit page", Tab::Wiki, &main);
        }
        let _ = write!(
            main,
            "<form method=\"post\" action=\"{path}\" data-keep=\"part {0}\"><input type=\"hidden\" name=\"csrf\" value=\"{1}\"><input type=\"hidden\" name=\"rev\" value=\"{2}\"><input type=\"hidden\" name=\"part\" value=\"{3}-{4}\"><label class=\"f\">Title<input class=\"t\" type=\"text\" name=\"title\" value=\"{5}\" maxlength=\"180\" required></label><label class=\"f\">Text{6}</label><p class=\"fine\"># Heading, - list, **bold**, [[page-name]] links a page.</p><button class=\"p\">Save page</button></form>",
            self.number,
            csrf(app, &holder(caller), &path),
            self.page.rev.get(),
            self.range.start,
            self.range.end,
            exact(self.title),
            field
        );
        if let Some(theirs) = self.theirs {
            let _ = write!(
                main,
                "<h2>What is stored now</h2><pre class=\"wrap\">{}</pre>{}",
                fit(theirs, 4_000),
                if fits(theirs, 4_000) {
                    String::new()
                } else {
                    format!(
                        "<p class=\"fine\">This is only the beginning. <a href=\"/wiki/{id}\">Read all of it</a> before you replace it.</p>"
                    )
                }
            );
        }
        main.push_str(&turn(&path, self.number, self.of));
        main.push_str("</article>");
        shell(self.status, "Edit page", Tab::Wiki, &main)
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
            let (number, range) = pick(&parts, &look.part);
            let sheet = Sheet {
                page: &page,
                number,
                of: parts.len(),
                range: range.clone(),
                title: &page.title,
                text: &page.markdown[range],
                status: 200,
                message: None,
                theirs: None,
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
async fn save(State(app): AppRef, Path(id): Path<String>, request: Request) -> Response {
    let run = async {
        let id: Id = id.parse().map_err(|_| ErrorCode::NotFound)?;
        let path = format!("/pages/{id}/edit");
        let keep = |e: &Entry| e.text.clone();
        let (caller, entry) = match entry(&app, request, &path, keep).await? {
            Ok(sent) => sent,
            Err(reply) => return Ok(reply),
        };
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
        for _ in 0..3 {
            let now = load(&app, &caller, id, None).await?;
            // A version from before the page was shared may be closed to this person.
            let base = if rev == now.rev {
                Some(now.clone())
            } else {
                match load(&app, &caller, id, Some(rev)).await {
                    Ok(base) => Some(base),
                    Err(ErrorCode::NotFound) => None,
                    Err(code) => return Err(code),
                }
            };
            let base = base.filter(|b| b.markdown.get(place.clone()).is_some());
            let merged = match &base {
                Some(base) => {
                    let old = &base.markdown[place.clone()];
                    let last = place.end == base.markdown.len();
                    let whole = closed(old, &mine, last);
                    merge(&base.markdown, &now.markdown, place.clone(), &whole)
                }
                None => Merge::Lost,
            };
            let sheet = |range: std::ops::Range<usize>, status, message| {
                let parts = pieces(&now.markdown);
                Sheet {
                    page: &now,
                    number: parts.iter().position(|p| range.start < p.end).unwrap_or(0) + 1,
                    of: parts.len(),
                    range,
                    title,
                    text: &mine,
                    status,
                    message: Some(message),
                    theirs: None,
                    lost: false,
                }
            };
            // Without a valid token nothing is written, wherever the text would go.
            let valid = csrf_valid(&app, &holder(&caller), &path, &entry.csrf);
            let refused = if valid { 409 } else { 403 };
            let markdown = match merged {
                Merge::Clean(text) => text,
                Merge::Clash(here) => {
                    let mut sheet = sheet(
                        here.clone(),
                        refused,
                        "Somebody else changed the same lines while you were writing. Nothing was saved. Save again to replace theirs, which you see below.",
                    );
                    sheet.theirs = Some(&now.markdown[here]);
                    return Ok(sheet.show(&app, &caller));
                }
                Merge::Lost => {
                    let mut sheet = sheet(
                        0..0,
                        refused,
                        "This page changed too much while you were writing, so nothing was saved. Copy your text, then open the page again.",
                    );
                    sheet.lost = true;
                    return Ok(sheet.show(&app, &caller));
                }
            };
            // Errors show the form for the version it was opened on, so nothing moves.
            let again = |status, message| {
                let base = base.as_ref().unwrap_or(&now);
                let parts = pieces(&base.markdown);
                let form = Sheet {
                    page: base,
                    of: parts.len(),
                    number: part_at(&base.markdown, place.start),
                    ..sheet(place.clone(), status, message)
                };
                form.show(&app, &caller)
            };
            if !valid {
                return Ok(again(403, STALE_FORM));
            }
            if title.is_empty() || title.chars().count() > 180 {
                return Ok(again(
                    400,
                    "The page needs a title with at most 180 characters.",
                ));
            }
            // A new title of somebody else stays, unless this form changed it too.
            let kept = base.as_ref().is_some_and(|b| b.title.trim() == title);
            let title = if kept { &now.title } else { title };
            if markdown == now.markdown && title == now.title {
                return Ok(redirect(&format!("/wiki/{id}#saved")));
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
            let key = once(&entry.csrf, &format!("page {}", now.rev.get()));
            match send(&app, &caller, Input::PageSave(Box::new(input)), key).await {
                Ok(_) => return Ok(redirect(&format!("/wiki/{id}#saved"))),
                Err(ErrorCode::StaleRevision) => {}
                Err(ErrorCode::NotFound) => return Err(ErrorCode::NotFound),
                Err(ErrorCode::TooLarge) => {
                    return Ok(again(
                        413,
                        "The page is too long now. Move a part of it to a new page.",
                    ));
                }
                Err(code) => return Ok(again(code.http_status(), LOST)),
            }
        }
        Err(ErrorCode::Unavailable)
    };
    run.await.unwrap_or_else(unread)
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
