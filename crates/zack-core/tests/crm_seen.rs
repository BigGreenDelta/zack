//! Exercise the wire from the same commit, as owner, colleague and a pre-CRM installation.
mod common;
use serde_json::{Value, json};
use sqlx::PgPool;
use std::{path::Path, time::Duration};
use zack_core::{
    Core, Envelope, Output, Principal,
    sync::{self, Audience, Frame},
};
use zack_proto::*;

struct Lab {
    db: PgPool,
    core: Core,
    owner: Principal,
    other: Principal,
}
impl Lab {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL").unwrap();
        let db = PgPool::connect(&url).await.unwrap();
        zack_core::run_migrations(
            &db,
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations"),
        )
        .await
        .unwrap();
        let owner = common::workspace(&db).await;
        let (actor,connection)=sqlx::query_as(
        "WITH person AS (INSERT INTO actors(workspace_id,name,handle,kind) VALUES($1,'Other','other','human') RETURNING id)
        INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key)
        SELECT $1,id,'test','test','' FROM person RETURNING actor_id,id")
        .bind(owner.workspace).fetch_one(&db).await.unwrap();
        let other = Principal {
            actor,
            connection,
            ..owner
        };
        let options: sqlx::postgres::PgConnectOptions = url.parse().unwrap();
        let core = Core::new(
            PgPool::connect_with(options.options([("role", "zack_runtime")]))
                .await
                .unwrap(),
            None,
        );
        Self {
            db,
            core,
            owner,
            other,
        }
    }
    async fn call(
        &self,
        who: Principal,
        op: &str,
        input: Value,
        key: Id,
        crm: bool,
    ) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let input = op.parse(input.to_string().as_bytes(), true)?;
        let env = Envelope {
            input,
            idempotency_key: (op.kind != Kind::Read).then(|| key.to_string()),
        };
        let until = tokio::time::Instant::now() + Duration::from_secs(30);
        let Output::Public(v) = self.core.dispatch_for(who, env, until, None, crm).await? else {
            panic!()
        };
        Ok(v)
    }
    async fn ok(&self, op: &str, input: Value) -> Value {
        self.call(self.owner, op, input, Id::new_v4(), true)
            .await
            .unwrap_or_else(|e| panic!("{op}: {e:?}"))
    }
    async fn page(&self, who: Principal, since: Seq, crm: bool) -> Value {
        let page = sync::sync_page_for(
            &self.core.pool,
            who,
            since,
            Some(Seq::from(1)),
            Some(500),
            None,
            crm,
        )
        .await
        .unwrap();
        let mut page = json!(page);
        if !crm {
            leave_out_of_page("key-call,2026-12", &mut page);
        }
        page
    }
}

#[tokio::test]
async fn snapshots_and_frames_require_every_parent_and_skip_imports() {
    let l = Lab::new().await;
    let w = l.owner.workspace;
    let [company, contact, note, imported] = std::array::from_fn(|_| Id::new_v4());
    let mut tx = l.db.begin().await.unwrap();
    Frame::default().stage(&mut tx, l.owner).await.unwrap();
    let since = sync::next_seq(&mut tx, w).await.unwrap();
    sqlx::query(
        "INSERT INTO companies(workspace_id,id,creator_id,name,scope,fields)
        VALUES ($1,$2,$3,'Company','private','{\"city\":\"Moonville\"}')",
    )
    .bind(w)
    .bind(company)
    .bind(l.owner.actor)
    .execute(&mut *tx)
    .await
    .unwrap();
    sqlx::query("INSERT INTO contacts(workspace_id,id,creator_id,name) VALUES ($1,$2,$3,'Public')")
        .bind(w)
        .bind(contact)
        .bind(l.owner.actor)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO contact_notes(workspace_id,id,contact_id,contacts,companies,author_id,at,kind,text,source)
        VALUES ($1,$2,$3,ARRAY[$3],ARRAY[$4],$5,now(),'note','Sundew',NULL),
               ($1,$6,$3,ARRAY[$3],'{}',$5,now(),'meeting','Cloudberry','file')")
    .bind(w).bind(note).bind(contact).bind(company).bind(l.owner.actor).bind(imported).execute(&mut *tx).await.unwrap();
    let mut frame = Frame::default();
    for (kind, id) in [
        ("contact", contact),
        ("company", company),
        ("contact_note", note),
        ("contact_note", imported),
    ] {
        frame.upsert(kind, id, Rev::from(1));
    }
    frame.stage(&mut tx, l.owner).await.unwrap();
    sync::next_seq(&mut tx, w).await.unwrap();
    tx.commit().await.unwrap();
    for start in [Seq::ZERO, since] {
        let owner = l.page(l.owner, start, true).await.to_string();
        assert!(
            owner.contains("Sundew") && owner.contains("Moonville"),
            "{owner}"
        );
        assert!(!owner.contains("Cloudberry") && !owner.contains(&imported.to_string()));
        let other = l.page(l.other, start, true).await.to_string();
        assert!(other.contains("Public"));
        assert!(
            !other.contains("Sundew") && !other.contains(&company.to_string()),
            "{other}"
        );
        let old = l.page(l.owner, start, false).await.to_string();
        assert!(!old.contains("Public") && !old.contains("Moonville") && !old.contains("Sundew"));
    }
    let other = l
        .call(
            l.other,
            "contact.list",
            json!({"id": contact}),
            Id::new_v4(),
            true,
        )
        .await
        .unwrap();
    assert_eq!(other["items"][0]["notes"]["total_count"], 1, "{other}");
    assert!(!other.to_string().contains("Sundew"));
    let old = l
        .call(l.owner, "contact.list", json!({}), Id::new_v4(), false)
        .await
        .unwrap();
    assert_eq!(old["total_count"], 0, "{old}");
    for word in ["Moonville", "Sundew"] {
        let query = json!({"query":word});
        let own = l.ok("search", query.clone()).await;
        assert_eq!(own["total_count"], 1, "{own}");
        let other = l
            .call(l.other, "search", query, Id::new_v4(), true)
            .await
            .unwrap();
        assert_eq!(other["total_count"], 0, "{other}");
    }
}

