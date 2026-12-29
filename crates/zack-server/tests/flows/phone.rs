//! Finding, writing and sorting on the phone.
use super::*;

fn escaped(text: &str) -> String {
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    let text = text.replace('>', "&gt;").replace('"', "&quot;");
    text.replace('\'', "&#39;")
}
impl Lab {
    /// How often anything was written through a form.
    async fn writes(&self) -> i64 {
        self.count(
            "SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op IN
             ('issue.create','issue.update','issue.transition','issue.comment','request.answer')",
        )
        .await
    }
}

#[tokio::test]
async fn one_list_finds_issues_and_pages() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let (noor, _) = lab.human("noor", "member").await;
    for n in 1..=34 {
        lab.put_issue(mara, n, &format!("Invoice {n}."), "workspace")
            .await;
    }
    let hidden = lab
        .put_issue(noor, 40, "NOORSECRET invoice", "private")
        .await;
    lab.put_page(mara, "ops/printer", "Printer guide", "workspace", "Toner")
        .await;
    lab.exec("UPDATE issues SET status='triage' WHERE workspace_id=$1 AND number=3")
        .await;
    lab.exec("UPDATE issues SET status='done' WHERE workspace_id=$1 AND number=4")
        .await;
    lab.exec_with(
        "UPDATE issues SET assignee_id=$2 WHERE workspace_id=$1 AND number=5",
        mara,
    )
    .await;
    let see = async |query: &str| {
        let page = lab.get(&format!("/find{query}"), &cookie).await.is(200);
        check_page("find", &page);
        assert!(!page.body.contains("NOORSECRET"));
        page.body
    };
    let rows = |body: &str| body.matches("<li>").count();
    let first = see("").await;
    assert_eq!(rows(&first), 30);
    assert!(first.contains("href=\"/find?show=open&amp;from=30\""));
    let rest = see("?show=open&from=30").await;
    assert_eq!(rows(&rest), 3);
    assert!(!rest.contains("Show more"));
    for (show, title) in [
        ("mine", "Invoice 5."),
        ("triage", "Invoice 3."),
        ("closed", "Invoice 4."),
        ("wiki", "Printer guide"),
    ] {
        let body = see(&format!("?show={show}")).await;
        assert!(body.contains(title) && rows(&body) == 1, "{show}");
    }
    let exact = see("?q=toner").await;
    assert!(exact.contains("Printer guide") && !exact.contains("Related"));
    let near = see("?q=printer+guides").await;
    assert!(near.contains("Printer guide") && near.contains("Related wiki"));
    assert!(see("?q=invoice").await.contains("Invoice 1"));
    see(&format!("?q={}", "%22%3E%3Cscript%3E".repeat(40))).await;
    for q in ["Z-7", "7"] {
        let page = lab.get(&format!("/find?q={q}"), &cookie).await.is(303);
        assert!(page.header("location").starts_with("/issues/"));
    }
    assert!(!see("?q=40").await.contains(&hidden.to_string()));
}

