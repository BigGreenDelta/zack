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
    for word in ["Moonville", "Sundew", "Public"] {
        let old = l
            .call(
                l.owner,
                "search",
                json!({"query":word}),
                Id::new_v4(),
                false,
            )
            .await
            .unwrap();
        assert_eq!(old["total_count"], 0, "{old}");
    }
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
    let input = json!({"id":id,"expected":"0","name":"Hidden","visibility":"private","layout":"list","filter":{},"customers":{"step":"late"}});
    let key = Id::new_v4();
    l.call(l.owner, "view.save", input.clone(), key, true)
        .await
        .unwrap();
    let history = l
        .ok("event.list", json!({"subject":format!("saved_view:{id}")}))
        .await;
    let event = &history["items"][0]["id"];
    assert!(event.is_string(), "{history}");
    let seen = async |who| l.page(who, Seq::ZERO, true).await.to_string();
    assert!(seen(l.owner).await.contains("Hidden"));
    assert!(!seen(l.other).await.contains("Hidden"));
    l.ok("event.undo", json!({"event_id":event})).await;
    let page = l.page(l.owner, Seq::ZERO, true).await;
    let gone = page["snapshot"].to_string();
    assert!(
        gone.contains("Hidden") == gone.contains("\"archived\":true"),
        "{gone}"
    );
    assert_eq!(
        l.call(l.owner, "view.save", input, key, true)
            .await
            .unwrap_err(),
        ErrorCode::NotFound
    );
}

/// A program of 1.0 would show a view of customers as one of all issues.
#[tokio::test]
async fn an_old_program_never_receives_a_view_of_customers() {
    let l = Lab::new().await;
    let [hers, turned] = std::array::from_fn(|_| Id::new_v4());
    let view = |id: Id, rev: &str, name: &str, more: Value| {
        let mut v = json!({"id":id,"expected":rev,"name":name,"visibility":"workspace","layout":"list","filter":{}});
        for (k, x) in more.as_object().unwrap() {
            v[k] = x.clone();
        }
        v
    };
    l.ok("view.save", view(turned, "0", "Plain", json!({})))
        .await;
    let since = l.page(l.owner, Seq::ZERO, true).await["high_water"].clone();
    let since: Seq = serde_json::from_value(since).unwrap();
    let step = json!({"customers":{"step":"none"}});
    l.ok("view.save", view(hers, "0", "Orchard", step.clone()))
        .await;
    l.ok("view.save", view(turned, "1", "Meadow", step)).await;
    for from in [Seq::ZERO, since] {
        let new = l.page(l.other, from, true).await.to_string();
        assert!(new.contains("Orchard") && new.contains("Meadow"), "{new}");
        let old = l.page(l.other, from, false).await;
        let text = old.to_string();
        assert!(
            !text.contains("Orchard") && !text.contains("Meadow"),
            "{old}"
        );
        assert!(!text.contains("customers"), "{old}");
        // The one it knew is taken from it.
        let changes = old["frames"].as_array().into_iter().flatten();
        let mut changes = changes.flat_map(|f| f["changes"].as_array().unwrap());
        assert_eq!(
            changes.any(|c| c["type"] == "remove" && c["id"] == json!(turned)),
            from == since,
            "{old}"
        );
    }
    // Nor does it write in one, or take the answer of a new program for its own.
    let key = Id::new_v4();
    let name = view(hers, "1", "Mine", json!({}));
    let old = l.call(l.other, "view.save", name.clone(), key, false).await;
    assert_eq!(old.unwrap_err(), ErrorCode::NotFound);
    let still = l.page(l.owner, Seq::ZERO, true).await.to_string();
    assert!(still.contains("Orchard") && !still.contains("Mine"));
    let key = Id::new_v4();
    l.call(l.other, "view.save", name.clone(), key, true)
        .await
        .unwrap();
    let again = l.call(l.other, "view.save", name, key, false).await;
    assert_eq!(again.unwrap_err(), ErrorCode::NotFound);
}

impl Lab {
    async fn undo_last(&self, kind: &str, id: Id) {
        let history = self
            .ok("event.list", json!({"subject":format!("{kind}:{id}")}))
            .await;
        let event = &history["items"][0];
        assert_eq!(event["undoable"], true, "{history}");
        self.ok("event.undo", json!({"event_id":event["id"]})).await;
    }
}

