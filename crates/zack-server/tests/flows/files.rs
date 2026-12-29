//! Folders that lie elsewhere. The other side is a stand-in for Google over TLS with the answers that
//! its documentation and its public pages show, and it writes down what reaches it.
use super::{hub::Tls, key_calls::Pki, *};
use axum::{
    Form, Json,
    extract::{Path, Query, State},
    response::{IntoResponse, Response},
    routing,
};
use std::{
    collections::HashMap,
    sync::{Mutex, MutexGuard},
};
use tokio::net::TcpListener;
use zack_server::outside::Outside;

const FOLDER: &str = "application/vnd.google-apps.folder";
const DOC: &str = "application/vnd.google-apps.document";
const CLIENT: &str = "123-abc.apps.googleusercontent.com";
const SECRET: &str = "GOCSPX-SHELFWORDS-secret";
/// Words that are only in files.
const WORDS: &str = "SHELFWORDS the rent is 900";
type Fields = HashMap<String, String>;

#[derive(Clone)]
struct Entry {
    id: &'static str,
    name: String,
    mime: String,
    parent: &'static str,
    text: String,
    changed: String,
}
fn entry(id: &'static str, name: &str, mime: &str, parent: &'static str, text: &str) -> Entry {
    Entry {
        id,
        name: name.into(),
        mime: mime.into(),
        parent,
        text: text.into(),
        changed: "2026-12-01T10:00:00.000Z".into(),
    }
}
struct World {
    files: Vec<Entry>,
    token: String,
    refresh: String,
    lasts: i64,
    scope: String,
    ended: bool,
    renewals: usize,
    /// Every request with a method that is not GET, apart from the sign-in.
    written: usize,
    /// The files whose content was sent.
    sent: Vec<String>,
}
#[derive(Clone)]
struct Google(Arc<Mutex<World>>);
impl Google {
    fn new() -> Self {
        Self(Arc::new(Mutex::new(World {
            files: vec![
                entry("top-folder", "Contracts at Google", FOLDER, "root", ""),
                entry("harbor-file", "Harbor lease", DOC, "top-folder", WORDS),
                entry(
                    "secret-file",
                    "Harbor salaries",
                    "text/plain",
                    "top-folder",
                    WORDS,
                ),
                entry("below-folder", "Old", FOLDER, "top-folder", ""),
                entry(
                    "below-file",
                    "Pier 1998",
                    "text/plain",
                    "below-folder",
                    "old words",
                ),
                entry("other-file", "Diary", "text/plain", "root", "private words"),
                entry(
                    "short-file",
                    "Leads out",
                    "application/vnd.google-apps.shortcut",
                    "top-folder",
                    "",
                ),
            ],
            token: String::new(),
            refresh: String::new(),
            lasts: 3600,
            scope: "https://www.googleapis.com/auth/drive.readonly".into(),
            ended: false,
            renewals: 0,
            written: 0,
            sent: vec![],
        })))
    }
    fn world(&self) -> MutexGuard<'_, World> {
        self.0.lock().unwrap()
    }
    async fn start(&self, pki: &Pki) -> SocketAddr {
        let router = Router::new()
            .route("/token", routing::post(token))
            .route("/revoke", routing::post(async || StatusCode::OK))
            .route("/drive/v3/drives", routing::get(drives))
            .route("/drive/v3/files", routing::get(search))
            .route("/drive/v3/files/{id}", routing::get(file))
            .route("/drive/v3/files/{id}/export", routing::get(export))
            .route("/embeddedfolderview", routing::get(shown))
            .route("/download", routing::get(download))
            .route(
                "/document/d/{id}/export",
                routing::get(async |Path(id): Path<String>| {
                    let to = format!("https://doc-1.googleusercontent.com/download?id={id}");
                    (StatusCode::TEMPORARY_REDIRECT, [(header::LOCATION, to)])
                }),
            )
            .fallback(async |State(g): State<Self>| {
                g.world().written += 1;
                StatusCode::NOT_FOUND
            })
            .with_state(self.clone());
        let listener = Tls {
            tcp: TcpListener::bind("127.0.0.1:0").await.unwrap(),
            tls: pki.acceptor(),
        };
        let at = listener.tcp.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await });
        at
    }
    fn allowed(&self, headers: &HeaderMap) -> bool {
        let world = self.world();
        let sent = headers
            .get(header::AUTHORIZATION)
            .map(|v| v.to_str().unwrap());
        !world.token.is_empty() && sent == Some(&format!("Bearer {}", world.token))
    }
    fn shown(file: &Entry) -> Value {
        json!({ "id": file.id, "name": file.name, "mimeType": file.mime, "parents": [file.parent],
            "modifiedTime": file.changed, "trashed": false, "ownedByMe": true,
            "owners": [{ "emailAddress": "owner@example.test" }],
            "webViewLink": format!("https://drive.google.com/file/d/{}/view", file.id) })
    }
}
fn unauthorized() -> Response {
    (StatusCode::UNAUTHORIZED, "no").into_response()
}
async fn token(State(google): State<Google>, Form(sent): Form<Fields>) -> Response {
    let mut world = google.world();
    let refused = || {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({ "error": "invalid_grant" })),
        )
            .into_response()
    };
    if sent["client_id"] != CLIENT || sent["client_secret"] != SECRET {
        return refused();
    }
    let fresh = |what: &str| {
        format!(
            "ya29-SHELFWORDS-{what}-{}",
            keys::b64(&keys::random::<24>())
        )
    };
    let first = sent["grant_type"] == "authorization_code";
    if first {
        assert_eq!(sent["redirect_uri"], format!("{ORIGIN}/google/callback"));
        assert!(sent["code_verifier"].len() > 42);
        world.refresh = fresh("refresh");
        world.ended = false;
    } else {
        world.renewals += 1;
        if world.ended || sent["refresh_token"] != world.refresh {
            return refused();
        }
    }
    world.token = fresh("access");
    let mut reply = json!({ "access_token": world.token, "expires_in": world.lasts,
        "scope": world.scope, "token_type": "Bearer" });
    // Google sends the refresh token once.
    if first {
        let who = json!({ "iss": "https://accounts.google.com", "email": "owner@example.test" });
        reply["refresh_token"] = json!(world.refresh);
        reply["id_token"] = json!(format!("x.{}.x", keys::b64(who.to_string().as_bytes())));
    }
    Json(reply).into_response()
}
async fn drives(State(google): State<Google>, headers: HeaderMap) -> Response {
    match google.allowed(&headers) {
        true => {
            Json(json!({ "drives": [{ "id": "shared-drive", "name": "Sales" }] })).into_response()
        }
        false => unauthorized(),
    }
}
/// The part of the language of `q` that Zack writes.
async fn search(
    State(google): State<Google>,
    headers: HeaderMap,
    Query(asked): Query<Fields>,
) -> Response {
    if !google.allowed(&headers) {
        return unauthorized();
    }
    assert_eq!(asked["includeItemsFromAllDrives"], "true");
    let q = &asked["q"];
    // Google refuses an order together with a search in the text.
    if q.contains("fullText") && asked.contains_key("orderBy") {
        return (StatusCode::FORBIDDEN, "no order").into_response();
    }
    let every = |before: &str, after: &str| -> Vec<String> {
        let parts = q.split(before).skip(1);
        parts
            .map(|p| p.split(after).next().unwrap().to_lowercase())
            .collect()
    };
    let parents: Vec<String> = q
        .split("' in parents")
        .filter_map(|p| p.rsplit('\'').next())
        .map(str::to_owned)
        .collect();
    let words = every("fullText contains '", "'");
    let since = every("modifiedTime>'", "'");
    let fits = |file: &&Entry| {
        let text = format!("{} {}", file.name, file.text).to_lowercase();
        let has = |word: &String| text.contains(word);
        parents.iter().any(|p| p == file.parent)
            && (!q.contains(&format!("mimeType='{FOLDER}'")) || file.mime == FOLDER)
            && (!q.contains("mimeType!=") || !file.mime.ends_with(".shortcut"))
            && (words.is_empty()
                || if q.contains(" or fullText") {
                    words.iter().any(has)
                } else {
                    words.iter().all(has)
                })
            && since
                .iter()
                .all(|since| file.changed.to_lowercase() > *since)
    };
    let world = google.world();
    let found: Vec<_> = world.files.iter().filter(fits).map(Google::shown).collect();
    Json(json!({ "files": found })).into_response()
}
async fn file(
    State(google): State<Google>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(asked): Query<Fields>,
) -> Response {
    if !google.allowed(&headers) {
        return unauthorized();
    }
    let mut world = google.world();
    let Some(file) = world.files.iter().find(|file| file.id == id).cloned() else {
        return (StatusCode::NOT_FOUND, "no").into_response();
    };
    if asked.get("alt").is_some_and(|alt| alt == "media") {
        if file.text == "FAILS" {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        }
        world.sent.push(id);
        return file.text.into_response();
    }
    Json(Google::shown(&file)).into_response()
}
async fn export(
    State(google): State<Google>,
    headers: HeaderMap,
    Path(id): Path<String>,
    Query(asked): Query<Fields>,
) -> Response {
    if !google.allowed(&headers) {
        return unauthorized();
    }
    assert_eq!(asked["mimeType"], "text/markdown");
    download(State(google), Query([("id".to_owned(), id)].into())).await
}
async fn download(State(google): State<Google>, Query(asked): Query<Fields>) -> Response {
    let mut world = google.world();
    let file = world.files.iter().find(|file| file.id == asked["id"]);
    let Some(text) = file.map(|file| file.text.clone()) else {
        return (StatusCode::NOT_FOUND, "no").into_response();
    };
    world.sent.push(asked["id"].clone());
    text.into_response()
}
async fn shown(State(google): State<Google>, Query(asked): Query<Fields>) -> Response {
    let world = google.world();
    let Some(folder) = world.files.iter().find(|file| file.id == asked["id"]) else {
        return (StatusCode::NOT_FOUND, "no").into_response();
    };
    let mut page = format!(
        "<!DOCTYPE html><html><head><title>{}</title></head><body>",
        folder.name
    );
    for file in world.files.iter().filter(|file| file.parent == folder.id) {
        let link = match file.mime.as_str() {
            FOLDER => format!("https://drive.google.com/drive/folders/{}", file.id),
            DOC => format!("https://docs.google.com/document/d/{}/edit", file.id),
            _ => format!("https://drive.google.com/file/d/{}/view", file.id),
        };
        page += &format!(
            "<div class=\"flip-entry\" id=\"entry-{}\" tabindex=\"0\"><a href=\"{link}\"><div class=\"flip-entry-title\">{}</div></a></div>",
            file.id, file.name
        );
    }
    page.into_response()
}

