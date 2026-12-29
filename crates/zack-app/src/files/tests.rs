use super::*;
use crate::sync::{Login, http_client};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::watch;

async fn server(
    op: &'static str,
    replies: Vec<(u16, Value)>,
) -> (
    Connection,
    watch::Sender<Option<Login>>,
    tokio::task::JoinHandle<Vec<Value>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let login = Login {
        origin: origin.clone(),
        token: "example".into(),
        profile: None,
        key: Some(ed25519_dalek::SigningKey::from_bytes(&[7; 32])),
    };
    let (send, logins) = watch::channel(Some(login));
    let connection = Connection::for_test(logins, http_client(&origin).unwrap());
    let received = tokio::spawn(async move {
        let mut requests = vec![];
        for (status, data) in replies {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut reader = BufReader::new(&mut socket);
            let mut headers = String::new();
            while !headers.ends_with("\r\n\r\n") {
                assert_ne!(reader.read_line(&mut headers).await.unwrap(), 0);
            }
            assert!(headers.starts_with(&format!("POST /api/v1/op/{op} ")));
            let headers = headers.to_ascii_lowercase();
            assert!(headers.contains("authorization: bearer example"));
            assert!(headers.contains("x-zack-proof:"));
            let len = headers
                .lines()
                .find_map(|l| l.strip_prefix("content-length: "))
                .unwrap()
                .parse()
                .unwrap();
            let mut body = vec![0; len];
            reader.read_exact(&mut body).await.unwrap();
            requests.push(serde_json::from_slice(&body).unwrap());
            if status == 0 {
                std::future::pending::<()>().await;
            }
            let text = json!({"data":data}).to_string();
            let response = format!(
                "HTTP/1.1 {status} Reply\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            socket.write_all(response.as_bytes()).await.unwrap();
        }
        requests
    });
    (connection, send, received)
}

fn png() -> Vec<u8> {
    rune::encode_png_rgba8(2, 1, &[255; 8]).unwrap()
}

fn part(bytes: &[u8], limit: usize) -> Value {
    let n = bytes.len().min(limit);
    json!(zack_proto::FileGetOutput {
        name: "map.png".into(),
        size: bytes.len() as u32,
        mime: "image/png".into(),
        data: STANDARD.encode(&bytes[..n]),
        next: (n < bytes.len()).then_some(n as u32)
    })
}

#[tokio::test]
async fn each_read_checks_the_parent_even_on_disk_and_a_refusal_drops_the_picture() {
    let bytes = png();
    let (connection, _login, requests) = server(
        "file.get",
        vec![
            (200, part(&bytes, 1)),
            (200, part(&bytes, bytes.len())),
            (403, Value::Null),
        ],
    )
    .await;
    let id = Id::new_v4();
    let Some(Loaded::New(preview, _)) = connection
        .start(move |s| read::load(s, id, None, None))
        .unwrap()
        .await
        .unwrap()
    else {
        panic!("missing preview")
    };
    assert_eq!(preview.picture.as_ref().unwrap().pixels.size(), (2, 1));
    let dir = std::env::temp_dir().join(id.to_string());
    std::fs::create_dir(&dir).unwrap();
    let cached = read::Cached::store(&dir, &bytes).unwrap();
    let mut files = Files::default();
    files.complete(id, Some(Loaded::New(preview, Some(cached))));
    files.large = Some(id);
    let cached = files.cache.remove(&id);
    let result = connection
        .start(move |s| read::load(s, id, cached, None))
        .unwrap()
        .await
        .unwrap();
    files.complete(id, result);
    assert!(files.previews.is_empty() && files.cache.is_empty() && files.large.is_none());
    std::fs::remove_dir(dir).unwrap();
    let requests = requests.await.unwrap();
    assert_eq!(requests.len(), 3);
    assert!(requests.iter().all(|r| r["id"] == id.to_string()));
}

#[tokio::test]
async fn losing_the_login_cancels_work_and_prevents_another_request() {
    let (connection, login, _) = server("file.get", vec![]).await;
    let rx = connection.start(|_| std::future::pending::<()>()).unwrap();
    login.send_replace(None);
    assert!(rx.await.is_err());
    assert!(connection.start(|_| async {}).is_none());
}

#[tokio::test]
async fn saving_rechecks_access_and_never_overwrites() {
    let bytes = png();
    let (connection, _login, requests) = server(
        "file.get",
        vec![
            (403, Value::Null),
            (200, part(&bytes, bytes.len())),
            (200, part(&bytes, bytes.len())),
        ],
    )
    .await;
    let id = Id::new_v4();
    let path = std::env::temp_dir().join(id.to_string());
    let save = || {
        let path = path.clone();
        connection.start(move |s| read::save(s, id, path)).unwrap()
    };
    assert!(save().await.unwrap().is_err());
    assert!(!path.exists());
    save().await.unwrap().unwrap();
    assert!(save().await.unwrap().is_err());
    assert_eq!(std::fs::read(&path).unwrap(), bytes);
    std::fs::remove_file(path).unwrap();
    assert_eq!(requests.await.unwrap().len(), 3);
}

use crate::state::Act;
use rune::{ClipboardContent, ClipboardImage, Runtime, TextEdit};

fn issue(connection: Connection) -> State {
    let mut s = State::mock();
    let id = s.db.issues[0].id.clone();
    s.apply(Act::Open(id));
    let mut live = crate::sync::Handle::ended();
    live.files = Some(connection);
    s.live = Some(live);
    s.current = true;
    s
}

fn clipboard() -> ClipboardContent {
    ClipboardContent::new("").with_image(ClipboardImage::from_png(png()).unwrap())
}

async fn finish(s: &mut State) {
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while s.files.upload.is_some() {
            tokio::task::yield_now().await;
            s.poll_upload(&mut Tx::default());
        }
    })
    .await
    .unwrap();
}