#[tokio::test]
async fn a_deal_is_found_by_its_own_field_until_undo() {
    let l = Lab::new().await;
    let [field, deal] = std::array::from_fn(|_| Id::new_v4());
    l.ok("crm.setup", json!({})).await;
    l.ok("crm.save",json!({"field":{"id":field,"expected":"0","of":"deal","key":"region","name":"Region","type":"text"}})).await;
    l.ok(
        "crm.save",
        json!({"field":{"id":field,"expected":"1","name":"Area"}}),
    )
    .await;
    l.undo_last("crm_field", field).await;
    let setup = l.ok("crm.setup", json!({})).await;
    assert_eq!(setup["fields"][0]["name"], "Region", "{setup}");
    l.ok(
        "deal.save",
        json!({"id":deal,"expected":"0","name":"Window repair","fields":{"region":"Seabrook"}}),
    )
    .await;
    let query = json!({"query":"Seabrook","kinds":["deal"]});
    let hits = l.ok("search", query.clone()).await;
    assert_eq!(
        hits["items"][0]["source"]["ref"],
        format!("deal:{deal}"),
        "{hits}"
    );
    let snapshot = l.page(l.other, Seq::ZERO, true).await;
    assert!(snapshot.to_string().contains("Seabrook"), "{snapshot}");
    l.undo_last("deal", deal).await;
    assert_eq!(l.ok("search", query).await["total_count"], 0);
}

#[tokio::test]
async fn a_receipt_rechecks_a_former_company_of_a_shared_deal() {
    let l = Lab::new().await;
    let [company, deal, key] = std::array::from_fn(|_| Id::new_v4());
    l.ok("crm.setup", json!({})).await;
    sqlx::query(
        "INSERT INTO companies(workspace_id,id,creator_id,name) VALUES($1,$2,$3,'Factory')",
    )
    .bind(l.owner.workspace)
    .bind(company)
    .bind(l.other.actor)
    .execute(&l.db)
    .await
    .unwrap();
    let input = json!({"id":deal,"expected":"0","name":"Installation","companies":[company]});
    let first = l
        .call(l.owner, "deal.save", input.clone(), key, true)
        .await
        .unwrap();
    l.ok(
        "deal.save",
        json!({"id":deal,"expected":first["rev"],"companies":[]}),
    )
    .await;
    sqlx::query("UPDATE companies SET scope='private',rev=rev+1 WHERE workspace_id=$1 AND id=$2")
        .bind(l.owner.workspace)
        .bind(company)
        .execute(&l.db)
        .await
        .unwrap();
    assert_eq!(
        l.call(l.owner, "deal.save", input, key, true)
            .await
            .unwrap_err(),
        ErrorCode::NotFound
    );
    let history = l
        .ok("event.list", json!({"subject":format!("deal:{deal}")}))
        .await;
    assert!(
        !history.to_string().contains(&company.to_string()),
        "{history}"
    );
}

#[tokio::test]
async fn renaming_a_pipeline_and_changing_the_currency_are_reversible() {
    let l = Lab::new().await;
    let before = l.ok("crm.setup", json!({})).await;
    let pipe = &before["pipelines"][0];
    l.ok(
        "crm.save",
        json!({"pipeline":{"id":pipe["id"],"expected":pipe["rev"],"name":"Distribution"}}),
    )
    .await;
    l.ok(
        "crm.save",
        json!({"settings":{"expected":before["settings"]["rev"],"currency":"GBP"}}),
    )
    .await;
    l.undo_last(
        "crm_pipeline",
        serde_json::from_value(pipe["id"].clone()).unwrap(),
    )
    .await;
    l.undo_last("crm_settings", l.owner.workspace).await;
    let after = l.ok("crm.setup", json!({})).await;
    assert_eq!(after["pipelines"][0]["name"], pipe["name"]);
    assert_eq!(
        after["settings"]["currency"],
        before["settings"]["currency"]
    );
}

