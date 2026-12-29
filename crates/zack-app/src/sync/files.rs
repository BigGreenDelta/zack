//! Pictures and files of issues, on their way beside the queue: a large one holds nothing up.
//!
//! None of it is kept on this disk. What a window shows is asked for again, with the rights of now.
use super::{Login, News};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::{mpsc, watch};
use zack_proto::Id;

/// The most that the server takes for one file.
pub const MOST: u64 = 25 * 1024 * 1024;
fn offline() -> &'static str {
    t!("linear-edit.there_is_no_connection_right_now")
}

#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct File {
    pub id: Id,
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// Who added it.
    pub by: Id,
}
impl File {
    pub fn is_picture(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

/// A picture that was read, and how large it is.
#[derive(Clone, Debug)]
pub struct Picture {
    pub pixels: rune::Pixels,
    pub size: [u32; 2],
}

/// Where the bytes of a new file are.
#[derive(Clone, Debug)]
pub enum Source {
    Disk(PathBuf),
    Bytes(Arc<[u8]>),
}

/// `issue` is the id on the server.
pub enum Ask {
    List {
        issue: String,
    },
    Add {
        issue: String,
        file: Id,
        name: String,
        from: Source,
    },
    Picture {
        file: Id,
    },
    Save {
        file: Id,
        to: PathBuf,
    },
    Remove {
        issue: String,
        file: Id,
    },
}
#[derive(Debug)]
pub enum Told {
    /// None if it could not be asked for.
    List(String, Option<Vec<File>>),
    Added(String, Id, Result<File, String>),
    /// None if it cannot be shown.
    Picture(Id, Option<Picture>),
    Saved(Result<PathBuf, String>),
    Removed(String, Id, Result<(), String>),
}

/// Reads a picture. A small file can stand for a huge one, so there is an end to what it may take.
pub fn read(bytes: impl Into<Arc<[u8]>>) -> Option<Picture> {
    let cache = rune::ImageCache::new(Arc::new(|| {}));
    let image = cache.load(bytes);
    let size = image.wait().ok()?;
    (size[0] > 0 && size[1] > 0).then(|| Picture {
        pixels: image.pixels().clone(),
        size,
    })
}
/// The bytes of a file that somebody dropped, if the server takes that many.
pub fn load(from: &Source) -> Result<Arc<[u8]>, String> {
    let bytes: Arc<[u8]> = match from {
        Source::Bytes(b) => b.clone(),
        Source::Disk(path) => {
            let about = std::fs::metadata(path).map_err(|e| e.to_string())?;
            if !about.is_file() {
                return Err(t!("linear-edit.a_folder_cannot_be_added_add").into());
            }
            if about.len() > MOST {
                return Err(t!("linear-edit.it_is_larger_than_25_mb").into());
            }
            std::fs::read(path).map_err(|e| e.to_string())?.into()
        }
    };
    match bytes.len() as u64 {
        0 => Err(t!("linear-edit.it_is_empty").into()),
        n if n > MOST => Err(t!("linear-edit.it_is_larger_than_25_mb").into()),
        _ => Ok(bytes),
    }
}
/// Work with the disk or with pixels, off the thread that serves the network.
async fn apart<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

impl Login {
    async fn send(
        &self,
        http: &reqwest::Client,
        method: Method,
        target: &str,
        body: Vec<u8>,
    ) -> Result<reqwest::Response, String> {
        let r = http.request(method.clone(), self.url(target)?);
        let r = self.sign(r, method.as_str(), target, &body);
        let r = r.timeout(std::time::Duration::from_secs(150)).body(body);
        let reply = r.send().await.map_err(|_| offline().to_string())?;
        if reply.status().is_success() {
            return Ok(reply);
        }
        let missing = reply.status() == reqwest::StatusCode::NOT_FOUND;
        // A server from before it knew files has no words of its own for this.
        let words = reply.json::<Value>().await.ok();
        let words = words.and_then(|v| Some(v["error"]["message"].as_str()?.to_owned()));
        Err(match words {
            Some(words) => zack_i18n::worded(&words).into_owned(),
            None if missing => t!("linear-edit.this_server_keeps_no_files_yet").into(),
            None => t!("linear-edit.the_server_did_not_take_it").into(),
        })
    }
}

async fn answer(login: Option<Login>, http: reqwest::Client, ask: Ask) -> Told {
    let offline = || offline().to_string();
    match ask {
        Ask::List { issue } => {
            let Some(login) = login else {
                return Told::List(issue, None);
            };
            let body = serde_json::json!({ "ref": format!("issue:{issue}"), "limit": 1 })
                .to_string()
                .into_bytes();
            let reply = login.post(&http, "issue.get", None, None, body).await;
            let files = reply.ok().map(|v| {
                let files = v["data"]["files"].as_array().cloned().unwrap_or_default();
                let read = |f: Value| serde_json::from_value(f).ok();
                files.into_iter().filter_map(read).collect()
            });
            Told::List(issue, files)
        }
        Ask::Add {
            issue,
            file,
            name,
            from,
        } => {
            let sent = async {
                let login = login.ok_or_else(offline)?;
                let bytes = apart(move || load(&from)).await.ok_or_else(offline)??;
                let mut place = login
                    .url("/")
                    .and_then(|u| reqwest::Url::parse(&u).map_err(|e| e.to_string()))?;
                place
                    .query_pairs_mut()
                    .append_pair("subject", "issue")
                    .append_pair("id", &issue)
                    .append_pair("name", &name);
                // The signature covers the address exactly as it is sent.
                let target = format!("/attachments/{file}?{}", place.query().unwrap_or_default());
                let reply = login.send(&http, Method::PUT, &target, bytes.to_vec());
                let reply = reply.await?.json::<File>().await;
                reply.map_err(|_| t!("linear-edit.the_server_answered_in_a_way").into())
            };
            let sent = sent.await;
            Told::Added(issue, file, sent)
        }
        Ask::Picture { file } => {
            let seen = async {
                let login = login?;
                let target = format!("/attachments/{file}");
                let reply = login.send(&http, Method::GET, &target, vec![]).await.ok()?;
                let bytes = reply.bytes().await.ok()?.to_vec();
                apart(move || read(bytes)).await?
            };
            Told::Picture(file, seen.await)
        }
        Ask::Save { file, to } => {
            let saved = async {
                let login = login.ok_or_else(offline)?;
                let target = format!("/attachments/{file}");
                let reply = login.send(&http, Method::GET, &target, vec![]).await?;
                let bytes = reply.bytes().await.map_err(|_| offline())?;
                let path = to.clone();
                let done = apart(move || std::fs::write(&path, &bytes)).await;
                done.ok_or_else(offline)?.map_err(|e| e.to_string())?;
                Ok(to)
            };
            Told::Saved(saved.await)
        }
        Ask::Remove { issue, file } => {
            let gone = async {
                let login = login.ok_or_else(offline)?;
                let target = format!("/attachments/{file}");
                login.send(&http, Method::DELETE, &target, vec![]).await?;
                Ok(())
            };
            let gone = gone.await;
            Told::Removed(issue, file, gone)
        }
    }
}

/// Each question on its own, so a film on its way keeps no small picture waiting.
pub(super) async fn serve<T: Fn(News) + Clone + Send + 'static>(
    logins: watch::Receiver<Option<Login>>,
    http: reqwest::Client,
    mut asks: mpsc::UnboundedReceiver<Ask>,
    tell: T,
) {
    while let Some(ask) = asks.recv().await {
        let login = logins.borrow().clone();
        let (logins, http, tell) = (logins.clone(), http.clone(), tell.clone());
        tokio::spawn(async move {
            let told = answer(login.clone(), http, ask).await;
            // Nothing of one login may show up below another.
            let same = match (&*logins.borrow(), &login) {
                (Some(now), Some(then)) => now.same_credentials(then),
                (now, None) => now.is_none(),
                (None, Some(_)) => false,
            };
            if same {
                tell(News::File(told));
            }
        });
    }
}
