//! Pipelines, deals, own fields and what they say of customers, through the dispatcher against Postgres. The
//! requests run as the runtime role, so row security is part of every assertion.
use serde_json::{Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{path::Path, str::FromStr, time::Duration};
use zack_core::{Core, Envelope, Output, Principal, access};
use zack_proto::{ErrorCode::*, *};

mod common;

struct World {
    admin: PgPool,
    core: Core,
    /// Owner of the workspace, with an agent.
    ada: Principal,
    ada_agent: Principal,
    /// A member, with an agent.
    bob: Principal,
    bob_agent: Principal,
}
fn id() -> String {
    Id::new_v4().to_string()
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("not a string: {v}"))
}
/// The object with everything of the second one in it.
fn with(mut one: Value, more: Value) -> Value {
    for (k, v) in more.as_object().unwrap() {
        one[k] = v.clone();
    }
    one
}
impl World {
    async fn new() -> Self {
        let url = std::env::var("DATABASE_URL")
            .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into());
        let admin = PgPoolOptions::new()
            .max_connections(3)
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
            .max_connections(6)
            .connect_with(options)
            .await
            .unwrap();
        let ada = common::workspace(&admin).await;
        let mut w = Self {
            admin,
            core: Core::new(pool, None),
            ada,
            ada_agent: ada,
            bob: ada,
            bob_agent: ada,
        };
        w.bob = w.actor("bob", None).await;
        w.ada_agent = w.actor("ada-agent", Some(ada.actor)).await;
        w.bob_agent = w.actor("bob-agent", Some(w.bob.actor)).await;
        w
    }
    async fn actor(&self, handle: &str, owner: Option<Id>) -> Principal {
        let actor: Id = sqlx::query_scalar(
            "INSERT INTO actors(workspace_id,name,handle,kind,owner_id)
             VALUES($1,$2,$2,CASE WHEN $3::uuid IS NULL THEN 'human' ELSE 'agent' END,$3) RETURNING id",
        )
        .bind(self.ada.workspace)
        .bind(handle)
        .bind(owner)
        .fetch_one(&self.admin)
        .await
        .unwrap();
        let connection = sqlx::query_scalar(
            "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key)
             VALUES($1,$2,'test','test','') RETURNING id",
        )
        .bind(self.ada.workspace)
        .bind(actor)
        .fetch_one(&self.admin)
        .await
        .unwrap();
        Principal {
            workspace: self.ada.workspace,
            actor,
            connection,
            private: true,
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let input = op.parse(input.to_string().as_bytes(), true)?;
        let envelope = Envelope {
            input,
            idempotency_key: (op.kind != Kind::Read).then(id),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        match self.core.dispatch(who, envelope, deadline).await? {
            Output::Public(v) => Ok(v),
            _ => panic!("a secret"),
        }
    }
    async fn ok(&self, who: Principal, op: &str, input: Value) -> Value {
        let shown = input.to_string();
        self.call(who, op, input)
            .await
            .unwrap_or_else(|e| panic!("{op} failed with {e:?}: {shown}"))
    }
    async fn err(&self, who: Principal, op: &str, input: Value) -> ErrorCode {
        match self.call(who, op, input).await {
            Err(e) => e,
            Ok(v) => panic!("{op} was accepted: {v}"),
        }
    }
    /// The refusal with its sentence.
    async fn says(&self, who: Principal, op: &str, input: Value) -> (ErrorCode, String) {
        access::explained(async {
            let code = self.err(who, op, input).await;
            let said = access::said().unwrap_or_else(|| panic!("{op} says nothing: {code:?}"));
            (code, said.message)
        })
        .await
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .bind(self.ada.workspace)
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
    async fn sql(&self, sql: &str) {
        sqlx::query(sql)
            .bind(self.ada.workspace)
            .execute(&self.admin)
            .await
            .unwrap();
    }
    async fn setup(&self) -> Value {
        self.ok(self.ada, "crm.setup", json!({})).await
    }
    async fn field(&self, of: &str, key: &str, kind: &str, more: Value) -> Value {
        let field = json!({"id":id(),"expected":"0","of":of,"key":key,"name":key,"type":kind});
        let input = json!({ "field": with(field, more) });
        self.ok(self.ada, "crm.save", input).await["field"].clone()
    }
    async fn pipeline(&self, who: Principal, of: &Value, more: Value) -> Result<Value, ErrorCode> {
        let edit = json!({"id":of["id"],"expected":of["rev"]});
        let input = json!({ "pipeline": with(edit, more) });
        Ok(self.call(who, "crm.save", input).await?["pipeline"].clone())
    }
}

#[tokio::test]
async fn the_first_pipeline_is_there_once_even_if_two_ask_at_the_same_time() {
    let w = World::new().await;
    // A question of anybody makes it, also one of an agent.
    let ask = |who| w.ok(who, "crm.setup", json!({}));
    let (a, b, c) = tokio::join!(ask(w.ada), ask(w.bob_agent), ask(w.bob));
    assert_eq!((&a, &a), (&b, &c));
    let all = a["pipelines"].as_array().unwrap();
    assert_eq!(all.len(), 1);
    let stages = all[0]["stages"].as_array().unwrap().iter();
    let stages: Vec<_> = stages.map(|x| s(&x["kind"])).collect();
    assert_eq!(stages, ["open", "open", "open", "won", "lost"]);
    assert_eq!(a["settings"]["currency"], "EUR");
    assert_eq!(a["settings"]["company_by_mail"], true);
    assert_eq!(a["settings"]["id"], w.ada.workspace.to_string());
    // It is news for every computer, once, and nobody did it.
    let news = "SELECT count(*) FROM sync_log,jsonb_array_elements(mutations) m WHERE workspace_id=$1 AND m->>'kind'='crm_pipeline'";
    assert_eq!(w.count(news).await, 1);
    // Only what belongs to the people.
    let of = w.ok(w.ada, "crm.setup", json!({"of":"contact"})).await;
    assert_eq!(of["pipelines"], json!([]));
}

#[tokio::test]
async fn settings_fields_and_pipelines_are_for_admins() {
    let w = World::new().await;
    let setup = w.setup().await;
    let line = &setup["pipelines"][0];
    let settings = json!({"settings":{"expected":"1","currency":"CHF"}});
    let field =
        json!({"field":{"id":id(),"expected":"0","of":"deal","key":"a","name":"A","type":"text"}});
    for who in [w.bob, w.ada_agent, w.bob_agent] {
        assert_eq!(w.err(who, "crm.save", settings.clone()).await, Forbidden);
        assert_eq!(w.err(who, "crm.save", field.clone()).await, Forbidden);
        let renamed = w.pipeline(who, line, json!({"name":"Mine"})).await;
        assert_eq!(renamed.unwrap_err(), Forbidden);
    }
    let saved = w.ok(w.ada, "crm.save", settings.clone()).await;
    assert_eq!(saved["settings"]["currency"], "CHF");
    assert_eq!(saved["settings"]["company_by_mail"], true);
    assert_eq!(w.err(w.ada, "crm.save", settings).await, StaleRevision);
}

#[tokio::test]
async fn an_own_field_keeps_its_key_and_its_values() {
    let w = World::new().await;
    let field = w.field(
        "deal",
        "source",
        "choice",
        json!({"options":[{"key":"fair","name":"Fair"}]}),
    );
    let field = field.await;
    let edit =
        |more| json!({ "field": with(json!({"id":field["id"],"expected":field["rev"]}), more) });
    assert_eq!(
        w.err(w.ada, "crm.save", edit(json!({"key":"other"}))).await,
        InvalidInput
    );
    assert_eq!(
        w.err(w.ada, "crm.save", edit(json!({"of":"contact"})))
            .await,
        InvalidInput
    );
    assert_eq!(
        w.err(w.ada, "crm.save", edit(json!({"options":null})))
            .await,
        InvalidInput
    );
    // The key is taken, also while the field is off.
    let off = w
        .ok(w.ada, "crm.save", edit(json!({"archived":true})))
        .await;
    assert_eq!(off["field"]["archived"], true);
    let twin = json!({"field":{"id":id(),"expected":"0","of":"deal","key":"source","name":"Again","type":"text"}});
    let (code, text) = w.says(w.ada, "crm.save", twin.clone()).await;
    assert_eq!(code, InvalidTransition);
    assert!(text.contains("source"), "{text}");
    // The same key of another kind of record is another field.
    let mut other = twin;
    other["field"]["of"] = json!("company");
    w.ok(w.ada, "crm.save", other).await;
    let task =
        json!({"field":{"id":id(),"expected":"0","of":"task","key":"x","name":"X","type":"text"}});
    assert_eq!(w.err(w.ada, "crm.save", task).await, InvalidInput);
}

#[tokio::test]
async fn a_pipeline_only_takes_stages_that_make_sense() {
    let w = World::new().await;
    let line = w.setup().await["pipelines"][0].clone();
    let stages = line["stages"].clone();
    // Nothing but open stages, or none that is open, is no way to an end.
    for keep in [&[0, 1, 2][..], &[3, 4], &[0, 3]] {
        let some: Vec<_> = keep.iter().map(|n| stages[*n].clone()).collect();
        let code = w.pipeline(w.ada, &line, json!({ "stages": some })).await;
        assert_eq!(code.expect_err(&format!("{keep:?}")), InvalidInput);
    }
    let mut more = stages.clone();
    more.as_array_mut()
        .unwrap()
        .insert(1, json!({"id":id(),"name":"Visit","kind":"open"}));
    let saved = w.pipeline(w.ada, &line, json!({ "stages": more })).await;
    let saved = saved.unwrap();
    assert_eq!(saved["stages"], more);
    // The last pipeline stays, and a second one cannot borrow a stage.
    let gone = w.pipeline(w.ada, &saved, json!({"archived":true})).await;
    assert_eq!(gone.unwrap_err(), InvalidTransition);
    let new = json!({"id":id(),"rev":"0"});
    let twin = w
        .pipeline(w.ada, &new, json!({"name":"Second","stages":stages}))
        .await;
    assert_eq!(twin.unwrap_err(), InvalidInput);
}

// ---- Deals ----

impl World {
    async fn deal(&self, who: Principal, more: Value) -> Value {
        let new = json!({"id":id(),"expected":"0","name":"Roof"});
        self.ok(who, "deal.save", with(new, more)).await
    }
    fn on(deal: &Value, more: Value) -> Value {
        with(json!({"id":deal["id"],"expected":deal["rev"]}), more)
    }
    async fn edit(&self, who: Principal, deal: &Value, more: Value) -> Value {
        self.ok(who, "deal.save", Self::on(deal, more)).await
    }
    async fn list(&self, who: Principal, input: Value) -> Value {
        self.ok(who, "deal.list", input).await
    }
    /// The stages of the first pipeline: three open ones, won, lost.
    async fn stages(&self) -> Vec<Value> {
        let all = self.setup().await["pipelines"][0]["stages"].clone();
        let all = all.as_array().unwrap();
        all.iter().map(|s| s["id"].clone()).collect()
    }
    async fn undo(&self, who: Principal, deal: &Value) -> Result<Value, ErrorCode> {
        let subject = json!({"subject":format!("deal:{}", s(&deal["id"])),"limit":1});
        let last = self.ok(who, "event.list", subject).await["items"][0].clone();
        self.call(who, "event.undo", json!({"event_id":last["id"]}))
            .await
    }
    async fn read(&self, who: Principal, deal: &Value) -> Value {
        self.list(who, json!({"id":deal["id"]})).await["items"][0].clone()
    }
    async fn today(&self) -> String {
        sqlx::query_scalar("SELECT ((now() AT TIME ZONE 'UTC')::date)::text")
            .fetch_one(&self.admin)
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn a_new_deal_starts_in_the_first_stage_and_closes_with_the_month() {
    let w = World::new().await;
    let stages = w.stages().await;
    let deal = w.deal(w.ada, json!({"cents":120000})).await;
    assert_eq!(
        (&deal["stage"], &deal["currency"]),
        (&stages[0], &json!("EUR"))
    );
    assert_eq!(deal["owner"], w.ada.actor.to_string());
    let last = "SELECT count(*) FROM deals WHERE workspace_id=$1 AND close_on=(date_trunc('month',now() AT TIME ZONE 'UTC')+interval '1 month -1 day')::date";
    assert_eq!(w.count(last).await, 1);
    // An agent keeps it for its person, and somebody can say that it has no day and no owner.
    let other = w
        .deal(w.bob_agent, json!({"close_on":null,"stage":stages[2]}))
        .await;
    assert_eq!(other["owner"], w.bob.actor.to_string());
    assert_eq!(
        (&other["close_on"], &other["stage"]),
        (&json!(null), &stages[2])
    );
    for more in [
        json!({"name":null}),
        json!({"stage":id()}),
        json!({"pipeline":id()}),
        json!({"cents":200_000_000_000_000_i64}),
        json!({"companies":[id()]}),
        json!({"contacts":[id()]}),
        json!({"labels":[id()]}),
        json!({"project":id()}),
        json!({"owner":id()}),
        json!({"reason":"Too soon"}),
        json!({"fields":{"nothing":1}}),
    ] {
        let new = json!({"id":id(),"expected":"0","name":"Roof"});
        let mut new = with(new, more.clone());
        new.as_object_mut()
            .unwrap()
            .retain(|k, v| k != "name" || !v.is_null());
        assert_eq!(w.err(w.ada, "deal.save", new).await, InvalidInput, "{more}");
    }
}

#[tokio::test]
async fn winning_losing_and_reopening_keep_the_clocks() {
    let w = World::new().await;
    let st = w.stages().await;
    let today = json!(w.today().await);
    let deal = w.deal(w.ada, json!({"close_on":"2099-01-31"})).await;
    let same = w
        .edit(w.ada, &deal, json!({"name":"Big roof","stage":st[0]}))
        .await;
    assert_eq!(same["stage_since"], deal["stage_since"]);
    let won = w
        .edit(w.ada, &same, json!({"stage":st[3],"reason":"Price"}))
        .await;
    assert_ne!(won["stage_since"], deal["stage_since"]);
    assert_eq!(
        (&won["close_on"], &won["reason"]),
        (&today, &json!("Price"))
    );
    assert!(won["closed"].is_string());
    // The first closing stays while it is won.
    let more = w.edit(w.ada, &won, json!({"cents":5})).await;
    assert_eq!(
        (&more["closed"], &more["reason"]),
        (&won["closed"], &won["reason"])
    );
    // Lost is another end, and why it was won says nothing about it.
    let lost = w.edit(w.ada, &more, json!({"stage":st[4]})).await;
    assert_ne!(lost["closed"], won["closed"]);
    assert_eq!(lost["reason"], json!(null));
    let open = w.edit(w.ada, &lost, json!({"stage":st[1]})).await;
    assert_eq!(
        (&open["closed"], &open["reason"]),
        (&json!(null), &json!(null))
    );
    // A day that lies behind stays.
    let past = json!({"stage":st[3],"close_on":"2020-02-03"});
    let past = w.edit(w.ada, &open, past).await;
    assert_eq!(past["close_on"], "2020-02-03");
}

#[tokio::test]
async fn of_two_moves_at_the_same_moment_one_wins() {
    let w = World::new().await;
    let st = w.stages().await;
    let deal = w.deal(w.ada, json!({})).await;
    let go = |who, stage: &Value| {
        w.call(
            who,
            "deal.save",
            World::on(&deal, json!({ "stage": stage })),
        )
    };
    let (a, b) = tokio::join!(go(w.ada, &st[1]), go(w.bob, &st[3]));
    let (won, lost) = if a.is_ok() { (a, b) } else { (b, a) };
    assert_eq!(lost.unwrap_err(), StaleRevision);
    let held = w.read(w.ada, &deal).await;
    assert_eq!(held["stage"], won.unwrap()["stage"]);
}

#[tokio::test]
async fn a_private_deal_is_in_nobody_elses_list_or_sum() {
    let w = World::new().await;
    let st = w.stages().await;
    w.deal(w.ada, json!({"cents":1001})).await;
    w.deal(w.ada, json!({"cents":500,"currency":"USD"})).await;
    let mine = w
        .deal(w.ada, json!({"cents":70000,"scope":"private"}))
        .await;
    let sums = |of: &Value| {
        let all = of["sums"].as_array().unwrap().clone();
        let one = |s: &Value| {
            assert_eq!(s["stage"], st[0]);
            let n = |k: &str| s[k].as_i64().unwrap();
            (
                s["currency"].as_str().unwrap().to_owned(),
                n("count"),
                n("cents"),
            )
        };
        all.iter().map(one).collect::<Vec<_>>()
    };
    let (eur, usd) = (|n, c| ("EUR".to_owned(), n, c), ("USD".to_owned(), 1, 500));
    for who in [w.bob, w.bob_agent] {
        let seen = w.list(who, json!({})).await;
        assert_eq!(sums(&seen), [eur(1, 1001), usd.clone()]);
        assert_eq!(seen["total_count"], 2);
        assert_eq!(
            w.list(who, json!({"id":mine["id"]})).await["total_count"],
            0
        );
        let save = World::on(&mine, json!({"cents":1}));
        assert_eq!(w.err(who, "deal.save", save).await, NotFound);
    }
    // An agent counts what is private for its person only if it was allowed to read it.
    let seen = w.list(w.ada_agent, json!({})).await;
    assert_eq!(sums(&seen), [eur(1, 1001), usd.clone()]);
    w.sql(&format!(
        "UPDATE connections SET scopes=ARRAY['{}'] WHERE workspace_id=$1 AND actor_id='{}'",
        access::PRIVATE_SCOPE,
        w.ada_agent.actor
    ))
    .await;
    for who in [w.ada, w.ada_agent] {
        assert_eq!(
            sums(&w.list(who, json!({})).await),
            [eur(2, 71001), usd.clone()]
        );
    }
    // Nobody else looks after it, and only its owner shares it.
    let give = World::on(&mine, json!({"owner":w.bob.actor}));
    assert_eq!(w.err(w.ada, "deal.save", give).await, InvalidTransition);
    w.edit(
        w.ada,
        &mine,
        json!({"scope":"workspace","owner":w.bob.actor}),
    )
    .await;
    assert_eq!(w.list(w.bob, json!({})).await["total_count"], 3);
    // Pages: the sums are over everything.
    let mut seen = vec![];
    let mut cursor = Value::Null;
    loop {
        let mut ask = json!({"limit":1});
        if !cursor.is_null() {
            ask["cursor"] = cursor;
        }
        let page = w.list(w.bob, ask).await;
        assert_eq!(sums(&page).len(), 2);
        seen.push(page["items"][0]["id"].clone());
        cursor = page["cursor"].clone();
        if cursor.is_null() {
            break;
        }
    }
    seen.dedup();
    assert_eq!(seen.len(), 3);
}

#[tokio::test]
async fn the_list_finds_what_was_asked_for() {
    let w = World::new().await;
    let st = w.stages().await;
    let firm = json!({"id":id(),"name":"Hill 100%"});
    w.sql(&format!(
        "INSERT INTO companies(workspace_id,id,creator_id,name) SELECT $1,'{}',id,'Hill 100%' FROM actors WHERE workspace_id=$1 LIMIT 1",
        s(&firm["id"])
    ))
    .await;
    let roof = w.deal(w.ada, json!({"companies":[firm["id"]]})).await;
    let won = w.deal(w.bob, json!({"name":"Door_1","stage":st[3]})).await;
    let gone = w.deal(w.bob, json!({"name":"Gone","archived":true})).await;
    w.sql("UPDATE deals SET contacted_at=now()-CASE name WHEN 'Roof' THEN interval '9 days' ELSE interval '1 day' END WHERE workspace_id=$1")
        .await;
    for (ask, found) in [
        (json!({}), vec![&won, &roof]),
        (json!({"text":"rÓof"}), vec![&roof]),
        (
            json!({"rules":[{"field":"stage","is":"any_of","value":[st[3]]}]}),
            vec![&won],
        ),
        (json!({"text":"r_1"}), vec![&won]),
        (json!({"text":"r_o"}), vec![]),
        (json!({"state":"won"}), vec![&won]),
        (json!({"stage":st[0]}), vec![&roof]),
        (json!({"owner":w.bob.actor}), vec![&won]),
        (json!({"company":firm["id"]}), vec![&roof]),
        (json!({"contact":id()}), vec![]),
        (json!({"quiet_days":9}), vec![&roof]),
        (json!({"quiet_days":10}), vec![]),
        (json!({"archived":true}), vec![&gone]),
        (json!({"id":gone["id"]}), vec![&gone]),
    ] {
        let seen = w.list(w.ada, ask.clone()).await;
        let ids = |all: Vec<&Value>| {
            let mut all: Vec<_> = all.iter().map(|d| s(&d["id"]).to_owned()).collect();
            all.sort();
            all
        };
        let items = seen["items"].as_array().unwrap().iter().collect();
        assert_eq!(ids(items), ids(found), "{ask}");
    }
    // In the order that was asked for.
    for (down, first) in [(false, &won), (true, &roof)] {
        let ask = json!({"sort":[{"field":"name","down":down}],"limit":1});
        let page = w.list(w.ada, ask.clone()).await;
        assert_eq!(
            (&page["items"][0]["id"], &page["total_count"]),
            (&first["id"], &json!(2))
        );
        let next = w
            .list(w.ada, with(ask, json!({"cursor":page["cursor"]})))
            .await;
        assert_ne!(next["items"][0]["id"], first["id"]);
    }
}

#[tokio::test]
async fn an_agent_replaces_what_a_person_wrote_only_when_told() {
    let w = World::new().await;
    let deal = w.deal(w.ada, json!({"cents":100})).await;
    let more = World::on(&deal, json!({"cents":200,"next":"Call"}));
    let (code, text) = w.says(w.ada_agent, "deal.save", more.clone()).await;
    assert_eq!(code, InvalidTransition);
    assert!(text.contains("cents") && !text.contains("next"), "{text}");
    // Blanks it fills, and what it wrote itself it may change.
    let deal = w.edit(w.ada_agent, &deal, json!({"next":"Call"})).await;
    let deal = w.edit(w.ada_agent, &deal, json!({"next":"Write"})).await;
    let deal = w
        .edit(w.ada_agent, &deal, json!({"cents":200,"told":true}))
        .await;
    assert_eq!(deal["cents"], 200);
    // A deal of somebody else is not for it, told or not.
    let more = World::on(&deal, json!({"about":"x","told":true}));
    assert_eq!(w.err(w.bob_agent, "deal.save", more).await, Forbidden);
    w.edit(w.bob, &deal, json!({"about":"x"})).await;
}

#[tokio::test]
async fn taking_a_move_back_brings_the_closing_and_the_reason() {
    let w = World::new().await;
    let st = w.stages().await;
    let deal = w.deal(w.ada, json!({"close_on":"2099-01-31"})).await;
    let lost = w
        .edit(w.ada, &deal, json!({"stage":st[4],"reason":"Price"}))
        .await;
    let same = |a: &Value, b: &Value| {
        let plain = |d: &Value| {
            let mut d = d.clone();
            d["rev"] = Value::Null;
            d
        };
        assert_eq!(plain(a), plain(b));
    };
    // Back to open: the day and the clock of the stage as they were.
    w.undo(w.ada, &lost).await.unwrap();
    let back = w.read(w.ada, &deal).await;
    same(&back, &deal);
    // And a reopened one is lost again, for the same reason since the same moment.
    let lost = w
        .edit(w.ada, &back, json!({"stage":st[4],"reason":"Price"}))
        .await;
    let open = w.edit(w.ada, &lost, json!({"stage":st[2]})).await;
    w.undo(w.ada, &open).await.unwrap();
    same(&w.read(w.ada, &deal).await, &lost);
    // Somebody changed the same field since: not over their head.
    let deal = w.read(w.ada, &deal).await;
    let moved = w.edit(w.ada, &deal, json!({"stage":st[1]})).await;
    let first = json!({"subject":format!("deal:{}", s(&deal["id"])),"limit":1});
    let first = w.ok(w.ada, "event.list", first).await["items"][0]["id"].clone();
    w.edit(w.bob, &moved, json!({"stage":st[0]})).await;
    let late = w
        .err(w.ada, "event.undo", json!({ "event_id": first }))
        .await;
    assert_eq!(late, StaleRevision);
    // Taking back that it was made puts it away.
    let new = w.deal(w.ada, json!({"name":"Door"})).await;
    w.undo(w.ada, &new).await.unwrap();
    assert_eq!(w.read(w.ada, &new).await["archived"], true);
}

#[tokio::test]
async fn deals_go_where_somebody_says_when_their_stage_goes() {
    let w = World::new().await;
    let st = w.stages().await;
    let deal = w.deal(w.ada, json!({"stage":st[1]})).await;
    let line = w.setup().await["pipelines"][0].clone();
    let mut less = line["stages"].clone();
    less.as_array_mut().unwrap().remove(1);
    let gone = w.pipeline(w.ada, &line, json!({ "stages": less })).await;
    assert_eq!(gone.unwrap_err(), InvalidTransition);
    let to = json!({ "stages": less, "moved": { s(&st[1]): st[2] } });
    w.pipeline(w.ada, &line, to).await.unwrap();
    let now = w.read(w.bob, &deal).await;
    assert_eq!((&now["stage"], &now["rev"]), (&st[2], &json!("2")));
}

/// Who else may read something is up to the person it belongs to.
#[tokio::test]
async fn only_whose_a_deal_is_changes_who_sees_it() {
    let w = World::new().await;
    w.sql(&format!(
        "UPDATE connections SET scopes=ARRAY['{}'] WHERE workspace_id=$1",
        access::PRIVATE_SCOPE
    ))
    .await;
    for (from, to) in [("private", "workspace"), ("workspace", "private")] {
        let deal = w.deal(w.ada, json!({ "scope": from })).await;
        let turn = World::on(&deal, json!({"scope":to,"told":true}));
        for who in [w.ada_agent, w.bob, w.bob_agent] {
            let code = w.err(who, "deal.save", turn.clone()).await;
            assert!([NotFound, Forbidden].contains(&code), "{from}: {code:?}");
        }
        let turned = w.ok(w.ada, "deal.save", turn).await;
        assert_eq!(turned["scope"], to);
    }
}

// ---- What a review found ----

impl World {
    /// Where somebody is, for the days they see.
    async fn lives(&self, who: Principal, zone: &str) {
        self.sql(&format!(
            "UPDATE actors SET digest_zone='{zone}' WHERE workspace_id=$1 AND id='{}'",
            who.actor
        ))
        .await;
    }
}

#[tokio::test]
async fn an_edit_from_another_time_zone_does_not_close_it_again() {
    let w = World::new().await;
    let st = w.stages().await;
    // It is never the same day in both places.
    w.lives(w.ada, "Pacific/Kiritimati").await;
    w.lives(w.bob, "Pacific/Pago_Pago").await;
    let deal = w.deal(w.ada, json!({"close_on":"2099-01-31"})).await;
    let won = w.edit(w.ada, &deal, json!({"stage":st[3]})).await;
    let day = won["close_on"].clone();
    let more = w.edit(w.bob, &won, json!({"name":"Big roof"})).await;
    assert_eq!(more["close_on"], day);
    // Sent back as it was is no new day either.
    let more = json!({"close_on":day,"stage":st[3],"cents":1});
    let won = World::on(&w.read(w.bob, &won).await, more);
    let won = w.ok(w.bob, "deal.save", won).await;
    assert_eq!(won["close_on"], day);
    // Nor is taking something back.
    let open = w.edit(w.bob, &won, json!({"stage":st[0]})).await;
    w.undo(w.bob, &open).await.unwrap();
    assert_eq!(w.read(w.bob, &won).await["close_on"], day);
    // Whoever does send one that lies ahead of them gets theirs.
    let ahead = w.read(w.bob, &won).await;
    let ahead = w
        .edit(w.bob, &ahead, json!({"close_on":"2098-01-01"}))
        .await;
    assert_ne!(ahead["close_on"], day);
}

#[tokio::test]
async fn deals_belong_to_people() {
    let w = World::new().await;
    w.stages().await;
    w.deal(w.ada, json!({"cents":100})).await;
    let agents = w
        .deal(w.bob, json!({"cents":200,"owner":w.ada_agent.actor}))
        .await;
    assert_eq!(agents["owner"], w.ada.actor.to_string());
    let mine = json!({"rules":[{"field":"owner","is":"is","value":"me"}]});
    for owner in [w.ada, w.ada_agent] {
        let owner = json!({"owner":owner.actor});
        assert_eq!(w.list(w.bob, owner).await["sums"][0]["cents"], 300);
    }
    for who in [w.ada, w.ada_agent] {
        assert_eq!(w.list(who, mine.clone()).await["sums"][0]["cents"], 300);
    }
}

/// Whoever cannot see a record does not hear from a refusal or a project that it is there.
#[tokio::test]
async fn nothing_counts_what_its_reader_cannot_see() {
    let w = World::new().await;
    let st = w.stages().await;
    let two = json!({"pipeline":{"id":id(),"expected":"0","name":"Two","stages":[
        {"id":id(),"name":"O","kind":"open"},{"id":id(),"name":"W","kind":"won"},{"id":id(),"name":"L","kind":"lost"}]}});
    w.ok(w.ada, "crm.save", two).await;
    let line = w.setup().await["pipelines"][0].clone();
    let mut left = line["stages"].as_array().unwrap().clone();
    left.remove(1);
    let mut turned = line["stages"].clone();
    for (n, kind) in [(1, "won"), (3, "open")] {
        turned[n]["kind"] = json!(kind);
    }
    let line = |more: Value| json!({"pipeline":with(json!({"id":line["id"],"expected":line["rev"]}), more)});
    let mut refused = vec![
        line(json!({ "stages": left })),
        line(json!({ "stages": turned })),
        line(json!({"archived":true})),
    ];
    for of in ["contact", "company", "deal"] {
        let field = w.field(of, "secret", "text", json!({})).await;
        let edit = json!({"id":field["id"],"expected":field["rev"],"type":"number"});
        refused.push(json!({ "field": edit }));
        let more = match of {
            "deal" => json!({"name":"Hidden","stage":st[1]}),
            _ => json!({"name":"Hidden"}),
        };
        let new = json!({"id":id(),"expected":"0","scope":"private","fields":{"secret":"x"}});
        w.ok(w.bob, &format!("{of}.save"), with(new, more)).await;
    }
    for input in &refused {
        let said = w.says(w.ada, "crm.save", input.clone()).await;
        let words = "Records you cannot see may be in the way.".to_owned();
        assert_eq!(said, (InvalidTransition, words), "{input}");
    }
    // What the admin sees is named.
    w.deal(w.ada, json!({"stage":st[1]})).await;
    for input in &refused[..3] {
        let (_, words) = w.says(w.ada, "crm.save", input.clone()).await;
        assert!(words.starts_with("There are "), "{words}");
    }

    // A project that sleeps.
    let project = id();
    w.sql(&format!("INSERT INTO projects(workspace_id,id,name,slug,tier,archived_at,quiet_at) VALUES($1,'{project}','Harbor','harbor','produkt',now(),now())"))
        .await;
    let sleeps = "SELECT count(*) FROM projects WHERE workspace_id=$1 AND quiet_at IS NOT NULL";
    let hidden = w.deal(w.ada, json!({"scope":"private","project":project}));
    let hidden = hidden.await;
    let new = json!({"id":id(),"expected":"0","name":"Jo","scope":"private","project":project});
    w.ok(w.ada, "contact.save", new).await;
    let open = json!({"id":id(),"expected":"0","name":"Ann"});
    let open = w.ok(w.ada, "contact.save", open).await;
    w.sql(&format!(
        "UPDATE contacts SET project_id='{project}' WHERE workspace_id=$1 AND name='Ann'"
    ))
    .await;
    let note =
        |about: Value| json!({"id":id(),"expected":"0","kind":"note","text":"Hi","about":about});
    let about = json!({"contacts":[open["id"]],"deals":[hidden["id"]]});
    w.ok(w.ada, "note.save", note(about)).await;
    assert_eq!(w.count(sleeps).await, 1);
    w.ok(w.ada, "note.save", note(json!({"contacts":[open["id"]]})))
        .await;
    assert_eq!(w.count(sleeps).await, 0);
}

#[tokio::test]
async fn a_search_looks_into_any_number_of_own_fields() {
    let w = World::new().await;
    w.stages().await;
    w.sql("INSERT INTO crm_fields(workspace_id,of,key,name,type) SELECT $1,'deal','f'||n,'F'||n,'text' FROM generate_series(1,250) n")
        .await;
    let deal = w.deal(w.ada, json!({"fields":{"f250":"Zirconium"}})).await;
    w.deal(w.ada, json!({})).await;
    let found = w.list(w.ada, json!({"text":"zircon"})).await;
    assert_eq!(
        (&found["total_count"], &found["items"][0]["id"]),
        (&json!(1), &deal["id"])
    );
}

#[tokio::test]
async fn between_two_pages_only_what_moved_is_out_of_place() {
    let w = World::new().await;
    let mut all = vec![];
    for n in 0..6 {
        all.push(w.deal(w.ada, json!({"name":format!("{n}")})).await);
    }
    let sort = json!({"sort":[{"field":"name"}],"limit":3});
    let first = w.list(w.ada, sort.clone()).await;
    // One goes back over the edge, one is gone, one is new at the end.
    w.edit(w.ada, &all[4], json!({"name":"0 again"})).await;
    w.edit(w.ada, &all[5], json!({"archived":true})).await;
    w.deal(w.ada, json!({"name":"7"})).await;
    let next = with(sort, json!({"cursor":first["cursor"]}));
    let next = w.list(w.ada, next).await;
    let names = |page: &Value| {
        let all = page["items"].as_array().unwrap().iter();
        all.map(|d| s(&d["name"]).to_owned()).collect::<Vec<_>>()
    };
    assert_eq!(
        (names(&first), names(&next)),
        (
            vec!["0".into(), "1".into(), "2".into()],
            vec!["3".into(), "7".into()]
        )
    );
    assert_eq!(next["cursor"], Value::Null);
}

// ---- The words of the first pipeline ----

impl World {
    async fn speaks(&self, who: Principal, language: &str) {
        self.sql(&format!(
            "UPDATE actors SET digest_language='{language}' WHERE workspace_id=$1 AND id='{}'",
            who.actor
        ))
        .await;
    }
    /// The names in the first pipeline after somebody asked, with its own first.
    async fn words(&self, who: Principal) -> Vec<String> {
        let setup = self.ok(who, "crm.setup", json!({})).await;
        let line = &setup["pipelines"][0];
        let stages = line["stages"].as_array().unwrap().iter();
        let all = std::iter::once(&line["name"]).chain(stages.map(|x| &x["name"]));
        all.map(|n| s(n).to_owned()).collect()
    }
}
const ENGLISH: [&str; 6] = ["Sales", "First talk", "Offer", "Contract", "Won", "Lost"];
const GERMAN: [&str; 6] = [
    "Vertrieb",
    "Erstgespräch",
    "Angebot",
    "Vertrag",
    "Gewonnen",
    "Verloren",
];

#[tokio::test]
async fn the_first_stages_have_the_words_of_whoever_needs_them() {
    // The agent of a German, before anybody else looked.
    let w = World::new().await;
    w.speaks(w.bob, "de").await;
    assert_eq!(w.words(w.bob_agent).await, GERMAN);
    // They are the team's now, whoever comes next.
    w.speaks(w.ada, "en").await;
    assert_eq!(w.words(w.ada).await, GERMAN);
    // A save makes them as well.
    let w = World::new().await;
    w.speaks(w.bob, "de").await;
    let deal = w.deal(w.bob, json!({})).await;
    assert_eq!(deal["stage"], w.stages().await[0]);
    assert_eq!(w.words(w.ada).await, GERMAN);
}

#[tokio::test]
async fn untouched_english_stages_wait_for_the_first_known_language() {
    let w = World::new().await;
    assert_eq!(w.words(w.ada).await, ENGLISH);
    let ids = w.stages().await;
    w.speaks(w.bob, "de").await;
    // Two at once settle it once, and it is news for every computer.
    let (a, b) = tokio::join!(w.words(w.bob), w.words(w.bob_agent));
    assert_eq!((&a[..], &b[..]), (&GERMAN.map(String::from)[..], &a[..]));
    assert_eq!(w.stages().await, ids);
    let news = "SELECT count(*) FROM sync_log,jsonb_array_elements(mutations) m WHERE workspace_id=$1 AND m->>'kind'='crm_pipeline'";
    assert_eq!(w.count(news).await, 2);

    // Somebody English settles it too, although no word changes.
    let w = World::new().await;
    assert_eq!(w.words(w.ada).await, ENGLISH);
    w.speaks(w.ada, "en").await;
    w.speaks(w.bob, "de").await;
    assert_eq!(w.words(w.ada).await, ENGLISH);
    assert_eq!(w.words(w.bob).await, ENGLISH);

    // Not once there is a deal, even a private one, or somebody wrote in it.
    let w = World::new().await;
    w.deal(w.ada, json!({"scope":"private"})).await;
    w.speaks(w.bob, "de").await;
    assert_eq!(w.words(w.bob).await, ENGLISH);
    let w = World::new().await;
    let line = w.setup().await["pipelines"][0].clone();
    w.pipeline(w.ada, &line, json!({"position":2.0}))
        .await
        .unwrap();
    w.speaks(w.bob, "de").await;
    assert_eq!(w.words(w.bob).await, ENGLISH);
}

// ---- What a list is asked ----

/// Every rule has to fit, and what is empty fits only where it is asked for.
#[tokio::test]
async fn a_rule_finds_what_it_says() {
    let w = World::new().await;
    let st = w.stages().await;
    let option = |k: &str| json!({"key":k,"name":k});
    let tiers = json!({"options":[option("tin"),option("gold")]});
    w.field("contact", "tier", "choice", tiers).await;
    w.field("contact", "size", "number", json!({})).await;
    w.field(
        "contact",
        "likes",
        "choices",
        json!({"options":[option("tea"),option("rum")]}),
    )
    .await;
    let (rain, sun) = (id(), id());
    w.sql(&format!("INSERT INTO companies(workspace_id,id,creator_id,name) SELECT $1,x.id::uuid,'{}',x.name FROM (VALUES('{rain}','Rain'),('{sun}','Sun')) x(id,name)", w.ada.actor))
        .await;
    // On the edge of a day in Berlin, where the clock changed that night.
    let people = [
        (
            "Müller",
            json!({"city":"Straße 5","companies":[rain],"owner":w.bob.actor,"fields":{"tier":"gold","size":5,"likes":["tea","rum"]}}),
            "2026-03-28T23:00:00Z",
        ),
        (
            "100% Bio",
            json!({"city":"STRASSE 9","companies":[sun, rain],"fields":{"tier":"tin","size":-1}}),
            "2026-03-29T21:59:59Z",
        ),
        (
            "100 Bio",
            json!({"no_mail":true,"fields":{"likes":["rum"]}}),
            "2026-03-29T22:00:00Z",
        ),
        ("a_b", json!({"owner":null}), ""),
        (
            "aXb",
            json!({"owner":w.ada.actor,"next_step":"Call","next_on":"2026-03-29"}),
            "",
        ),
    ];
    for (name, more, at) in people {
        let new = with(json!({"id":id(),"expected":"0","name":name}), more);
        let owner = json!({"owner":new["owner"]});
        let made = w.ok(w.ada, "contact.save", with(new, owner)).await;
        let at = if at.is_empty() {
            "NULL".into()
        } else {
            format!("'{at}'")
        };
        w.sql(&format!(
            "UPDATE contacts SET last_at={at},contacted_at={at} WHERE workspace_id=$1 AND id='{}'",
            s(&made["id"])
        ))
        .await;
    }
    w.lives(w.ada, "Europe/Berlin").await;
    let r = |field: &str, is: &str, value: Value| json!({"field":field,"is":is,"value":value});
    let none = |field: &str, is: &str| json!({"field":field,"is":is});
    let or = |rule: Value| with(rule, json!({"or_empty":true}));
    let day = json!("2026-03-29");
    const ALL: &[&str] = &["100 Bio", "100% Bio", "Müller", "aXb", "a_b"];
    for (rules, found) in [
        (vec![], ALL),
        (
            vec![r("name", "is", json!("MU\u{308}LLER"))],
            &["Müller"][..],
        ),
        (vec![r("name", "contains", json!("0% b"))], &["100% Bio"]),
        (vec![r("name", "starts", json!("a_"))], &["a_b"]),
        (
            vec![r("name", "not_contains", json!("bio"))],
            &["Müller", "aXb", "a_b"],
        ),
        (
            vec![r("city", "starts", json!("strasse"))],
            &["100% Bio", "Müller"],
        ),
        // Whoever has no city is not in another city.
        (vec![r("city", "is_not", json!("Strasse 5"))], &["100% Bio"]),
        (
            vec![or(r("city", "is_not", json!("Strasse 5")))],
            &["100 Bio", "100% Bio", "aXb", "a_b"],
        ),
        (vec![none("city", "empty")], &["100 Bio", "aXb", "a_b"]),
        (
            vec![none("city", "filled"), none("owner", "filled")],
            &["Müller"],
        ),
        (vec![r("owner", "is", json!("me"))], &["aXb"]),
        (vec![r("owner", "none_of", json!(["me"]))], &["Müller"]),
        (
            vec![r("companies", "any_of", json!([rain]))],
            &["100% Bio", "Müller"],
        ),
        (vec![r("companies", "none_of", json!([sun]))], &["Müller"]),
        (vec![r("no_mail", "is", json!(true))], &["100 Bio"]),
        (vec![r("fields.tier", "is_not", json!("tin"))], &["Müller"]),
        (
            vec![or(r("fields.size", "more", json!(4)))],
            &["100 Bio", "Müller", "aXb", "a_b"],
        ),
        (
            vec![r("fields.size", "between", json!([-1, 4]))],
            &["100% Bio"],
        ),
        (
            vec![r("fields.likes", "is", json!("rum"))],
            &["100 Bio", "Müller"],
        ),
        (
            vec![r("fields.likes", "none_of", json!(["tea"]))],
            &["100 Bio"],
        ),
        // The day of whoever looks, with both of its ends.
        (vec![r("last", "is", day.clone())], &["100% Bio", "Müller"]),
        (vec![r("last", "after", day.clone())], &["100 Bio"]),
        (vec![r("last", "is_not", day.clone())], &["100 Bio"]),
        (vec![r("next_on", "between", json!([day, day]))], &["aXb"]),
    ] {
        let list = w.ok(w.ada, "contact.list", json!({ "rules": rules })).await;
        let mut names: Vec<_> = list["items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| s(&c["contact"]["name"]))
            .collect();
        names.sort();
        assert_eq!(names, found, "{rules:?}");
    }
    // Elsewhere that day is another one.
    let on = json!({"rules":[r("last", "is", day)]});
    let list = w.ok(w.bob, "contact.list", on).await;
    assert_eq!(list["total_count"], 2);
    assert!(list.to_string().contains("100 Bio") && !list.to_string().contains("Müller"));
    // What is empty comes last, both ways.
    for (down, order) in [(false, [-1.0, 5.0]), (true, [5.0, -1.0])] {
        let sort = json!({"sort":[{"field":"fields.size","down":down}]});
        let list = w.ok(w.ada, "contact.list", sort).await;
        let sizes = [0, 1, 2].map(|n| list["items"][n]["contact"]["fields"]["size"].as_f64());
        assert_eq!(sizes, [Some(order[0]), Some(order[1]), None]);
    }
    // A deal knows how it stands and for how long.
    let old = w
        .deal(w.ada, json!({"name":"Old","companies":[rain]}))
        .await;
    w.deal(w.ada, json!({"name":"Won","stage":st[3]})).await;
    w.sql(
        "UPDATE deals SET stage_since=now()-interval '8 days' WHERE workspace_id=$1 AND name='Old'",
    )
    .await;
    for rule in [
        r("stage_days", "more", json!(7)),
        r("state", "any_of", json!(["open"])),
        r("stage", "is_not", st[3].clone()),
        none("closed", "empty"),
    ] {
        let list = w.list(w.ada, json!({"rules":[rule]})).await;
        assert_eq!(
            (&list["total_count"], &list["items"][0]["id"]),
            (&json!(1), &old["id"]),
            "{rule}"
        );
    }
    let firms = json!({"rules":[r("contacts", "is", json!(2)), none("next_task", "empty")]});
    let firms = w.ok(w.ada, "company.list", firms).await;
    assert_eq!(
        (&firms["total_count"], &firms["items"][0]["company"]["name"]),
        (&json!(1), &json!("Rain"))
    );
    // One flat list: no groups, no field that is not there, nothing that cannot be asked of one.
    let rule = r("name", "is", json!("x"));
    for rules in [
        json!({"any":[rule]}),
        json!([{"any":[rule]}]),
        json!([r("lifecycle", "is", json!("lead"))]),
        json!([r("fields.gone", "is", json!("x"))]),
        json!([r("name", "more", json!(1))]),
        json!([r("last", "is", json!("soon"))]),
    ] {
        let code = w
            .err(w.ada, "contact.list", json!({ "rules": rules }))
            .await;
        assert_eq!(code, InvalidInput, "{rules}");
    }
}

/// Only what reached them counts: a call that somebody took, a meeting, a mail from us.
#[tokio::test]
async fn quiet_is_who_did_not_hear_from_us() {
    let w = World::new().await;
    let st = w.stages().await;
    let rows = [
        ("Called", Some(json!({"kind":"call","outcome":"connected"}))),
        ("Met", Some(json!({"kind":"meeting"}))),
        ("Mailed", Some(json!({"kind":"email","direction":"out"}))),
        (
            "Not there",
            Some(json!({"kind":"call","outcome":"no_answer"})),
        ),
        (
            "Wrote to us",
            Some(json!({"kind":"email","direction":"in"})),
        ),
        ("Noted", Some(json!({"kind":"note"}))),
        ("New", None),
    ];
    for (name, note) in rows {
        let new = json!({"id":id(),"expected":"0","name":name});
        let one = w.ok(w.ada, "contact.save", new).await;
        let deal = w
            .deal(
                w.ada,
                json!({"name":name,"contacts":[one["id"]],"stage":st[0]}),
            )
            .await;
        if let Some(note) = note {
            let new = json!({"id":id(),"expected":"0","text":"Words","about":{"contacts":[one["id"]],"deals":[deal["id"]]}});
            w.ok(w.ada, "note.save", with(new, note)).await;
        }
    }
    for (op, of) in [("contact.list", "/contact/name"), ("deal.list", "/name")] {
        let list = w.ok(w.ada, op, json!({"quiet_days":1})).await;
        let items = list["items"].as_array().unwrap().iter();
        let mut names: Vec<_> = items.map(|c| s(c.pointer(of).unwrap())).collect();
        names.sort();
        assert_eq!(names, ["New", "Not there", "Noted", "Wrote to us"], "{op}");
    }
}

// ---- Views of customers ----

impl World {
    fn view(expected: &str, of: &Value, visibility: &str, customers: Value) -> Value {
        json!({"id":of,"expected":expected,"name":"Hers","filter":{},"layout":"list","visibility":visibility,"customers":customers})
    }
}

#[tokio::test]
async fn a_view_of_customers_is_saved_shared_and_put_away_like_any_other() {
    let w = World::new().await;
    let st = w.stages().await;
    let label = json!(id());
    let new = json!({"id":label,"expected":"0","name":"Fair","color":"#336699"});
    w.ok(w.ada, "label.save", new).await;
    let options = json!({"options":[{"key":"gold","name":"Gold"}]});
    let tier = w.field("company", "tier", "choices", options).await;
    let all = json!({"stages":[st[0],st[1]],"owners":["me",w.bob.actor],"labels":[label],
        "fields":{s(&tier["id"]):["gold"]},"step":"late"});
    let v = json!(id());
    let made = World::view("0", &v, "private", all.clone());
    let made = w.ok(w.ada, "view.save", made).await;
    assert_eq!(made["customers"], all);
    // Nobody else hears of it.
    let theirs = World::view("1", &v, "private", json!({"step":"none"}));
    for who in [w.bob, w.bob_agent] {
        assert_eq!(w.err(who, "view.save", theirs.clone()).await, NotFound);
    }
    // Sharing is up to whose it is, and then everybody may tune it.
    let share = World::view("1", &v, "workspace", all.clone());
    w.ok(w.ada, "view.save", share).await;
    let tuned = World::view("2", &v, "workspace", json!({"step":"none"}));
    assert_eq!(
        w.err(w.bob_agent, "view.save", tuned.clone()).await,
        Forbidden
    );
    w.ok(w.bob, "view.save", tuned).await;
    let mine = World::view("3", &v, "private", json!({"step":"none"}));
    assert_eq!(w.err(w.bob, "view.save", mine).await, Forbidden);
    // One way back.
    let about = json!({"subject":format!("saved_view:{}", s(&v)),"limit":1});
    let last = w.ok(w.bob, "event.list", about.clone()).await["items"][0]["id"].clone();
    w.ok(w.bob, "event.undo", json!({ "event_id": last })).await;
    // What is not said about it stays.
    let mut name = World::view("4", &v, "workspace", json!(null));
    name.as_object_mut().unwrap().remove("customers");
    name["name"] = json!("Ours");
    let named = w.ok(w.bob, "view.save", name.clone()).await;
    assert_eq!(
        (&named["name"], &named["customers"]),
        (&json!("Ours"), &all)
    );
    // It shows no issues, and an issue is nothing to ask of it.
    assert_eq!(
        w.err(w.ada, "issue.list", json!({ "view": v })).await,
        NotFound
    );
    let both = with(
        World::view("5", &v, "workspace", all.clone()),
        json!({"filter":{"priority":"high"}}),
    );
    assert_eq!(w.err(w.ada, "view.save", both).await, InvalidInput);
    // A label that went away since is no reason to refuse the rest.
    w.sql("DELETE FROM labels WHERE workspace_id=$1").await;
    let mut less = all.clone();
    less["step"] = json!("none");
    let gone = with(
        World::view("5", &v, "workspace", less),
        json!({"archived":true}),
    );
    assert_eq!(
        w.err(w.ada_agent, "view.save", gone.clone()).await,
        Forbidden
    );
    assert_eq!(w.ok(w.ada, "view.save", gone).await["archived"], true);
    let last = w.ok(w.ada, "event.list", about).await["items"][0]["id"].clone();
    w.ok(w.ada, "event.undo", json!({ "event_id": last })).await;
    name["expected"] = json!("7");
    let back = w.ok(w.bob, "view.save", name).await;
    assert_eq!(
        (&back["archived"], &back["customers"]),
        (&Value::Null, &all)
    );
}

/// A view that everybody reads must not say that a record is there which they cannot see, and neither
/// may the refusal.
#[tokio::test]
async fn a_view_names_no_record_of_a_customer() {
    let w = World::new().await;
    let st = w.stages().await;
    let firm = w.field("contact", "place", "text", json!({})).await;
    let mut hidden = vec![];
    for of in ["contact", "company", "deal"] {
        let new = json!({"id":id(),"expected":"0","name":"Takeover","scope":"private"});
        hidden.push(w.ok(w.ada, &format!("{of}.save"), new).await["id"].clone());
    }
    let nobody = json!(id());
    for visibility in ["workspace", "private"] {
        for who in [w.ada, w.ada_agent, w.bob] {
            for part in ["stages", "owners", "projects", "labels"] {
                let mut said = vec![];
                for one in hidden.iter().chain([&nobody]) {
                    let new = json!({ part: [one] });
                    let new = World::view("0", &json!(id()), visibility, new);
                    said.push(w.err(who, "view.save", new).await);
                }
                assert!(said.iter().all(|c| *c == InvalidInput), "{part}: {said:?}");
            }
            for one in hidden.iter().chain([&nobody]) {
                let new = json!({"fields":{s(one):["x"]}});
                let new = World::view("0", &json!(id()), visibility, new);
                assert_eq!(w.err(who, "view.save", new).await, InvalidInput);
            }
        }
    }
    // Nor is there any other part that could.
    for more in [
        json!({"companies":[hidden[1]]}),
        json!({"stages":[]}),
        json!({"stages":[st[0], st[0]]}),
        json!({"step":"soon"}),
        json!({"fields":{s(&firm["id"]):[["x"]]}}),
    ] {
        let new = World::view("0", &json!(id()), "workspace", more.clone());
        assert_eq!(w.err(w.ada, "view.save", new).await, InvalidInput, "{more}");
    }
    assert_eq!(
        w.count("SELECT count(*) FROM saved_views WHERE workspace_id=$1")
            .await,
        0
    );
}

// ---- The way a deal took ----

#[tokio::test]
async fn the_way_of_a_deal_shows_no_step_from_when_it_was_private() {
    use zack_core::{access::Viewer, crm::deals::moves};
    let w = World::new().await;
    let st = w.stages().await;
    let deal = w.deal(w.ada, json!({"scope":"private"})).await;
    let deal = w.edit(w.ada, &deal, json!({"stage":st[1]})).await;
    let deal = w.edit(w.ada, &deal, json!({"scope":"workspace"})).await;
    let deal = w.edit(w.bob, &deal, json!({"stage":st[2]})).await;
    let hidden = w.deal(w.ada, json!({"scope":"private"})).await;
    w.edit(w.ada, &hidden, json!({"stage":st[1]})).await;
    let ids: Vec<Id> = [&deal, &hidden]
        .map(|d| s(&d["id"]).parse().unwrap())
        .into();
    for (who, steps) in [(w.ada, 3), (w.bob, 1), (w.bob_agent, 1)] {
        let mut tx = w.core.pool.begin().await.unwrap();
        access::scope_tx(&mut tx, who.workspace, Some(who.actor))
            .await
            .unwrap();
        let viewer = Viewer::load(&mut tx, who).await.unwrap();
        let far = chrono::TimeDelta::days(1);
        let now = chrono::Utc::now();
        let seen = moves(&mut tx, &viewer, &ids, Some(now - far), Some(now + far))
            .await
            .unwrap();
        assert_eq!(seen.len(), steps, "{}", who.actor);
    }
}
