//! A customer shows us their screen: who can make a link, what it gives away and who sees anything.
//! What two browsers do with it is in scripts/help-test/run.py.
use super::*;
use tokio::net::{TcpListener, TcpStream};

const COMPANY: &str = "Example Software GmbH";

struct Desk {
    lab: Lab,
    cookie: String,
    agent: Device,
}
impl Desk {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (_, cookie) = lab.owner().await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        Self { lab, cookie, agent }
    }
    async fn make(&self, cookie: &str, more: &[(&str, &str)]) -> Res {
        let csrf = self.lab.get("/help", cookie).await.is(200).hidden("csrf");
        let mut fields = vec![("csrf", csrf.as_str()), ("action", "make")];
        if !more.iter().any(|(name, _)| *name == "name") {
            fields.push(("name", COMPANY));
        }
        fields.extend(more);
        self.lab.submit("/help", cookie, &fields).await
    }
    /// The path of our page and that of the customer.
    async fn link(&self, more: &[(&str, &str)]) -> (String, String) {
        let ours = self.make(&self.cookie, more).await.is(303);
        let ours = ours.header("location").to_owned();
        let page = self.lab.get(&ours, &self.cookie).await.is(200);
        check_page("help, link", &page);
        let link = page.body.split("data-link>").nth(1).unwrap();
        let link = link.split('<').next().unwrap();
        (ours, link.strip_prefix(ORIGIN).unwrap().into())
    }
    async fn guest(&self, path: &str, language: &str) -> Res {
        let request = Request::get(path).header(header::ACCEPT_LANGUAGE, language);
        self.lab.send(request.body(Body::empty()).unwrap()).await
    }
    async fn look(&self) -> (Value, bool) {
        self.look_at(json!({})).await
    }
    async fn look_at(&self, input: Value) -> (Value, bool) {
        let look = json!({ "op": "help.look", "input": input });
        self.agent.tool(&self.lab, "/mcp", "zack_read", look).await
    }
    /// The same router behind a real port, for the WebSockets.
    async fn listen(&self) -> SocketAddr {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        tokio::spawn(axum::serve(listener, self.lab.router.clone()).into_future());
        address
    }
    /// A customer who shows something. It is no browser, so it can also do what our page never does.
    async fn shows(&self, at: SocketAddr, link: &str, agents: bool) -> Wire {
        let mut wire = Wire::show(at, &link[1..]).await.unwrap();
        let hello = json!({ "code": &link[1..], "minutes": 30, "agents": agents });
        wire.say(&hello.to_string()).await;
        let news = wire.news(|n| n["token"].is_string() || n["end"].is_string());
        assert!(news.await["token"].is_string(), "{link}");
        wire
    }
    /// What an agent gets when this customer answers its question with this picture.
    async fn picture(&self, input: Value, customer: &mut Wire, mark: u8) -> Vec<u8> {
        let (bearer, body) = (self.agent.bearer(), input.to_string());
        let extra = [("authorization", bearer.as_str())];
        let (kind, token) = ("application/json", self.agent.text("access_token"));
        let (key, path) = (&self.agent.key, "/api/v1/help/look");
        let asked = self
            .lab
            .proven(key, "POST", path, kind, body, token, &extra);
        let (reply, ()) = tokio::join!(asked, async {
            let news = customer.news(|n| n["look"].is_u64()).await;
            let n = news["look"].as_u64().unwrap() as u32;
            customer.send(2, &jpeg(n, mark)).await;
        });
        let reply = reply.is(200).json();
        let picture = reply["data"]["picture"]["base64"].as_str().unwrap();
        base64::Engine::decode(&base64::engine::general_purpose::STANDARD, picture).unwrap()
    }
    async fn watch(&self, at: SocketAddr, ours: &str) -> Wire {
        let cookie = format!("Cookie: {}\r\n", self.cookie);
        Wire::open(at, &format!("/api/v1{ours}/watch"), &cookie)
            .await
            .unwrap()
    }
    async fn end(&self, cookie: &str, ours: &str) {
        let csrf = self.lab.get("/access", cookie).await.is(200).hidden("csrf");
        let end = end_of(ours);
        let end = [("csrf", csrf.as_str()), ("action", &end)];
        self.lab.submit("/access", cookie, &end).await.is(303);
    }
}

