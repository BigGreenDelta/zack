//! A customer shows us their screen: who can make a link, what it gives away and who sees anything.
//! What two browsers do with it is in scripts/help-test/run.py.
use super::*;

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
        let mut fields = vec![
            ("csrf", csrf.as_str()),
            ("action", "make"),
            ("name", COMPANY),
        ];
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
        let look = json!({ "op": "help.look", "input": {} });
        self.agent.tool(&self.lab, "/mcp", "zack_read", look).await
    }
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
        "Mit Safari geht es nicht.",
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