/// Every form that takes words: whatever goes wrong they come back whole, and they are written once.
#[tokio::test]
async fn words_are_written_once_and_never_lost() {
    let lab = Lab::new().await;
    let (mara, email) = lab.human("mara", "owner").await;
    let cookie = lab.sign_in(&email).await;
    let (_, other) = lab.human("noor", "member").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let issue = lab.put_issue(mara, 1, "Ink", "workspace").await;
    lab.exec("UPDATE workspaces SET next_issue_number=2 WHERE id=$1")
        .await;
    let ask = json!({ "id": Id::new_v4(), "to": mara, "question": "When?", "options": ["Now"],
        "deadline": Utc::now() + TimeDelta::minutes(60) });
    let asked = agent.op(&lab, "request.ask", ask.clone(), "ask-on-the-phone-1");
    asked.await.is(200);
    let forms = [
        ("/issues/new".to_owned(), "text", ""),
        (format!("/issues/{issue}"), "text", "comment"),
        (
            format!("/approve/{}", ask["id"].as_str().unwrap()),
            "answer",
            "answer",
        ),
    ];
    for (path, name, action) in &forms {
        let odd = "a \"b\" & <i>c</i> &amp; </textarea> é\n\n- one\n- two";
        let me = mara.to_string();
        let send = async |cookie: &str, csrf: &str, rev: &str, text: &str| {
            let fields = [
                ("csrf", csrf),
                ("action", action),
                ("rev", rev),
                ("title", "My \"title\""),
                ("by", &me),
                (name, text),
            ];
            let left = if name == &"answer" { 3 } else { 9 };
            let fields: Vec<_> = fields
                .into_iter()
                .enumerate()
                .filter(|(n, _)| *n != left)
                .map(|(_, field)| field)
                .collect();
            lab.submit(path, cookie, &fields).await
        };
        let whole = |page: &Res, text: &str| {
            assert!(!page.body.contains("page is too large"), "{path}");
            assert!(page.body.contains(&escaped(text)), "{path}: {}", page.body);
        };
        let page = lab.get(path, &cookie).await.is(200);
        check_page("a form", &page);
        let rev = if name == &"answer" {
            page.hidden("rev")
        } else {
            "1".into()
        };
        let csrf = page.hidden("csrf");
        let start = lab.writes().await;
        whole(&send(&cookie, "AAAA", &rev, odd).await.is(403), odd);
        let long = odd.repeat(100);
        whole(&send(&cookie, &csrf, &rev, &long).await, &long);

        // Signed out while writing: the words wait behind the sign-in, for the same person only.
        for (who, back) in [(&other, false), (&email, true)] {
            let door = send("", &csrf, &rev, odd).await;
            whole(&door, odd);
            let kept = [("title", "My \"title\""), (name, odd), ("by", &me)];
            let kept = &kept[usize::from(name == &"answer")..];
            let (pre, csrf) = (door.cookie(), door.hidden("csrf"));
            let mut mail = vec![("csrf", csrf.as_str()), ("action", "email"), ("email", who)];
            mail.extend(kept);
            let code = lab.submit(path, &pre, &mail).await.is(200);
            whole(&code, odd);
            let magic = keys::b64(&keys::random::<32>());
            lab.plant(&json!(code.hidden("challenge")), &magic).await;
            let csrf = code.hidden("csrf");
            let mut press = vec![
                ("csrf", csrf.as_str()),
                ("action", "verify"),
                ("magic", &magic),
            ];
            press.extend(kept);
            let done = lab.submit(path, &pre, &press).await;
            assert!(done.cookie().starts_with("zack_session="));
            if back {
                whole(&done.is(200), odd);
            } else {
                assert_eq!(done.is(303).header("location"), path);
            }
        }
        assert_eq!(lab.writes().await, start, "{path}");

        // Two taps at once, the same request again, and the same words from a fresh page.
        let (a, b) = tokio::join!(
            send(&cookie, &csrf, &rev, odd),
            send(&cookie, &csrf, &rev, odd)
        );
        a.is(303);
        b.is(303);
        send(&cookie, &csrf, &rev, odd).await.is(303);
        if name != &"answer" {
            let fresh = lab.get(path, &cookie).await.is(200).hidden("csrf");
            send(&cookie, &fresh, &rev, odd).await.is(303);
        }
        assert_eq!(lab.writes().await, start + 1, "{path}");
    }
}

#[tokio::test]
async fn an_issue_is_sorted_and_closed_on_the_phone() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let (_, email) = lab.human("noor", "member").await;
    let theirs = lab.sign_in(&email).await;
    let agent = lab.connect(&theirs, "Codex", "zack-cli").await;
    let id = lab.put_issue(mara, 1, "Ink", "workspace").await;
    let path = format!("/issues/{id}");
    let now = async || -> (String, String, Option<Id>) {
        sqlx::query_as("SELECT status,priority,assignee_id FROM issues WHERE id=$1")
            .bind(id)
            .fetch_one(&lab.pool)
            .await
            .unwrap()
    };
    let press = async |action: &str, who: &str| {
        let page = lab.get(&path, &cookie).await.is(200);
        let (csrf, rev) = (page.hidden("csrf"), page.hidden("rev"));
        let fields = [
            ("csrf", csrf.as_str()),
            ("rev", &rev),
            ("action", action),
            ("assignee", who),
            ("priority", "high"),
        ];
        lab.submit(&path, &cookie, &fields).await
    };
    press("save", &mara.to_string()).await.is(303);
    assert_eq!(now().await, ("todo".into(), "high".into(), Some(mara)));
    // Somebody else decides about their agent.
    let codex = agent.id("actor_id").to_string();
    let page = press("save", &codex).await.is(200);
    assert!(page.body.contains("The owner of this agent has to agree"));
    assert_eq!(now().await.2, Some(mara));
    let page = press("save", &Id::new_v4().to_string()).await;
    assert!(page.status.is_client_error());
    for status in [
        "in_progress",
        "in_review",
        "backlog",
        "done",
        "todo",
        "canceled",
    ] {
        press(&format!("status:{status}"), "").await.is(303);
        assert_eq!(now().await.0, status);
    }
    press("status:nonsense", "").await.is(400);
}