/// A workspace with an owner, their agent, and a colleague with an agent.
struct Shelves {
    lab: Lab,
    google: Google,
    cookie: String,
    owner: Id,
    agent: Device,
    ben: Id,
    other: Device,
    other_cookie: String,
}
impl Shelves {
    async fn new() -> Self {
        let (pki, google, lab) = (Pki::new(), Google::new(), Lab::new().await);
        let at = google.start(&pki).await;
        let names = [
            "www.googleapis.com",
            "oauth2.googleapis.com",
            "drive.google.com",
            "docs.google.com",
            "drive.usercontent.google.com",
            "doc-1.googleusercontent.com",
        ];
        let outside = Outside {
            root: Some(pki.root.clone()),
            names: names.map(|name| (name.to_owned(), vec![at])).into(),
            open: vec![at],
        };
        let mut core = Core::new(lab.core.pool.clone(), Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let config = ServerConfig {
            outside: Some(outside),
            ..ServerConfig::default()
        };
        let lab = lab.restarted(core, config);
        let (owner, cookie) = lab.owner().await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let (ben, email) = lab.human("ben", "member").await;
        let other_cookie = lab.sign_in(&email).await;
        let other = lab.connect(&other_cookie, "Codex", "zack-cli").await;
        Self {
            lab,
            google,
            cookie,
            owner,
            agent,
            ben,
            other,
            other_cookie,
        }
    }
    async fn press(&self, path: &str, fields: &[(&str, &str)]) -> Res {
        self.press_as(&self.cookie, path, fields).await
    }
    async fn press_as(&self, cookie: &str, path: &str, fields: &[(&str, &str)]) -> Res {
        let page = self.lab.get(path, cookie).await;
        let csrf = match page.body.contains("name=\"csrf\"") {
            true => page.hidden("csrf"),
            false => "made-up".into(),
        };
        let mut all = vec![("csrf", csrf.as_str())];
        all.extend(fields);
        let to = path.split('?').next().unwrap();
        self.lab.submit(to, cookie, &all).await
    }
    async fn app(&self) {
        let app = [("action", "set"), ("name", CLIENT), ("value", SECRET)];
        self.press("/google", &app).await.is(303);
    }
    async fn sign_in(&self) -> Res {
        let connect = [("action", "connect")];
        let on = self.press("/google/files", &connect).await.is(200);
        let at = on.body.find("href=\"https://accounts.google.com").unwrap() + 6;
        let address = on.body[at..].split('"').next().unwrap();
        let address = reqwest::Url::parse(&address.replace("&amp;", "&")).unwrap();
        let asked: Fields = address.query_pairs().into_owned().collect();
        // Only looking, and nothing but files.
        assert_eq!(
            asked["scope"],
            "openid email https://www.googleapis.com/auth/drive.readonly"
        );
        let back = format!("/google/callback?state={}&code=4%2Fx", asked["state"]);
        self.lab.get(&back, &self.cookie).await
    }
    /// Shares a folder from Drive under a name of the owner's. Returns its page.
    async fn share(&self) -> String {
        self.app().await;
        let back = self.sign_in().await.is(303);
        assert_eq!(back.header("location"), "/folders");
        self.add("/folders/new?drive=top-folder", "Contracts 2026")
            .await
    }
    async fn add(&self, from: &str, name: &str) -> String {
        let page = self.lab.get(from, &self.cookie).await.is(200);
        check_page("folders, a new one", &page);
        let mut fields = vec![("action", "add".to_owned()), ("name", name.to_owned())];
        for hidden in ["place", "connection", "folder"] {
            if page.body.contains(&format!("name=\"{hidden}\"")) {
                fields.push((hidden, page.hidden(hidden)));
            }
        }
        let fields: Vec<_> = fields.iter().map(|(k, v)| (*k, v.as_str())).collect();
        let done = self.press(from, &fields).await.is(303);
        done.header("location").to_owned()
    }
    async fn ask(&self, who: &Device, name: &str, input: Value) -> (Value, bool) {
        let arguments = json!({ "op": name, "input": input });
        who.tool_full(&self.lab, "/mcp", "zack_read", arguments)
            .await
    }
    async fn find(&self, who: &Device, input: Value) -> Value {
        let (found, failed) = self.ask(who, "file.find", input).await;
        assert!(!failed, "{found}");
        found["data"].clone()
    }
    async fn read(&self, who: &Device, file: &str) -> (Value, bool) {
        self.ask(who, "file.read", json!({ "ref": file })).await
    }
    async fn refused(&self, who: &Device, file: &str) -> Value {
        let (answer, failed) = self.read(who, file).await;
        assert!(failed, "{answer}");
        answer["error"].clone()
    }
    /// A question of the colleague's agent, and the page where the owner answers it.
    async fn question(&self, text: &str) -> String {
        let id = Id::new_v4();
        let input = json!({ "id": id, "to": self.owner, "question": text,
            "open": [{ "kind": "shelf", "name": "Contracts 2026", "level": "look" }],
            "deadline": Utc::now() + TimeDelta::hours(1) });
        let key = format!("asks-{id}");
        self.other
            .op(&self.lab, "request.ask", input, &key)
            .await
            .is(200);
        format!("/approve/{id}")
    }
    async fn answer(&self, page: &str, fields: &[(&str, &str)]) -> Res {
        let shown = self.lab.get(page, &self.cookie).await.is(200);
        let (csrf, rev) = (shown.hidden("csrf"), shown.hidden("rev"));
        let mut all = vec![("csrf", csrf.as_str()), ("rev", rev.as_str())];
        all.extend(fields);
        self.lab.submit(page, &self.cookie, &all).await
    }
    fn sent(&self) -> Vec<String> {
        self.google.world().sent.clone()
    }
    /// No word of a file and no token stands in any table.
    async fn nothing_kept(&self, but: &[&str]) {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT table_name::text FROM information_schema.tables WHERE table_schema='public' AND table_type='BASE TABLE'",
        )
        .fetch_all(&self.lab.pool)
        .await
        .unwrap();
        for table in tables.iter().filter(|table| !but.contains(&table.as_str())) {
            let sql =
                format!("SELECT count(*) FROM \"{table}\" t WHERE t::text LIKE '%SHELFWORDS%'");
            let found: i64 = sqlx::query_scalar(&sql)
                .fetch_one(&self.lab.pool)
                .await
                .unwrap();
            assert_eq!(found, 0, "{table}");
        }
    }
}
fn id_of(page: &str) -> &str {
    page.rsplit('/').next().unwrap()
}