/// One end of a WebSocket, written out by hand.
struct Wire {
    socket: TcpStream,
    /// A page that is gone does not answer a ping.
    dead: bool,
}
impl Wire {
    /// The status instead, if the server does not want it.
    async fn open(at: SocketAddr, path: &str, more: &str) -> Result<Self, u16> {
        let mut socket = TcpStream::connect(at).await.unwrap();
        let hello = format!(
            "GET {path} HTTP/1.1\r\nHost: {at}\r\nOrigin: {ORIGIN}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n{more}\r\n"
        );
        socket.write_all(hello.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(socket.read_u8().await.unwrap());
        }
        let status = std::str::from_utf8(&head[9..12]).unwrap().parse().unwrap();
        let dead = false;
        (status == 101)
            .then_some(Self { socket, dead })
            .ok_or(status)
    }
    /// `pass` is what our page puts beside its hello.
    async fn show(at: SocketAddr, pass: &str) -> Result<Self, u16> {
        let pass = format!("Sec-WebSocket-Protocol: zack, {pass}\r\n");
        Self::open(at, "/api/v1/help/show", &pass).await
    }
    /// The server may have hung up already. Whoever reads next finds out.
    async fn send(&mut self, kind: u8, data: &[u8]) {
        let mut frame = vec![0x80 | kind];
        match data.len() {
            n @ 0..126 => frame.push(0x80 | n as u8),
            n @ 126..65536 => {
                frame.push(0x80 | 126);
                frame.extend((n as u16).to_be_bytes());
            }
            n => {
                frame.push(0x80 | 127);
                frame.extend((n as u64).to_be_bytes());
            }
        }
        frame.extend([0; 4]);
        frame.extend(data);
        let _ = self.socket.write_all(&frame).await;
    }
    async fn say(&mut self, text: &str) {
        self.send(1, text.as_bytes()).await;
    }
    /// The next message with something in it. `None` when it is closed.
    async fn next(&mut self) -> Option<(u8, Vec<u8>)> {
        loop {
            let kind = self.socket.read_u8().await.ok()? & 15;
            let size = match self.socket.read_u8().await.ok()? {
                126 => self.socket.read_u16().await.ok()?.into(),
                127 => self.socket.read_u64().await.ok()?,
                n => n.into(),
            };
            let mut data = vec![0; usize::try_from(size).unwrap()];
            self.socket.read_exact(&mut data).await.ok()?;
            match kind {
                8 => return None,
                9 if !self.dead => self.send(10, &data).await,
                1 | 2 => return Some((kind, data)),
                _ => {}
            }
        }
    }
    async fn within(&mut self, seconds: u64) -> Option<(u8, Vec<u8>)> {
        tokio::time::timeout(Duration::from_secs(seconds), self.next())
            .await
            .expect("nothing came")
    }
    /// What the server says, up to the message that `is` waits for.
    async fn news(&mut self, is: impl Fn(&Value) -> bool) -> Value {
        loop {
            let (kind, data) = self.within(16).await.expect("still open");
            if kind == 1 {
                let news = serde_json::from_slice(&data).unwrap();
                if is(&news) {
                    return news;
                }
            }
        }
    }
    async fn closes(&mut self) {
        while self.within(5).await.is_some() {}
    }
}
/// The head of a WebP picture of this size. Nobody here looks at the rest.
fn webp(width: u32, height: u32) -> Vec<u8> {
    let mut tile = b"RIFF\x20\0\0\0WEBPVP8L\x14\0\0\0\x2f".to_vec();
    tile.extend(((width - 1) | (height - 1) << 14).to_le_bytes());
    tile.resize(40, 7);
    tile
}
/// A picture of 256 x 128 with these parts.
fn frame(count: u16, tiles: &[(u16, u16, u32, &[u8])]) -> Vec<u8> {
    let mut out = vec![1];
    for n in [256, 128, count] {
        out.extend(n.to_be_bytes());
    }
    for (x, y, size, data) in tiles {
        out.extend(x.to_be_bytes());
        out.extend(y.to_be_bytes());
        out.extend(size.to_be_bytes());
        out.extend(*data);
    }
    out
}
/// A JPEG as far as anybody here reads it, answering the request `n`.
fn jpeg(n: u32, mark: u8) -> Vec<u8> {
    let mut out = vec![2];
    out.extend(n.to_be_bytes());
    out.extend([
        0xFF, 0xD8, 0xFF, 0xC0, 0, 11, 8, 0, 100, 0, 200, 1, 1, 0x11, 0,
    ]);
    out.extend([mark; 20]);
    out
}

#[tokio::test]
async fn the_page_of_the_customer_says_who_asks_and_uses_nothing_up() {
    let desk = Desk::new().await;
    let (ours, link) = desk.link(&[("told", "agents")]).await;
    // `/BCDF-1234`, short enough to say.
    assert_eq!(link.len(), 10, "{link}");
    let german = [
        "<h1>mara möchte Ihren Bildschirm sehen</h1>",
        COMPANY,
        "<b>127.0.0.1:3000</b>",
        "Dann schließen Sie diese Seite.",
        "Was er sieht, geht an einen KI-Anbieter.",
        "Bildschirm zeigen, 30 Minuten",
        "In Safari funktioniert es nicht.",
    ];
    for _ in 0..3 {
        let page = desk.guest(&link, "de-DE,de;q=0.9").await.is(200);
        check_page("help, customer", &page);
        for words in german {
            assert!(page.body.contains(words), "{words}");
        }
    }
    let page = desk.guest(&link, "en-GB").await.is(200);
    check_page("help, customer in English", &page);
    assert!(page.body.contains("would like to see your screen"));
    // A box that somebody else ticked is no consent.
    assert!(!page.body.contains(" checked"));
    // However it is typed, and whatever a program does with it.
    let typed = link.to_lowercase().replace('-', "");
    desk.guest(&typed, "en").await.is(200);
    let post = Request::post(&link).header(header::CONTENT_TYPE, FORM);
    let post = desk
        .lab
        .send(post.body(Body::from("action=allow")).unwrap());
    post.await.is(404);
    desk.guest(&link, "en").await.is(200);

    // Without the tick on our side nobody is asked about agents.
    let (_, plain) = desk.link(&[]).await;
    assert!(!desk.guest(&plain, "de").await.body.contains("KI-Anbieter"));

    // A guessed code, an ended link and one of nobody read the same.
    let guessed = desk.guest("/BCDF-0000", "de").await.is(404);
    check_page("help, no link", &guessed);
    let csrf = desk.lab.get("/access", &desk.cookie).await.hidden("csrf");
    let end = end_of(&ours);
    let end = [("csrf", csrf.as_str()), ("action", &end)];
    desk.lab.submit("/access", &desk.cookie, &end).await.is(303);
    let ended = desk.guest(&link, "de").await.is(404);
    assert_eq!(ended.body, guessed.body);
    assert_eq!(
        desk.lab
            .count("SELECT count(*) FROM visits WHERE workspace_id=$1")
            .await,
        0
    );
}

