//! Who can let a computer start work by itself: a person in their browser and nobody else.
use super::*;

struct Shop {
    lab: Lab,
    cookie: String,
    app: Device,
    agent: Device,
    project: Id,
}
async fn op(lab: &Lab, who: &Device, name: &str, input: Value) -> Value {
    let key = format!("runner-{}", Id::new_v4());
    who.op(lab, name, input, &key).await.is(200).json()["data"].clone()
}
impl Shop {
    async fn new() -> Self {
        let lab = Lab::new().await;
        let (_, cookie) = lab.owner().await;
        let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
        let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
        let project = Id::new_v4();
        let save = json!({ "id": project, "expected": "0", "name": "Till", "slug": "till", "tier": "firma",
            "health": "unknown", "archived": false });
        op(&lab, &app, "project.save", save).await;
        Self {
            lab,
            cookie,
            app,
            agent,
            project,
        }
    }
    fn asked(&self, folder: &str) -> String {
        let (agent, project) = (self.agent.id("connection_id"), self.project);
        format!("/runner?connection={agent}&project={project}&folder={folder}")
    }
    async fn press(&self, cookie: &str, action: &str, folder: &str) -> Res {
        let csrf = self.lab.get("/runner", cookie).await.is(200);
        // Without a form there is nothing to press, so any other token of this person has to do.
        let csrf = match csrf.body.contains("name=\"csrf\"") {
            true => csrf.hidden("csrf"),
            false => self
                .lab
                .get(&self.asked("/work/till"), cookie)
                .await
                .hidden("csrf"),
        };
        // "off computer" names one field, and "allow" all of them.
        let (action, what) = action.split_once(' ').unwrap_or((action, ""));
        let (connection, project) = (self.agent.text("connection_id"), self.project.to_string());
        let mut fields = vec![
            ("csrf", csrf.as_str()),
            ("action", action),
            ("folder", folder),
        ];
        if what != "project" {
            fields.push(("connection", connection));
        }
        if what != "computer" {
            fields.push(("project", &project));
        }
        self.lab.submit("/runner", cookie, &fields).await
    }
    /// The signed request of the listener.
    async fn signed(&self, who: &Device, method: &str, path: &str) -> Res {
        let bearer = who.bearer();
        let extra = [("authorization", bearer.as_str())];
        let token = who.text("access_token");
        self.lab
            .proven(
                &who.key,
                method,
                path,
                "application/json",
                String::new(),
                token,
                &extra,
            )
            .await
    }
    async fn work(&self) -> Value {
        self.signed(&self.agent, "GET", "/api/v1/runner")
            .await
            .is(200)
            .json()
    }
    /// Computer, project and folder.
    async fn on(&self) -> (bool, bool, i64) {
        let one = async |table: &str| {
            let sql = format!("SELECT count(*) FROM {table} WHERE workspace_id=$1 AND starts_work");
            self.lab.count(&sql).await > 0
        };
        let folders = "SELECT count(*) FROM work_folders WHERE workspace_id=$1";
        (
            one("connections").await,
            one("projects").await,
            self.lab.count(folders).await,
        )
    }
}
const OFF: (bool, bool, i64) = (false, false, 0);
const ON: (bool, bool, i64) = (true, true, 1);

#[tokio::test]
async fn a_person_allows_one_folder_and_the_issue_may_start() {
    let shop = Shop::new().await;
    assert_eq!(
        shop.work().await,
        json!({ "on": false, "hands_over": true, "issues": [], "known": null, "leaving": [], "offers": [] })
    );
    // Looking at the question decides nothing.
    let page = shop
        .lab
        .get(&shop.asked("/work/till"), &shop.cookie)
        .await
        .is(200);
    check_page("runner", &page);
    assert!(page.body.contains("<code>/work/till</code>") && page.body.contains("Till"));
    assert_eq!(shop.on().await, OFF);
    shop.press(&shop.cookie, "allow", "/work/till")
        .await
        .is(303);
    assert_eq!(shop.on().await, ON);

    let fields = json!({ "title": "Round up", "project": shop.project, "assignee": shop.agent.id("actor_id") });
    let new = json!({ "id": Id::new_v4(), "mode": "commit", "fields": fields });
    let issue = op(&shop.lab, &shop.app, "issue.create", new).await["value"].clone();
    let todo = json!({ "id": issue["id"], "expected": issue["rev"], "status": "todo" });
    op(&shop.lab, &shop.app, "issue.transition", todo).await;
    let work = shop.work().await;
    assert_eq!(work["on"], true);
    assert_eq!(work["issues"][0]["folder"], "/work/till");
    assert_eq!(work["issues"][0]["id"], issue["id"]);

    let page = shop.lab.get("/runner", &shop.cookie).await.is(200);
    check_page("runner", &page);
    assert!(page.body.contains("/work/till") && page.body.contains("Turn off"));
    for (action, left) in [
        ("off computer", (false, true, 1)),
        ("on computer", ON),
        ("off project", (true, false, 1)),
        ("on project", ON),
    ] {
        shop.press(&shop.cookie, action, "").await.is(303);
        assert_eq!(shop.on().await, left, "{action}");
    }
}