#[tokio::test]
async fn old_clients_follow_project_changes_at_the_commit_that_made_them() {
    let l = Lab::new().await;
    let [project, contact, note] = std::array::from_fn(|_| Id::new_v4());
    l.ok("project.save",json!({"id":project,"expected":"0","name":"Project","slug":"sales","tier":"firma","health":"unknown","archived":false})).await;
    let mut tx = l.db.begin().await.unwrap();
    let w = l.owner.workspace;
    sqlx::query("INSERT INTO contacts(workspace_id,id,creator_id,name) VALUES ($1,$2,$3,'Person')")
        .bind(w)
        .bind(contact)
        .bind(l.owner.actor)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO contact_notes(workspace_id,id,contact_id,contacts,author_id,at,kind,text)
        VALUES ($1,$2,$3,ARRAY[$3],$4,now(),'note','Follow me')",
    )
    .bind(w)
    .bind(note)
    .bind(contact)
    .bind(l.owner.actor)
    .execute(&mut *tx)
    .await
    .unwrap();
    let since = sync::head(&mut tx, w).await.unwrap();
    let subject = Ref::Object {
        kind: "contact".into(),
        id: contact,
    };
    for (rev, from, to) in [(2, None, Some(project)), (3, Some(project), None)] {
        sqlx::query("UPDATE contacts SET project_id=$3,rev=rev+1 WHERE workspace_id=$1 AND id=$2")
            .bind(w)
            .bind(contact)
            .bind(to)
            .execute(&mut *tx)
            .await
            .unwrap();
        let mut f = Frame::default();
        let change = Change {
            subject: subject.clone(),
            field: "project".into(),
            before: from.map(|v| json!(v)),
            after: to.map(|v| json!(v)),
        };
        f.event(
            "contact.save",
            vec![subject.clone()],
            vec![change],
            false,
            Audience::workspace(),
        );
        f.upsert("contact", contact, Rev::from(rev));
        f.stage(&mut tx, l.owner).await.unwrap();
        sync::next_seq(&mut tx, w).await.unwrap();
    }
    tx.commit().await.unwrap();
    let page = l.page(l.owner, since, false).await;
    let frames = page["frames"].as_array().unwrap();
    assert_eq!(frames.len(), 2, "{page}");
    assert!(frames[0].to_string().contains("Follow me"));
    let last = frames[1]["changes"].as_array().unwrap();
    for id in [contact, note] {
        assert!(
            last.iter()
                .any(|c| c["type"] == "remove" && c["id"] == json!(id)),
            "{page}"
        );
    }
}

#[tokio::test]
async fn a_private_view_is_undoable_and_its_receipt_loses_access() {
    let l = Lab::new().await;
    l.ok("crm.setup", json!({})).await;
    let id = Id::new_v4();
    let input =
        json!({"view":{"id":id,"expected":"0","name":"Hidden","visibility":"private","of":"deal"}});
    let key = Id::new_v4();
    l.call(l.owner, "crm.save", input.clone(), key, true)
        .await
        .unwrap();
    let history = l
        .ok("event.list", json!({"subject":format!("crm_view:{id}")}))
        .await;
    let event = &history["items"][0]["id"];
    assert!(event.is_string(), "{history}");
    assert!(
        !l.ok("crm.setup", json!({})).await["views"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    let other = l
        .call(l.other, "crm.setup", json!({}), Id::new_v4(), true)
        .await
        .unwrap();
    assert!(!other.to_string().contains("Hidden"));
    l.ok("event.undo", json!({"event_id":event})).await;
    assert!(
        !l.ok("crm.setup", json!({}))
            .await
            .to_string()
            .contains("Hidden")
    );
    assert_eq!(
        l.call(l.owner, "crm.save", input, key, true)
            .await
            .unwrap_err(),
        ErrorCode::NotFound
    );
}