#[tokio::test]
async fn only_a_person_in_their_browser_makes_a_link_and_only_they_use_it() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    check_page("help, sign in", &lab.get("/help", "").await.is(200));
    // The first one names the company, everybody after that finds it filled in.
    assert!(!lab.get("/help", &desk.cookie).await.body.contains(COMPANY));
    desk.make(&desk.cookie, &[("name", "a\u{202e}b")])
        .await
        .is(400);
    let (ours, _) = desk.link(&[]).await;
    let page = lab.get("/help", &desk.cookie).await.is(200);
    check_page("help", &page);
    // Without a live connection the page still ends it, where everything ends.
    let failed = lab.get(&ours, &desk.cookie).await.is(200).body;
    let failed = failed.split_once("data-view=\"failed\"").unwrap().1;
    assert!(failed.contains("action=\"/access\""), "{failed}");
    assert!(failed.contains(&end_of(&ours)), "{failed}");
    assert!(page.body.contains(COMPANY));
    let page = lab.get("/access", &desk.cookie).await.is(200);
    check_page("access, a visitor", &page);
    assert!(page.body.contains("Waits for the customer"));

    // An agent opens none of the pages, with its token it is nobody there.
    for path in ["/help", &ours] {
        let page = desk.agent.read(lab, path).await;
        assert!(
            page.body.contains("Your email<input"),
            "{path}: {}",
            page.body
        );
    }
    let watch = format!("/api/v1{ours}/watch");
    desk.agent.read(lab, &watch).await.is(403);
    lab.get(&watch, "").await.is(401);

    // Somebody else of us neither sees it nor ends it.
    let (_, email) = lab.human("noor", "admin").await;
    let noor = lab.sign_in(&email).await;
    lab.get(&ours, &noor).await.is(404);
    lab.get(&watch, &noor).await.is(404);
    let page = lab.get("/access", &noor).await.is(200);
    assert!(!page.body.contains("Waits for the customer"));
    // With nothing to end there is no form, and the one of another page does not count.
    let csrf = lab.get("/help", &noor).await.hidden("csrf");
    let end = end_of(&ours);
    let end = [("csrf", csrf.as_str()), ("action", &end)];
    lab.submit("/access", &noor, &end).await.is(403);
    lab.get(&ours, &desk.cookie).await.is(200);
    // Nor with the form of somebody else.
    let forged = [
        ("csrf", csrf.as_str()),
        ("action", "make"),
        ("name", COMPANY),
    ];
    lab.submit("/help", &desk.cookie, &forged).await.is(403);

    // Ten at a time.
    for _ in 1..10 {
        desk.make(&desk.cookie, &[]).await.is(303);
    }
    desk.make(&desk.cookie, &[]).await.is(429);
}

#[tokio::test]
async fn help_names_a_contact_only_to_those_who_may_read_it() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let project = Id::new_v4();
    let save = json!({ "id": project, "expected": "0", "name": "Till", "slug": "till", "tier": "firma",
        "health": "unknown", "archived": false });
    lab.browser_op(&desk.cookie, "project.save", &save)
        .await
        .is(200);
    let (contact, private) = (Id::new_v4(), Id::new_v4());
    let (_, email) = lab.human("noor", "member").await;
    let noor = lab.sign_in(&email).await;
    let open =
        json!({ "id": contact, "expected": "0", "project": project, "name": "Praxis am Markt" });
    lab.browser_op(&desk.cookie, "contact.save", &open)
        .await
        .is(200);
    let hidden = json!({ "id": private, "expected": "0", "project": project, "name": "Quiet lead", "scope": "private" });
    lab.browser_op(&noor, "contact.save", &hidden).await.is(200);

    let page = lab
        .get(&format!("/help?contact={contact}"), &desk.cookie)
        .await;
    assert!(page.is(200).body.contains("For <b>Praxis am Markt</b>"));
    let page = lab
        .get(&format!("/help?contact={private}"), &desk.cookie)
        .await;
    assert!(!page.is(200).body.contains("Quiet lead"));
    desk.make(&desk.cookie, &[("key", &private.to_string())])
        .await
        .is(404);
    // The customer does not read what we call them.
    let (_, link) = desk.link(&[("key", &contact.to_string())]).await;
    assert!(
        !desk
            .guest(&link, "de")
            .await
            .is(200)
            .body
            .contains("Praxis am Markt")
    );
}

#[tokio::test]
async fn an_agent_is_told_why_it_sees_nothing() {
    let desk = Desk::new().await;
    desk.link(&[("told", "agents")]).await;
    // The link alone shows nothing.
    let (answer, failed) = desk.look().await;
    assert!(failed);
    assert_eq!(answer["error"]["code"], "not_found");
    let next = answer["error"]["next_step"].as_str().unwrap();
    assert!(next.contains("The customer has to allow it"), "{next}");
    // The same for the command, and in the list of what there is.
    let (bearer, body) = (desk.agent.bearer(), "{}".to_owned());
    let extra = [("authorization", bearer.as_str())];
    let (kind, token) = ("application/json", desk.agent.text("access_token"));
    let path = "/api/v1/help/look";
    let asked = desk
        .lab
        .proven(&desk.agent.key, "POST", path, kind, body, token, &extra);
    asked.await.is(404);
    let write = json!({ "op": "help.look", "input": {}, "idempotency_key": "look-write-0001" });
    assert!(
        desk.agent
            .tool(&desk.lab, "/mcp", "zack_write", write)
            .await
            .1
    );
    let bad = json!({ "op": "help.look", "input": { "pointer": true } });
    let (answer, _) = desk.agent.tool(&desk.lab, "/mcp", "zack_read", bad).await;
    assert_eq!(answer["error"]["code"], "invalid_input");
}

