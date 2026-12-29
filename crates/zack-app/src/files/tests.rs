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
    let (preview, _) = connection
        .start(move |s| read::load(s, id, None))
        .unwrap()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(preview.picture.as_ref().unwrap().size(), (2, 1));
    let dir = std::env::temp_dir().join(id.to_string());
    std::fs::create_dir(&dir).unwrap();
    let cached = read::Cached::store(&dir, &bytes).unwrap();
    let mut files = Files::default();
    files.complete(id, Some((preview, Some(cached))));
    files.large = Some(id);
    let cached = files.cache.remove(&id);
    let result = connection
        .start(move |s| read::load(s, id, cached))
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
