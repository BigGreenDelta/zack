//! Files on their way to the server and back. They go beside the queue of writes, so a large one
//! holds nothing up. A file is not kept for later: without a connection the person hears it at once.
use super::*;
use std::path::PathBuf;
use zack_proto::original;

/// What the window asks for.
pub(super) enum Ask {
    Keep(Id, String, Vec<u8>),
    Fetch(Id),
    /// A file from version 1.
    Old(Id),
    /// Puts a file on a request: its own ID, that of the request, its name.
    Hang(Id, Id, String, Vec<u8>),
    /// Takes it off again.
    Drop(Id),
    /// A file of a request, into the folder for downloads.
    Load(Id),
    /// A picture of a request, for the card.
    See(Id),
}
/// How it ended. A sentence says why not.
pub enum Moved {
    Kept(Result<(), String>),
    /// Where it is on this computer now.
    Fetched(Result<PathBuf, String>),
    Hung(Result<(), String>),
    Seen(Result<Vec<u8>, String>),
}

const PATIENCE: std::time::Duration = std::time::Duration::from_secs(180);

impl Handle {
    /// Sends the original of a page that is about to be saved.
    pub fn keep_file(&self, page: Id, name: String, bytes: Vec<u8>) {
        let _ = self.originals.send(Ask::Keep(page, name, bytes));
    }
    /// Puts the original of a page into the folder for downloads.
    pub fn fetch_file(&self, page: Id) {
        let _ = self.originals.send(Ask::Fetch(page));
    }
    pub fn fetch_old(&self, id: Id) {
        let _ = self.originals.send(Ask::Old(id));
    }
    pub fn hang_file(&self, id: Id, request: Id, name: String, bytes: Vec<u8>) {
        let _ = self.originals.send(Ask::Hang(id, request, name, bytes));
    }
    pub fn drop_file(&self, id: Id) {
        let _ = self.originals.send(Ask::Drop(id));
    }
    pub fn load_file(&self, id: Id) {
        let _ = self.originals.send(Ask::Load(id));
    }
    pub fn see_file(&self, id: Id) {
        let _ = self.originals.send(Ask::See(id));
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
        let id = match &ask {
            Ask::Keep(id, ..) | Ask::Hang(id, ..) => *id,
            Ask::Fetch(id) | Ask::Old(id) | Ask::Drop(id) | Ask::Load(id) | Ask::See(id) => *id,
        };
        let moved = match (login, ask) {
            // It hangs on a question that is still open. Nobody waits for this.
            (None, Ask::Drop(_)) => continue,
            (None, Ask::Keep(..)) => Moved::Kept(Err(away())),
            (None, Ask::Hang(..)) => Moved::Hung(Err(away())),
            (None, Ask::See(_)) => Moved::Seen(Err(away())),
            (None, Ask::Fetch(_) | Ask::Old(_) | Ask::Load(_)) => Moved::Fetched(Err(away())),
            (Some(login), Ask::Keep(page, name, bytes)) => {
                let to = format!("{}?name={}", original::path(page), original::escaped(&name));
                Moved::Kept(keep(&login, &http, &to, bytes).await)
            }
            (Some(login), Ask::Hang(id, on, name, bytes)) => {
                let name = original::escaped(&name);
                let to = format!("{}?subject=request&id={on}&name={name}", attached(id));
                Moved::Hung(keep(&login, &http, &to, bytes).await)
            }
            (Some(login), Ask::Drop(id)) => {
                let to = attached(id);
                if let Ok(url) = login.url(&to) {
                    let r = login.sign(http.delete(url), "DELETE", &to, &[]);
                    if let Err(e) = answer(r).await {
                        tracing::info!("a file stays on its question: {e}");
                    }
                }
                continue;
            }
            (Some(login), Ask::See(id)) => {
                let got = bring(&login, &http, &attached(id)).await;
                Moved::Seen(got.map(|(_, bytes)| bytes))
            }
            (Some(login), Ask::Fetch(id)) => {
                Moved::Fetched(fetch(&login, &http, &original::path(id)).await)
            }
            (Some(login), Ask::Old(id)) => {
                Moved::Fetched(fetch_old(&login, &http, &original::old_path(id)).await)
            }
            (Some(login), Ask::Load(id)) => {
                Moved::Fetched(fetch(&login, &http, &attached(id)).await)
            }
        };
        tell(News::Moved(id, moved));
    }
}

