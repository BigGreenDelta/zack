//! Two records of one customer become one and two again. Every name and number here is invented.
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{collections::HashSet, path::Path, str::FromStr, time::Duration};
use zack_core::crm::merge::{Moves, POINTERS};
use zack_core::{Core, Envelope, Output, Principal};
use zack_proto::{ErrorCode::*, *};

mod common;

struct World {
    admin: PgPool,
    core: Core,
    ada: Principal,
    bob: Principal,
    /// An agent of Bob.
    bot: Principal,
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect(&url)
            .await
            .expect("local Postgres");
        let migrations = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations");
        zack_core::run_migrations(&admin, &migrations)
            .await
            .unwrap();
        let options = sqlx::postgres::PgConnectOptions::from_str(&url)
            .unwrap()
            .options([("role", "zack_runtime")]);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        let ada = common::workspace(&admin).await;
        let mut made = vec![];
        for (name, kind) in [("bob", "human"), ("bot", "agent")] {
            let owner = made.first().map(|p: &Principal| p.actor);
            let actor: Id = sqlx::query_scalar("INSERT INTO actors(workspace_id,name,handle,kind,role,owner_id) VALUES($1,$2,$2,$3,'member',$4) RETURNING id")
                .bind(ada.workspace)
                .bind(name)
                .bind(kind)
                .bind(owner)
                .fetch_one(&admin)
                .await
                .unwrap();
            let connection = sqlx::query_scalar(
                "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
            )
            .bind(ada.workspace)
            .bind(actor)
            .fetch_one(&admin)
            .await
            .unwrap();
            made.push(Principal {
                actor,
                connection,
                ..ada
            });
        }
        Self {
            admin,
            core: Core::new(pool, None),
            ada,
            bob: made[0],
            bot: made[1],
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let input = op.parse(input.to_string().as_bytes(), true)?;
        let envelope = Envelope {
            input,
            idempotency_key: (op.kind != Kind::Read).then(|| Id::new_v4().to_string()),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        match self.core.dispatch(who, envelope, deadline).await? {
            Output::Public(v) => Ok(v),
            _ => panic!("a secret"),
        }
    }
    /// A record as it lies in the table, made by Ada.
    async fn add(&self, table: &str, row: Value) -> Id {
        let id = Id::new_v4();
        let mut row = row;
        row["workspace_id"] = json!(self.ada.workspace);
        row["id"] = json!(id);
        let who = if table == "contact_notes" {
            "author_id"
        } else {
            "creator_id"
        };
        if table != "visits" && table != "import_links" && row[who].is_null() {
            row[who] = json!(self.ada.actor);
        }
        let names: Vec<String> = row
            .as_object()
            .unwrap()
            .keys()
            .map(|k| format!("\"{k}\""))
            .collect();
        let names = names.join(",");
        self.sql(&format!("INSERT INTO {table}({names}) SELECT {names} FROM jsonb_populate_record(NULL::{table},$1)"), row).await;
        id
    }
    async fn sql(&self, sql: &str, with: Value) {
        sqlx::query(sql)
            .bind(with)
            .execute(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    async fn row(&self, table: &str, id: Id) -> Value {
        let sql = format!(
            "SELECT to_jsonb(k)-'rev'-'updated_at' FROM {table} k WHERE workspace_id=$1 AND id=$2"
        );
        sqlx::query_scalar(&sql)
            .bind(self.ada.workspace)
            .bind(id)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    /// Every record of a customer, without revisions.
    async fn all(&self) -> Vec<Value> {
        let mut parts = vec![];
        for table in [
            "contacts",
            "companies",
            "deals",
            "contact_notes",
            "issues",
            "visits",
            "import_links",
        ] {
            parts.push(format!("SELECT '{table}'||(to_jsonb(k)-'rev'-'updated_at')::text AS r FROM {table} k WHERE workspace_id=$1"));
        }
        let sql = format!(
            "SELECT to_jsonb(r) FROM ({}) x ORDER BY r",
            parts.join(" UNION ALL ")
        );
        sqlx::query_scalar(&sql)
            .bind(self.ada.workspace)
            .fetch_all(&self.admin)
            .await
            .unwrap()
    }
    async fn rev(&self, table: &str, id: Id) -> i64 {
        let sql = format!("SELECT rev FROM {table} WHERE workspace_id=$1 AND id=$2");
        sqlx::query_scalar(&sql)
            .bind(self.ada.workspace)
            .bind(id)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn merge(
        &self,
        who: Principal,
        of: &str,
        keep: Id,
        gone: Id,
    ) -> Result<Value, ErrorCode> {
        let table = match of {
            "company" => "companies",
            "deal" => "deals",
            _ => "contacts",
        };
        let revs = (
            self.rev(table, keep).await.to_string(),
            self.rev(table, gone).await.to_string(),
        );
        let input = json!({"of": of, "keep": keep, "expected": revs.0, "gone": gone, "gone_expected": revs.1});
        Ok(self.call(who, "crm.merge", input).await?[of].take())
    }
    async fn event(&self) -> Id {
        let sql = "SELECT id FROM audit_events WHERE workspace_id=$1 AND op='crm.merge' ORDER BY sync_seq DESC LIMIT 1";
        sqlx::query_scalar(sql)
            .bind(self.ada.workspace)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn undo(&self, who: Principal, event: Id) -> Result<Value, ErrorCode> {
        self.call(who, "event.undo", json!({"event_id": event}))
            .await
    }
    /// A pipeline with one stage.
    async fn pipeline(&self) -> (Id, Id) {
        self.call(self.ada, "crm.setup", json!({})).await.unwrap();
        let sql =
            "SELECT id,(stages->0->>'id')::uuid FROM crm_pipelines WHERE workspace_id=$1 LIMIT 1";
        if let Some(found) = sqlx::query_as(sql)
            .bind(self.ada.workspace)
            .fetch_optional(&self.admin)
            .await
            .unwrap()
        {
            return found;
        }
        let id = Id::new_v4();
        self.call(
            self.ada,
            "deal.save",
            json!({"id": id, "expected": "0", "name": "first"}),
        )
        .await
        .unwrap();
        sqlx::query("DELETE FROM deals WHERE id=$1")
            .bind(id)
            .execute(&self.admin)
            .await
            .unwrap();
        sqlx::query_as(sql)
            .bind(self.ada.workspace)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
}

/// Whoever adds a column with ids has to decide what a merge does with it.
#[tokio::test]
async fn every_column_that_points_at_a_customer_is_named() {
    let w = World::new().await;
    let named: HashSet<String> = POINTERS
        .iter()
        .map(|p| format!("{}.{}", p.table, p.column))
        .collect();
    // Ids without a foreign key that point at something else.
    let others: HashSet<&str> = [
        "contacts.labels",
        "companies.labels",
        "deals.labels",
        "deals.stage_id",
        "crm_merges.event_id",
        "crm_merges.actor_id",
        "import_seen.was_run",
    ]
    .into();
    let columns: Vec<(String, bool)> = sqlx::query_as(
        "SELECT c.table_name||'.'||c.column_name,COALESCE(bool_or(f.confrelid IN ('contacts'::regclass,'companies'::regclass,'deals'::regclass)),false)
         FROM information_schema.columns c
         JOIN information_schema.tables t ON t.table_schema=c.table_schema AND t.table_name=c.table_name AND t.table_type='BASE TABLE'
         LEFT JOIN pg_attribute a ON a.attrelid=to_regclass(quote_ident(c.table_name)) AND a.attname=c.column_name
         LEFT JOIN pg_constraint f ON f.contype='f' AND f.conrelid=a.attrelid AND a.attnum=ANY(f.conkey) AND c.column_name<>'workspace_id'
         WHERE c.table_schema='public' AND c.udt_name IN ('uuid','_uuid') AND c.column_name<>'workspace_id'
         GROUP BY 1 HAVING count(f.oid)=0 OR bool_or(f.confrelid IN ('contacts'::regclass,'companies'::regclass,'deals'::regclass))",
    )
    .fetch_all(&w.admin)
    .await
    .unwrap();
    assert!(columns.len() > 40, "{columns:?}");
    let own_id = |c: &str| c.ends_with(".id") && !c.starts_with("import_");
    let customers = [
        "contact",
        "compan",
        "deal",
        "customer",
        "crm_",
        "import_",
        "about_",
        "object_id",
    ];
    let mut missing: Vec<&str> = vec![];
    for (column, key) in &columns {
        let near = customers.iter().any(|c| column.contains(c));
        if !named.contains(column)
            && (*key || near && !own_id(column) && !others.contains(&**column))
        {
            missing.push(column);
        }
    }
    missing.retain(|c| {
        ![
            "passes.object_id",
            "import_rows.run_id",
            "import_links.run_id",
            "crm_imports.id",
        ]
        .contains(c)
    });
    assert!(
        missing.is_empty(),
        "say in crm/merge.rs what a merge does with {missing:?}"
    );
    let there: HashSet<&String> = columns.iter().map(|(c, _)| c).collect();
    assert!(
        named.iter().all(|n| there.contains(n)),
        "a pointer that is not there: {named:?}"
    );
    assert!(
        POINTERS
            .iter()
            .filter(|p| p.to.is_none())
            .all(|p| !matches!(p.moves, Moves::One | Moves::Many(_)))
    );
}

#[tokio::test]
async fn two_contacts_become_one_and_two_again() {
    let w = World::new().await;
    let (pipeline, stage) = w.pipeline().await;
    let firm = w.add("companies", json!({"name": "Nordlicht Werke"})).await;
    let keep = w.add("contacts", json!({"name": "Ida Holm", "email": "ida@nordlicht.example", "phone": "+49 1", "city": "Husum", "labels": [], "emails": [],
        "companies": [], "fields": {"size": "L"}, "by_hand": ["phone"], "scope": "workspace", "stage": "lead", "no_mail": false})).await;
    let gone = w.add("contacts", json!({"name": "I. Holm", "email": "IDA.HOLM@example.test", "phone": "+49 2", "mobile": "+49 3", "zip": "25813",
        "emails": ["Ida@Nordlicht.example", "third@example.test"], "companies": [firm], "company": "Nordlicht Werke", "no_mail": true,
        "fields": {"size": "S", "coffee": "tea"}, "by_hand": ["mobile", "phone"], "labels": [], "scope": "workspace", "stage": "won"})).await;
    let list = json!({"companies": [], "deals": [], "attendees": [], "receivers": [], "pinned": false, "at": "2026-01-02T03:04:05Z"});
    let with = |more: Value| {
        let mut all = list.clone();
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        all
    };
    let only = w
        .add(
            "contact_notes",
            with(json!({"kind": "note", "text": "only", "contacts": [gone], "contact_id": gone})),
        )
        .await;
    let two = w.add("contact_notes", with(json!({"kind": "call", "text": "both", "contacts": [gone, keep], "contact_id": gone, "source": "hubspot"}))).await;
    let deal = w.add("deals", json!({"name": "Halle 4", "pipeline_id": pipeline, "stage_id": stage, "currency": "EUR", "contacts": [gone], "companies": [],
        "labels": [], "fields": {}, "by_hand": [], "state": "open", "scope": "workspace", "stage_since": "2026-01-01T00:00:00Z"})).await;
    let issue = w.call(w.ada, "issue.create", json!({"id": Id::new_v4(), "mode": "commit", "fields": {"title": "Call back", "about": {"contacts": [gone]}}})).await;
    issue.unwrap();
    w.add(
        "visits",
        json!({"actor_id": w.ada.actor, "contact_id": gone, "agents": false}),
    )
    .await;
    let run = Id::new_v4();
    w.call(
        w.ada,
        "crm.import",
        json!({"start": {"id": run, "source": "csv", "name": "x"}}),
    )
    .await
    .unwrap();
    sqlx::query("INSERT INTO import_links(workspace_id,source,account,kind,outside_id,id,run_id) VALUES($1,'csv','','contact','17',$2,$3)")
        .bind(w.ada.workspace)
        .bind(gone)
        .bind(run)
        .execute(&w.admin)
        .await
        .unwrap();
    let before = w.all().await;

    let stayed = w.merge(w.bob, "contact", keep, gone).await.unwrap();
    assert_eq!(stayed["id"], json!(keep));
    let ida = w.row("contacts", keep).await;
    // What was there stays, and nothing of the other one is lost.
    assert_eq!(
        (&ida["name"], &ida["phone"], &ida["city"], &ida["zip"]),
        (
            &json!("Ida Holm"),
            &json!("+49 1"),
            &json!("Husum"),
            &Value::Null
        ),
        "half an address is none"
    );
    assert_eq!(
        (&ida["mobile"], &ida["no_mail"]),
        (&json!("+49 3"), &json!(true))
    );
    assert_eq!(
        ida["emails"],
        json!(["IDA.HOLM@example.test", "third@example.test"])
    );
    assert_eq!(ida["fields"], json!({"size": "L", "coffee": "tea"}));
    assert_eq!(
        (&ida["companies"], &ida["company"]),
        (&json!([firm]), &json!("Nordlicht Werke"))
    );
    assert_eq!(ida["by_hand"], json!(["mobile", "phone"]));
    assert_eq!(
        w.row("contact_notes", only).await["contact_id"],
        json!(keep)
    );
    assert_eq!(w.row("contact_notes", two).await["contacts"], json!([keep]));
    assert_eq!(w.row("deals", deal).await["contacts"], json!([keep]));
    let left = w.all().await;
    // Nothing but the history points at the other one.
    let named: Vec<_> = left
        .iter()
        .filter(|r| r.as_str().unwrap().contains(&gone.to_string()))
        .collect();
    assert_eq!(named.len(), 1, "{named:?}");
    let seen = w.call(w.bob, "contact.list", json!({"id": gone})).await;
    let away = |seen: &Value| {
        seen["items"]
            .as_array()
            .is_none_or(|i| i.iter().all(|i| i["contact"]["archived"] == true))
    };
    assert!(seen.as_ref().is_ok_and(away), "{seen:?}");

    let event = w.event().await;
    w.undo(w.bob, event).await.unwrap();
    assert_eq!(w.all().await, before);
    assert_eq!(
        w.undo(w.bob, event).await,
        Err(InvalidTransition),
        "once is enough"
    );
}

#[tokio::test]
async fn what_changed_since_a_merge_stays_when_it_is_taken_back() {
    let w = World::new().await;
    let new = |name: &str, more: Value| {
        let mut all = json!({"name": name, "labels": [], "domains": [], "fields": {}, "by_hand": [], "scope": "workspace"});
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        all
    };
    let gone = w.add("companies", new("Lund Bau GmbH", json!({"domain": "lund.example", "website": "lund.example", "about": "Old", "phone": "1"}))).await;
    let keep = w
        .add(
            "companies",
            new(
                "Lund",
                json!({"domain": "lund-bau.example", "about": "New"}),
            ),
        )
        .await;
    let person = |name: &str| {
        json!({"name": name, "company": "Lund Bau GmbH", "companies": [gone], "labels": [], "emails": [], "fields": {}, "by_hand": [],
        "scope": "workspace", "stage": "lead", "no_mail": false})
    };
    let jon = w.add("contacts", person("Jon")).await;
    let kai = w.add("contacts", person("Kai")).await;
    w.merge(w.ada, "company", keep, gone).await.unwrap();
    let event = w.event().await;
    let firm = w.row("companies", keep).await;
    assert_eq!(
        (&firm["domains"], &firm["about"], &firm["website"]),
        (
            &json!(["lund.example"]),
            &json!("New"),
            &json!("lund.example")
        )
    );
    assert_eq!(
        w.row("contacts", jon).await["company"],
        "Lund",
        "the name follows the company"
    );

    // Somebody goes on working with it.
    let other = w.add("companies", new("Other", json!({}))).await;
    let set = "UPDATE contacts SET companies=ARRAY[($1->>1)::uuid,($1->>2)::uuid],rev=rev+1 WHERE id=($1->>0)::uuid";
    w.sql(set, json!([kai, other, keep])).await;
    w.sql(
        "UPDATE companies SET website='bridges.example',rev=rev+1 WHERE id=($1->>0)::uuid",
        json!([keep]),
    )
    .await;
    w.undo(w.ada, event).await.unwrap();
    let firm = w.row("companies", keep).await;
    assert_eq!(
        (&firm["domains"], &firm["phone"], &firm["website"]),
        (&json!([]), &Value::Null, &json!("bridges.example"))
    );
    assert_eq!(w.row("companies", gone).await["archived_at"], Value::Null);
    let jon = w.row("contacts", jon).await;
    assert_eq!(
        (&jon["companies"], &jon["company"]),
        (&json!([gone]), &json!("Lund Bau GmbH"))
    );
    assert_eq!(
        w.row("contacts", kai).await["companies"],
        json!([other, gone])
    );
}

#[tokio::test]
async fn deals_merge_and_not_everybody_may() {
    let w = World::new().await;
    let (pipeline, stage) = w.pipeline().await;
    let deal = |name: &str, more: Value| {
        let mut all = json!({"name": name, "pipeline_id": pipeline, "stage_id": stage, "currency": "EUR", "contacts": [], "companies": [], "labels": [],
            "fields": {}, "by_hand": [], "state": "open", "scope": "workspace", "stage_since": "2026-01-01T00:00:00Z"});
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        all
    };
    let keep = w.add("deals", deal("Halle", json!({}))).await;
    let gone = w
        .add(
            "deals",
            deal(
                "Halle 4",
                json!({"cents": 900, "currency": "USD", "close_on": "2026-05-06"}),
            ),
        )
        .await;
    let hers = w
        .add("deals", deal("Hers", json!({"owner_id": w.ada.actor})))
        .await;
    let secret = w
        .add("deals", deal("Secret", json!({"scope": "private"})))
        .await;
    let old = w
        .add(
            "deals",
            deal("Old", json!({"archived_at": "2026-01-01T00:00:00Z"})),
        )
        .await;

    assert_eq!(
        w.merge(w.bob, "deal", keep, secret).await,
        Err(NotFound),
        "nobody learns that it is there"
    );
    assert_eq!(
        w.merge(w.ada, "deal", keep, secret).await,
        Err(InvalidTransition)
    );
    assert_eq!(
        w.merge(w.ada, "deal", keep, old).await,
        Err(InvalidTransition)
    );
    assert_eq!(w.merge(w.bot, "deal", keep, hers).await, Err(Forbidden));
    let late =
        json!({"of": "deal", "keep": keep, "expected": "7", "gone": gone, "gone_expected": "1"});
    assert_eq!(w.call(w.ada, "crm.merge", late).await, Err(StaleRevision));
    let wrong =
        json!({"of": "contact", "keep": keep, "expected": "1", "gone": gone, "gone_expected": "1"});
    assert_eq!(w.call(w.ada, "crm.merge", wrong).await, Err(NotFound));

    // The amount comes with its currency.
    let stayed = w.merge(w.ada, "deal", keep, gone).await.unwrap();
    assert_eq!(
        (&stayed["cents"], &stayed["currency"], &stayed["close_on"]),
        (&json!(900), &json!("USD"), &json!("2026-05-06")),
        "{stayed}"
    );
    let first = w.event().await;
    // Merged again, the later merge goes back first.
    w.merge(w.ada, "deal", hers, keep).await.unwrap();
    let second = w.event().await;
    assert_eq!(w.undo(w.ada, first).await, Err(InvalidTransition));
    w.undo(w.ada, second).await.unwrap();
    w.undo(w.ada, first).await.unwrap();
    let back = w.row("deals", keep).await;
    assert_eq!(
        (&back["cents"], &back["currency"], &back["archived_at"]),
        (&Value::Null, &json!("EUR"), &Value::Null)
    );
    assert_eq!(w.row("deals", gone).await["archived_at"], Value::Null);
}

fn person(name: &str, more: Value) -> Value {
    let mut all = json!({"name": name, "labels": [], "emails": [], "companies": [], "fields": {}, "by_hand": [], "scope": "workspace",
        "stage": "lead", "no_mail": false});
    all.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    all
}

/// A list has room for so many. Two that are too much together stay two, or something would be lost.
#[tokio::test]
async fn a_merge_that_has_no_room_for_all_addresses_does_nothing() {
    let w = World::new().await;
    let more: Vec<String> = (0..20).map(|n| format!("k{n}@example.test")).collect();
    let keep = json!({"email": "ida@example.test", "emails": more});
    let keep = w.add("contacts", person("Ida Holm", keep)).await;
    let gone = json!({"email": "holm@example.test"});
    let gone = w.add("contacts", person("I. Holm", gone)).await;
    let firm = |name: &str, more: Value| {
        let mut all = json!({"name": name, "labels": [], "domains": [], "fields": {}, "by_hand": [], "scope": "workspace"});
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        all
    };
    let more: Vec<String> = (0..20).map(|n| format!("k{n}.example")).collect();
    let big = json!({"domain": "lund.example", "domains": more});
    let big = w.add("companies", firm("Lund", big)).await;
    let small = json!({"domain": "lund-bau.example"});
    let small = w.add("companies", firm("Lund Bau", small)).await;
    let before = w.all().await;
    for (of, keep, gone) in [("contact", keep, gone), ("company", big, small)] {
        assert_eq!(
            w.merge(w.ada, of, keep, gone).await,
            Err(InvalidTransition),
            "{of}"
        );
    }
    assert_eq!(w.all().await, before);
}

/// Every address is on one contact, whatever somebody wrote between a merge and its undo.
#[tokio::test]
async fn an_address_is_on_one_contact_after_a_merge_is_taken_back() {
    let w = World::new().await;
    let keep = json!({"email": "ida@example.test"});
    let keep = w.add("contacts", person("Ida Holm", keep)).await;
    let gone = json!({"email": "holm@example.test", "emails": ["old@example.test"]});
    let gone = w.add("contacts", person("I. Holm", gone)).await;
    w.merge(w.ada, "contact", keep, gone).await.unwrap();
    let event = w.event().await;
    let rev = w.rev("contacts", keep).await.to_string();
    let edit = json!({"id": keep, "expected": rev, "email": "holm@example.test",
        "emails": ["ida@example.test", "old@example.test", "new@example.test"]});
    w.call(w.bob, "contact.save", edit).await.unwrap();
    w.undo(w.ada, event).await.unwrap();
    let ida = w.row("contacts", keep).await;
    assert_eq!(
        (&ida["email"], &ida["emails"]),
        (&json!("ida@example.test"), &json!(["new@example.test"]))
    );
    let other = w.row("contacts", gone).await;
    assert_eq!(
        (&other["email"], &other["emails"]),
        (&json!("holm@example.test"), &json!(["old@example.test"]))
    );

    // Meanwhile somebody else has the address. Then the merge stays.
    w.merge(w.ada, "contact", keep, gone).await.unwrap();
    let event = w.event().await;
    let rev = w.rev("contacts", keep).await.to_string();
    let edit =
        json!({"id": keep, "expected": rev, "emails": ["new@example.test", "old@example.test"]});
    w.call(w.bob, "contact.save", edit).await.unwrap();
    let new =
        json!({"id": Id::new_v4(), "expected": "0", "name": "Third", "email": "holm@example.test"});
    w.call(w.bob, "contact.save", new).await.unwrap();
    assert_eq!(w.undo(w.ada, event).await, Err(InvalidTransition));
    assert!(w.row("contacts", gone).await["archived_at"].is_string());
}

/// What only Bob sees has the same address. Ada takes her merge back all the same, and learns nothing.
#[tokio::test]
async fn a_private_record_of_somebody_else_says_nothing_to_a_merge() {
    let w = World::new().await;
    let mine = |more: Value| {
        let mut all = person("Ida", json!({"scope": "private"}));
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        all
    };
    let keep = w
        .add("contacts", mine(json!({"email": "ida@example.test"})))
        .await;
    let gone = w
        .add("contacts", mine(json!({"email": "holm@example.test"})))
        .await;
    w.merge(w.ada, "contact", keep, gone).await.unwrap();
    let event = w.event().await;
    let his = json!({"name": "Secret", "email": "holm@example.test", "creator_id": w.bob.actor});
    w.add("contacts", mine(his)).await;
    w.undo(w.ada, event).await.unwrap();
    assert_eq!(w.row("contacts", gone).await["archived_at"], Value::Null);
}

/// Ids stand inside of views and suggestions as well. After a merge nothing but the history and the
/// record itself names the one that is gone.
#[tokio::test]
async fn views_and_suggestions_follow_a_merge() {
    let w = World::new().await;
    let keep = w.add("contacts", person("Ida Holm", json!({}))).await;
    let gone = w.add("contacts", person("I. Holm", json!({}))).await;
    let other = w.add("contacts", person("Kai", json!({}))).await;
    let task = json!({"id": Id::new_v4(), "mode": "commit", "fields": {"title": "Call", "about": {"contacts": [gone]}}});
    let task = w.call(w.ada, "issue.create", task).await.unwrap()["value"].clone();
    let view = |ids: Value| {
        json!({"id": Id::new_v4(), "expected": "0", "name": "Ours", "layout": "list", "visibility": "workspace",
        "filter": {"customers": ids}})
    };
    let one = w.call(w.ada, "view.save", view(json!([other, gone]))).await;
    let one = one.unwrap()["id"].clone();
    let both = w.call(w.ada, "view.save", view(json!([keep, gone]))).await;
    let both = both.unwrap()["id"].clone();
    let proof = json!({"source_ref": format!("contact:{other}"), "note": "They said so"});
    let draft = json!({"id": Id::new_v4(), "mode": "draft", "evidence": proof,
        "fields": {"title": "Offer", "about": {"contacts": [gone]}}});
    w.call(w.bot, "issue.create", draft).await.unwrap();
    let edit = json!({"id": task["id"], "expected": task["rev"], "evidence": proof,
        "patch": {"title": "Call them", "about": {"contacts": [other, gone]}}});
    w.call(w.bot, "issue.update", edit).await.unwrap();

    let named = async || -> Vec<String> {
        let tables: Vec<String> = sqlx::query_scalar(
            "SELECT c.table_name::text FROM information_schema.columns c JOIN information_schema.tables t USING(table_schema,table_name)
             WHERE c.table_schema='public' AND c.column_name='workspace_id' AND t.table_type='BASE TABLE' ORDER BY 1",
        )
        .fetch_all(&w.admin)
        .await
        .unwrap();
        let mut found = vec![];
        for table in tables {
            let sql = format!(
                "SELECT count(*) FROM {table} k WHERE workspace_id=$1 AND strpos(to_jsonb(k)::text,$2)>0"
            );
            let n: i64 = sqlx::query_scalar(&sql)
                .bind(w.ada.workspace)
                .bind(gone.to_string())
                .fetch_one(&w.admin)
                .await
                .unwrap();
            if n > 0 {
                found.push(table);
            }
        }
        found
    };
    let kept = |table: &String| {
        // What happened, what was answered then, the record itself and its own place in the search.
        ![
            "audit_events",
            "sync_log",
            "crm_merges",
            "contacts",
            "idempotency",
            "operation_receipts",
            "memory_entities",
            "search_sources",
            "import_before",
        ]
        .contains(&&**table)
    };
    let of = async |id: &Value| {
        let sql = "SELECT filter->'customers' FROM saved_views WHERE workspace_id=$1 AND id=($2->>0)::uuid";
        sqlx::query_scalar::<_, Value>(sql)
            .bind(w.ada.workspace)
            .bind(json!([id]))
            .fetch_one(&w.admin)
            .await
            .unwrap()
    };
    let abouts = async || -> Vec<Value> {
        let sql = "SELECT COALESCE(frozen_input->'fields'->'about',frozen_input->'patch'->'about')->'contacts' FROM proposals
            WHERE workspace_id=$1 ORDER BY kind";
        sqlx::query_scalar(sql)
            .bind(w.ada.workspace)
            .fetch_all(&w.admin)
            .await
            .unwrap()
    };
    let before = abouts().await;
    assert_eq!(before.len(), 2, "{before:?}");
    w.merge(w.ada, "contact", keep, gone).await.unwrap();
    assert_eq!(
        (of(&one).await, of(&both).await),
        (json!([other, keep]), json!([keep]))
    );
    let shown = json!({"filter": {"customers": of(&one).await}});
    let shown = w.call(w.bob, "issue.list", shown).await.unwrap();
    assert_eq!(shown["items"][0]["title"], "Call", "{shown}");
    let mut left = named().await;
    left.retain(kept);
    assert_eq!(left, Vec::<String>::new());

    let event = w.event().await;
    w.undo(w.ada, event).await.unwrap();
    assert_eq!(
        (of(&one).await, of(&both).await),
        (json!([other, gone]), json!([keep, gone]))
    );
    assert_eq!(abouts().await, before);
}