/// The three doors a browser opens without asking anybody are closed for pages of others.
#[tokio::test]
async fn no_page_of_others_opens_a_socket() {
    let desk = Desk::new().await;
    let (ours, _) = desk.link(&[]).await;
    for path in ["/api/v1/help/show".into(), format!("/api/v1{ours}/watch")] {
        for origin in ["https://elsewhere.example", "null"] {
            let request = Request::get(&path)
                .header(header::COOKIE, &desk.cookie)
                .header(header::ORIGIN, origin)
                .header(header::CONNECTION, "upgrade")
                .header(header::UPGRADE, "websocket")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==");
            let reply = desk.lab.send(request.body(Body::empty()).unwrap()).await;
            assert_eq!(reply.status, 403, "{path} from {origin}: {}", reply.body);
        }
    }
}

/// What the button of Access says about a visit, from the address of its page.
fn end_of(ours: &str) -> String {
    let id = ours.strip_prefix("/help/").unwrap();
    format!("end:visit:{id}:{id}")
}

#[tokio::test]
async fn invited_link_dies_when_inviter_signs_out_or_is_removed() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let at = desk.listen().await;
    let (person, email) = lab.human("noor", "member").await;
    for way in ["signs out", "is signed out elsewhere", "is removed"] {
        let cookie = lab.sign_in(&email).await;
        let ours = desk.make(&cookie, &[]).await.is(303);
        let page = lab.get(ours.header("location"), &cookie).await.is(200);
        let link = page.body.split("data-link>").nth(1).unwrap();
        let link = link.split('<').next().unwrap().strip_prefix(ORIGIN);
        let link = link.unwrap();
        desk.guest(link, "de").await.is(200);
        match way {
            "signs out" => {
                let csrf = lab.get("/", &cookie).await.is(200).hidden("csrf");
                let out = lab.submit("/logout", &cookie, &[("csrf", &csrf)]).await;
                out.is(303);
            }
            "is removed" => {
                let path = format!("/people/{person}");
                let csrf = lab.get(&path, &desk.cookie).await.is(200).hidden("csrf");
                let remove = [("csrf", csrf.as_str()), ("action", "remove")];
                lab.submit(&path, &desk.cookie, &remove).await.is(303);
            }
            // Another process did it, and nothing told this one.
            _ => {
                sqlx::query("UPDATE connections SET revoked_at=now() WHERE actor_id=$1 AND revoked_at IS NULL")
                    .bind(person)
                    .execute(&lab.pool)
                    .await
                    .unwrap();
            }
        }
        // Whoever had the page open already presses the button now.
        let mut wire = Wire::show(at, &link[1..]).await.unwrap();
        wire.say(&json!({ "code": &link[1..], "minutes": 30 }).to_string())
            .await;
        let news = wire.news(|n| !n["end"].is_null() || !n["token"].is_null());
        assert_eq!(news.await, json!({ "end": "gone" }), "{way}");
        desk.guest(link, "de").await.is(404);
        let count = "SELECT count(*) FROM visits WHERE workspace_id=$1";
        assert_eq!(lab.count(count).await, 0, "{way}");
    }
}

#[tokio::test]
async fn unauthenticated_show_sockets_and_slow_watcher_stay_bounded() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let (ours, link) = desk.link(&[]).await;
    // Somebody without a code opens one socket after the other and says nothing.
    let mut quiet = Vec::new();
    let mut refused = 0;
    for _ in 0..32 {
        match Wire::show(at, "BCDF-0000").await {
            Ok(wire) => quiet.push(wire),
            Err(status) => {
                assert!([429, 503].contains(&status), "{status}");
                refused += 1;
            }
        }
    }
    assert_eq!((quiet.len(), refused), (16, 16));
    // Before the code is checked a message is small.
    quiet[0].say(&"x".repeat(2000)).await;
    let answer = quiet[0].news(|n| !n["visit"].is_null() || n["end"] == "gone");
    assert!(answer.await["visit"].is_null());
    quiet[0].closes().await;
    // That keeps nobody out who has a link.
    let mut customer = desk.shows(at, &link, false).await;
    drop(quiet);

    // Four windows of ours, the fifth reads why.
    let mut windows = Vec::new();
    for _ in 0..4 {
        let mut window = desk.watch(at, &ours).await;
        window.news(|n| n["stage"] == "live").await;
        windows.push(window);
    }
    let mut fifth = desk.watch(at, &ours).await;
    fifth.news(|n| n["stage"] == "full").await;
    fifth.closes().await;
    customer.news(|n| n["watching"] == 4).await;

    // Twenty presses at the same moment make ten links in all.
    let csrf = desk.lab.get("/help", &desk.cookie).await.hidden("csrf");
    let make = [("csrf", csrf.as_str()), ("action", "make")];
    let press = || desk.lab.submit("/help", &desk.cookie, &make);
    let presses: [_; 20] = std::array::from_fn(|_| press());
    let made = futures_util::future::join_all(presses).await;
    let made = made.iter().filter(|r| r.status == 303).count();
    assert_eq!(made, 9);
}

