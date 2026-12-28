//! What steps aside, by hand or by itself, and how it comes back.
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{path::Path, time::Duration};
use tokio::time::Instant;
use zack_core::{Core, Envelope, Output, Principal, auth, sweep, sync};
use zack_proto::{ErrorCode::*, *};

fn id() -> String {
    Id::new_v4().to_string()
}

struct World {
    pool: PgPool,
    core: Core,
    ada: Principal,
    agent: Principal,
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect(&url)
            .await
            .expect("local Postgres");
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&pool, &migrations).await.unwrap();
        let slug = format!("test-{}", Id::new_v4());
        let ada = auth::bootstrap_workspace(&pool, &slug, "Ada", "ada@example.test")
            .await
            .unwrap();
        let agent: Id = sqlx::query_scalar(
            "INSERT INTO actors(workspace_id,name,handle,kind,owner_id) VALUES($1,'Bot','bot','agent',$2) RETURNING id",
        )
        .bind(ada.workspace)
        .bind(ada.actor)
        .fetch_one(&pool)
        .await
        .unwrap();
        let connection = sqlx::query_scalar(
            "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
        )
        .bind(ada.workspace)
        .bind(agent)
        .fetch_one(&pool)
        .await
        .unwrap();
        let agent = Principal {
            actor: agent,
            connection,
            ..ada
        };
        let core = Core::new(pool.clone(), None);
        Self {
            pool,
            core,
            ada,
            agent,
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let envelope = Envelope {
            input: op.parse(input.to_string().as_bytes(), true)?,
            idempotency_key: (op.kind != Kind::Read).then(id),
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        match self.core.dispatch(who, envelope, deadline).await? {
            Output::Public(v) => Ok(v),
            _ => panic!("unexpected secret"),
        }
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        let shown = input.to_string();
        let done = self.call(self.ada, op, input).await;
        done.unwrap_or_else(|e| panic!("{op} failed with {e:?}: {shown}"))
    }
    async fn sql(&self, sql: &str) {
        let query = sqlx::query(sql).bind(self.ada.workspace);
        query.execute(&self.pool).await.unwrap();
    }
    async fn project(&self, name: &str) -> String {
        let project = id();
        let input = json!({"id":project,"expected":"0","name":name,"slug":name.to_lowercase(),
            "tier":"firma","health":"unknown","archived":false});
        self.ok("project.save", input).await;
        project
    }
    async fn issue(&self, fields: Value) -> String {
        let issue = id();
        let input = json!({"id":issue,"fields":fields,"mode":"commit"});
        self.ok("issue.create", input).await;
        issue
    }
    /// Change one issue as it is now.
    async fn patch(&self, who: Principal, issue: &str, patch: Value) -> Result<Value, ErrorCode> {
        let rev = self.row(issue).await["rev"].clone();
        let input = json!({"id":issue,"expected":rev,"patch":patch});
        self.call(who, "issue.update", input).await
    }
    async fn rows(&self) -> Vec<Value> {
        let page = sync::sync_page(&self.pool, self.ada, Seq::ZERO, None, Some(500), None);
        let page = json!(page.await.unwrap());
        page["objects"].as_array().unwrap().clone()
    }
    /// A record as a new replica gets it.
    async fn row(&self, id: &str) -> Value {
        let rows = self.rows().await;
        let row = rows.into_iter().find(|r| r["id"] == id);
        row.map_or(Value::Null, |r| r["data"].clone())
    }
    async fn listed(&self) -> usize {
        let page = self.ok("issue.list", json!({})).await;
        page["items"].as_array().unwrap().len()
    }
    async fn last(&self) -> Value {
        self.ok("event.list", json!({"limit":1})).await["items"][0].clone()
    }
    async fn sweep(&self) -> u32 {
        let swept = sweep::run_sweep_for_workspace(&self.pool, self.ada.workspace);
        swept.await.unwrap().quiet
    }
    async fn age(&self) {
        self.sql("UPDATE projects SET quiet_from=now()-interval '15 days',updated_at=now()-interval '15 days' WHERE workspace_id=$1").await;
        for table in ["issues", "comments"] {
            self.sql(&format!(
                "UPDATE {table} SET updated_at=now()-interval '15 days' WHERE workspace_id=$1"
            ))
            .await;
        }
    }
}