/// A colleague's agent learns the name and nothing else, asks, and gets one file for a time.
#[tokio::test]
async fn a_colleague_gets_the_file_that_was_picked_and_no_other() {
    let s = Shelves::new().await;
    let page = s.share().await;
    let shelf = id_of(&page);
    let one = s.lab.get(&page, &s.cookie).await.is(200);
    check_page("folders, one", &one);
    let list = s.lab.get("/folders", &s.cookie).await.is(200);
    check_page("folders", &list);
    assert!(list.body.contains(">Only you</span>") && list.body.contains("Contracts 2026"));
    check_page(
        "folders, Drive",
        &s.lab.get("/folders/drive", &s.cookie).await.is(200),
    );

    // The owner's agent reads. Below the folder counts, beside it and a link out of it do not.
    let found = s.find(&s.agent, json!({ "query": "harbor lease" })).await;
    assert_eq!(found["files"][0]["ref"], format!("{shelf}/harbor-file"));
    assert_eq!(found["files"].as_array().unwrap().len(), 1, "{found}");
    let (text, failed) = s.read(&s.agent, &format!("{shelf}/harbor-file")).await;
    assert!(!failed && text["data"]["text"] == WORDS, "{text}");
    assert_eq!(text["data"]["untrusted"], true);
    assert!(!s.read(&s.agent, &format!("{shelf}/below-file")).await.1);
    for away in [
        "other-file",
        "short-file",
        "top-folder",
        "nothing-here",
        "../about",
    ] {
        let refused = s.refused(&s.agent, &format!("{shelf}/{away}")).await;
        assert_eq!(refused["code"], "forbidden", "{away}: {refused}");
    }
    let prime = json!({ "lines": true });
    let lines = s
        .agent
        .op(&s.lab, "prime", prime.clone(), "prime-0000000001")
        .await
        .is(200);
    assert!(
        lines.body.contains("Folders: Contracts 2026 (file.find)"),
        "{}",
        lines.body
    );

    // "Only me": for everybody else it is not there at all.
    let nothing = s.find(&s.other, json!({})).await;
    assert!(nothing["folders"].is_null(), "{nothing}");
    let (a, b) = (
        s.refused(&s.other, &format!("{shelf}/harbor-file")).await,
        s.refused(&s.other, &format!("{}/harbor-file", Id::new_v4()))
            .await,
    );
    assert_eq!((a["code"].as_str(), &a), (Some("not_found"), &b));
    assert_eq!(s.lab.get(&page, &s.other_cookie).await.status, 404);
    let ask = json!({ "id": Id::new_v4(), "to": s.owner, "question": "May I?",
        "open": [{ "kind": "shelf", "name": "Contracts 2026", "level": "look" }],
            "deadline": Utc::now() + TimeDelta::hours(1) });
    s.other
        .op(&s.lab, "request.ask", ask, "asks-0000000000001")
        .await
        .is(404);

    // "Others may ask": the name that the owner wrote, and no other word.
    s.press(&page, &[("action", "asks")]).await.is(303);
    let before = s.sent().len();
    let told = s.find(&s.other, json!({ "query": "harbor lease" })).await;
    assert_eq!(told["folders"][0]["name"], "Contracts 2026");
    assert_eq!(told["folders"][0]["level"], "ask");
    let step = told["next_step"].as_str().unwrap();
    assert!(
        step.contains("request.ask") && step.contains(&s.owner.to_string()),
        "{step}"
    );
    for word in ["Harbor lease", "salaries", "Google", "Old"] {
        assert!(!told.to_string().contains(word), "{told}");
    }
    // A real file and an invented one have the same answer, before and after there is a pass.
    let same = async || {
        let real = s.refused(&s.other, &format!("{shelf}/secret-file")).await;
        let invented = s.refused(&s.other, &format!("{shelf}/invented-file")).await;
        assert_eq!(real["code"], "forbidden");
        assert_eq!(real, invented);
    };
    same().await;
    assert_eq!(s.sent().len(), before);

    // Only the owner of the folder can be asked, also when somebody else is an admin.
    let (admin, _) = s.lab.human("ada", "admin").await;
    let ask = json!({ "id": Id::new_v4(), "to": admin, "question": "May I?",
        "open": [{ "kind": "shelf", "name": "Contracts 2026", "level": "look" }],
            "deadline": Utc::now() + TimeDelta::hours(1) });
    s.other
        .op(&s.lab, "request.ask", ask, "asks-0000000000002")
        .await
        .is(403);

    let card = s
        .question("I need the Harbor lease to answer the landlord.")
        .await;
    let shown = s.lab.get(&card, &s.cookie).await.is(200);
    check_page("approve, a folder", &shown);
    assert!(shown.body.contains("Harbor lease") && shown.body.contains("The whole folder"));
    assert!(!shown.body.contains("SHELFWORDS"));
    // Nobody else sees what lies there, and the sign-in of the app decides nothing.
    let peek = s.lab.get(&card, &s.other_cookie).await;
    assert!(!peek.body.contains("Harbor salaries"));
    let id: Id = id_of(&card).parse().unwrap();
    let allow = json!({ "id": id, "expected": "1", "reply": { "type": "allow", "parts": [{ "id": shelf }] } });
    let by_agent = s
        .other
        .op(
            &s.lab,
            "request.answer",
            allow.clone(),
            "allow-000000000001",
        )
        .await;
    assert!(by_agent.status.is_client_error(), "{}", by_agent.body);
    let by_agent = s
        .agent
        .op(&s.lab, "request.answer", allow, "allow-000000000002")
        .await;
    assert!(by_agent.status.is_client_error(), "{}", by_agent.body);

    // Nothing ticked opens nothing, and the list is still there.
    let again = s
        .answer(&card, &[("action", "allow"), ("minutes", "60")])
        .await
        .is(400);
    assert!(
        again.body.contains("Tick what may be read first") && again.body.contains("Harbor lease")
    );
    same().await;
    let pick = format!("{shelf}/harbor-file\tHarbor lease");
    let pick = [
        ("action", "allow"),
        ("minutes", "60"),
        ("pick1", pick.as_str()),
    ];
    s.answer(&card, &pick).await.is(303);

    let (text, failed) = s.read(&s.other, &format!("{shelf}/harbor-file")).await;
    assert!(!failed && text["data"]["text"] == WORDS, "{text}");
    assert!(
        text["data"]["note"]
            .as_str()
            .unwrap()
            .contains("to you alone")
    );
    same().await;
    let found = s.find(&s.other, json!({ "query": "harbor" })).await;
    let refs = found["files"].as_array().unwrap();
    assert_eq!(
        (refs.len(), refs[0]["name"].as_str()),
        (1, Some("Harbor lease"))
    );
    // It was opened to this agent. Another agent of the same person has nothing.
    let third = s
        .lab
        .connect(&s.other_cookie, "Claude Code", "zack-cli")
        .await;
    assert_eq!(
        s.refused(&third, &format!("{shelf}/harbor-file")).await["code"],
        "forbidden"
    );

    // One line for each read, with who, what and when, and never what was in it.
    let reads = "SELECT count(*) FROM file_reads WHERE workspace_id=$1";
    assert_eq!(s.lab.count(reads).await, 3);
    assert_eq!(s.sent().len(), 3);
    let open = "SELECT count(*) FROM pass_uses WHERE workspace_id=$1 AND ended_at IS NULL";
    assert_eq!(s.lab.count(open).await, 0);
    let log = s.lab.get(&page, &s.cookie).await.is(200);
    assert!(
        log.body.contains("Pier 1998") && log.body.contains("agent of ben"),
        "{}",
        log.body
    );
    assert!(!log.body.contains("SHELFWORDS"));

    // The hour is over.
    s.lab
        .exec("UPDATE passes SET created_at=created_at-interval '1 day',until=until-interval '1 day' WHERE workspace_id=$1 AND until IS NOT NULL")
        .await;
    assert_eq!(
        s.refused(&s.other, &format!("{shelf}/harbor-file")).await["code"],
        "forbidden"
    );
    s.nothing_kept(&[]).await;
}

