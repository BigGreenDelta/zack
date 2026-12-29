//! Files on issues and questions, and lines from elsewhere on a project: who may read, add and end them.
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::path::Path;
use tokio::time::{Duration, Instant};
use zack_core::attachments::{self, New, Subject};
use zack_core::sources::{self, Said};
use zack_core::{Core, Envelope, Output, Principal};
use zack_proto::{ErrorCode::*, *};

mod common;

struct World {
    pool: PgPool,
    core: Core,
    ada: Principal,
    bob: Principal,
    agent: Principal,
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
        let pool = PgPoolOptions::new().max_connections(4).connect(&url).await;
        let pool = pool.expect("local Postgres");
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&pool, &migrations).await.unwrap();
        let ada = common::workspace(&pool).await;
        let core = Core::new(pool.clone(), None);
        let bob = join(&pool, ada, "bob", "human", None).await;
        let agent = join(&pool, ada, "bot", "agent", Some(ada.actor)).await;
        Self {
            pool,
            core,
            ada,
            bob,
            agent,
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let envelope = Envelope {
            input: op.parse(input.to_string().as_bytes(), true)?,
            idempotency_key: (op.kind != Kind::Read).then(|| Id::new_v4().to_string()),
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        match self.core.dispatch(who, envelope, deadline).await? {
            Output::Public(v) => Ok(v),
            _ => panic!("unexpected secret"),
        }
    }
    async fn issue(&self, scope: &str) -> Id {
        let id = Id::new_v4();
        let input =
            json!({"id":id,"mode":"commit","fields":{"title":"Draw the page","scope":scope}});
        self.call(self.ada, "issue.create", input).await.unwrap();
        id
    }
    async fn add(&self, who: Principal, id: Id, on: Id, name: &str) -> Result<(), ErrorCode> {
        let new = New {
            id,
            on: Subject::Issue(on),
            name,
            data: b"\x89PNG",
        };
        attachments::add(&self.core, who, new).await.map(drop)
    }
    async fn read(&self, who: Principal, id: Id) -> Result<Vec<u8>, ErrorCode> {
        attachments::read(&self.core, who, id).await.map(|f| f.2)
    }
}
async fn join(
    pool: &PgPool,
    ada: Principal,
    name: &str,
    kind: &str,
    owner: Option<Id>,
) -> Principal {
    let actor = sqlx::query_scalar(
        "INSERT INTO actors(workspace_id,name,handle,kind,owner_id) VALUES($1,$2,$2,$3,$4) RETURNING id",
    )
    .bind(ada.workspace)
    .bind(name)
    .bind(kind)
    .bind(owner)
    .fetch_one(pool)
    .await
    .unwrap();
    let connection = sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
    )
    .bind(ada.workspace)
    .bind(actor)
    .fetch_one(pool)
    .await
    .unwrap();
    Principal {
        actor,
        connection,
        ..ada
    }
}

