//! Pipelines, deals, own fields, views and the report, through the dispatcher against Postgres. The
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
    async fn views(&self, who: Principal) -> usize {
        let all = self.ok(who, "crm.setup", json!({"of":"deal"})).await;
        all["views"].as_array().unwrap().len()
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
    let stages: Vec<_> = all[0]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["kind"].as_str().unwrap(),
                s["probability"].as_u64().unwrap(),
            )
        })
        .collect();
    let open = [20, 40, 60, 80, 90].map(|p| ("open", p));
    assert_eq!(stages, [&open[..], &[("won", 100), ("lost", 0)]].concat());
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
async fn a_view_is_private_until_its_owner_shares_it() {
    let w = World::new().await;
    let view = json!({"id":id(),"expected":"0","of":"deal","name":"Big ones","layout":"board",
        "rules":{"any":[{"all":[{"field":"cents","is":"more","value":100000}]}]},"columns":["name","cents"],
        "sort":[{"field":"cents","down":true}]});
    let saved = w.ok(w.bob, "crm.save", json!({ "view": view })).await["view"].clone();
    assert_eq!(saved["visibility"], "private");
    assert_eq!((w.views(w.bob).await, w.views(w.ada).await), (1, 0));
    assert_eq!(w.views(w.bob_agent).await, 0);
    let edit =
        |rev: &str, more| json!({ "view": with(json!({"id":saved["id"],"expected":rev}), more) });
    let wrong = w
        .err(w.ada, "crm.save", edit("1", json!({"name":"Mine"})))
        .await;
    assert_eq!(wrong, NotFound);
    let shared = w
        .ok(
            w.bob,
            "crm.save",
            edit("1", json!({"visibility":"workspace"})),
        )
        .await;
    // What was left out stayed.
    assert_eq!(shared["view"]["rules"], saved["rules"]);
    assert_eq!(w.views(w.ada).await, 1);
    // Everybody tunes it, only whose it is takes it back.
    w.ok(
        w.ada,
        "crm.save",
        edit("2", json!({"name":"Large ones","columns":null})),
    )
    .await;
    let hide = w
        .err(
            w.ada,
            "crm.save",
            edit("3", json!({"visibility":"private"})),
        )
        .await;
    assert_eq!(hide, Forbidden);
    w.ok(w.bob, "crm.save", edit("3", json!({"archived":true})))
        .await;
    assert_eq!(w.views(w.bob).await, 0);
    for more in [
        json!({"pipeline":id()}),
        json!({"columns":["name","nothing"]}),
        json!({"sort":[{"field":"fields.gone"}]}),
        json!({"rules":{"any":[{"all":[{"field":"position","is":"filled"}]}]}}),
    ] {
        let new = json!({"id":id(),"expected":"0","of":"deal","name":"X"});
        let view = json!({ "view": with(new, more) });
        assert_eq!(w.err(w.bob, "crm.save", view).await, InvalidInput);
    }
}

#[tokio::test]
async fn a_pipeline_only_takes_stages_that_make_sense() {
    let w = World::new().await;
    let line = w.setup().await["pipelines"][0].clone();
    let stages = line["stages"].clone();
    let but = |n: usize, more: Value| {
        let mut all = stages.clone();
        all[n] = with(all[n].clone(), more);
        json!({ "stages": all })
    };
    let nobody = id();
    for (n, more) in [
        (5, json!({"probability":90})),
        (6, json!({"probability":5})),
        (0, json!({"stale_days":0})),
        (0, json!({"needs":["nothing"]})),
        (0, json!({"needs":["fields.gone"]})),
        (0, json!({"on_enter":[{"do":"tell","who":nobody}]})),
        (
            0,
            json!({"on_enter":[{"do":"set","field":"stage","value":stages[1]["id"]}]}),
        ),
        (
            0,
            json!({"on_enter":[{"do":"set","field":"probability","value":101}]}),
        ),
        (
            0,
            json!({"on_enter":[{"do":"set","field":"close_on","value":"soon"}]}),
        ),
        (
            0,
            json!({"on_enter":[{"do":"set","field":"fields.gone","value":"x"}]}),
        ),
    ] {
        let code = w.pipeline(w.ada, &line, but(n, more.clone())).await;
        let code = code.expect_err(&more.to_string());
        assert_eq!(code, InvalidInput, "{more}");
    }
    w.field("deal", "budget", "money", json!({})).await;
    let good = json!({"stale_days":14,"needs":["cents","fields.budget"],"on_enter":[
        {"do":"task","title":"Call them","days":2,"task":"call"},{"do":"tell","who":w.bob.actor},
        {"do":"set","field":"probability","value":50.0},{"do":"set","field":"fields.budget","value":100.0}]});
    let saved = w
        .pipeline(w.ada, &line, but(1, good.clone()))
        .await
        .unwrap();
    assert_eq!(saved["stages"][1], with(stages[1].clone(), good));
    // Its field cannot go while the stage asks for it.
    let budget = w.setup().await["fields"][0].clone();
    let off = json!({"field":{"id":budget["id"],"expected":budget["rev"],"archived":true}});
    assert_eq!(w.err(w.ada, "crm.save", off).await, InvalidTransition);
    // The last pipeline stays, and a second one cannot borrow a stage.
    let gone = w.pipeline(w.ada, &saved, json!({"archived":true})).await;
    assert_eq!(gone.unwrap_err(), InvalidTransition);
    let new = json!({"id":id(),"rev":"0"});
    let twin = w
        .pipeline(w.ada, &new, json!({"name":"Second","stages":stages}))
        .await;
    assert_eq!(twin.unwrap_err(), InvalidInput);
}