/// A long file comes in pieces that fit. Nothing of it waits on the server for somebody whose access
/// has ended.
#[tokio::test]
async fn a_long_file_comes_in_pieces_and_none_is_kept() {
    let s = Shelves::new().await;
    let long: String = (0..2500).map(|n| format!("\"line\" {n} ü\n")).collect();
    let file = entry("long-file", "Long lease", "text/plain", "top-folder", &long);
    s.google.world().files.push(file);
    for n in 0..60 {
        let id: &'static str = Box::leak(format!("many-{n}").into_boxed_str());
        let name = format!("Harbor {n} {}", "x".repeat(200));
        s.google
            .world()
            .files
            .push(entry(id, &name, "text/plain", "top-folder", "words"));
    }
    let page = s.share().await;
    let shelf = id_of(&page);
    s.press(&page, &[("action", "asks")]).await.is(303);
    let ben = format!("person:{}", s.ben);
    let give = [
        ("action", "give"),
        ("role", ben.as_str()),
        ("minutes", "60"),
    ];
    s.press(&page, &[("action", "me")]).await.is(303);
    s.press(&page, &give).await.is(303);
    let list = s.lab.get("/folders", &s.cookie).await.is(200);
    assert!(list.body.contains(">You and 1 more</span>"));
    let file = format!("{shelf}/long-file");
    let read = async |from: u64| {
        let input = json!({ "op": "file.read", "input": { "ref": file, "from": from } });
        // Not `tool_full`: nothing may point to a place where the rest lies.
        s.other.tool(&s.lab, "/mcp", "zack_read", input).await
    };
    let (mut from, mut all, mut pieces) = (0, String::new(), 0);
    loop {
        let (piece, failed) = read(from).await;
        assert!(!failed && piece["file"].is_null(), "{piece}");
        assert_eq!(piece["data"]["from"], from);
        assert!(piece.to_string().len() <= INLINE_LIMIT);
        all += piece["data"]["text"].as_str().unwrap();
        pieces += 1;
        match piece["data"]["next"].as_u64() {
            Some(next) => from = next,
            None => break,
        }
    }
    assert!(all == long && pieces > 3, "{pieces}");
    let list = json!({ "op": "file.find", "input": { "query": "harbor" } });
    let (list, failed) = s.other.tool(&s.lab, "/mcp", "zack_read", list).await;
    assert!(!failed && list["file"].is_null(), "{list}");
    assert_eq!(
        (&list["data"]["more"], &list["data"]["untrusted"]),
        (&json!(true), &json!(true))
    );
    assert!(!list["data"]["files"].as_array().unwrap().is_empty());

    // "Only me" ends what others got before, and they do not even learn the name any more.
    s.press(&page, &[("action", "me")]).await.is(303);
    let (refused, failed) = read(0).await;
    assert!(
        failed && refused["error"]["code"] == "not_found",
        "{refused}"
    );
    assert!(s.find(&s.other, json!({})).await["folders"].is_null());
    assert!(!s.read(&s.agent, &format!("{shelf}/harbor-file")).await.1);
}