#[tokio::test]
async fn a_file_is_seen_by_whoever_sees_its_issue() {
    let w = World::new().await;
    let (open, hidden) = (w.issue("workspace").await, w.issue("private").await);
    let (shot, secret) = (Id::new_v4(), Id::new_v4());
    w.add(w.agent, shot, open, "page.png").await.unwrap();
    // The answer got lost, and the same file comes again.
    w.add(w.agent, shot, open, "page.png").await.unwrap();
    let other = w.add(w.agent, shot, open, "other.png").await;
    assert_eq!(other.unwrap_err(), IdempotencyConflict);
    w.add(w.ada, secret, hidden, "secret.png").await.unwrap();

    assert_eq!(w.read(w.bob, shot).await.unwrap(), b"\x89PNG");
    assert_eq!(w.read(w.bob, secret).await.unwrap_err(), NotFound);
    let sneaked = w.add(w.bob, Id::new_v4(), hidden, "in.png").await;
    assert_eq!(sneaked.unwrap_err(), NotFound);
    for name in ["../up.png", "run.exe", ".png", "page"] {
        let refused = w.add(w.ada, Id::new_v4(), open, name).await;
        assert_eq!(refused.unwrap_err(), InvalidInput, "{name}");
    }
    let input = json!({"ref":format!("issue:{open}")});
    let issue = w.call(w.bob, "issue.get", input).await.unwrap();
    assert_eq!(issue["files"].as_array().unwrap().len(), 1, "{issue}");
    assert_eq!(issue["files"][0]["name"], "page.png");

    // An agent takes away only its own. A person also what an agent added.
    let mine = Id::new_v4();
    w.add(w.ada, mine, open, "mine.png").await.unwrap();
    let agent = attachments::remove(&w.core, w.agent, mine).await;
    assert_eq!(agent.unwrap_err(), Forbidden);
    let bob = attachments::remove(&w.core, w.bob, mine).await;
    assert_eq!(bob.unwrap_err(), Forbidden);
    attachments::remove(&w.core, w.bob, shot).await.unwrap();
    assert_eq!(w.read(w.ada, shot).await.unwrap_err(), NotFound);
    let left: i64 = sqlx::query_scalar("SELECT count(*) FROM files WHERE workspace_id=$1")
        .bind(w.ada.workspace)
        .fetch_one(&w.pool)
        .await
        .unwrap();
    assert_eq!(left, 2, "the bytes go with the file");
}

#[tokio::test]
async fn lines_from_elsewhere_are_paged_changed_and_ended() {
    let w = World::new().await;
    let project = Id::new_v4();
    let input = json!({"id":project,"expected":"0","name":"Website","slug":"website","tier":"firma",
        "health":"unknown","archived":false});
    w.call(w.ada, "project.save", input).await.unwrap();
    let origin = Id::new_v4();
    let mut tx = w.pool.begin().await.unwrap();
    let now = chrono::Utc::now();
    let ws = w.ada.workspace;
    for n in 0..5 {
        let (external, title) = (format!("call/{n}"), format!("Call {n}"));
        let line = Said {
            project,
            source: SourceOf::Recording,
            kind: SourceKind::Call,
            external: &external,
            origin: (n < 4).then_some(origin),
            at: now - chrono::Duration::hours(n),
            author: Some("Mara"),
            title: &title,
            link: Some("javascript:alert(1)"),
        };
        assert!(sources::put(&mut tx, ws, &line).await.unwrap());
        // Writing it again changes it and makes no second one.
        assert!(sources::put(&mut tx, ws, &line).await.unwrap());
    }
    tx.commit().await.unwrap();
    let page = |cursor: Value| {
        let mut input = json!({"id":project,"sources":true,"limit":3});
        if !cursor.is_null() {
            input["cursor"] = cursor;
        }
        input
    };
    let first = w
        .call(w.bob, "project.list", page(Value::Null))
        .await
        .unwrap();
    let first = &first["items"][0]["sources"];
    assert_eq!(first["total_count"], 5);
    assert_eq!(first["items"][0]["title"], "Call 0");
    assert!(first["items"][0]["link"].is_null(), "{first}");
    let next = w
        .call(w.bob, "project.list", page(first["cursor"].clone()))
        .await
        .unwrap();
    let next = &next["items"][0]["sources"];
    assert_eq!(next["items"].as_array().unwrap().len(), 2);
    assert_eq!(next["items"][1]["title"], "Call 4");
    // Unasked, nobody gets them.
    let plain = w
        .call(w.agent, "project.list", json!({"id":project}))
        .await
        .unwrap();
    assert!(plain["items"][0].get("sources").is_none(), "{plain}");

    let mut tx = w.pool.begin().await.unwrap();
    assert_eq!(sources::end(&mut tx, ws, origin).await.unwrap(), 4);
    tx.commit().await.unwrap();
    let left = w
        .call(w.bob, "project.list", page(Value::Null))
        .await
        .unwrap();
    assert_eq!(left["items"][0]["sources"]["items"][0]["title"], "Call 4");
}