#[tokio::test]
async fn no_token_and_no_other_person_switches_it_on() {
    let shop = Shop::new().await;
    let page = shop.lab.get(&shop.asked("/work/till"), &shop.cookie).await;
    let csrf = page.hidden("csrf");
    let project = shop.project.to_string();
    let press = |csrf: &str| {
        form(&[
            ("csrf", csrf),
            ("action", "allow"),
            ("connection", shop.agent.text("connection_id")),
            ("project", &project),
            ("folder", "/work/till"),
        ])
    };
    // Not the agent's token and not the one of the person's own app, even with a stolen form.
    for device in [&shop.agent, &shop.app] {
        let request = Request::post("/runner")
            .header(header::CONTENT_TYPE, FORM)
            .header(header::AUTHORIZATION, device.bearer())
            .header(header::ORIGIN, "null")
            .header("sec-fetch-site", "same-origin");
        let reply = shop
            .lab
            .send(request.body(Body::from(press(&csrf))).unwrap())
            .await;
        assert!(!reply.status.is_success() && !reply.status.is_redirection());
    }
    // Not another site with the person's browser, and not without the form.
    let request = Request::post("/runner")
        .header(header::CONTENT_TYPE, FORM)
        .header(header::COOKIE, &shop.cookie)
        .header(header::ORIGIN, "https://elsewhere.test")
        .header("sec-fetch-site", "cross-site");
    let reply = shop
        .lab
        .send(request.body(Body::from(press(&csrf))).unwrap())
        .await;
    assert_eq!(reply.status, 403);
    let bad = [("csrf", "x"), ("action", "allow")];
    shop.lab.submit("/runner", &shop.cookie, &bad).await.is(403);
    assert_eq!(shop.on().await, OFF);

    // A colleague does not see the computer, and naming it does not help.
    let (_, email) = shop.lab.human("noor", "admin").await;
    let noor = shop.lab.sign_in(&email).await;
    let page = shop.lab.get(&shop.asked("/work/till"), &noor).await.is(404);
    assert!(!page.body.contains("Codex"));
    // She has a form of her own, for a computer of her own.
    let hers = shop.lab.connect(&noor, "Codex", "zack-cli").await;
    let hers = format!(
        "/runner?connection={}&project={}&folder=/hers",
        hers.id("connection_id"),
        shop.project
    );
    let csrf = shop.lab.get(&hers, &noor).await.is(200).hidden("csrf");
    shop.press(&shop.cookie, "allow", "/work/till")
        .await
        .is(303);
    for action in ["off computer", "allow"] {
        let action = action.split(' ').next().unwrap();
        let fields = [
            ("csrf", csrf.as_str()),
            ("action", action),
            ("connection", shop.agent.text("connection_id")),
            ("project", &project),
            ("folder", "/home/noor"),
        ];
        shop.lab.submit("/runner", &noor, &fields).await.is(404);
        assert_eq!(shop.on().await, ON, "{action}");
    }

    // A path that does not say where it leads.
    for folder in [
        "till",
        "/work/../etc",
        "/work/till\u{202e}x",
        "/work\n/till",
        "/",
    ] {
        let reply = shop.press(&shop.cookie, "allow", folder).await;
        assert!(!reply.status.is_redirection(), "{folder:?}");
    }
    let same = "SELECT count(*) FROM work_folders WHERE workspace_id=$1 AND folder='/work/till'";
    assert_eq!(shop.lab.count(same).await, 1);
    // It is no operation, so no agent tool has it.
    let ops = zack_proto::OPERATIONS;
    assert!(ops.iter().all(|op| !op.name.contains("runner")));
}

#[tokio::test]
async fn everybody_can_stop_a_project_and_an_archived_one_is_gone() {
    let shop = Shop::new().await;
    let page = shop.lab.get(&shop.asked("/work/till"), &shop.cookie).await;
    assert!(page.body.contains("turns the project on for everybody"));
    shop.press(&shop.cookie, "allow", "/work/till")
        .await
        .is(303);
    let (_, email) = shop.lab.human("noor", "admin").await;
    let noor = shop.lab.sign_in(&email).await;
    let hers = async || shop.lab.get("/runner", &noor).await.is(200);
    let page = hers().await;
    check_page("runner", &page);
    assert!(page.body.contains("Till") && page.body.contains("On a computer of somebody else"));
    assert!(!page.body.contains("/work/till") && !page.body.contains("Codex"));
    shop.press(&noor, "off project", "").await.is(303);
    assert_eq!(shop.on().await, (true, false, 1));
    // Only a person with a computer for it switches it on again.
    assert!(!hers().await.body.contains("Till"));
    shop.press(&shop.cookie, "on project", "").await.is(303);

    let list = json!({ "id": shop.project });
    let project = op(&shop.lab, &shop.app, "project.list", list).await["items"][0].clone();
    let save = json!({ "id": shop.project, "expected": project["rev"], "name": "Till", "slug": "till",
        "tier": "firma", "health": "unknown", "archived": true });
    op(&shop.lab, &shop.app, "project.save", save).await;
    let mine = shop.lab.get("/runner", &shop.cookie).await.is(200);
    for page in [mine, hers().await] {
        assert!(!page.body.contains("Till"));
    }
}

