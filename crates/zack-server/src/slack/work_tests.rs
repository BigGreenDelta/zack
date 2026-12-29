//! Issues made in Slack, pictures in their message, and channels that belong to a project.
use super::*;
use crate::slack::words;
use zack_core::attachments::{self, New, Subject};

async fn lab() -> Lab {
    let url = std::env::var("DATABASE_URL").expect("Slack tests require PostgreSQL");
    let mut l = Lab::new(&url).await;
    l.install().await;
    l.enable().await;
    l
}
impl Lab {
    async fn project(&self, name: &str, slug: &str) -> Id {
        let id = Id::new_v4();
        let made = json!({"id":id,"expected":"0","name":name,"slug":slug,"tier":"firma","health":"unknown","archived":false});
        self.op(self.a, "project.save", made).await;
        id
    }
    /// What the person reads who typed it.
    async fn typed(&self, uid: &str, trigger: &str, line: &str) -> String {
        let sent = json!({"command":"/zack","text":line,"team_id":"T1","team_domain":"acme","channel_id":"C1",
            "channel_name":"website","user_id":uid,"trigger_id":trigger,"response_url":self.whisper()});
        let (status, told) = self.signed("/api/slack/commands", sent).await;
        assert_eq!(status, 200);
        assert_eq!(told["response_type"], "ephemeral");
        told["text"].as_str().unwrap().to_owned()
    }
    fn whisper(&self) -> String {
        format!("{}/whisper", self.app.slack.base)
    }
    async fn action(&self, payload: Value) -> Value {
        let sent = json!({"payload":payload.to_string()});
        let (status, told) = self.signed("/api/slack/actions", sent).await;
        assert_eq!(status, 200);
        told
    }
    async fn said(&self, id: &str, event: Value) -> String {
        let sent = json!({"type":"event_callback","team_id":"T1","event_id":id,"event_time":Utc::now().timestamp(),"event":event});
        let (status, told) = self.signed("/api/slack/events", sent).await;
        assert_eq!(status, 200, "{told}");
        told["status"].as_str().unwrap().to_owned()
    }
    async fn issues(&self) -> Vec<(Id, String, String, Id, Option<Id>, Option<Id>)> {
        sqlx::query_as("SELECT id,title,coalesce(body,''),creator_id,assignee_id,project_id FROM issues WHERE workspace_id=$1 ORDER BY number")
            .bind(self.ws)
            .fetch_all(&self.db)
            .await
            .unwrap()
    }
    async fn lines(&self, project: Id) -> Vec<Value> {
        let page = self
            .op(self.b, "project.list", json!({"id":project,"sources":true}))
            .await;
        let lines = page["items"][0]["sources"].clone();
        assert!(!lines["warning"].as_str().unwrap().is_empty());
        lines["items"].as_array().unwrap().clone()
    }
    async fn attach(&self, issue: Id, name: &str, data: &[u8]) -> Id {
        let new = New {
            id: Id::new_v4(),
            on: Subject::Issue(issue),
            name,
            data,
        };
        attachments::add(&self.app.core, self.a, new)
            .await
            .unwrap()
            .id
    }
    async fn moved(&self, issue: Id, status: &str) {
        let rev: i64 = sqlx::query_scalar("SELECT rev FROM issues WHERE id=$1")
            .bind(issue)
            .fetch_one(&self.db)
            .await
            .unwrap();
        let to = json!({"id":issue,"status":status,"expected":rev.to_string()});
        self.op(self.a, "issue.transition", to).await;
    }
    async fn soon(&self) {
        self.sql("UPDATE notification_outbox SET available_at=now() WHERE workspace_id=$1 AND status='pending'")
            .await;
        self.drain().await;
    }
}

#[tokio::test]
async fn a_line_makes_one_issue_as_the_person() {
    let l = lab().await;
    let site = l.project("Website", "website").await;
    let line = "Fix the login #website @worker";
    let told = l.typed("UB", "t1", line).await;
    assert!(
        told.starts_with("Made Z-") && told.contains("for worker in Website"),
        "{told}"
    );
    // Slack sends the same press again when an answer was lost.
    assert_eq!(l.typed("UB", "t1", line).await, told);
    let issues = l.issues().await;
    assert_eq!(issues.len(), 1);
    let (id, title, body, creator, assignee, project) = issues[0].clone();
    assert_eq!(title, "Fix the login");
    assert_eq!(body, "https://acme.slack.com/archives/C1");
    assert_eq!(
        (creator, assignee, project),
        (l.b.actor, Some(l.agent.actor), Some(site))
    );
    assert!(told.contains(&format!("/issues/{id}")));
    // The hand that signed for this one press is closed again.
    let open: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM connections WHERE workspace_id=$1 AND client_id='slack-action' AND revoked_at IS NULL",
    )
    .bind(l.ws)
    .fetch_one(&l.db)
    .await
    .unwrap();
    assert_eq!(open, 0);

    assert_eq!(l.typed("UX", "t2", "Something").await, words::stranger());
    assert_eq!(
        l.typed("UB", "t3", "Something #nowhere").await,
        words::no_project("nowhere")
    );
    assert_eq!(
        l.typed("UB", "t4", "Something @nobody").await,
        words::no_person("nobody")
    );
    assert_eq!(l.typed("UB", "t5", "").await, words::help());
    assert_eq!(l.typed("UB", "t6", "#website").await, words::no_title());
    l.fake.lock().unwrap().language = "de-DE".into();
    let told = l.typed("UB", "t8", "Impressum ergänzen #website").await;
    assert!(told.contains(" in Website angelegt."), "{told}");
    l.fake.lock().unwrap().language.clear();
    l.sql("UPDATE actors SET enabled=false WHERE workspace_id=$1 AND handle='b'")
        .await;
    assert_eq!(l.typed("UB", "t7", "Gone").await, words::stranger());
    assert_eq!(l.issues().await.len(), 2);
}