#[tokio::test]
async fn an_archived_issue_leaves_the_lists_and_comes_back_whole() {
    let w = World::new().await;
    let parent = w.issue(json!({"title":"Parent"})).await;
    let child = w.issue(json!({"title":"Child","parent":parent})).await;
    let comment = id();
    let input = json!({"id":comment,"issue":parent,"body":"Keep this"});
    w.ok("issue.comment", input).await;

    let away = json!({"archived":true});
    assert_eq!(
        w.patch(w.agent, &parent, away.clone()).await,
        Err(Forbidden)
    );
    w.patch(w.ada, &parent, away).await.unwrap();
    assert_eq!(w.listed().await, 1);
    assert_eq!(w.row(&parent).await["archived"], true);
    let gone = json!({"ref":format!("issue:{parent}")});
    assert_eq!(
        w.call(w.ada, "issue.get", gone.clone()).await,
        Err(NotFound)
    );
    let title = json!({"title":"No"});
    assert_eq!(w.patch(w.ada, &parent, title).await, Err(NotFound));
    let title = json!({"title":"Child of an archived issue"});
    w.patch(w.ada, &child, title).await.unwrap();

    w.patch(w.ada, &parent, json!({"archived":false}))
        .await
        .unwrap();
    assert_eq!(w.listed().await, 2);
    assert_eq!(w.row(&comment).await["body"], "Keep this");
    assert_eq!(w.row(&parent).await["archived"], Value::Null);
    let back = w.last().await;
    assert_eq!(back["op"], "issue.update");
    w.ok("event.undo", json!({"event_id":back["id"]})).await;
    assert_eq!(w.row(&parent).await["archived"], true);
}

#[tokio::test]
async fn an_issue_comes_back_where_it_still_fits() {
    let w = World::new().await;
    let (a, b) = (w.project("A").await, w.project("B").await);
    let parent = w.issue(json!({"title":"Parent","project":a})).await;
    let child = json!({"title":"Child","project":a,"parent":parent});
    let child = w.issue(child).await;
    w.sql("UPDATE issues SET status='backlog',expires_at=now()-interval '1 day' WHERE workspace_id=$1").await;
    w.patch(w.ada, &child, json!({"archived":true}))
        .await
        .unwrap();
    w.patch(w.ada, &parent, json!({"project":b})).await.unwrap();
    w.patch(w.ada, &child, json!({"archived":false}))
        .await
        .unwrap();
    let back = w.row(&child).await;
    assert_eq!(
        (&back["parent"], &back["project"]),
        (&Value::Null, &json!(a))
    );
    let until: Time = serde_json::from_value(back["expires_at"].clone()).unwrap();
    assert!(until > chrono::Utc::now() + chrono::Duration::days(6));
}

#[tokio::test]
async fn an_issue_whose_creation_was_undone_is_in_no_archive() {
    let w = World::new().await;
    let issue = w.issue(json!({"title":"Oops"})).await;
    let made = w.last().await;
    w.ok("event.undo", json!({"event_id":made["id"]})).await;
    assert_eq!(w.row(&issue).await, Value::Null);
    let back = json!({"id":issue,"expected":"2","patch":{"archived":false}});
    assert_eq!(w.call(w.ada, "issue.update", back).await, Err(NotFound));
}

#[tokio::test]
async fn a_quiet_project_steps_aside_and_any_change_in_it_brings_it_back() {
    let w = World::new().await;
    let (still, busy, shut) = (
        w.project("Still").await,
        w.project("Busy").await,
        w.project("Shut").await,
    );
    let issue = w.issue(json!({"title":"Later","project":still})).await;
    let due = json!({"title":"Due","project":busy,"due_on":"2027-06-01"});
    w.issue(due).await;
    let inside = w.issue(json!({"title":"Inside","project":shut})).await;
    let mut input = w.row(&shut).await;
    (input["expected"], input["archived"]) = (input["rev"].take(), json!(true));
    input.as_object_mut().unwrap().remove("rev");
    w.ok("project.save", input).await;
    assert_eq!(w.sweep().await, 0, "two weeks have to pass");

    let changes = [
        (
            "issue.comment",
            json!({"issue":issue,"body":"Still wanted"}),
        ),
        (
            "issue.create",
            json!({"mode":"commit","fields":{"title":"New","project":still}}),
        ),
        (
            "contact.save",
            json!({"expected":"0","project":still,"name":"Grace"}),
        ),
    ];
    for (op, mut input) in changes {
        w.age().await;
        w.sql("UPDATE contacts SET updated_at=now()-interval '15 days' WHERE workspace_id=$1")
            .await;
        assert_eq!(w.sweep().await, 1, "before {op}");
        assert_eq!(w.last().await["op"], "sweep.quiet");
        assert_eq!(w.row(&still).await["archived"], true);
        assert_eq!(w.row(&busy).await["archived"], false);
        assert_eq!(w.sweep().await, 0);
        input["id"] = json!(id());
        w.ok(op, input).await;
        assert_eq!(w.row(&still).await["archived"], false, "after {op}");
    }
    let input = json!({"id":id(),"issue":inside,"body":"Still talking"});
    w.ok("issue.comment", input).await;
    assert_eq!(w.row(&shut).await["archived"], true, "a person did that");
}