fn window(s: State) -> Runtime<State> {
    let mut rt = Runtime::new(
        s,
        crate::views::view,
        (1100., 800.),
        rune::Env::new(true, 1.),
    );
    rt.hooks.on_key_capture = Some(crate::keys::capture);
    for time in [0., 0.1, 0.5] {
        rt.frame(time);
    }
    rt
}

#[tokio::test]
async fn image_paste_replaces_the_selection_and_plain_paste_still_types() {
    let id = Id::new_v4();
    let link = format!("![Map](/api/v1/files/{id})");
    let (connection, _login, requests) = server(
        "file.add",
        vec![(200, json!({"id":id,"offset":png().len(),"markdown":link}))],
    )
    .await;
    let mut rt = window(issue(connection));
    rt.update(|s, tx| {
        tx.focus("comment", false);
        s.comment = TextEdit::new("A map here");
        s.comment.set_selection(2, 5);
    });
    rt.frame(0.6);
    rt.paste_content(clipboard());
    rt.frame(0.7);
    assert_eq!(rt.state.uploading(Field::Comment), Some(0));
    finish(&mut rt.state).await;
    assert_eq!(rt.state.comment.text, format!("A {link} here"));
    let sent = requests.await.unwrap();
    assert_eq!(sent[0]["data"], STANDARD.encode(png()));
    assert_eq!(sent[0]["name"], "Clipboard.png");
    assert_eq!(rt.state.queued, 0);
    rt.paste("!");
    rt.frame(0.8);
    assert_eq!(rt.state.comment.text, format!("A {link}! here"));
}

#[tokio::test]
async fn drop_sends_parts_and_inserts_only_the_final_link() {
    let id = Id::new_v4();
    let link = format!("[Notes](/api/v1/files/{id})");
    let n = zack_proto::FILE_PART;
    let (connection, _login, requests) = server(
        "file.add",
        vec![
            (200, json!({"id":id,"offset":n})),
            (200, json!({"id":id,"offset":n+1,"markdown":link})),
        ],
    )
    .await;
    let mut rt = window(issue(connection));
    let path = std::env::temp_dir().join(format!("{id}.txt"));
    std::fs::write(&path, vec![b'x'; n as usize + 1]).unwrap();
    let point = rt.find("comment").unwrap();
    rt.drop_files(vec![path.clone()], Some(point));
    rt.frame(0.6);
    assert!(rt.state.files.upload.is_some());
    assert!(rt.state.comment.text.is_empty());
    finish(&mut rt.state).await;
    std::fs::remove_file(path).unwrap();
    assert_eq!(rt.state.comment.text, link);
    let sent = requests.await.unwrap();
    assert_eq!(sent[0]["last"], false);
    assert_eq!(sent[1]["last"], true);
    assert_eq!(sent[1]["offset"], n);
    assert_eq!(sent[1]["id"], id.to_string());
}