#[tokio::test]
async fn first_setup_moves_an_old_backlink_to_the_note_that_wrote_it() {
    let l = Lab::new().await;
    let [page, contact, note, company] = std::array::from_fn(|_| Id::new_v4());
    l.ok("page.save",json!({"id":page,"expected":"0","slug":"price-list","title":"Prices","markdown":"Prices","scope":"workspace","purpose":"knowledge"})).await;
    let w = l.owner.workspace;
    let mut tx = l.db.begin().await.unwrap();
    // Simulate the former document with the timeline folded into its contact.
    sqlx::query("INSERT INTO contacts(workspace_id,id,creator_id,name,company) VALUES($1,$2,$3,'Customer','[[price-list]]')")
        .bind(w).bind(contact).bind(l.owner.actor).execute(&mut *tx).await.unwrap();
    zack_memory::index::refresh(&mut tx, w, EntityKind::Contact, contact)
        .await
        .unwrap();
    sqlx::query("UPDATE contacts SET company=NULL WHERE workspace_id=$1 AND id=$2")
        .bind(w)
        .bind(contact)
        .execute(&mut *tx)
        .await
        .unwrap();
    sqlx::query("INSERT INTO companies(workspace_id,id,creator_id,name,scope) VALUES($1,$2,$3,'Other','private')")
        .bind(w).bind(company).bind(l.owner.actor).execute(&mut *tx).await.unwrap();
    sqlx::query("INSERT INTO contact_notes(workspace_id,id,author_id,contact_id,contacts,companies,kind,text,at)
        VALUES($1,$2,$3,$4,ARRAY[$4::uuid],ARRAY[$5::uuid],'note','[[price-list]]',now())")
        .bind(w).bind(note).bind(l.owner.actor).bind(contact).bind(company).execute(&mut *tx).await.unwrap();
    tx.commit().await.unwrap();
    l.ok("crm.setup", json!({})).await;
    let input = json!({"ref":"wiki:price-list"});
    let backlinks = l.ok("page.get", input.clone()).await;
    assert_eq!(
        backlinks["backlinks"],
        json!([format!("contact_note:{note}")]),
        "{backlinks}"
    );
    let other = l
        .call(l.other, "page.get", input, Id::new_v4(), true)
        .await
        .unwrap();
    assert_eq!(other["backlinks"], json!([]), "{other}");
}

#[tokio::test]
async fn legacy_receipts_for_a_contact_and_note_end_with_the_project_link() {
    let l = Lab::new().await;
    let [project, contact, note, ck, nk] = std::array::from_fn(|_| Id::new_v4());
    l.ok("project.save",json!({"id":project,"expected":"0","name":"Company","slug":"sales","tier":"firma","health":"unknown","archived":false})).await;
    let contact_input = json!({"id":contact,"expected":"0","name":"Baker","project":project});
    let note_input = json!({"id":note,"expected":"0","contact":contact,"text":"Call on Monday"});
    let writes = [
        ("contact.save", contact_input, ck),
        ("note.save", note_input, nk),
    ];
    for (op, input, key) in &writes {
        l.call(l.owner, op, input.clone(), *key, false)
            .await
            .unwrap();
    }
    sqlx::query("UPDATE contacts SET project_id=NULL,rev=rev+1 WHERE workspace_id=$1 AND id=$2")
        .bind(l.owner.workspace)
        .bind(contact)
        .execute(&l.db)
        .await
        .unwrap();
    for (op, input, key) in writes {
        assert_eq!(
            l.call(l.owner, op, input.clone(), key, false)
                .await
                .unwrap_err(),
            ErrorCode::NotFound
        );
        assert!(l.call(l.owner, op, input, key, true).await.is_ok());
    }
}

#[tokio::test]
async fn company_mentions_in_own_fields_reach_the_page_only_for_its_readers() {
    let l = Lab::new().await;
    let [page, company] = std::array::from_fn(|_| Id::new_v4());
    l.ok("page.save",json!({"id":page,"expected":"0","slug":"service","title":"Service","markdown":"Repairs","scope":"workspace","purpose":"knowledge"})).await;
    let w = l.owner.workspace;
    let mut tx = l.db.begin().await.unwrap();
    let since = sync::head(&mut tx, w).await.unwrap();
    sqlx::query("INSERT INTO companies(workspace_id,id,creator_id,name,scope,fields) VALUES($1,$2,$3,'Studio','private',$4)")
        .bind(w).bind(company).bind(l.owner.actor).bind(json!({"terms":"[[service]]"})).execute(&mut *tx).await.unwrap();
    let mut f = Frame::default();
    f.event(
        "company.save",
        vec![Ref::Object {
            kind: "company".into(),
            id: company,
        }],
        vec![],
        false,
        Audience::private(l.owner.actor, l.owner.actor),
    );
    f.upsert("company", company, Rev::from(1));
    f.stage(&mut tx, l.owner).await.unwrap();
    sync::next_seq(&mut tx, w).await.unwrap();
    tx.commit().await.unwrap();
    let wanted = format!("company:{company}");
    let input = json!({"ref":"wiki:service"});
    let backlinks = l.ok("page.get", input.clone()).await;
    assert_eq!(backlinks["backlinks"], json!([wanted]), "{backlinks}");
    let other = l
        .call(l.other, "page.get", input, Id::new_v4(), true)
        .await
        .unwrap();
    assert_eq!(other["backlinks"], json!([]), "{other}");
    assert!(
        l.page(l.owner, since, true)
            .await
            .to_string()
            .contains(&wanted)
    );
    assert!(
        !l.page(l.other, since, true)
            .await
            .to_string()
            .contains(&company.to_string())
    );
}

#[tokio::test]
async fn archived_issues_lose_a_deal_that_goes_private() {
    let l = Lab::new().await;
    let deal = Id::new_v4();
    l.ok("crm.setup", json!({})).await;
    let saved = l
        .ok(
            "deal.save",
            json!({"id":deal,"expected":"0","name":"Installation"}),
        )
        .await;
    let issue: Id = sqlx::query_scalar("INSERT INTO issues(workspace_id,number,title,creator_id,about_deals) VALUES($1,1,'Survey',$2,ARRAY[$3::uuid]) RETURNING id")
        .bind(l.owner.workspace).bind(l.owner.actor).bind(deal).fetch_one(&l.db).await.unwrap();
    // An open one stands in the way.
    let input = json!({"id":deal,"expected":saved["rev"],"scope":"private"});
    assert_eq!(
        l.call(l.owner, "deal.save", input.clone(), Id::new_v4(), true)
            .await,
        Err(ErrorCode::InvalidTransition)
    );
    sqlx::query("UPDATE issues SET archived_at=now() WHERE workspace_id=$1")
        .bind(l.owner.workspace)
        .execute(&l.db)
        .await
        .unwrap();
    l.ok("deal.save", input).await;
    let left: Vec<Id> = sqlx::query_scalar("SELECT about_deals FROM issues WHERE id=$1")
        .bind(issue)
        .fetch_one(&l.db)
        .await
        .unwrap();
    assert!(left.is_empty());
    let epoch: i64 = sqlx::query_scalar("SELECT access_epoch FROM workspaces WHERE id=$1")
        .bind(l.owner.workspace)
        .fetch_one(&l.db)
        .await
        .unwrap();
    for since in [Seq::ZERO, Seq::from(1)] {
        let epoch = Some(Seq::new(epoch).unwrap());
        let page =
            sync::sync_page_for(&l.core.pool, l.other, since, epoch, Some(500), None, true).await;
        let page = json!(page.unwrap()).to_string();
        assert!(!page.contains(&deal.to_string()), "{page}");
    }
    // Only whoever sees the deal reads in the history that it was there.
    let subject = json!({"subject":format!("issue:{issue}")});
    let own = l.ok("event.list", subject.clone()).await;
    let change = &own["items"][0]["changes"][0];
    assert_eq!(
        (&change["field"], &change["before"], &change["after"]),
        (&json!("about"), &json!({"deals":[deal]}), &Value::Null)
    );
    let other = l
        .call(l.other, "event.list", subject, Id::new_v4(), true)
        .await
        .unwrap();
    assert_eq!(other["items"], json!([]));
}

/// Aborted copies are in nobody's way, and whoever still reads an older one reads to its end.
#[tokio::test]
async fn starting_again_takes_no_place_from_anybody() {
    let l = Lab::new().await;
    let page = async |limit: u32, cursor: Option<&str>| {
        let page = sync::sync_page(&l.core.pool, l.owner, Seq::ZERO, None, Some(limit), cursor);
        page.await.unwrap()
    };
    let mut starts = vec![];
    for n in 0..5 {
        let new = json!({"id":Id::new_v4(),"expected":"0","name":format!("Shop {n}")});
        l.ok("company.save", new).await;
        starts.push((n + 1, page(1, None).await));
    }
    let shops = |p: &SyncPage| {
        let rows = p.objects.iter().flatten();
        rows.filter(|r| r.kind == "company")
            .map(|r| r.id)
            .collect::<Vec<_>>()
    };
    for (n, first) in starts {
        let (mut seen, mut cursor) = (shops(&first), first.cursor.clone());
        while let Some(at) = cursor {
            let next = page(2, Some(&at)).await;
            assert_eq!(next.high_water, first.high_water);
            seen.extend(shops(&next));
            if !next.more {
                assert_eq!(next.through, first.high_water);
            }
            cursor = next.cursor;
        }
        let all = seen.len();
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), all, "nothing comes twice");
        assert!((n..=5).contains(&all), "{n}: {all}");
        // The frames from there on say everything that came later.
        let later = l.page(l.owner, first.high_water, true).await.to_string();
        for id in shops(&page(500, None).await) {
            assert!(seen.contains(&id) || later.contains(&id.to_string()));
        }
    }
}