#[tokio::test]
async fn a_full_server_says_so_and_keeps_the_link() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let at = desk.listen().await;
    let mut open = Vec::new();
    let mut last = String::new();
    'all: for n in 0.. {
        let (_, email) = lab.human(&format!("helper{n}"), "admin").await;
        let cookie = lab.sign_in(&email).await;
        for _ in 0..10 {
            let ours = desk.make(&cookie, &[]).await.is(303);
            let page = lab.get(ours.header("location"), &cookie).await.is(200);
            let link = page.body.split("data-link>").nth(1).unwrap();
            let link = link.split('<').next().unwrap();
            last = link.strip_prefix(ORIGIN).unwrap().into();
            if open.len() == 32 {
                break 'all;
            }
            open.push(desk.shows(at, &last, false).await);
        }
    }
    let knock = async || {
        let mut wire = Wire::show(at, &last[1..]).await.unwrap();
        let hello = json!({ "code": &last[1..], "minutes": 30 });
        wire.say(&hello.to_string()).await;
        wire.news(|n| !n["end"].is_null() || !n["token"].is_null())
            .await
    };
    assert_eq!(knock().await, json!({ "end": "full" }));
    let page = desk.guest(&last, "de").await.is(200);
    assert!(page.body.contains("Gerade zeigen zu viele Menschen"));
    // Somebody else is done, and there is room.
    open.pop().unwrap().say(r#"{"say":"end"}"#).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(knock().await["token"].is_string());
}

#[tokio::test]
async fn member_cannot_change_workspace_company() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let (_, link) = desk.link(&[]).await;
    let page = desk.guest(&link, "de").await.is(200);
    // Who says it stands beside it, and so does what nobody can choose.
    assert!(page.body.contains("<dt>Firma, nach Angabe von mara</dt>"));
    assert!(page.body.contains(COMPANY) && page.body.contains("<b>127.0.0.1:3000</b>"));

    let (_, email) = lab.human("noor", "member").await;
    let noor = lab.sign_in(&email).await;
    let page = lab.get("/help", &noor).await.is(200);
    assert!(page.body.contains(COMPANY) && !page.body.contains("name=\"name\""));
    let csrf = page.hidden("csrf");
    let company = async || -> String {
        sqlx::query_scalar("SELECT company FROM workspaces WHERE id=$1")
            .bind(lab.ws)
            .fetch_one(&lab.pool)
            .await
            .unwrap()
    };
    for (action, status) in [("make", 303), ("company", 403)] {
        let fake = [
            ("csrf", csrf.as_str()),
            ("action", action),
            ("name", "Fake Bank"),
        ];
        let reply = lab.submit("/help", &noor, &fake).await.is(status);
        assert_eq!(company().await, COMPANY);
        if action == "make" {
            let ours = lab.get(reply.header("location"), &noor).await.is(200);
            let link = ours.body.split("data-link>").nth(1).unwrap();
            let link = link.split('<').next().unwrap().strip_prefix(ORIGIN);
            let page = desk.guest(link.unwrap(), "de").await.is(200);
            assert!(page.body.contains(COMPANY) && !page.body.contains("Fake Bank"));
        }
    }
    // An invitation of an owner does not change it either. That has a button of its own.
    desk.make(&desk.cookie, &[("name", "Other")]).await.is(303);
    assert_eq!(company().await, COMPANY);
    let csrf = lab.get("/help", &desk.cookie).await.hidden("csrf");
    let change = [
        ("csrf", csrf.as_str()),
        ("action", "company"),
        ("name", "Example Holding"),
    ];
    lab.submit("/help", &desk.cookie, &change).await.is(303);
    assert_eq!(company().await, "Example Holding");
}

#[tokio::test]
async fn create_end_churn_is_throttled_and_desk_is_bounded() {
    let desk = Desk::new().await;
    let mut made = 0;
    for _ in 0..70 {
        let reply = desk.make(&desk.cookie, &[]).await;
        if reply.status == 429 {
            assert!(reply.body.contains("many links in a short time"));
            break;
        }
        desk.end(&desk.cookie, reply.is(303).header("location"))
            .await;
        made += 1;
    }
    assert_eq!(made, 60);
}

#[tokio::test]
async fn hostile_tile_count_and_truncated_frame_are_rejected() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let tile = webp(128, 128);
    let size = tile.len() as u32;
    let two = frame(2, &[(0, 0, size, &tile), (128, 0, size, &tile)]);
    let mut screen = two.clone();
    screen[1..3].copy_from_slice(&3841_u16.to_be_bytes());
    let mut empty = two.clone();
    empty[1..5].fill(0);
    let (bomb, wide) = (webp(16_000, 16_000), webp(129, 128));
    let hostile = [
        ("too many tiles", frame(5000, &[(0, 0, size, &tile)])),
        ("no tile", frame(0, &[])),
        (
            "longer than what is left",
            frame(1, &[(0, 0, size + 1, &tile)]),
        ),
        ("something after the end", [two.clone(), vec![0]].concat()),
        ("one tile less than it says", two[..two.len() - 48].to_vec()),
        ("outside", frame(1, &[(256, 0, size, &tile)])),
        ("over the edge", frame(1, &[(128, 0, size, &wide)])),
        ("a bomb", frame(1, &[(0, 0, size, &bomb)])),
        ("no picture", frame(1, &[(0, 0, 40, &[7; 40])])),
        ("a screen that is too large", screen),
        ("a screen of nothing", empty),
        ("only a head", vec![1, 0]),
        ("an unknown kind", vec![9; 100]),
    ];
    let (ours, link) = desk.link(&[]).await;
    let mut customer = desk.shows(at, &link, false).await;
    let mut window = desk.watch(at, &ours).await;
    window.news(|n| n["stage"] == "live").await;
    customer.send(2, &two).await;
    let good = loop {
        let (kind, data) = window.within(5).await.unwrap();
        if kind == 2 {
            break data;
        }
    };
    assert_eq!(good, two);
    desk.end(&desk.cookie, &ours).await;
    for (what, bad) in hostile {
        let (ours, link) = desk.link(&[]).await;
        let mut customer = desk.shows(at, &link, false).await;
        let mut window = desk.watch(at, &ours).await;
        window.news(|n| n["stage"] == "live").await;
        customer.send(2, &bad).await;
        customer.closes().await;
        // Our page hears that the line is gone, and nothing of what was in it.
        loop {
            let (kind, data) = window.within(5).await.unwrap();
            assert_eq!(kind, 1, "{what}");
            let news: Value = serde_json::from_slice(&data).unwrap();
            if news["away"] == true {
                break;
            }
        }
        desk.end(&desk.cookie, &ours).await;
    }
}

