//! Google Drive, read only: everything here is a GET. A company's folder is looked at live, so what
//! left it a moment ago is not read any more, and nothing of it is kept.
//!
//! Follows `connectors/google/src/drive.rs` of getomnico/omni (Apache-2.0), changed: no index, no
//! permissions, no shortcuts.
use super::{Item, Trouble, text};
use crate::{
    App,
    google::{self, Purpose},
};
use reqwest::Url;
use serde_json::Value;
use std::{collections::HashMap, sync::Arc, time::Duration};
use zack_proto::{Id, Time};
use zeroize::Zeroizing;

const API: &str = "https://www.googleapis.com/drive/v3";
const FIELDS: &str =
    "id,name,mimeType,parents,modifiedTime,size,webViewLink,trashed,owners(emailAddress),ownedByMe";
pub(super) const FOLDER: &str = "application/vnd.google-apps.folder";
/// It lies here and points somewhere else, so it is never followed and never shown.
const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
const LONGEST: Duration = Duration::from_secs(20);
/// How deep a folder is followed, and how many of them below one another are searched.
const DEEP: usize = 20;
const FOLDERS: usize = 400;

/// The Drive of one person.
pub(super) struct Drive<'a> {
    pub app: &'a Arc<App>,
    pub workspace: Id,
    pub person: Id,
}
impl Drive<'_> {
    async fn get(&self, path: &str, fields: &[(&str, &str)]) -> Result<reqwest::Response, Trouble> {
        let url =
            Url::parse_with_params(&format!("{API}{path}"), fields).map_err(|_| Trouble::Gone)?;
        let mut rejected: Option<Zeroizing<String>> = None;
        let mut waited = false;
        loop {
            let token = google::token(
                self.app,
                self.workspace,
                self.person,
                Purpose::Files,
                rejected.as_ref(),
            )
            .await?;
            let sent = self
                .app
                .hub
                .http
                .get(url.clone())
                .bearer_auth(token.as_str());
            let answer = sent
                .timeout(LONGEST)
                .send()
                .await
                .map_err(|_| Trouble::Away)?;
            match answer.status().as_u16() {
                200 => return Ok(answer),
                401 if rejected.is_none() => rejected = Some(token),
                401 => return Err(Trouble::SignIn),
                404 => return Err(Trouble::Gone),
                // Google counts requests for each person and says this for a second or two.
                403 | 429 | 500..=599 if !waited => {
                    waited = true;
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
                403 => return Err(Trouble::Refused),
                _ => return Err(Trouble::Away),
            }
        }
    }
    async fn json(&self, path: &str, fields: &[(&str, &str)]) -> Result<Value, Trouble> {
        let answer = self.get(path, fields).await?;
        let body = super::limited(answer, 8 * 1024 * 1024).await?;
        serde_json::from_slice(&body).map_err(|_| Trouble::Away)
    }
    pub async fn item(&self, id: &str) -> Result<Item, Trouble> {
        if !plain(id) {
            return Err(Trouble::Gone);
        }
        let fields = [("fields", FIELDS), ("supportsAllDrives", "true")];
        let found = self.json(&format!("/files/{id}"), &fields).await?;
        item(&found).ok_or(Trouble::Gone)
    }
    /// Everything that fits, up to `most`. The second one is whether there is more.
    async fn all(&self, q: &str, sorted: bool, most: usize) -> Result<(Vec<Item>, bool), Trouble> {
        let every = format!("nextPageToken,incompleteSearch,files({FIELDS})");
        let q = format!("{q} and trashed=false and mimeType!='{SHORTCUT}'");
        let size = most.clamp(1, 1000).to_string();
        let mut found = vec![];
        let mut page = String::new();
        loop {
            let mut fields = vec![
                ("q", q.as_str()),
                ("fields", &every),
                ("pageSize", &size),
                ("corpora", "allDrives"),
                ("supportsAllDrives", "true"),
                ("includeItemsFromAllDrives", "true"),
            ];
            // Google refuses an order together with a search in the text.
            if sorted {
                fields.push(("orderBy", "folder,name_natural"));
            }
            if !page.is_empty() {
                fields.push(("pageToken", &page));
            }
            let answer = self.json("/files", &fields).await?;
            let files = answer["files"].as_array().into_iter().flatten();
            found.extend(files.filter_map(item));
            let next = answer["nextPageToken"].as_str().unwrap_or_default();
            if next.is_empty() || found.len() >= most {
                let more = !next.is_empty()
                    || found.len() > most
                    || answer["incompleteSearch"] == Value::Bool(true);
                found.truncate(most);
                return Ok((found, more));
            }
            page = next.to_owned();
        }
    }
    pub async fn list(&self, folder: &str, most: usize) -> Result<(Vec<Item>, bool), Trouble> {
        if !plain(folder) {
            return Err(Trouble::Gone);
        }
        self.all(&format!("'{folder}' in parents"), true, most)
            .await
    }
    /// What changed in a folder since then.
    pub async fn recent(&self, folder: &str, since: Time) -> Result<Vec<Item>, Trouble> {
        if !plain(folder) {
            return Err(Trouble::Gone);
        }
        let since = since.format("%Y-%m-%dT%H:%M:%SZ");
        let q = format!("'{folder}' in parents and modifiedTime>'{since}'");
        Ok(self.all(&q, true, 200).await?.0)
    }
    /// The folders that a person can choose from: their own, those shared with them, shared drives.
    pub async fn top(&self) -> Result<Vec<Item>, Trouble> {
        let mine = format!("mimeType='{FOLDER}' and ('root' in parents or sharedWithMe)");
        let drives = self.json("/drives", &[("pageSize", "50")]);
        let (mine, drives) = tokio::join!(self.all(&mine, true, 200), drives);
        let mut all = mine?.0;
        let drives = drives.unwrap_or_default();
        for drive in drives["drives"].as_array().into_iter().flatten() {
            if let (Some(id), Some(name)) = (drive["id"].as_str(), drive["name"].as_str()) {
                all.push(Item {
                    id: id.into(),
                    name: name.into(),
                    mime: FOLDER.into(),
                    ..Item::default()
                });
            }
        }
        Ok(all)
    }
    /// The file and every folder above it, up to `root` and without it. Asked for step by step at
    /// Google right now: whoever moves a file out of the folder takes it back.
    pub async fn way(&self, root: &str, item: &Item) -> Result<Vec<String>, Trouble> {
        let mut way = vec![item.id.clone()];
        let mut above = item.parent.clone();
        while let Some(id) = above {
            if id == root {
                return Ok(way);
            }
            if way.len() > DEEP || way.contains(&id) {
                break;
            }
            let folder = self.item(&id).await?;
            way.push(id);
            above = folder.parent;
        }
        Err(Trouble::Gone)
    }
    /// The folders below `root`, each with the one above it. The second one is whether that is all.
    async fn tree(&self, root: &str) -> Result<(HashMap<String, String>, bool), Trouble> {
        let mut above = HashMap::new();
        let mut layer = vec![root.to_owned()];
        for _ in 0..DEEP {
            let mut next = vec![];
            for some in layer.chunks(40) {
                let q = format!("mimeType='{FOLDER}' and ({})", within(some));
                let (found, more) = self.all(&q, false, FOLDERS).await?;
                for folder in found {
                    let Some(parent) = folder.parent else {
                        continue;
                    };
                    if folder.id != root && !above.contains_key(&folder.id) {
                        above.insert(folder.id.clone(), parent);
                        next.push(folder.id);
                    }
                }
                if more || above.len() >= FOLDERS {
                    return Ok((above, false));
                }
            }
            if next.is_empty() {
                return Ok((above, true));
            }
            layer = next;
        }
        Ok((above, false))
    }
    /// Files in these folders or below them whose name or text has the words. `all` wants every word.
    pub async fn find(
        &self,
        roots: &[String],
        words: &[String],
        all: bool,
        most: usize,
    ) -> Result<(Vec<Item>, bool), Trouble> {
        if words.is_empty() || !roots.iter().all(|id| plain(id)) {
            return Ok((vec![], false));
        }
        let mut folders = vec![];
        let mut whole = true;
        for root in roots {
            let (below, complete) = self.tree(root).await?;
            whole &= complete;
            folders.push(root.clone());
            folders.extend(below.into_keys());
        }
        folders.sort();
        folders.dedup();
        let has: Vec<_> = words
            .iter()
            .map(|word| format!("fullText contains '{}'", quoted(word)))
            .collect();
        let has = has.join(if all { " and " } else { " or " });
        let mut found: Vec<Item> = vec![];
        let mut more = !whole;
        for some in folders.chunks(40) {
            let q = format!("({has}) and ({})", within(some));
            let (some, rest) = self.all(&q, false, most).await?;
            more |= rest;
            for one in some {
                if found.iter().all(|other| other.id != one.id) {
                    found.push(one);
                }
            }
            if found.len() >= most {
                more |= found.len() > most;
                break;
            }
        }
        found.truncate(most);
        Ok((found, more))
    }
    /// What is in it, as something that [`text`] can read.
    pub async fn bytes(&self, item: &Item) -> Result<(Vec<u8>, String), Trouble> {
        let path = format!("/files/{}", item.id);
        let answer = match text::export(&item.mime) {
            Some(to) => {
                let path = format!("{path}/export");
                let answer = self.get(&path, &[("mimeType", to)]).await?;
                (answer, to.to_owned())
            }
            None if item.mime.starts_with("application/vnd.google-apps.") => {
                return Err(Trouble::Unreadable);
            }
            None => {
                let fields = [("alt", "media"), ("supportsAllDrives", "true")];
                (self.get(&path, &fields).await?, item.mime.clone())
            }
        };
        Ok((super::limited(answer.0, text::LARGEST).await?, answer.1))
    }
}
/// The ids of Google. What is not one never gets into an address or a question.
pub(super) fn plain(id: &str) -> bool {
    (5..=200).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
        || id == "root"
}
fn quoted(word: &str) -> String {
    word.replace('\\', "\\\\").replace('\'', "\\'")
}
fn within(folders: &[String]) -> String {
    let all: Vec<_> = folders
        .iter()
        .map(|id| format!("'{id}' in parents"))
        .collect();
    all.join(" or ")
}
fn item(file: &Value) -> Option<Item> {
    let field = |name: &str| file[name].as_str().map(str::to_owned);
    let mime = field("mimeType")?;
    if mime == SHORTCUT || file["trashed"] == Value::Bool(true) {
        return None;
    }
    let owner = file["owners"][0]["emailAddress"].as_str();
    Some(Item {
        id: field("id")?,
        name: field("name")?,
        mime,
        parent: file["parents"][0].as_str().map(str::to_owned),
        changed: field("modifiedTime").and_then(|at| at.parse::<Time>().ok()),
        link: field("webViewLink").filter(|link| link.starts_with("https://")),
        // Whoever shared it with the owner of the folder may not want it to go further.
        owner: owner
            .filter(|_| file["ownedByMe"] == Value::Bool(false))
            .map(str::to_owned),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_word_stays_a_word_in_a_question() {
        assert_eq!(quoted(r"it's \ here"), r"it\'s \\ here");
        assert_eq!(
            within(&["a".into(), "b".into()]),
            "'a' in parents or 'b' in parents"
        );
        assert!(plain("1oow464Z4Et95RAwtRZn6dLOFb_YYpLwL") && plain("root"));
        for id in ["", "a'b in parents", "../about", "a/b/c/d", "id?alt=media"] {
            assert!(!plain(id), "{id}");
        }
    }
    #[test]
    fn a_shortcut_and_a_file_in_the_bin_are_not_there() {
        let file = |mime: &str, trashed: bool| {
            item(
                &json!({ "id": "f-1", "name": "A", "mimeType": mime, "trashed": trashed,
                "owners": [{ "emailAddress": "x@example.com" }], "ownedByMe": false }),
            )
        };
        assert!(file(SHORTCUT, false).is_none());
        assert!(file("text/plain", true).is_none());
        let there = file("text/plain", false).unwrap();
        assert_eq!(there.owner.as_deref(), Some("x@example.com"));
    }
}