/// Where an agent is and whether it can begin, before somebody gives it the issue.
#[tokio::test]
async fn the_choice_says_where_an_agent_is() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex on Studio", "zack-cli").await;
    let id = lab.put_issue(mara, 1, "Ink", "workspace").await;
    let shows = async |text: &str| {
        let page = lab.get(&format!("/issues/{id}"), &cookie).await.is(200);
        let option = format!("<option value=\"{}\">", agent.id("actor_id"));
        let after = page.body.split(&option).nth(1).expect("the agent");
        let name = after.split("</option>").next().unwrap();
        assert!(name.ends_with(text) && !name.contains("agent of"), "{name}");
    };
    shows(" · Codex on Studio · offline").await;
    let (connection, session) = (agent.id("connection_id"), Id::new_v4());
    for (change, text) in [
        (
            format!(
                "INSERT INTO agent_sessions(workspace_id,connection_id,session_id,state,listener,last_seen,acked_seq)
                 SELECT $1,'{connection}','{session}','idle',true,now(),0"
            ),
            "starts by hand",
        ),
        // Everything that the runner asks for itself.
        (
            "WITH p AS (INSERT INTO projects(workspace_id,slug,name,tier,starts_work) VALUES($1,'pay','Pay','firma',true) RETURNING id)
             UPDATE issues SET project_id=(SELECT id FROM p) WHERE workspace_id=$1".into(),
            "starts by hand",
        ),
        (
            format!(
                "INSERT INTO work_folders(workspace_id,connection_id,project_id,creator_id,folder)
                 SELECT $1,'{connection}',id,'{mara}','/pay' FROM projects WHERE workspace_id=$1"
            ),
            "starts by hand",
        ),
        (
            "UPDATE connections SET starts_work=true WHERE workspace_id=$1".into(),
            "ready",
        ),
        (
            "UPDATE agent_sessions SET state='working' WHERE workspace_id=$1".into(),
            "working",
        ),
        (
            "UPDATE agent_sessions SET last_seen=now()-interval '2 minutes' WHERE workspace_id=$1".into(),
            "offline",
        ),
    ] {
        lab.exec(&change).await;
        shows(&format!(" · Codex on Studio · {text}")).await;
    }
}
/// The middle of the map as a list: what the agents work on and which keys are open, and nothing that
/// this person may not see.
#[tokio::test]
async fn the_start_page_lists_what_is_on_its_way() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let (noor, email) = lab.human("noor", "member").await;
    let theirs = lab.sign_in(&email).await;
    let agent = lab.connect(&theirs, "build-01", "zack-cli").await;
    // Noor lets this agent read what is private to her.
    let sql = "UPDATE connections SET scopes=array_append(scopes,'private') WHERE workspace_id=$1 AND actor_id=$2";
    lab.exec_with(sql, agent.id("actor_id")).await;
    // What a computer calls itself is not what its owner called it here.
    let sql =
        "UPDATE connections SET host='noors-own-macbook' WHERE workspace_id=$1 AND actor_id=$2";
    lab.exec_with(sql, agent.id("actor_id")).await;
    let road = async |cookie: &str| {
        let page = lab.get("/", cookie).await.is(200).body;
        let (_, road) = page.split_once("id=\"road\"").expect("a section");
        road.split_once("</details>").unwrap().0.to_owned()
    };
    assert!(road(&cookie).await.contains("Nothing is on its way."));

    let shared = lab
        .put_issue(noor, 7, "Ship the invoice", "workspace")
        .await;
    let private = lab.put_issue(noor, 8, "Quiet talks", "private").await;
    let begins = json!({"id": shared, "expected": "1", "status": "in_progress"});
    agent
        .op(&lab, "issue.transition", begins, "begins-00000000001")
        .await
        .is(200);
    for (issue, state) in [(shared, "working"), (private, "waiting_for_human")] {
        let input =
            json!({"session_id": Id::new_v4(), "state": state, "listener": true, "issue": issue});
        let key = format!("beat-{}", Id::new_v4());
        agent.op(&lab, "session.beat", input, &key).await.is(200);
    }
    let own = road(&theirs).await;
    for words in [
        "Ship the invoice",
        "Z-7",
        "Working",
        "Quiet talks",
        "Waiting",
    ] {
        assert!(own.contains(words), "{words}: {own}");
    }
    let other = road(&cookie).await;
    assert!(other.contains("Ship the invoice") && other.contains("Working"));
    assert!(other.contains(" on build-01"), "{other}");
    let page = lab.get("/", &cookie).await.is(200);
    check_page("home", &page);
    assert!(!page.body.contains("noors-own-macbook"), "{}", page.body);
    let page = lab.get("/", &theirs).await.is(200).body;
    let (_, mine) = page.split_once("id=\"computers\"").unwrap();
    assert!(mine.contains("noors-own-macbook"), "{mine}");
    assert!(
        !other.contains("Quiet talks") && !other.contains("Z-8"),
        "{other}"
    );

    // The page says when this was true, and its script gets it anew for whoever comes back.
    let minute = chrono::Utc::now()
        .format("As of <time datetime=\"%Y-%m-%dT")
        .to_string();
    assert!(other.contains(&minute), "{other}");
    assert!(page.contains("visibilitychange") && page.contains("location.reload()"));

    // A second session on the same issue waits for somebody. That goes first, whoever spoke last.
    for state in ["waiting_for_human", "working"] {
        let input =
            json!({"session_id": Id::new_v4(), "state": state, "listener": true, "issue": shared});
        let key = format!("beat-{}", Id::new_v4());
        agent.op(&lab, "session.beat", input, &key).await.is(200);
    }
    let other = road(&cookie).await;
    assert_eq!(other.matches("Ship the invoice").count(), 1, "{other}");
    assert!(
        other.contains("Waiting") && !other.contains("Working"),
        "{other}"
    );

    // Whoever stopped long ago is on no road.
    let sql =
        "UPDATE agent_sessions SET last_seen=now()-interval '10 minutes' WHERE workspace_id=$1";
    sqlx::query(sql)
        .bind(lab.ws)
        .execute(&lab.pool)
        .await
        .unwrap();
    assert!(road(&theirs).await.contains("Nothing is on its way."));
}