/// A folder that is opened counts for what lies in it now, and ends when its owner says so.
#[tokio::test]
async fn what_leaves_the_folder_is_not_read_any_more() {
    let s = Shelves::new().await;
    let page = s.share().await;
    let shelf = id_of(&page);
    s.press(&page, &[("action", "asks")]).await.is(303);
    let card = s.question("The old piers, please").await;
    let pick = format!("{shelf}/below-folder\tOld");
    s.answer(&card, &[("action", "allow"), ("pick1", &pick)])
        .await
        .is(303);
    let below = format!("{shelf}/below-file");
    assert!(!s.read(&s.other, &below).await.1);
    assert_eq!(
        s.refused(&s.other, &format!("{shelf}/harbor-file")).await["code"],
        "forbidden"
    );
    // Searched only there, whatever else fits.
    let found = s.find(&s.other, json!({ "query": "pier harbor" })).await;
    assert_eq!(found["files"].as_array().unwrap().len(), 1, "{found}");
    let inside = json!({ "folder": format!("{shelf}/below-folder") });
    assert_eq!(
        s.find(&s.other, inside).await["files"][0]["name"],
        "Pier 1998"
    );

    let to = |parent| {
        let mut world = s.google.world();
        world
            .files
            .iter_mut()
            .find(|file| file.id == "below-file")
            .unwrap()
            .parent = parent;
    };
    // Out of the part that was opened, and then out of the folder.
    to("top-folder");
    assert_eq!(s.refused(&s.other, &below).await["code"], "forbidden");
    assert!(!s.read(&s.agent, &below).await.1);
    to("root");
    assert_eq!(s.refused(&s.agent, &below).await["code"], "forbidden");
    to("below-folder");
    assert!(!s.read(&s.other, &below).await.1);

    let pass: Id = sqlx::query_scalar(
        "SELECT id FROM passes WHERE workspace_id=$1 AND to_kind='agent' AND object_kind='shelf' AND ended_at IS NULL",
    )
    .bind(s.lab.ws)
    .fetch_one(&s.lab.pool)
    .await
    .unwrap();
    // Not by somebody else, and at once by the owner.
    let end = [("action", "end"), ("value", &*pass.to_string())];
    assert_ne!(s.press_as(&s.other_cookie, &page, &end).await.status, 303);
    assert!(!s.read(&s.other, &below).await.1);
    s.press(&page, &end).await.is(303);
    assert_eq!(s.refused(&s.other, &below).await["code"], "forbidden");

    // The whole folder, for a person and all their agents, for a day.
    let ben = format!("person:{}", s.ben);
    let give = |minutes| {
        [
            ("action", "give"),
            ("role", ben.as_str()),
            ("minutes", minutes),
        ]
    };
    s.press(&page, &give("0")).await.is(400);
    s.press(&page, &give("1440")).await.is(303);
    assert!(!s.read(&s.other, &format!("{shelf}/secret-file")).await.1);
    s.press(&page, &[("action", "stop")]).await.is(303);
    for who in [&s.agent, &s.other] {
        let refused = s.refused(who, &format!("{shelf}/harbor-file")).await;
        assert_eq!(refused["code"], "not_found");
        assert!(s.find(who, json!({})).await["folders"].is_null());
    }
    assert_eq!(s.google.world().written, 0, "Zack only reads");
}