#[tokio::test]
async fn a_computer_switches_only_itself_off() {
    let shop = Shop::new().await;
    shop.press(&shop.cookie, "allow", "/work/till")
        .await
        .is(303);
    // A copied token without the key of the installation reads nothing and stops nothing.
    shop.agent.read(&shop.lab, "/api/v1/runner").await.is(403);
    // A person's own installation is no agent.
    shop.signed(&shop.app, "GET", "/api/v1/runner")
        .await
        .is(403);
    shop.signed(&shop.app, "POST", "/api/v1/runner/stop")
        .await
        .is(403);
    let other = shop.lab.connect(&shop.cookie, "Codex", "zack-cli").await;
    shop.signed(&other, "POST", "/api/v1/runner/stop")
        .await
        .is(200);
    assert_eq!(shop.on().await, ON, "another computer");

    for _ in 0..2 {
        shop.signed(&shop.agent, "POST", "/api/v1/runner/stop")
            .await
            .is(200);
        assert_eq!(shop.on().await, (false, true, 1));
    }
    let once = "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='runner.off'";
    assert_eq!(shop.lab.count(once).await, 1);
    assert_eq!(shop.work().await["on"], false);
    shop.signed(&shop.agent, "GET", "/api/v1/runner?issue=x")
        .await
        .is(400);
}

#[tokio::test]
async fn only_a_signed_agent_says_that_a_run_leaves() {
    let shop = Shop::new().await;
    // A person's own app is no computer that works, and it has to say which run.
    for path in ["/api/v1/runner/left", "/api/v1/runner/talk"] {
        shop.signed(&shop.app, "POST", path).await.is(403);
        shop.signed(&shop.agent, "POST", path).await.is(400);
    }
}

#[tokio::test]
async fn at_a_limit_the_work_waits_until_a_person_says_otherwise() {
    let shop = Shop::new().await;
    let passes = async || {
        let sql = "SELECT count(*) FROM connections WHERE workspace_id=$1 AND passes_on";
        shop.lab.count(sql).await == 1
    };
    let page = async || shop.lab.get("/runner", &shop.cookie).await.is(200);
    shop.press(&shop.cookie, "allow", "/work/till")
        .await
        .is(303);
    assert!(!passes().await && page().await.body.contains("it waits and goes on by itself"));
    let (_, email) = shop.lab.human("noor", "admin").await;
    let noor = shop.lab.sign_in(&email).await;
    let hers = shop.lab.connect(&noor, "Codex", "zack-cli").await;
    let hers = format!(
        "/runner?connection={}&project={}&folder=/hers",
        hers.id("connection_id"),
        shop.project
    );
    let csrf = shop.lab.get(&hers, &noor).await.is(200).hidden("csrf");
    let fields = [
        ("csrf", csrf.as_str()),
        ("action", "pass"),
        ("connection", shop.agent.text("connection_id")),
    ];
    shop.lab.submit("/runner", &noor, &fields).await.is(404);
    // It is about a computer, never about a project.
    for what in ["pass", "pass project"] {
        shop.press(&shop.cookie, what, "").await.is(400);
    }
    assert!(!passes().await);
    shop.press(&shop.cookie, "pass computer", "").await.is(303);
    let on = page().await;
    check_page("runner", &on);
    assert!(passes().await && on.body.contains("another ready agent of yours goes on"));
    assert_eq!(shop.on().await, ON);
    shop.press(&shop.cookie, "wait computer", "").await.is(303);
    assert!(!passes().await);
    assert_eq!(shop.on().await, ON);

    // The list of what is signed in says how its account is.
    for (set, words) in [
        ("limited_until=now()+interval '9 days'", "Limited until "),
        ("signed_out=true", "Its client is signed out"),
        ("signed_out=false,limited_until=now()", "Your agent · "),
    ] {
        let sql = format!("UPDATE connections SET {set} WHERE workspace_id=$1 AND id=$2");
        sqlx::query(&sql)
            .bind(shop.lab.ws)
            .bind(shop.agent.id("connection_id"))
            .execute(&shop.lab.pool)
            .await
            .unwrap();
        let home = shop.lab.get("/", &shop.cookie).await.is(200);
        assert!(home.body.contains(words), "{words}");
        let halted = home.body.contains("Limited") || home.body.contains("client is signed");
        assert_eq!(halted, !words.starts_with("Your"));
    }
    // Only the signed computer of an agent says how its account is.
    let path = "/api/v1/runner/account";
    shop.signed(&shop.app, "POST", path).await.is(403);
    shop.signed(&shop.agent, "POST", path).await.is(400);
}