#[tokio::test]
async fn today_follows_the_two_dates_on_the_issue_form() {
    let lab = Lab::new().await;
    let (person, cookie) = lab.owner().await;
    let (_, email) = lab.human("kim", "member").await;
    let other = lab.sign_in(&email).await;
    let me = person.to_string();
    let page = lab.get("/issues/new", &cookie).await.is(200);
    let fields = [
        ("csrf", page.hidden("csrf")),
        ("title", "Prepare samples".into()),
        ("assignee", me.clone()),
        ("planned_on", "2000-01-01".into()),
        ("due_on", "2099-11-12".into()),
    ];
    let fields = fields
        .each_ref()
        .map(|(name, value)| (*name, value.as_str()));
    let created = lab.submit("/issues/new", &cookie, &fields).await.is(303);
    let path = created.header("location");
    let page = lab.get(path, &cookie).await.is(200);
    assert!(
        page.body
            .contains(r#"name="planned_on" value="2000-01-01""#)
    );
    assert!(page.body.contains(r#"name="due_on" value="2099-11-12""#));
    let save = async |plan: &str, due: &str| {
        let page = lab.get(path, &cookie).await.is(200);
        let fields = [
            ("csrf", page.hidden("csrf")),
            ("rev", page.hidden("rev")),
            ("assignee", me.clone()),
            ("action", "save".into()),
            ("planned_on", plan.into()),
            ("due_on", due.into()),
        ];
        let fields = fields
            .each_ref()
            .map(|(name, value)| (*name, value.as_str()));
        lab.submit(path, &cookie, &fields).await
    };
    let today = async |cookie: &str| {
        let page = lab.get("/today", cookie).await.is(200);
        check_page("today", &page);
        page.body
    };
    assert!(!today(&other).await.contains("Prepare samples"));
    assert!(today(&cookie).await.contains("Carried over"));
    save("2000-02-30", "").await.is(400);
    assert!(today(&cookie).await.contains("Carried over"));
    save("", "2000-01-02").await.is(303);
    assert!(today(&cookie).await.contains("Overdue"));
    save("", "").await.is(303);
    assert!(!today(&cookie).await.contains("Prepare samples"));
}

#[tokio::test]
async fn today_and_next_read_the_agents_own_assignments_over_mcp() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    lab.put_issue(owner, 1, "To check", "workspace").await;
    lab.exec_with(
        "UPDATE issues SET assignee_id=$2, status='todo', due_on='2000-01-01' WHERE workspace_id=$1",
        agent.id("actor_id"),
    )
    .await;
    for op in ["issue.today", "issue.next"] {
        let (result, error) = agent
            .tool(&lab, "/mcp", "zack_read", json!({"op":op}))
            .await;
        assert!(
            !error && result.to_string().contains("To check"),
            "{result}"
        );
        let (_, error) = agent
            .tool(&lab, "/mcp", "zack_write", json!({"op":op,"input":{}}))
            .await;
        assert!(error);
    }
}

#[tokio::test]
async fn today_restarts_after_an_expired_cursor() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let page = lab.get("/today?cursor=expired", &cookie).await.is(303);
    assert_eq!(page.header("location"), "/today");
}