#[tokio::test]
async fn offline_and_cancel_keep_the_original_text_and_queue_nothing() {
    let (connection, _login, _) = server("file.add", vec![]).await;
    let mut s = issue(connection);
    let before = s.desc_edit.text.clone();
    s.offline = true;
    assert!(s.paste_picture(Field::Details, &clipboard()));
    assert!(s.toast.as_ref().unwrap().text.contains("offline"));
    assert!(s.files.upload.is_none());
    s.offline = false;
    assert!(s.paste_picture(Field::Details, &clipboard()));
    assert!(s.files.upload.is_some());
    s.cancel_upload();
    tokio::task::yield_now().await;
    assert!(!s.poll_upload(&mut Tx::default()));
    assert_eq!(s.desc_edit.text, before);
    assert_eq!(s.queued, 0);
}

#[tokio::test]
async fn leaving_the_editor_does_not_send_a_link_to_another_issue() {
    let id = Id::new_v4();
    let link = format!("![Map](/api/v1/files/{id})");
    let (connection, _login, _) = server(
        "file.add",
        vec![(200, json!({"id":id,"offset":png().len(),"markdown":link}))],
    )
    .await;
    let mut s = issue(connection);
    s.paste_picture(Field::Comment, &clipboard());
    s.open = Some(s.db.issues[1].id.clone());
    finish(&mut s).await;
    assert!(s.comment.text.is_empty());
}

#[tokio::test]
async fn wiki_paste_is_an_edit_at_the_original_caret() {
    let id = Id::new_v4();
    let link = format!("![Map](/api/v1/files/{id})");
    let (connection, _login, _) = server(
        "file.add",
        vec![(200, json!({"id":id,"offset":png().len(),"markdown":link}))],
    )
    .await;
    let mut s = State::mock();
    s.db.page_mut("payments").unwrap().md = "See here".into();
    s.apply(Act::OpenPage("payments".into()));
    let mut live = crate::sync::Handle::ended();
    live.files = Some(connection);
    s.live = Some(live);
    s.current = true;
    let block = s.wiki.ed.doc.blocks[0].id;
    s.wiki.ed.place(crate::document::edit::Caret::at(block, 4));
    assert!(s.wiki_paste(&clipboard(), &mut Tx::default()));
    finish(&mut s).await;
    assert_eq!(s.wiki.ed.doc.blocks[0].text, format!("See {link}here"));
    assert!(s.wiki_unsaved());
}

#[test]
fn a_comment_with_a_file_still_opens_for_correction() {
    let mut s = State::mock();
    let file = Id::new_v4();
    let id = Id::new_v4().to_string();
    let text = format!("See ![Map](/api/v1/files/{file})");
    let issue = std::sync::Arc::make_mut(&mut s.db.issues[0]);
    issue.act = vec![crate::model::Activity {
        who: issue.who.clone(),
        say: true,
        text: text.clone(),
        edited: Some("today".into()),
        comment: Some(crate::model::Remote {
            id: id.clone(),
            rev: "2".into(),
        }),
        ..Default::default()
    }];
    let issue = issue.id.clone();
    s.apply(Act::Open(issue));
    s.live = Some(crate::sync::Handle::ended());
    s.current = true;
    // Keep the activity below the issue details in view.
    let mut rt = Runtime::new(
        s,
        crate::views::view,
        (1100., 1600.),
        rune::Env::new(true, 1.),
    );
    for time in [0., 0.1, 0.5] {
        rt.frame(time);
    }
    assert!(rt.state.files.shown.values().any(|key| *key == file));
    rt.click_by_role("button", "Edit");
    rt.frame(0.6);
    assert_eq!(rt.state.revisions[&id].text.text, text);
}