/// What a sign-in at Google that ends or is renewed means for the folders. The sign-in itself is
/// tested with the services.
#[tokio::test]
async fn a_folder_follows_the_sign_in_of_its_owner() {
    let s = Shelves::new().await;
    let page = s.lab.get("/folders", &s.cookie).await.is(200);
    check_page("folders, no app yet", &page);
    assert!(page.body.contains("Set up Google") && !page.body.contains("Choose a folder"));
    let drive = s.lab.get("/folders/drive", &s.cookie).await.is(200);
    assert!(drive.body.contains("Sign in at Google first"));
    s.app().await;
    // It ends within a minute, so everything here has to renew it.
    s.google.world().lasts = 30;
    s.sign_in().await.is(303);
    let page = s.lab.get("/folders", &s.cookie).await.is(200);
    assert!(page.body.contains("Choose a folder"), "{}", page.body);
    let page = s
        .add("/folders/new?drive=top-folder", "Contracts 2026")
        .await;
    let shelf = id_of(&page).to_owned();
    s.nothing_kept(&[]).await;

    let file = format!("{shelf}/harbor-file");
    s.google.world().lasts = 3600;
    let before = s.google.world().renewals;
    let (a, b, c) = tokio::join!(
        s.read(&s.agent, &file),
        s.read(&s.agent, &file),
        s.read(&s.agent, &file)
    );
    assert!(!a.1 && !b.1 && !c.1, "{a:?} {b:?} {c:?}");
    assert_eq!(s.google.world().renewals, before + 1);
    // Google forgot the token early. It is renewed and the file is read all the same.
    s.google.world().token = "gone".into();
    assert!(!s.read(&s.agent, &file).await.1);

    // The company keeps its app, and the person their sign-in, when an admin puts the values in again.
    s.app().await;
    assert!(!s.read(&s.agent, &file).await.1);
    // Google ends it. The agent says what to do, and nothing of Google's words.
    s.google.world().ended = true;
    s.google.world().token = "gone".into();
    let refused = s.refused(&s.agent, &file).await;
    assert_eq!(refused["code"], "forbidden");
    assert!(
        refused["message"]
            .as_str()
            .unwrap()
            .contains("sign in at Google again"),
        "{refused}"
    );
    let page = s.lab.get("/folders", &s.cookie).await.is(200);
    assert!(page.body.contains("Google ended your sign-in"));
    s.sign_in().await.is(303);
    assert!(!s.read(&s.agent, &file).await.1);
    let out = [("action", "disconnect")];
    let back = s.press("/google/files", &out).await.is(303);
    assert_eq!(back.header("location"), "/folders");
    assert_eq!(s.refused(&s.agent, &file).await["code"], "forbidden");
    s.nothing_kept(&[]).await;
}
/// A folder that Google shows to everybody with the link needs no app and no sign-in.
#[tokio::test]
async fn a_shared_link_works_without_any_sign_in() {
    let s = Shelves::new().await;
    let link = |link| [("action", "link"), ("place", link)];
    s.press(
        "/folders",
        &link("https://example.test/drive/folders/top-folder"),
    )
    .await
    .is(400);
    let to = "https://drive.google.com/drive/folders/top-folder?usp=sharing";
    let next = s.press("/folders", &link(to)).await.is(303);
    assert_eq!(next.header("location"), "/folders/new?link=top-folder");
    let page = s.add(next.header("location"), "Contracts 2026").await;
    let shelf = id_of(&page);
    let found = s.find(&s.agent, json!({ "query": "pier" })).await;
    assert_eq!(found["files"][0]["ref"], format!("{shelf}/below-file"));
    // Google sends a document on to another address of its own.
    let (text, failed) = s.read(&s.agent, &format!("{shelf}/harbor-file")).await;
    assert!(!failed && text["data"]["text"] == WORDS, "{text}");
    assert_eq!(
        s.refused(&s.agent, &format!("{shelf}/other-file")).await["code"],
        "forbidden"
    );
    // Its owner at Google ended it.
    s.google
        .world()
        .files
        .retain(|file| file.id != "top-folder");
    assert_eq!(
        s.refused(&s.agent, &format!("{shelf}/harbor-file")).await["code"],
        "forbidden"
    );
    s.nothing_kept(&[]).await;
}

