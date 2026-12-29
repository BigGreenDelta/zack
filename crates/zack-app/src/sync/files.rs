//! Files on their way to the server and back. They go beside the queue of writes, so a large one
//! holds nothing up. A file is not kept for later: without a connection the person hears it at once.
use super::*;
use std::path::PathBuf;
use zack_proto::original;

/// What the window asks for.
pub(super) enum Ask {
    Keep(Id, String, Vec<u8>),
    Fetch(Id),
}
/// How it ended. A sentence says why not.
pub enum Moved {
    Kept(Result<(), String>),
    /// Where it is on this computer now.
    Fetched(Result<PathBuf, String>),
}

const PATIENCE: std::time::Duration = std::time::Duration::from_secs(180);

impl Handle {
    /// Sends the original of a page that is about to be saved.
    pub fn keep_file(&self, page: Id, name: String, bytes: Vec<u8>) {
        let _ = self.files.send(Ask::Keep(page, name, bytes));
    }
    /// Puts the original of a page into the folder for downloads.
    pub fn fetch_file(&self, page: Id) {
        let _ = self.files.send(Ask::Fetch(page));
    }
}

pub(super) async fn run(
    logins: watch::Receiver<Option<Login>>,
    http: reqwest::Client,
    mut asks: chan::UnboundedReceiver<Ask>,
    tell: impl Fn(News),
) {
    while let Some(ask) = asks.recv().await {
        let login = logins.borrow().clone();
        let page = match &ask {
            Ask::Keep(page, ..) | Ask::Fetch(page) => *page,
        };
        let moved = match (login, ask) {
            (None, Ask::Keep(..)) => Moved::Kept(Err(AWAY.into())),
            (None, Ask::Fetch(_)) => Moved::Fetched(Err(AWAY.into())),
            (Some(login), Ask::Keep(page, name, bytes)) => {
                Moved::Kept(keep(&login, &http, page, &name, bytes).await)
            }
            (Some(login), Ask::Fetch(page)) => Moved::Fetched(fetch(&login, &http, page).await),
        };
        tell(News::File(page, moved));
    }
}

const AWAY: &str = "No connection. Try again when you are online.";

async fn answer(r: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    let r = r.timeout(PATIENCE).send().await;
    let r = r.map_err(|_| AWAY.to_owned())?;
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status();
    let why = r.json::<Value>().await.unwrap_or_default();
    Err(match (status.as_u16(), why["error"]["message"].as_str()) {
        // A server from before files, or a page somebody took away.
        (404 | 405, _) => "The server does not have this file.".into(),
        (400 | 403 | 413, Some(why)) => why.to_owned(),
        (401, _) => "Your sign-in is being renewed. Try again.".into(),
        _ => "The server could not take it now. Try again.".into(),
    })
}
async fn keep(
    login: &Login,
    http: &reqwest::Client,
    page: Id,
    name: &str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let target = format!("{}?name={}", original::path(page), original::escaped(name));
    let r = login.sign(http.put(login.url(&target)?), "PUT", &target, &bytes);
    let r = r.header("Content-Type", "application/octet-stream");
    answer(r.body(bytes)).await.map(|_| ())
}
async fn fetch(login: &Login, http: &reqwest::Client, page: Id) -> Result<PathBuf, String> {
    let target = original::path(page);
    let r = login.sign(http.get(login.url(&target)?), "GET", &target, &[]);
    let mut r = answer(r).await?;
    let named = r.headers().get("content-disposition");
    let named = named.and_then(|v| v.to_str().ok()?.split_once("filename*=UTF-8''"));
    let name = named.map(|n| plain(n.1)).unwrap_or_default();
    // The name comes from somewhere else. It must not lead out of the folder or start a program.
    if !original::is_name(&name) || original::kind(&name).is_none() {
        return Err("The server does not have this file.".into());
    }
    let mut bytes = vec![];
    while let Some(piece) = r.chunk().await.map_err(|_| AWAY.to_owned())? {
        bytes.extend_from_slice(&piece);
        if bytes.len() > original::MOST {
            return Err("This file is too large.".into());
        }
    }
    put(&downloads(), &name, &bytes).map_err(|e| format!("Not saved: {e}"))
}
/// "%C3%BC" as "ü".
fn plain(text: &str) -> String {
    let mut out = vec![];
    let mut rest = text.as_bytes();
    while let [first, more @ ..] = rest {
        let hex = more.get(..2).filter(|_| *first == b'%');
        let byte = hex.and_then(|h| u8::from_str_radix(std::str::from_utf8(h).ok()?, 16).ok());
        out.push(byte.unwrap_or(*first));
        rest = if byte.is_some() { &more[2..] } else { more };
    }
    String::from_utf8_lossy(&out).into_owned()
}
fn downloads() -> PathBuf {
    let env = |k: &str| std::env::var_os(k).filter(|v| !v.is_empty());
    let home = env(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let folder = env("XDG_DOWNLOAD_DIR").map(PathBuf::from);
    let folder = folder.or_else(|| Some(PathBuf::from(home?).join("Downloads")));
    let folder = folder.filter(|f| f.is_dir());
    folder.unwrap_or_else(std::env::temp_dir)
}
/// Never over a file that is there. The same file again stays one.
fn put(folder: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let (stem, end) = name.rsplit_once('.').unwrap_or((name, ""));
    for n in 1..1000 {
        let path = folder.join(match n {
            1 => name.to_owned(),
            n => format!("{stem} ({n}).{end}"),
        });
        let mut new = std::fs::OpenOptions::new();
        match new.write(true).create_new(true).open(&path) {
            Ok(mut file) => return file.write_all(bytes).map(|()| path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let size = std::fs::metadata(&path).is_ok_and(|m| m.len() == bytes.len() as u64);
                if size && std::fs::read(&path).is_ok_and(|b| b == bytes) {
                    return Ok(path);
                }
            }
            Err(e) => return Err(e),
        }
    }
    Err(std::io::ErrorKind::AlreadyExists.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_download_never_replaces_a_file() {
        let dir = std::env::temp_dir().join(format!("zack-files-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir(&dir).unwrap();
        let named = |bytes: &[u8]| {
            let path = put(&dir, "Plan.pdf", bytes).unwrap();
            path.file_name().unwrap().to_string_lossy().into_owned()
        };
        assert_eq!(named(b"one"), "Plan.pdf");
        assert_eq!(named(b"two"), "Plan (2).pdf");
        assert_eq!(named(b"one"), "Plan.pdf");
        assert_eq!(std::fs::read(dir.join("Plan.pdf")).unwrap(), b"one");
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_name_from_the_server_is_read_back() {
        for name in ["Prüfung 100%.pdf", "a.b.md", "%.txt"] {
            assert_eq!(plain(&original::escaped(name)), name);
        }
    }
}