#[tokio::test]
async fn visible_picture_opens_closes_and_disappears_when_access_ends() {
    let bytes = png();
    let (connection, _login, requests) = server(
        "file.get",
        vec![
            (200, part(&bytes, 1)),
            (200, part(&bytes, bytes.len())),
            (403, Value::Null),
        ],
    )
    .await;
    let id = Id::new_v4();
    let mut s = issue(connection);
    s.desc_edit = TextEdit::new(format!("![Photo](/api/v1/files/{id})"));
    let mut rt = window(s);
    assert!(rt.state.files.shown.values().any(|key| *key == id));
    for now in [1., 22.] {
        rt.state.poll_files(now, &mut Tx::default());
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while rt.state.files.loading.is_some() {
                tokio::task::yield_now().await;
                rt.state.poll_files(now, &mut Tx::default());
            }
        })
        .await
        .unwrap();
        rt.update(|_, tx| tx.instant());
        rt.frame(now);
        if now == 1. {
            assert!(rt.state.files.previews.contains_key(&id));
            rt.click_by_role("button", "Enlarge map.png");
            rt.frame(1.2);
            assert_eq!(rt.state.files.large, Some(id));
            rt.key(rune::KeyEvent {
                key: rune::Key::Escape,
                mods: Default::default(),
            });
            rt.frame(1.3);
            assert!(rt.state.files.large.is_none());
            assert!(rt.state.open.is_some());
        }
    }
    assert!(rt.state.files.previews.is_empty());
    assert!(rt.state.files.cache.is_empty());
    assert_eq!(requests.await.unwrap().len(), 3);
}

#[tokio::test]
async fn file_picker_shows_progress_and_cancel_stops_the_following_parts() {
    let id = Id::new_v4();
    let n = zack_proto::FILE_PART;
    let (connection, _login, requests) = server(
        "file.add",
        vec![(200, json!({"id":id,"offset":n})), (0, Value::Null)],
    )
    .await;
    let mut s = State::mock();
    s.apply(Act::New("Check the path".into()));
    let mut live = crate::sync::Handle::ended();
    live.files = Some(connection);
    s.live = Some(live);
    s.current = true;
    let mut rt = window(s);
    let path = std::env::temp_dir().join(format!("{id}.txt"));
    std::fs::write(&path, vec![b'a'; n as usize * 3]).unwrap();
    rt.click_by_role("button", "Attach a file");
    rt.frame(0.6);
    assert!(rt.file_dialog().is_some());
    rt.resolve_file_dialog(Some(path.clone())).unwrap();
    rt.frame(0.7);
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while rt.state.uploading(Field::NewIssue) == Some(0) {
            tokio::task::yield_now().await;
            rt.state.poll_upload(&mut Tx::default());
        }
    })
    .await
    .unwrap();
    assert_eq!(rt.state.uploading(Field::NewIssue), Some(33));
    rt.update(|_, tx| tx.instant());
    rt.frame(0.8);
    rt.click_by_role("button", "Cancel upload");
    rt.frame(0.9);
    assert!(rt.state.files.upload.is_none());
    assert!(rt.state.draft.desc.text.is_empty());
    requests.abort();
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn a_workspace_update_rechecks_without_closing_or_discarding_pictures() {
    let (connection, _login, requests) = server("file.get", vec![(403, Value::Null)]).await;
    let mut s = issue(connection);
    let id = Id::new_v4();
    let bytes = png();
    let cached = read::Cached::store(&std::env::temp_dir(), &bytes).unwrap();
    let preview = Preview {
        name: "map.png".into(),
        size: cached.size,
        picture: Some(Picture {
            pixels: Pixels::from_rgba(2, 1, vec![255; 8]),
            width: 2,
        }),
        note: None,
    };
    s.files
        .complete(id, Some(Loaded::New(preview, Some(cached))));
    s.files.large = Some(id);
    s.files.checked.insert(id, 1.);
    s.receive(vec![crate::sync::News::Db(Box::new(s.db.clone()))], 2.);
    assert_eq!(s.files.large, Some(id));
    assert!(s.files.previews[&id].picture.is_some());
    assert!(s.files.cache.contains_key(&id));
    assert!(s.files.checked.is_empty());

    s.poll_files(2., &mut Tx::default());
    let (_, rx) = s.files.loading.take().unwrap();
    s.files.complete(id, rx.await.unwrap());
    assert_eq!(requests.await.unwrap()[0]["limit"], 1);
    assert!(s.files.previews.is_empty() && s.files.cache.is_empty() && s.files.large.is_none());
}