/// A folder on a computer is read by the listener there, and by no other one.
#[tokio::test]
async fn a_folder_on_a_computer_is_answered_by_that_computer() {
    let s = Shelves::new().await;
    let connection = s.agent.id("connection_id");
    let path = "/home/ada/Contracts";
    let from = |connection: Id| {
        format!("/folders/new?connection={connection}&folder=%2Fhome%2Fada%2FContracts&name=Papers")
    };
    // Nobody shares the computer of somebody else.
    let theirs = s
        .lab
        .get(&from(s.other.id("connection_id")), &s.cookie)
        .await
        .is(200);
    assert!(!theirs.body.contains("Add this folder?"));
    let shared = async |who: &Device| {
        let (token, bearer) = (who.text("access_token"), who.bearer());
        let extra = [("authorization", bearer.as_str())];
        let to = "/api/v1/folders/shared";
        let kind = "application/json";
        let reply = s
            .lab
            .proven(&who.key, "GET", to, kind, String::new(), token, &extra);
        reply.await.is(200).json()
    };
    // `zack share` waits for this. Only the computer itself hears of it.
    assert_eq!(shared(&s.agent).await, json!([]));
    let page = s.add(&from(connection), "Papers").await;
    assert_eq!(shared(&s.agent).await, json!([path]));
    assert_eq!(shared(&s.other).await, json!([]));
    let shelf = id_of(&page);
    let file = format!("{shelf}/2026/Offer.txt");
    let off = s.refused(&s.agent, &file).await;
    assert_eq!(off["code"], "unavailable");

    // What the listener does, by hand. Its own rules are tested in zack-cli.
    let asked = "/api/v1/folders/asked";
    let poll = async |who: &Device| {
        let token = who.text("access_token");
        let bearer = who.bearer();
        let extra = [("authorization", bearer.as_str())];
        let reply = s.lab.proven(
            &who.key,
            "GET",
            asked,
            "application/json",
            String::new(),
            token,
            &extra,
        );
        reply.await.is(200).json()
    };
    let answer = async |who: &Device, job: &Value, outcome: &str, body: String| {
        let to = format!(
            "/api/v1/folders/answer?job={}&outcome={outcome}",
            job["id"].as_str().unwrap()
        );
        let token = who.text("access_token");
        let bearer = who.bearer();
        let extra = [("authorization", bearer.as_str())];
        s.lab
            .proven(
                &who.key,
                "POST",
                &to,
                "application/json",
                body,
                token,
                &extra,
            )
            .await
    };
    // A token without the key of its computer gets no work.
    s.agent.read(&s.lab, asked).await.is(403);
    let entries = |all: &[(&str, bool)]| {
        let one = |(path, folder): &(&str, bool)| json!({ "path": path, "folder": folder, "changed": null });
        let all: Vec<_> = all.iter().map(one).collect();
        json!({ "entries": all, "more": false }).to_string()
    };
    let about = |path: &str| json!({ "about": { "paths": [path] } });
    let offer = "2026/Offer.txt";
    let work = async {
        // The first round tells the server that this computer is on.
        let next = async || {
            let asked = poll(&s.agent).await;
            assert_eq!(asked["shared"], json!([path]));
            asked["job"].clone()
        };
        let say = async |job: &Value, outcome: &str, body: String| {
            answer(&s.agent, job, outcome, body).await.is(200);
        };
        let job = next().await;
        assert_eq!(
            (&job["root"], &job["elsewhere"]),
            (&json!(path), &json!(false))
        );
        assert_eq!(job["want"], about(offer));
        say(&job, "done", entries(&[(offer, false)])).await;
        let job = next().await;
        assert_eq!(job["want"], json!({ "read": { "path": offer } }));
        // Another computer knows the number and answers. Nobody hears it.
        answer(&s.other, &job, "done", "forged".into())
            .await
            .is(200);
        say(&job, "done", WORDS.into()).await;
        // It is not there any more.
        say(&next().await, "done", entries(&[])).await;
        // The computer hears that somebody elsewhere asks. Its own yes is over.
        let job = next().await;
        assert_eq!(job["elsewhere"], true);
        say(&job, "unshared", String::new()).await;
        // A part of it, for a colleague: what it is, twice, and no look into it.
        for _ in 0..2 {
            let job = next().await;
            assert_eq!(job["want"], about("2026"));
            say(&job, "done", entries(&[("2026", true)])).await;
        }
    };
    // An agent of the same person on another computer.
    let far = s.lab.connect(&s.cookie, "Codex", "zack-cli").await;
    s.press(&page, &[("action", "asks")]).await.is(303);
    let reads = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let (text, failed) = s.read(&s.agent, &file).await;
        assert!(!failed && text["data"]["text"] == WORDS, "{text}");
        assert_eq!(s.refused(&s.agent, &file).await["code"], "forbidden");
        let ended = s.refused(&far, &file).await;
        assert_eq!(ended["code"], "forbidden");
        assert!(ended.to_string().contains("not shared on its computer"));
        let sql = "INSERT INTO passes(workspace_id,object_kind,object_id,scope_ref,to_kind,to_actor,level,given_by,decision)
             SELECT $1,'shelf',$2,'2026','agent',$3,'look',$4,'test'";
        sqlx::query(sql)
            .bind(s.lab.ws)
            .bind(shelf.parse::<Id>().unwrap())
            .bind(s.other.id("actor_id"))
            .bind(s.owner)
            .execute(&s.lab.pool)
            .await
            .unwrap();
        let found = s.find(&s.other, json!({ "folder": "Papers" })).await;
        assert_eq!(found["files"][0]["kind"], "folder", "{found}");
        let noted = "SELECT count(*) FROM file_reads WHERE workspace_id=$1";
        let before = s.lab.count(noted).await;
        let refused = s.refused(&s.other, &format!("{shelf}/2026")).await;
        assert!(
            refused.to_string().contains("This is a folder."),
            "{refused}"
        );
        assert_eq!(s.lab.count(noted).await, before);
    };
    tokio::join!(work, reads);
    for away in ["../x", "/etc/passwd", ".ssh/id_ed25519", "a/../../b"] {
        assert_eq!(
            s.refused(&s.agent, &format!("{shelf}/{away}")).await["code"],
            "forbidden"
        );
    }
    // A stop in the browser reaches the computer, which then takes it from its own list.
    s.press(&page, &[("action", "stop")]).await.is(303);
    assert_eq!(shared(&s.agent).await, json!([]));
    s.nothing_kept(&[]).await;
}