fn away() -> String {
    t!("voice.no_connection").into()
}

async fn answer(r: reqwest::RequestBuilder) -> Result<reqwest::Response, String> {
    let r = r.timeout(PATIENCE).send().await;
    let r = r.map_err(|_| away())?;
    if r.status().is_success() {
        return Ok(r);
    }
    let status = r.status();
    let why = r.json::<Value>().await.unwrap_or_default();
    Err(match (status.as_u16(), why["error"]["message"].as_str()) {
        // A server from before files, or a page somebody took away.
        (404 | 405, _) => t!("voice.server_has_no_file").into(),
        (400 | 403 | 413, Some(why)) => zack_i18n::worded(why).into_owned(),
        (401, _) => t!("voice.sign_in_renewed").into(),
        _ => t!("voice.server_busy").into(),
    })
}
async fn keep(
    login: &Login,
    http: &reqwest::Client,
    target: &str,
    bytes: Vec<u8>,
) -> Result<(), String> {
    let r = login.sign(http.put(login.url(target)?), "PUT", target, &bytes);
    let r = r.header("Content-Type", "application/octet-stream");
    answer(r.body(bytes)).await.map(|_| ())
}
/// A file of a request on the server.
fn attached(id: Id) -> String {
    format!("/attachments/{id}")
}
/// Its name, as the server says it, and its bytes.
async fn bring(
    login: &Login,
    http: &reqwest::Client,
    target: &str,
) -> Result<(String, Vec<u8>), String> {
    let r = login.sign(http.get(login.url(target)?), "GET", target, &[]);
    let mut r = answer(r).await?;
    let named = r.headers().get("content-disposition");
    let named = named.and_then(|v| v.to_str().ok()?.split_once("filename*=UTF-8''"));
    let name = named.map(|n| plain(n.1)).unwrap_or_default();
    let mut bytes = vec![];
    while let Some(piece) = r.chunk().await.map_err(|_| away())? {
        bytes.extend_from_slice(&piece);
        if bytes.len() > original::MOST {
            return Err(t!("voice.file_too_large").into());
        }
    }
    Ok((name, bytes))
}
async fn fetch(login: &Login, http: &reqwest::Client, target: &str) -> Result<PathBuf, String> {
    let (name, bytes) = bring(login, http, target).await?;
    // The name comes from somewhere else. It must not lead out of the folder or start a program.
    let known = original::kind(&name).is_some() || crate::state::clips::known(&name);
    if !original::is_name(&name) || !known {
        return Err(t!("voice.server_has_no_file").into());
    }
    put(&downloads(), &name, &bytes).map_err(|e| t!("voice.not_saved", why = e))
}
/// Version 1 took every kind of file. One that this computer might run is only ever shown in its
/// folder, and a name that is none here becomes one.
async fn fetch_old(login: &Login, http: &reqwest::Client, target: &str) -> Result<PathBuf, String> {
    let (name, bytes) = bring(login, http, target).await?;
    let name = match crate::state::files::tidy(&name) {
        name if original::is_name(&name) => name,
        _ => t!("voice.file_without_name").into(),
    };
    put(&downloads(), &name, &bytes).map_err(|e| t!("voice.not_saved", why = e))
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
    let home = home.map(PathBuf::from);
    let folder = env("XDG_DOWNLOAD_DIR").map(PathBuf::from);
    let folder = folder.or_else(|| Some(home.as_ref()?.join("Downloads")));
    // Everybody can read the temporary folder, so the home folder comes first.
    let folder = folder.filter(|f| f.is_dir()).or(home);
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
        let dir = std::env::temp_dir().join(format!("zack-originals-{}", uuid::Uuid::new_v4()));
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