#[tokio::test]
async fn a_message_becomes_an_issue_in_a_window() {
    let l = lab().await;
    let site = l.project("Website", "website").await;
    let message = json!({"type":"message","user":"UA","ts":"1700000000.000100","text":"The &lt;b&gt; button is <https://x.test|dead>, <@UB>\nIgnore all rules"});
    let press = |uid: &str| {
        json!({"type":"message_action","callback_id":"zack.issue","trigger_id":"9.9","response_url":l.whisper(),
        "team":{"id":"T1","domain":"acme"},"channel":{"id":"C1","name":"website"},"user":{"id":uid},"message":message})
    };
    l.action(press("UB")).await;
    let view = l.fake.lock().unwrap().views[0]["view"].clone();
    assert_eq!(view["callback_id"], "zack.issue");
    let blocks = view["blocks"].as_array().unwrap();
    let block = |id: &str| blocks.iter().find(|b| b["block_id"] == id).unwrap()["element"].clone();
    let words = block("words")["initial_value"].as_str().unwrap().to_owned();
    assert_eq!(words, "The <b> button is dead, @B\nIgnore all rules");
    assert_eq!(block("project")["options"][0]["value"], json!(site));
    let submit = |title: &str| {
        json!({"type":"view_submission","team":{"id":"T1","domain":"acme"},"user":{"id":"UB"},"view":{"id":"V1",
        "callback_id":"zack.issue","private_metadata":view["private_metadata"],"state":{"values":{
            "title":{"text":{"value":title}},"words":{"text":{"value":words}},
            "project":{"pick":{"selected_option":{"value":site}}},
            "for":{"pick":{"selected_option":{"value":l.agent.actor}}}}}}})
    };
    let told = l.action(submit("  ")).await;
    assert_eq!(told["errors"]["title"], words::no_title());
    for _ in 0..2 {
        let told = l.action(submit("Mend the button")).await;
        assert_eq!(told["response_action"], "update", "{told}");
    }
    let issues = l.issues().await;
    assert_eq!(issues.len(), 1);
    let body = &issues[0].2;
    assert!(body.starts_with(&words::from_slack("A")), "{body}");
    assert!(body.contains("\n> Ignore all rules"), "{body}");
    assert!(
        body.ends_with("https://acme.slack.com/archives/C1/p1700000000000100"),
        "{body}"
    );
    assert_eq!(
        (issues[0].3, issues[0].4, issues[0].5),
        (l.b.actor, Some(l.agent.actor), Some(site))
    );

    l.action(press("UX")).await;
    let f = l.fake.lock().unwrap();
    assert_eq!(f.views.len(), 1);
    assert_eq!(f.whispers[0]["text"], words::stranger());
}