#[test]
fn wiki_words_and_links_work_on_both_sides_of_a_file() {
    let mut s = State::mock();
    s.db.page_mut("payments").unwrap().md = format!(
        "[[regions]] and **this** [Notes](/api/v1/files/{}) [the site](https://example.com/)",
        Id::nil()
    );
    s.apply(Act::OpenPage("payments".into()));
    let mut rt = window(s);
    let text = rt
        .elements()
        .into_iter()
        .find(|e| e.text.as_deref().is_some_and(|t| t.contains("**this**")))
        .unwrap();
    let details = rt.element_details(&text.path).unwrap();
    assert_eq!(
        details.displayed_text().unwrap().trim(),
        "Launch regions and this"
    );
    let click = |rt: &mut Runtime<State>, name: &str| {
        let [x, y, w, h] = rt
            .elements()
            .into_iter()
            .find(|e| e.role == "link" && e.text.as_deref() == Some(name))
            .unwrap()
            .rect;
        rt.pointer_down(x + w / 2., y + h / 2.);
        rt.pointer_up(x + w / 2., y + h / 2.);
    };
    click(&mut rt, "the site");
    rt.frame(0.6);
    assert_eq!(rt.take_url_requests(), ["https://example.com/"]);
    click(&mut rt, "[[regions]]");
    rt.frame(0.7);
    assert_eq!(rt.state.page, "regions");
}

#[tokio::test]
async fn an_oversized_picture_explains_why_only_the_file_row_is_shown() {
    for (size, note) in [
        (16 * 1024 * 1024 + 1, "Too large to preview"),
        (read::FILE + 1, "Over transfer limit"),
    ] {
        let mut first = part(&png(), 1);
        first["size"] = json!(size);
        let (connection, _login, requests) = server("file.get", vec![(200, first)]).await;
        let mut s = issue(connection);
        let id = Id::new_v4();
        s.desc_edit = TextEdit::new(format!("![Map](/api/v1/files/{id})"));
        s.files.visible("photo", id, true);
        s.poll_files(1., &mut Tx::default());
        let (_, rx) = s.files.loading.take().unwrap();
        s.files.complete(id, rx.await.unwrap());
        let rt = window(s);
        assert!(
            rt.elements()
                .iter()
                .any(|e| e.text.as_deref() == Some(note))
        );
        assert_eq!(requests.await.unwrap()[0]["limit"], 1);
        assert_eq!(
            rt.elements()
                .iter()
                .any(|e| e.role == "button" && e.label.as_deref() == Some("Save map.png")),
            size <= read::FILE
        );
    }
}

#[tokio::test]
async fn mixed_clipboard_pastes_the_text_without_uploading_the_picture() {
    let (connection, _login, _) = server("file.add", vec![]).await;
    let mut rt = window(issue(connection));
    rt.update(|_, tx| tx.focus("comment", false));
    rt.frame(0.6);
    let text = "Rent\t950\nGas\t40";
    rt.paste_content(
        ClipboardContent::new(text).with_image(ClipboardImage::from_png(png()).unwrap()),
    );
    rt.frame(0.7);
    assert_eq!(rt.state.comment.text, text);
    assert!(rt.state.files.upload.is_none());
}