/// A program loads the state of today, and its copy goes. An older copy of the same connection has
/// not got what was saved in between, and no later frame brings it. So the program starts over.
#[tokio::test]
async fn nobody_goes_on_in_an_older_copy() {
    let l = Lab::new().await;
    // An agent may load with the private things of its person or without them.
    let (actor, connection): (Id, Id) = sqlx::query_as(
        "WITH agent AS (INSERT INTO actors(workspace_id,name,handle,kind,owner_id) VALUES($1,'Bot','bot','agent',$2) RETURNING id)
         INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key,scopes)
         SELECT $1,id,'test','test','',ARRAY[$3] FROM agent RETURNING actor_id,id",
    )
    .bind(l.owner.workspace)
    .bind(l.owner.actor)
    .bind(zack_core::access::PRIVATE_SCOPE)
    .fetch_one(&l.db)
    .await
    .unwrap();
    let bot = Principal {
        actor,
        connection,
        private: true,
        ..l.owner
    };
    let page = async |who: Principal, cursor: Option<&str>| {
        sync::sync_page(&l.core.pool, who, Seq::ZERO, None, Some(1), cursor).await
    };
    let shop = async |name: &str| {
        let new = json!({"id":Id::new_v4(),"expected":"0","name":name});
        l.ok("company.save", new).await;
    };
    shop("Shop 1").await;
    let a = page(bot, None).await.unwrap();
    shop("Shop 2").await;
    let b = page(bot, None).await.unwrap();
    assert!(a.high_water < b.high_water);
    let next = page(bot, a.cursor.as_deref()).await.unwrap();
    assert_eq!(next.newer, None);
    // Without the private things of its person for a moment, the next start takes the place of B,
    // and that copy is of no use to either of them.
    let scopes = async |all: &[&str]| {
        sqlx::query("UPDATE connections SET scopes=$2 WHERE id=$1")
            .bind(connection)
            .bind(all)
            .execute(&l.db)
            .await
            .unwrap();
    };
    scopes(&[]).await;
    page(bot, None).await.unwrap();
    scopes(&[zack_core::access::PRIVATE_SCOPE]).await;
    let gone = page(bot, b.cursor.as_deref()).await;
    assert_eq!(gone.err(), Some(ErrorCode::CursorExpired));
    let next = page(bot, next.cursor.as_deref()).await.unwrap();
    assert_eq!((next.high_water, next.newer), (a.high_water, None));

    // The other way round it goes on, and the page says so. A program of 1.0 reads no such word.
    shop("Shop 3").await;
    let c = page(bot, None).await.unwrap();
    shop("Shop 4").await;
    page(bot, None).await.unwrap();
    for (crm, newer) in [(true, Some(true)), (false, None)] {
        let at = next.cursor.as_deref();
        let on = sync::sync_page_for(&l.core.pool, bot, Seq::ZERO, None, Some(1), at, crm);
        let on = on.await.unwrap();
        assert_eq!((on.high_water, on.newer), (a.high_water, newer));
    }
    assert!(c.newer.is_none());
}