/// Two customers at the same time, and every answer belongs to the question it was asked for.
#[tokio::test]
async fn an_agent_names_the_screen_and_gets_only_the_picture_it_asked_for() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let (ours_a, link_a) = desk.link(&[("told", "agents")]).await;
    let (ours_b, link_b) = desk.link(&[("told", "agents")]).await;
    let mut a = desk.shows(at, &link_a, true).await;
    let mut b = desk.shows(at, &link_b, true).await;
    let (answer, failed) = desk.look().await;
    assert!(failed, "{answer}");
    let text = answer["error"].to_string();
    let id = |ours: &str| ours.strip_prefix("/help/").unwrap().to_owned();
    assert_eq!(answer["error"]["code"], "invalid_input", "{text}");
    assert!(
        text.contains("Which one") && text.contains(&id(&ours_a)) && text.contains(&id(&ours_b))
    );

    let asked = json!({ "visit": id(&ours_b) });
    let (answer, ()) = tokio::join!(desk.look_at(asked.clone()), async {
        let n = b.news(|n| n["look"].is_u64()).await["look"]
            .as_u64()
            .unwrap() as u32;
        // What belongs to an earlier question or to none answers nothing.
        b.send(2, &jpeg(n - 1, 0x0A)).await;
        b.send(2, &jpeg(n + 1, 0x0C)).await;
        b.send(2, &jpeg(n, 0x0B)).await;
        b.news(|n| n["looked"] == true).await;
    });
    assert!(!answer.1, "{}", answer.0);
    let seen = answer.0.to_string();
    assert!(seen.contains(&id(&ours_b)) && !seen.contains(&id(&ours_a)));
    let picture = desk.picture(asked.clone(), &mut b, 0x0D).await;
    assert_eq!(picture.last(), Some(&0x0D));
    // A had no part in it.
    a.say(r#"{"say":"here"}"#).await;
    let news = a.news(|n| n["look"].is_u64() || n["here"] == true).await;
    assert_eq!(news["here"], true);

    // The yes is taken back while an agent waits, and given again: that question is over.
    let (answer, ()) = tokio::join!(desk.look_at(asked), async {
        let n = b.news(|n| n["look"].is_u64()).await["look"]
            .as_u64()
            .unwrap() as u32;
        b.say(r#"{"say":"agents","may":false}"#).await;
        b.say(r#"{"say":"agents","may":true}"#).await;
        b.send(2, &jpeg(n, 0x0B)).await;
    });
    assert!(answer.1, "{}", answer.0);
    assert_eq!(answer.0["error"]["code"], "not_found");

    // One is over. Then there is nothing to choose.
    b.say(r#"{"say":"end"}"#).await;
    b.closes().await;
    let picture = desk.picture(json!({}), &mut a, 0x0A).await;
    assert_eq!(picture.last(), Some(&0x0A));
}

#[tokio::test]
async fn a_dead_window_of_ours_does_not_count_as_somebody_who_looks() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let (ours, link) = desk.link(&[]).await;
    let mut customer = desk.shows(at, &link, false).await;
    let mut window = desk.watch(at, &ours).await;
    window.news(|n| n["stage"] == "live").await;
    // Open is not the same as having seen something.
    let news = customer.news(|n| n["watching"] == 1).await;
    assert_eq!(news["seeing"], 0);
    let tile = webp(256, 128);
    let picture = frame(1, &[(0, 0, tile.len() as u32, &tile)]);
    customer.send(2, &picture).await;
    customer.say(r#"{"say":"sent","n":7}"#).await;
    window.news(|n| n["done"] == 7).await;
    window.say("7").await;
    let news = customer.news(|n| n["seeing"] == 1).await;
    assert_eq!(news["seen"], 7);
    // Its computer sleeps: the line stays open and nobody answers.
    window.dead = true;
    let began = std::time::Instant::now();
    let heart = async {
        loop {
            customer.say(r#"{"say":"here"}"#).await;
            let news = customer.news(|n| !n["here"].is_null() || n["watching"] == 0);
            if news.await["watching"] == 0 {
                break;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };
    let hears = async { while window.next().await.is_some() {} };
    tokio::join!(heart, hears);
    assert!(began.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn ended_page_does_not_claim_nothing_stored_after_ai_looked() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let (ours, link) = desk.link(&[("told", "agents")]).await;
    let words = [
        (
            "de",
            "Zack speichert keine Bildschirmbilder.",
            "bei ihm und bei seinem Anbieter",
        ),
        (
            "en",
            "Zack does not save screen pictures.",
            "may stay with its provider",
        ),
    ];
    for (language, none, agent) in words {
        for path in [&link, &ours] {
            let request = Request::get(path)
                .header(header::ACCEPT_LANGUAGE, language)
                .header(header::COOKIE, &desk.cookie);
            let page = desk.lab.send(request.body(Body::empty()).unwrap()).await;
            let page = page.is(200).body;
            assert!(page.contains(none), "{language} {path}");
            // Shown once an agent got a picture, see scripts/help-test.
            let own = page.split("data-given hidden>").nth(1).unwrap();
            assert!(own.split('<').next().unwrap().contains(agent), "{language}");
            for claim in [
                "wurde gespeichert",
                "was stored",
                "None of it",
                "note is on",
            ] {
                assert!(!page.contains(claim), "{claim}");
            }
        }
    }
    let mut customer = desk.shows(at, &link, true).await;
    let mut window = desk.watch(at, &ours).await;
    let news = window.news(|n| n["stage"] == "live").await;
    assert_eq!(news["looked"], false);
    desk.picture(json!({}), &mut customer, 1).await;
    window.news(|n| n["looked"] == true).await;
    customer.say(r#"{"say":"end"}"#).await;
    let news = window.news(|n| n["stage"] == "ended").await;
    assert_eq!(news["looked"], true);
}

#[tokio::test]
async fn an_agent_does_not_learn_which_private_contact_it_is() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let at = desk.listen().await;
    let (project, contact) = (Id::new_v4(), Id::new_v4());
    let save = json!({ "id": project, "expected": "0", "name": "Till", "slug": "till", "tier": "firma",
        "health": "unknown", "archived": false });
    let saved = lab.browser_op(&desk.cookie, "project.save", &save).await;
    saved.is(200);
    let save = json!({ "id": contact, "expected": "0", "project": project, "name": "Quiet lead", "scope": "private" });
    let saved = lab.browser_op(&desk.cookie, "contact.save", &save).await;
    saved.is(200);
    let key = contact.to_string();
    let (ours, link) = desk.link(&[("told", "agents"), ("key", &key)]).await;
    let mut customer = desk.shows(at, &link, true).await;
    let asked = json!({ "op": "help.look", "input": {} });
    let (reply, ()) = tokio::join!(desk.agent.tool(lab, "/mcp", "zack_read", asked), async {
        let n = customer.news(|n| n["look"].is_u64()).await["look"].clone();
        let n = n.as_u64().unwrap() as u32;
        customer.send(2, &jpeg(n, 1)).await;
    });
    assert!(!reply.1, "{}", reply.0);
    assert!(!reply.0.to_string().contains(&key), "{}", reply.0);
    // The way to the next link keeps the contact.
    let page = lab.get(&ours, &desk.cookie).await.is(200);
    assert!(page.body.contains(&format!("href=\"/help?contact={key}\"")));
}

#[tokio::test]
async fn our_pages_speak_the_language_of_the_helper() {
    let desk = Desk::new().await;
    let (ours, link) = desk.link(&[]).await;
    let read = async |path: &str, language: &str| {
        let request = Request::get(path)
            .header(header::ACCEPT_LANGUAGE, language)
            .header(header::COOKIE, &desk.cookie);
        let page = desk.lab.send(request.body(Body::empty()).unwrap()).await;
        check_page("help, ours", &page);
        page.is(200).body
    };
    let whole = format!("<p class=\"code\">127.0.0.1:3000{link}</p>");
    for (language, start, sent, call) in [
        (
            "de-AT,de;q=0.9",
            "<h1>Einem Kunden helfen</h1>",
            "<h1>Schick diesen Link</h1>",
            "Diese ganze Adresse im Browser eintippen",
        ),
        (
            "en",
            "<h1>Help a customer</h1>",
            "<h1>Send this link</h1>",
            "Type this whole address in your browser",
        ),
    ] {
        let page = read("/help", language).await;
        assert!(page.contains(start), "{language}");
        assert!(page.contains(&format!(" lang=\"{}\"", &language[..2])));
        let page = read(&ours, language).await;
        assert!(page.contains(sent), "{language}");
        // One address, the code in it. The form of the front page is for computers.
        assert!(page.contains(call) && page.contains(&whole), "{language}");
    }
    desk.guest(&link, "de").await.is(200);
}

#[tokio::test]
async fn a_silent_database_keeps_no_visit_open() {
    let desk = Desk::new().await;
    let at = desk.listen().await;
    let (ours, link) = desk.link(&[]).await;
    let lost = desk.shows(at, &link, false).await;
    let (_, link) = desk.link(&[]).await;
    let mut alive = desk.shows(at, &link, false).await;
    let mut window = desk.watch(at, &ours).await;
    window.news(|n| n["stage"] == "live").await;
    // From now on nobody gets an answer from the database.
    let mut held = vec![];
    for _ in 0..5 {
        held.push(desk.lab.core.pool.acquire().await.unwrap());
    }
    let start = std::time::Instant::now();
    // The clock goes on: a page that went silent is lost after twenty seconds.
    let clock = async {
        let end = window.news(|n| n["stage"] == "ended").await;
        assert_eq!(end["by"], "lost");
        assert!(
            start.elapsed() < Duration::from_secs(25),
            "{:?}",
            start.elapsed()
        );
    };
    // Nobody can say any more that this person may help, although the customer still shows.
    let unsure = async {
        loop {
            alive.say(r#"{"say":"here"}"#).await;
            let news = alive.news(|n| n["here"].is_boolean() || n["end"].is_string());
            let news = news.await;
            if news["end"].is_string() {
                return assert_eq!(news["end"], "server");
            }
            assert!(start.elapsed() < Duration::from_secs(45), "it goes on");
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    tokio::join!(clock, unsure);
    drop((lost, held));
}

#[tokio::test]
async fn signed_out_helper_can_sign_in_on_visit_page() {
    let desk = Desk::new().await;
    let (ours, _) = desk.link(&[]).await;
    let door = desk.lab.get(&ours, "").await.is(200);
    assert!(door.body.contains(&format!("action=\"{ours}\"")));
    let (pre, csrf) = (door.cookie(), door.hidden("csrf"));
    let email = [
        ("csrf", csrf.as_str()),
        ("action", "email"),
        ("email", "mara@example.test"),
    ];
    let code = desk.lab.submit(&ours, &pre, &email).await.is(200);
    let magic = keys::b64(&keys::random::<32>());
    let challenge = json!(code.hidden("challenge"));
    desk.lab.plant(&challenge, &magic).await;
    let csrf = code.hidden("csrf");
    let verify = [
        ("csrf", csrf.as_str()),
        ("action", "verify"),
        ("magic", &magic),
    ];
    let done = desk.lab.submit(&ours, &pre, &verify).await.is(303);
    assert_eq!(done.header("location"), ours);
    let page = desk.lab.get(&ours, &done.cookie()).await.is(200);
    assert!(page.body.contains("data-view=\"invited\""));
    // Whoever signed in elsewhere in the meantime gets the page, too.
    let twice = desk.lab.submit(&ours, &done.cookie(), &verify).await;
    assert_eq!(twice.is(303).header("location"), ours);
}

#[tokio::test]
async fn what_a_crash_left_open_is_over_after_the_start() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let (project, contact) = (Id::new_v4(), Id::new_v4());
    let save = json!({ "id": project, "expected": "0", "name": "Till", "slug": "till", "tier": "firma",
        "health": "unknown", "archived": false });
    lab.browser_op(&desk.cookie, "project.save", &save)
        .await
        .is(200);
    let save =
        json!({ "id": contact, "expected": "0", "project": project, "name": "Praxis am Markt" });
    lab.browser_op(&desk.cookie, "contact.save", &save)
        .await
        .is(200);
    // One of somebody who is still signed in, and one of somebody who is not. One is over already.
    let (gone, _) = lab.human("gone", "member").await;
    let owner = "(SELECT owner_id FROM actors WHERE workspace_id=$1 AND kind='agent' AND owner_id IS NOT NULL LIMIT 1)";
    lab.exec(&format!(
        "INSERT INTO visits(workspace_id,id,actor_id,contact_id,created_at,ended_at,ended_by) VALUES
         ($1,gen_random_uuid(),{owner},'{contact}',now()-interval '20 minutes',NULL,NULL),
         ($1,gen_random_uuid(),{owner},'{contact}',now()-interval '1 day',now()-interval '23 hours','helper'),
         ($1,gen_random_uuid(),'{gone}','{contact}',now()-interval '1 hour',NULL,NULL)"
    ))
    .await;
    lab.exec(&format!(
        "WITH p AS (INSERT INTO passes(workspace_id,object_kind,object_id,to_kind,level,given_by,decision)
           VALUES($1,'service',gen_random_uuid(),'everyone','look',{owner},'May look.') RETURNING id)
         INSERT INTO pass_uses(workspace_id,pass_id,actor_id,what,started_at)
         SELECT $1,p.id,{owner},'look',now()-interval '20 minutes' FROM p"
    ))
    .await;
    let open = "SELECT (SELECT count(*) FROM visits WHERE workspace_id=$1 AND ended_at IS NULL)
        +(SELECT count(*) FROM pass_uses WHERE workspace_id=$1 AND ended_at IS NULL)";
    assert_eq!(lab.count(open).await, 3);
    let notes = "SELECT count(*) FROM contact_notes WHERE workspace_id=$1 AND text LIKE '%The server restarted.'";
    for _ in 0..2 {
        zack_server::help::sweep(&lab.core, lab.ws).await.unwrap();
        assert_eq!(lab.count(open).await, 0);
        assert_eq!(lab.count(notes).await, 1);
    }
    let by = "SELECT count(*) FROM visits WHERE workspace_id=$1 AND ended_by='server'";
    assert_eq!(lab.count(by).await, 2);
}

#[tokio::test]
async fn a_screen_whose_time_is_over_is_not_open() {
    let desk = Desk::new().await;
    let lab = &desk.lab;
    let turn = Id::new_v4();
    let key = keys::sha256(turn.as_bytes());
    let screen = |until: chrono::DateTime<Utc>| {
        json!({ "on": true, "turn": { "id": turn, "from": "a", "agent": "Codex", "job": "Read the letter",
            "state": "acts", "until": until } })
    };
    sqlx::query(
        "INSERT INTO machines(workspace_id,person_id,connection_id,key,system,root,name,signed_by,signed_ms,signature,reaches,screen,screen_stop)
         SELECT $1,a.owner_id,c.id,$2,'Linux',false,'b',$2,1,$3,false,$4,$5
         FROM connections c JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
         WHERE c.workspace_id=$1 AND a.kind='agent' LIMIT 1",
    )
    .bind(lab.ws)
    .bind(&key[..])
    .bind(&[7_u8; 64][..])
    .bind(screen(Utc::now() + TimeDelta::hours(1)))
    .bind(turn)
    .execute(&lab.pool)
    .await
    .unwrap();
    // Somebody told it to stop, and its computer never answers.
    let page = lab.get("/access", &desk.cookie).await.is(200).body;
    assert!(page.contains("Read the letter"), "{page}");
    sqlx::query("UPDATE machines SET screen=$2 WHERE workspace_id=$1")
        .bind(lab.ws)
        .bind(screen(Utc::now() - TimeDelta::seconds(1)))
        .execute(&lab.pool)
        .await
        .unwrap();
    let page = lab.get("/access", &desk.cookie).await.is(200).body;
    assert!(!page.contains("Read the letter"), "{page}");
}
