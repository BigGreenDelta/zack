//! A Drive folder that its owner shared with everybody who has the link. It needs no app at Google and
//! no sign-in: Google shows such a folder as a plain page. The way of wkentaro/gdown (MIT).
use super::{Item, Trouble, drive::FOLDER, text};
use crate::App;
use reqwest::{Url, header::LOCATION};
use std::time::Duration;

const LONGEST: Duration = Duration::from_secs(20);
/// Folders that one question opens, and how deep.
const FOLDERS: usize = 60;
const DEEP: usize = 6;

/// The id in the link of a folder.
pub(crate) fn folder(link: &str) -> Option<String> {
    let url = Url::parse(link.trim()).ok()?;
    if url.host_str()? != "drive.google.com" {
        return None;
    }
    let parts: Vec<_> = url.path_segments()?.collect();
    let at = parts.iter().position(|part| *part == "folders")?;
    let id = (*parts.get(at + 1)?).to_owned();
    (super::drive::plain(&id) && id != "root").then_some(id)
}

/// One GET. Google sends some downloads on to another address of its own, and nowhere else.
async fn get(app: &App, address: &str) -> Result<reqwest::Response, Trouble> {
    let mut url = Url::parse(address).map_err(|_| Trouble::Gone)?;
    for _ in 0..4 {
        let sent = app.hub.http.get(url.clone()).timeout(LONGEST).send();
        let answer = sent.await.map_err(|_| Trouble::Away)?;
        match answer.status().as_u16() {
            200 => return Ok(answer),
            301 | 302 | 303 | 307 | 308 => {
                let to = answer
                    .headers()
                    .get(LOCATION)
                    .and_then(|to| to.to_str().ok());
                let to = to.and_then(|to| url.join(to).ok()).ok_or(Trouble::Away)?;
                let host = to.host_str().unwrap_or_default();
                // The page for signing in: it is not shared with everybody any more.
                if !host.ends_with(".googleusercontent.com") {
                    return Err(Trouble::Gone);
                }
                url = to;
            }
            401 | 403 | 404 | 410 => return Err(Trouble::Gone),
            _ => return Err(Trouble::Away),
        }
    }
    Err(Trouble::Away)
}
/// What lies in the folder, and its own name.
pub(crate) async fn list(app: &App, id: &str) -> Result<(String, Vec<Item>), Trouble> {
    if !super::drive::plain(id) {
        return Err(Trouble::Gone);
    }
    let address = format!("https://drive.google.com/embeddedfolderview?id={id}");
    let page = super::limited(get(app, &address).await?, 4 * 1024 * 1024).await?;
    read(&String::from_utf8_lossy(&page), id).ok_or(Trouble::Away)
}
/// The page has one block for each entry: its id, its link, the kind in words, and the title.
fn read(page: &str, folder: &str) -> Option<(String, Vec<Item>)> {
    let between = |text: &str, from: &str, to: &str| {
        let start = text.find(from)? + from.len();
        let end = text[start..].find(to)?;
        Some(unescaped(&text[start..start + end]))
    };
    let title = between(page, "<title>", "</title>")?;
    let mut items = vec![];
    for block in page.split("<div class=\"flip-entry\" id=\"entry-").skip(1) {
        let id = block.split('"').next()?.to_owned();
        let link = between(block, "href=\"", "\"")?;
        let name = between(block, "flip-entry-title\">", "</div>")?;
        let parts: Vec<_> = link.split('/').collect();
        let mime = match (parts.get(3), parts.get(4)) {
            (Some(&"drive"), Some(&"folders")) => FOLDER.to_owned(),
            (Some(&"document"), _) => "application/vnd.google-apps.document".into(),
            (Some(&"spreadsheets"), _) => "application/vnd.google-apps.spreadsheet".into(),
            (Some(&"presentation"), _) => "application/vnd.google-apps.presentation".into(),
            (Some(&"file"), _) => text::mime(&name).to_owned(),
            _ => "application/octet-stream".into(),
        };
        // A shortcut has the id of what it points to in its link, and may lead out of the folder.
        if !super::drive::plain(&id) || !link.contains(&id) {
            continue;
        }
        items.push(Item {
            id,
            name,
            mime,
            parent: Some(folder.to_owned()),
            changed: None,
            link: link.starts_with("https://").then_some(link),
            owner: None,
        });
    }
    Some((title, items))
}
fn unescaped(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
/// Everything below the folder. The second one is whether there is more.
pub(super) async fn below(app: &App, root: &str) -> Result<(Vec<Item>, bool), Trouble> {
    let mut all: Vec<Item> = vec![];
    let mut layer = vec![root.to_owned()];
    let mut asked = 0;
    for _ in 0..DEEP {
        let mut next = vec![];
        for id in &layer {
            if asked == FOLDERS {
                return Ok((all, true));
            }
            asked += 1;
            for item in list(app, id).await?.1 {
                if item.id == root || all.iter().any(|other| other.id == item.id) {
                    continue;
                }
                if item.folder() {
                    next.push(item.id.clone());
                }
                all.push(item);
            }
        }
        if next.is_empty() {
            return Ok((all, false));
        }
        layer = next;
    }
    Ok((all, true))
}
pub(super) async fn bytes(app: &App, item: &Item) -> Result<(Vec<u8>, String), Trouble> {
    let id = &item.id;
    let (address, mime) = match item.mime.as_str() {
        "application/vnd.google-apps.document" => (
            format!("https://docs.google.com/document/d/{id}/export?format=md"),
            "text/markdown",
        ),
        "application/vnd.google-apps.spreadsheet" => (
            format!("https://docs.google.com/spreadsheets/d/{id}/export?format=xlsx"),
            text::XLSX,
        ),
        "application/vnd.google-apps.presentation" => (
            format!("https://docs.google.com/presentation/d/{id}/export/txt"),
            "text/plain",
        ),
        mime => (
            format!(
                "https://drive.usercontent.google.com/download?id={id}&export=download&confirm=t"
            ),
            mime,
        ),
    };
    let answer = get(app, &address).await?;
    Ok((
        super::limited(answer, text::LARGEST).await?,
        mime.to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_to_one_folder_of_google() {
        let id = "15uNXeRBIhVvZJIhL4yTw4IsStMhUaaxl";
        for link in [
            format!("https://drive.google.com/drive/folders/{id}"),
            format!(" https://drive.google.com/drive/u/0/folders/{id}?usp=sharing "),
        ] {
            assert_eq!(folder(&link).as_deref(), Some(id), "{link}");
        }
        for link in [
            format!("https://drive.google.com.example.com/drive/folders/{id}"),
            format!("https://example.com/drive/folders/{id}"),
            "https://drive.google.com/drive/folders/root".into(),
            "https://drive.google.com/drive/folders/a'b".into(),
            "https://drive.google.com/drive/my-drive".into(),
            id.into(),
        ] {
            assert_eq!(folder(&link), None, "{link}");
        }
    }
    /// As Google sent it on 2026-12-29, shortened.
    #[test]
    fn the_page_of_a_folder_is_read() {
        let entry = |id: &str, link: &str, title: &str| {
            format!(
                "<div class=\"flip-entry\" id=\"entry-{id}\" tabindex=\"0\" role=\"link\"><div class=\"flip-entry-info\"><a href=\"{link}\" target=\"_blank\"><div class=\"flip-entry-title\">{title}</div></a></div></div>"
            )
        };
        let page = format!(
            "<!DOCTYPE html><html><head><title>Offers &amp; more</title></head><body>{}{}{}{}</body></html>",
            entry(
                "folder-1",
                "https://drive.google.com/drive/folders/folder-1",
                "Old"
            ),
            entry(
                "file-1",
                "https://drive.google.com/file/d/file-1/view?usp=drive_web",
                "a &lt;b&gt;.pdf"
            ),
            entry(
                "docum-1",
                "https://docs.google.com/document/d/docum-1/edit?usp=drive_web",
                "Plan"
            ),
            entry(
                "short-1",
                "https://drive.google.com/file/d/elsewhere/view",
                "Leads out"
            ),
        );
        let (title, items) = read(&page, "root-id").unwrap();
        assert_eq!(title, "Offers & more");
        let seen: Vec<_> = items.iter().map(|i| (&*i.id, &*i.name, &*i.mime)).collect();
        assert_eq!(
            seen,
            [
                ("folder-1", "Old", FOLDER),
                ("file-1", "a <b>.pdf", "application/pdf"),
                ("docum-1", "Plan", "application/vnd.google-apps.document"),
            ]
        );
        assert!(items.iter().all(|i| i.parent.as_deref() == Some("root-id")));
        assert!(read("<html>Sign in</html>", "x").is_none());
    }
}