#[tokio::test]
async fn legacy_search_names_the_first_project_contact_for_a_note() {
    let l = Lab::new().await;
    let [project, contact, other, note] = std::array::from_fn(|_| Id::new_v4());
    l.ok("project.save",json!({"id":project,"expected":"0","name":"Company","slug":"sales","tier":"firma","health":"unknown","archived":false})).await;
    let saved = l
        .ok(
            "contact.save",
            json!({"id":contact,"expected":"0","name":"Baker","project":project}),
        )
        .await;
    sqlx::query("INSERT INTO contacts(workspace_id,id,creator_id,name) VALUES($1,$2,$3,'Smith')")
        .bind(l.owner.workspace)
        .bind(other)
        .bind(l.owner.actor)
        .execute(&l.db)
        .await
        .unwrap();
    sqlx::query("INSERT INTO contact_notes(workspace_id,id,author_id,contact_id,contacts,at,kind,text,source)
        VALUES($1,$2,$3,$4,ARRAY[$4::uuid,$5::uuid],now(),'note','Requested samples','file')")
        .bind(l.owner.workspace).bind(note).bind(l.owner.actor).bind(other).bind(contact).execute(&l.db).await.unwrap();
    let query = json!({"query":"samples"});
    let hits = l.ok("search", query.clone()).await;
    assert_eq!(
        hits["items"][0]["source"]["ref"],
        format!("contact_note:{note}"),
        "{hits}"
    );
    for q in [
        query,
        json!({"query":"samples","kinds":["contact"],"project":project}),
    ] {
        let hits = l
            .call(l.owner, "search", q, Id::new_v4(), false)
            .await
            .unwrap();
        assert_eq!(
            hits["items"][0]["source"]["ref"],
            format!("contact:{contact}"),
            "{hits}"
        );
        assert_eq!(hits["items"][0]["source"]["rev"], saved["rev"]);
        assert_eq!(hits["items"][0]["title"], "Baker");
        assert!(
            hits["items"][0]["excerpt"]
                .as_str()
                .unwrap()
                .contains("samples")
        );
    }
    sqlx::query("UPDATE contacts SET scope='private' WHERE workspace_id=$1 AND id=$2")
        .bind(l.owner.workspace)
        .bind(other)
        .execute(&l.db)
        .await
        .unwrap();
    let hits = l
        .call(
            l.other,
            "search",
            json!({"query":"samples","kinds":["contact"]}),
            Id::new_v4(),
            false,
        )
        .await
        .unwrap();
    assert_eq!(hits["total_count"], 0, "{hits}");
}

#[tokio::test]
async fn setup_refreshes_old_contacts_without_links() {
    let l = Lab::new().await;
    sqlx::query("INSERT INTO contacts(workspace_id,creator_id,name) VALUES($1,$2,'Old')")
        .bind(l.owner.workspace)
        .bind(l.owner.actor)
        .execute(&l.db)
        .await
        .unwrap();
    l.ok("crm.setup", json!({})).await;
    let ready: bool = sqlx::query_scalar(
        "SELECT rev IS NOT DISTINCT FROM document_rev FROM search_sources
         WHERE workspace_id=$1 AND kind='contact'",
    )
    .bind(l.owner.workspace)
    .fetch_one(&l.db)
    .await
    .unwrap();
    assert!(ready);
}

#[tokio::test]
async fn stored_results_guard_archived_notes_but_reject_hidden_ones() {
    use zack_core::access::{self, Standing, Viewer};
    let l = Lab::new().await;
    let [contact, note] = std::array::from_fn(|_| Id::new_v4());
    sqlx::query("INSERT INTO contacts(workspace_id,id,creator_id,name) VALUES($1,$2,$3,'Baker')")
        .bind(l.owner.workspace)
        .bind(contact)
        .bind(l.owner.actor)
        .execute(&l.db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO contact_notes(workspace_id,id,author_id,contact_id,contacts,at,kind,text)
        VALUES($1,$2,$3,$4,ARRAY[$4::uuid],now(),'note','Mentioned samples')",
    )
    .bind(l.owner.workspace)
    .bind(note)
    .bind(l.owner.actor)
    .bind(contact)
    .execute(&l.db)
    .await
    .unwrap();
    let rows = [access::object("contact_note", note)].into_iter().collect();
    let mut tx = l.db.begin().await.unwrap();
    let viewer = Viewer::load(&mut tx, l.other).await.unwrap();
    for sql in [
        "UPDATE contacts SET archived_at=now() WHERE workspace_id=$1",
        "UPDATE contacts SET archived_at=NULL WHERE workspace_id=$1",
        "UPDATE contact_notes SET archived_at=now() WHERE workspace_id=$1",
        "UPDATE contacts SET scope='private' WHERE workspace_id=$1",
    ] {
        sqlx::query(sql)
            .bind(l.owner.workspace)
            .execute(&mut *tx)
            .await
            .unwrap();
        let got = access::result_sources(&mut tx, &viewer, &rows, &Default::default())
            .await
            .unwrap();
        if sql.contains("private") {
            assert!(got.is_none());
        } else {
            let standing = if sql.contains("NULL") {
                Standing::Open
            } else {
                Standing::Archived
            };
            assert_eq!(
                got,
                Some(vec![("contact_note".to_string(), note, standing)])
            );
        }
    }
}

#[tokio::test]
async fn punctuation_keeps_matches_scoped_and_exclusions_intact() {
    let l = Lab::new().await;
    let [id, hidden] = std::array::from_fn(|_| Id::new_v4());
    // A hidden contact does not prevent somebody else adding the same address.
    for (who, id, scope) in [(l.owner, hidden, "private"), (l.other, id, "workspace")] {
        l.call(
            who,
            "contact.save",
            json!({
                "id":id,"expected":"0","scope":scope,"name":"Arden-Pierce","phone":"+493065478239",
                "email":"nora.arden+sales@cedarworks.test", "companies":[]
            }),
            Id::new_v4(),
            true,
        )
        .await
        .unwrap();
    }
    for query in [
        "Arden-Pierce",
        "+493065478239",
        "nora.arden+sales@cedarworks.test",
        "cedarworks.test",
        "Arden-Peirce",
    ] {
        let hits = l
            .call(
                l.other,
                "search",
                json!({"query":query,"kinds":["contact"]}),
                Id::new_v4(),
                true,
            )
            .await
            .unwrap();
        assert_eq!(hits["total_count"], 1, "{query}: {hits}");
        assert_eq!(hits["items"][0]["source"]["ref"], format!("contact:{id}"));
    }
    let excluded = l
        .ok(
            "search",
            json!({"query":"Arden-Pierce -Pierce","kinds":["contact"]}),
        )
        .await;
    assert_eq!(excluded["total_count"], 0);
}

#[tokio::test]
async fn asking_by_id_gives_no_hint_of_a_private_customer_or_activity() {
    let l = Lab::new().await;
    let [company, deal, note] = std::array::from_fn(|_| Id::new_v4());
    l.ok(
        "company.save",
        json!({"id":company,"expected":"0","scope":"private","name":"Builder"}),
    )
    .await;
    l.ok(
        "deal.save",
        json!({"id":deal,"expected":"0","scope":"private","name":"Offer","companies":[company]}),
    )
    .await;
    l.ok("note.save", json!({"id":note,"expected":"0","about":{"companies":[company],"deals":[deal]},"text":"Called"})).await;
    for (op, id) in [
        ("company.list", company),
        ("deal.list", deal),
        ("note.list", note),
    ] {
        let ask = |id| l.call(l.other, op, json!({"id":id}), Id::new_v4(), true);
        let own = l.ok(op, json!({"id":id})).await;
        let row = &own["items"][0];
        assert_eq!(row.get("company").unwrap_or(row)["id"], json!(id), "{op}");
        let hidden = ask(id).await.unwrap();
        assert_eq!(hidden, ask(Id::new_v4()).await.unwrap(), "{op}");
        assert_eq!(hidden["total_count"], 0, "{op}");
    }
}