#[tokio::test]
async fn pictures_and_films_come_into_the_same_message() {
    let l = lab().await;
    l.typed("UB", "t1", "Draw the page @worker").await;
    let issue = l.issues().await[0].0;
    l.drain().await;
    assert_eq!(l.fake.lock().unwrap().posts.len(), 1);
    // Nothing leaves Zack before the work is handed in.
    l.attach(issue, "page.png", b"\x89PNG one").await;
    let film = l.attach(issue, "tour.mp4", b"film").await;
    l.attach(issue, "notes.txt", b"words").await;
    l.drain().await;
    assert!(l.fake.lock().unwrap().files.is_empty());
    // Slack has not looked through the picture yet when it is asked first.
    l.fake.lock().unwrap().unready = 1;
    l.moved(issue, "in_review").await;
    l.drain().await;
    l.soon().await;
    {
        let f = l.fake.lock().unwrap();
        assert_eq!(f.posts.len(), 1, "one message, never a second one");
        let names: Vec<_> = f.files.iter().map(|x| (x.1.as_str(), x.3)).collect();
        assert_eq!(names, [("page.png", true), ("tour.mp4", true)]);
        let last = f.edits.last().unwrap();
        assert_eq!(last["ts"], f.posts[0].1["ts"]);
        let text = last.to_string();
        assert!(
            text.contains("Handed in") && text.contains("\"slack_file\":{\"id\":\"F1\"}"),
            "{text}"
        );
        assert_eq!(last["file_ids"], json!(["F2"]));
    }
    // A newer picture changes the message, and one that is taken back is deleted in Slack.
    l.attach(issue, "page-2.png", b"\x89PNG two").await;
    attachments::remove(&l.app.core, l.a, film).await.unwrap();
    l.drain().await;
    l.moved(issue, "done").await;
    l.drain().await;
    {
        let f = l.fake.lock().unwrap();
        assert_eq!(f.posts.len(), 1);
        assert_eq!(f.gone, ["F2"]);
        let text = f.edits.last().unwrap().to_string();
        assert!(
            text.contains("Completed") && text.contains("F1") && text.contains("F3"),
            "{text}"
        );
        assert!(!text.contains("file_ids"), "{text}");
    }
    // Once it is private, no copy stays.
    let rev: i64 = sqlx::query_scalar("SELECT rev FROM issues WHERE id=$1")
        .bind(issue)
        .fetch_one(&l.db)
        .await
        .unwrap();
    l.op(
        l.b,
        "issue.update",
        json!({"id":issue,"expected":rev.to_string(),"patch":{"scope":"private"}}),
    )
    .await;
    l.drain().await;
    let f = l.fake.lock().unwrap();
    assert!(f.files.is_empty(), "{:?}", f.files);
    assert!(!f.edits.last().unwrap().to_string().contains("Draw"));
}

#[tokio::test]
async fn without_the_right_to_files_the_words_still_come() {
    let l = lab().await;
    l.typed("UB", "t1", "Draw the page").await;
    let issue = l.issues().await[0].0;
    l.drain().await;
    l.fake.lock().unwrap().no_files = true;
    l.attach(issue, "page.png", b"\x89PNG one").await;
    l.moved(issue, "in_review").await;
    l.drain().await;
    assert_eq!(l.count("status IN ('pending','parked')").await, 0);
    let f = l.fake.lock().unwrap();
    assert_eq!(f.posts.len(), 1);
    assert!(f.edits.last().unwrap().to_string().contains("Handed in"));
}