/// Meetings become pages where the owner of the folder wants them.
#[tokio::test]
async fn a_meeting_becomes_one_page_and_stays_with_whoever_changes_it() {
    let s = Shelves::new().await;
    let now = Utc::now().format("%Y-%m-%dT%H:%M:%S.000Z").to_string();
    let add = |id, name: &str, mime: &str, text: &str| {
        let mut one = entry(id, name, mime, "top-folder", text);
        one.changed.clone_from(&now);
        s.google.world().files.push(one);
    };
    add(
        "meet-video",
        "Weekly sync - 2026/12/28 10:00 CET - Recording",
        "video/mp4",
        "",
    );
    let page = s.share().await;
    let pages = async || -> Vec<(String, String, String, i64)> {
        sqlx::query_as("SELECT title,markdown,scope,rev FROM pages WHERE workspace_id=$1 AND slug LIKE 'meetings%' ORDER BY title")
            .bind(s.lab.ws)
            .fetch_all(&s.lab.pool)
            .await
            .unwrap()
    };
    let until = async |most: i64| {
        for _ in 0..100 {
            if pages().await.iter().any(|page| page.3 == most) {
                break;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        pages().await
    };
    assert!(
        pages().await.is_empty(),
        "nothing happens before the owner says so"
    );
    let to_me = [("action", "meetings"), ("project", "me")];
    s.press(&page, &to_me).await.is(303);
    let first = until(1).await;
    assert_eq!(first.len(), 1, "{first:?}");
    assert_eq!(first[0].0, "Weekly sync - 2026/12/28 10:00 CET");
    assert_eq!(first[0].2, "private");
    assert!(
        first[0]
            .1
            .contains("[Recording](https://drive.google.com/file/d/meet-video/view)")
    );

    // The transcript comes later. The same page gets it.
    add(
        "meet-words",
        "Weekly sync - 2026/12/28 10:00 CET - Transcript",
        DOC,
        "Ada: we ship on Monday.",
    );
    // By then the recording is no file of the last week any more, and stays on the page. Another
    // meeting that cannot be read keeps this one away from nobody.
    for file in &mut s.google.world().files {
        if file.id == "meet-video" {
            file.changed = "2026-01-01T10:00:00.000Z".into();
        }
    }
    add(
        "meet-lost",
        "A lost one - Transcript",
        "text/plain",
        "FAILS",
    );
    s.press(&page, &to_me).await.is(303);
    let second = until(2).await;
    assert_eq!(second.len(), 1);
    assert!(
        second[0].1.contains("\n> Ada: we ship on Monday.")
            && second[0].1.contains("[Recording](")
            && second[0].1.starts_with("> From Google Meet."),
        "{second:?}"
    );
    // Somebody wrote in it. What comes later leaves it alone.
    s.lab
        .exec("UPDATE pages SET rev=rev+1,markdown='mine' WHERE workspace_id=$1 AND slug LIKE 'meetings%'")
        .await;
    add(
        "meet-notes",
        "Weekly sync - 2026/12/28 10:00 CET - Notes by Gemini",
        DOC,
        "Notes",
    );
    s.press(&page, &to_me).await.is(303);
    tokio::time::sleep(Duration::from_millis(800)).await;
    let third = pages().await;
    assert_eq!((third.len(), third[0].1.as_str()), (1, "mine"));
}