#[tokio::test]
async fn an_existing_picture_needs_only_an_access_check_even_without_disk_cache() {
    let (connection, _login, requests) = server("file.get", vec![(200, part(&png(), 1))]).await;
    let mut s = issue(connection);
    let id = Id::new_v4();
    let pixels = Pixels::from_rgba(2, 1, vec![255; 8]);
    let signature = pixels.signature();
    s.files.previews.insert(
        id,
        Preview {
            name: "map.png".into(),
            size: png().len() as u32,
            picture: Some(Picture { pixels, width: 2 }),
            note: None,
        },
    );
    s.files.large = Some(id);
    s.poll_files(1., &mut Tx::default());
    let (_, rx) = s.files.loading.take().unwrap();
    s.files.complete(id, rx.await.unwrap());
    assert_eq!(
        s.files.previews[&id]
            .picture
            .as_ref()
            .unwrap()
            .pixels
            .signature(),
        signature
    );
    assert_eq!(requests.await.unwrap()[0]["limit"], 1);
}

#[tokio::test]
async fn only_a_refused_save_removes_the_preview() {
    let bytes = png();
    let (connection, _login, _) = server(
        "file.get",
        vec![
            (200, part(&bytes, bytes.len())),
            (503, Value::Null),
            (403, Value::Null),
        ],
    )
    .await;
    let mut s = issue(connection);
    let id = Id::new_v4();
    s.files.previews.insert(
        id,
        Preview {
            name: "map.png".into(),
            size: bytes.len() as u32,
            picture: Some(Picture {
                pixels: Pixels::from_rgba(2, 1, vec![255; 8]),
                width: 2,
            }),
            note: None,
        },
    );
    s.files.large = Some(id);
    s.files.checked.insert(id, 1.);
    let path = std::env::temp_dir().join(id.to_string());
    std::fs::write(&path, b"original").unwrap();
    for refused in [false, false, true] {
        s.files.save = Some((id, path.clone()));
        s.poll_files(1., &mut Tx::default());
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            while s.files.saving.is_some() {
                tokio::task::yield_now().await;
                s.poll_files(1., &mut Tx::default());
            }
        })
        .await
        .unwrap();
        assert_eq!(s.files.large.is_none(), refused);
        assert_eq!(s.files.previews.is_empty(), refused);
    }
    assert_eq!(std::fs::read(&path).unwrap(), b"original");
    std::fs::remove_file(path).unwrap();
}

#[test]
fn a_file_lost_while_choosing_a_path_reports_that_nothing_was_saved() {
    let mut s = State::mock();
    s.apply(Act::Open(s.db.issues[0].id.clone()));
    let id = Id::new_v4();
    s.desc_edit = TextEdit::new(format!("[Notes](/api/v1/files/{id})"));
    s.files.previews.insert(
        id,
        Preview {
            name: "Notes".into(),
            size: 3,
            picture: None,
            note: None,
        },
    );
    let mut rt = window(s);
    rt.click_by_role("button", "Save Notes");
    rt.frame(0.6);
    rt.state.files.invalidate();
    rt.resolve_file_dialog(Some(std::env::temp_dir().join(id.to_string())))
        .unwrap();
    rt.frame(0.7);
    assert!(rt.state.files.save.is_none());
    assert!(rt.state.toast.as_ref().unwrap().text.contains("not saved"));
}

#[tokio::test]
async fn a_delayed_lock_rechecks_still_mounted_files_when_the_workspace_returns() {
    let (connection, _login, requests) = server("file.get", vec![(403, Value::Null)]).await;
    let mut s = issue(connection);
    let id = Id::new_v4();
    s.comment = TextEdit::new("Keep this draft");
    s.files.visible("photo", id, true);
    s.files.checked.insert(id, 1.);
    s.files.large = Some(id);
    s.receive(vec![crate::sync::News::Locked("Sign in again".into())], 2.);
    assert!(s.locked.is_none() && s.files.large.is_none());
    s.poll_files(2., &mut Tx::default());
    assert!(s.files.loading.is_none());
    s.receive(vec![crate::sync::News::Db(Box::new(s.db.clone()))], 3.);
    s.poll_files(3., &mut Tx::default());
    let (_, rx) = s.files.loading.take().unwrap();
    assert!(rx.await.unwrap().is_none());
    assert_eq!(requests.await.unwrap()[0]["id"], id.to_string());
}