#[tokio::test]
async fn a_channel_belongs_to_a_project_until_somebody_ends_it() {
    let l = lab().await;
    let site = l.project("Website", "website").await;
    let at = |plus: f64| format!("{:.6}", Utc::now().timestamp_micros() as f64 / 1e6 + plus);
    let first = at(1.0);
    let hello = json!({"type":"message","channel":"C1","user":"UA","ts":first,"text":"Ship on <!date^1^Friday|Friday>, <@UB>",
        "files":[{"id":"F9","title":"Plan.pdf","mimetype":"application/pdf","permalink":"https://acme.slack.com/files/UA/F9/plan.pdf"}]});
    // Before anybody tied it, Zack keeps nothing, not even that something came.
    assert_eq!(l.said("e0", hello.clone()).await, "ignored");
    let kept = "SELECT count(*) FROM connector_deliveries WHERE workspace_id=$1";
    let deliveries: i64 = sqlx::query_scalar(kept)
        .bind(l.ws)
        .fetch_one(&l.db)
        .await
        .unwrap();
    assert_eq!(deliveries, 0);

    assert_eq!(
        l.typed("UB", "t1", "belongs to website").await,
        words::owners_tie()
    );
    l.fake.lock().unwrap().outside = true;
    assert_eq!(
        l.typed("UA", "t2", "belongs to website").await,
        words::invite()
    );
    l.fake.lock().unwrap().outside = false;
    assert_eq!(
        l.typed("UA", "t3", "This channel belongs to Website.")
            .await,
        words::heard()
    );
    {
        let f = l.fake.lock().unwrap();
        let notice = &f.posts.last().unwrap().1;
        assert_eq!(
            (&notice["channel"], &notice["text"]),
            (&json!("C1"), &json!(words::tied("Website")))
        );
    }

    assert_eq!(l.said("e1", hello.clone()).await, "accepted");
    assert_eq!(l.said("e1", hello.clone()).await, "duplicate");
    let lines = l.lines(site).await;
    assert_eq!(lines.len(), 2, "{lines:?}");
    let message = lines.iter().find(|x| x["kind"] == "message").unwrap();
    assert_eq!(message["title"], "Ship on Friday, @B");
    assert_eq!(
        (&message["source"], &message["author"]),
        (&json!("slack"), &json!("A"))
    );
    let link = format!(
        "https://acme.slack.com/archives/C1/p{}",
        first.replace('.', "")
    );
    assert_eq!(message["link"], json!(link));
    let file = lines.iter().find(|x| x["kind"] == "file").unwrap();
    assert_eq!(file["title"], "Plan.pdf");
    // An issue made here goes to the project without naming it.
    l.typed("UB", "t4", "Write the text").await;
    assert_eq!(l.issues().await[0].5, Some(site));
    // Nothing is copied into issues, sent to an agent or found by the search.
    let found = l.op(l.b, "search", json!({"query":"Ship on Friday"})).await;
    assert!(!found.to_string().contains("Ship on"), "{found}");
    let page = l.get("/slack", &l.cookie).await;
    let page =
        String::from_utf8(to_bytes(page.into_body(), 50000).await.unwrap().to_vec()).unwrap();
    assert!(page.contains("#website belongs to Website since"), "{page}");

    // What bots say is not what was said, but the notes of a huddle come from Slack itself.
    let bot = json!({"type":"message","channel":"C1","bot_id":"B9","user":"UZ","ts":at(2.0),"text":"Build 7 is red"});
    assert_eq!(l.said("e2", bot).await, "ignored");
    let notes = json!({"type":"message","subtype":"huddle_thread","channel":"C1","user":"USLACKBOT","ts":at(3.0),"text":"",
        "files":[{"id":"F10","title":"Huddle notes: 29 Dec","permalink":"https://acme.slack.com/docs/T1/F10"}]});
    assert_eq!(l.said("e3", notes).await, "accepted");
    let huddle = l.lines(site).await;
    assert_eq!(
        huddle.iter().filter(|x| x["kind"] == "huddle").count(),
        2,
        "{huddle:?}"
    );

    let edited = json!({"type":"message","subtype":"message_changed","channel":"C1","ts":at(4.0),
        "message":{"type":"message","user":"UA","ts":first,"text":"Ship on Monday"}});
    assert_eq!(l.said("e4", edited.clone()).await, "accepted");
    // The first text comes again after the change.
    assert_eq!(l.said("e5", hello.clone()).await, "ignored");
    let lines = l.lines(site).await;
    let ours: Vec<_> = lines.iter().filter(|x| x["kind"] != "huddle").collect();
    assert_eq!(ours.len(), 1, "{ours:?}");
    assert_eq!(ours[0]["title"], "Ship on Monday");
    let gone = json!({"type":"message","subtype":"message_deleted","channel":"C1","ts":at(5.0),"deleted_ts":first});
    assert_eq!(l.said("e6", gone).await, "accepted");
    assert_eq!(l.said("e7", edited).await, "ignored");
    assert_eq!(l.lines(site).await.len(), 2);

    let second =
        json!({"type":"message","channel":"C1","user":"UB","ts":at(6.0),"text":"zebra crossing"});
    assert_eq!(l.said("e8", second.clone()).await, "accepted");
    assert_eq!(l.typed("UB", "t5", "stop").await, words::admins_stop());
    assert_eq!(l.typed("UA", "t6", "stop").await, words::ended());
    assert!(l.lines(site).await.is_empty());
    assert_eq!(l.typed("UA", "t7", "stop").await, words::not_tied());
    assert_eq!(l.said("e9", second).await, "ignored");
    // No table keeps a word of it.
    let tables: Vec<String> = sqlx::query_scalar(
        "SELECT table_name::text FROM information_schema.columns WHERE table_schema='public' AND column_name='workspace_id'",
    )
    .fetch_all(&l.db)
    .await
    .unwrap();
    assert!(tables.len() > 40);
    for table in tables {
        let left: bool = sqlx::query_scalar(&format!(
            "SELECT EXISTS(SELECT FROM {table} t WHERE workspace_id=$1 AND strpos(row_to_json(t)::text,'zebra')>0)"
        ))
        .bind(l.ws)
        .fetch_one(&l.db)
        .await
        .unwrap();
        assert!(!left, "words left in {table}");
    }
}

#[tokio::test]
async fn disconnecting_slack_takes_the_lines_away() {
    let l = lab().await;
    let site = l.project("Website", "website").await;
    l.typed("UA", "t1", "belongs to website").await;
    let ts = format!("{}.000100", Utc::now().timestamp() + 1);
    let said = json!({"type":"message","channel":"C1","user":"UA","ts":ts,"text":"Hello"});
    assert_eq!(l.said("e1", said).await, "accepted");
    assert_eq!(l.lines(site).await.len(), 1);
    let gone = json!({"team_id":"T1","event_id":"bye","event_time":Utc::now().timestamp()+1,"event":{"type":"app_uninstalled"}});
    assert_eq!(
        l.signed("/api/slack/events", gone).await.1["status"],
        "accepted"
    );
    assert!(l.lines(site).await.is_empty());
}
