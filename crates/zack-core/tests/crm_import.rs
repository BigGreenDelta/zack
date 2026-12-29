//! Customers from another program: what the look before a run says is what the run does, nothing of a
//! person is replaced, and the whole run can be taken back. Every name and number here is invented.
use serde_json::{Map, Value, json};
use sqlx::{PgPool, postgres::PgPoolOptions};
use std::{path::Path, str::FromStr, time::Duration};
use zack_core::crm::import::{self, Batch, Known, Next, Outside};
use zack_core::{Core, Envelope, Output, Principal};
use zack_proto::{ErrorCode::*, *};

mod common;

struct World {
    admin: PgPool,
    core: Core,
    ada: Principal,
    bob: Principal,
}
fn new_id() -> String {
    Id::new_v4().to_string()
}
fn id(v: &Value) -> Id {
    v.as_str()
        .unwrap_or_else(|| panic!("no id: {v}"))
        .parse()
        .unwrap()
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
        // The requests run as the runtime role, so row security is part of every assertion.
        let options = sqlx::postgres::PgConnectOptions::from_str(&url)
            .unwrap()
            .options([("role", "zack_runtime")]);
        let pool = PgPoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .unwrap();
        let ada = common::workspace(&admin).await;
        let bob: Id = sqlx::query_scalar(
            "INSERT INTO actors(workspace_id,name,handle,kind,role,verified_email) VALUES($1,'Bob Berg','bob','human','member','bob@example.test') RETURNING id",
        )
        .bind(ada.workspace)
        .fetch_one(&admin)
        .await
        .unwrap();
        let connection = sqlx::query_scalar(
            "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'test','test','') RETURNING id",
        )
        .bind(ada.workspace)
        .bind(bob)
        .fetch_one(&admin)
        .await
        .unwrap();
        let bob = Principal {
            actor: bob,
            connection,
            ..ada
        };
        Self {
            admin,
            core: Core::new(pool, None),
            ada,
            bob,
        }
    }
    async fn call(&self, who: Principal, op: &str, input: Value) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let input = op.parse(input.to_string().as_bytes(), true)?;
        let envelope = Envelope {
            input,
            idempotency_key: (op.kind != Kind::Read).then(new_id),
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(60);
        match self.core.dispatch(who, envelope, deadline).await? {
            Output::Public(v) => Ok(v),
            _ => panic!("a secret"),
        }
    }
    async fn import(&self, who: Principal, input: Value) -> Value {
        let shown = input.to_string();
        let done = self.call(who, "crm.import", input).await;
        done.unwrap_or_else(|e| panic!("{e:?}: {shown}"))["runs"][0].clone()
    }
    async fn step(&self, who: Principal, run: &str, step: &str) -> Value {
        self.import(who, json!({"run": {"id": run, "step": step}}))
            .await
    }
    /// What the server does until somebody has to do something.
    async fn drive(&self, run: &str) {
        for _ in 0..500 {
            let next = import::advance(&self.core, self.ada.workspace, run.parse().unwrap()).await;
            if next.unwrap_or_else(|e| panic!("{e:?} in {run}")) == Next::Rest {
                return;
            }
        }
        panic!("it never ends");
    }
    /// Files that are read and looked at.
    async fn files(&self, who: Principal, start: Value, files: &[(&str, &str)]) -> Value {
        let run = new_id();
        let mut input = json!({"id": run, "source": "csv", "zone": "Europe/Berlin"});
        input
            .as_object_mut()
            .unwrap()
            .extend(start.as_object().unwrap().clone());
        self.import(who, json!({"start": input})).await;
        for (n, (of, text)) in files.iter().enumerate() {
            let mut lines = text
                .lines()
                .map(|l| l.split('|').map(str::trim).collect::<Vec<_>>());
            let columns = lines.next().unwrap();
            let rows: Vec<_> = lines.collect();
            let parts = rows.chunks(500).count();
            for (part, rows) in rows.chunks(500).enumerate() {
                let last = n + 1 == files.len() && part + 1 == parts;
                let rows = json!({"id": run, "of": of, "columns": columns, "rows": rows, "first": part * 500, "last": last});
                self.import(who, json!({"rows": rows})).await;
            }
        }
        self.drive(&run).await;
        let look = self.step(who, &run, "look").await;
        assert_eq!(look["state"], "ready", "{look}");
        look
    }
    /// The run after a look, which has to do exactly what the look said.
    async fn write(&self, who: Principal, look: &Value) -> Value {
        let run = look["id"].as_str().unwrap();
        self.step(who, run, "write").await;
        self.drive(run).await;
        let done = self.step(who, run, "look").await;
        assert_eq!(done["state"], "done", "{done}");
        assert_eq!(done["counts"], look["counts"]);
        assert_eq!(done["problems"], look["problems"]);
        done
    }
    async fn undo(&self, who: Principal, run: &Value) -> Value {
        let run = run["id"].as_str().unwrap();
        self.step(who, run, "undo").await;
        self.drive(run).await;
        let done = self.step(who, run, "look").await;
        assert_eq!(done["state"], "undone", "{done}");
        done
    }
    /// One JSON value for each row.
    async fn rows(&self, sql: &str) -> Vec<Value> {
        sqlx::query_scalar(&format!("SELECT to_jsonb(x) FROM ({sql}) x"))
            .bind(self.ada.workspace)
            .fetch_all(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }
    async fn one(&self, sql: &str) -> Value {
        let mut rows = self.rows(sql).await;
        assert_eq!(rows.len(), 1, "{sql}: {rows:?}");
        rows.remove(0)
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
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    /// Everything of the workspace that an import can touch, without what only counts.
    async fn all(&self) -> Vec<Value> {
        self.rows(
            "SELECT to_jsonb(k)-'rev'-'updated_at' AS r FROM contacts k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM companies k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM deals k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM contact_notes k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM issues k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM crm_fields k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'rev'-'updated_at' FROM crm_pipelines k WHERE workspace_id=$1 AND archived_at IS NULL
             UNION ALL SELECT to_jsonb(k)-'updated_at' FROM import_links k WHERE workspace_id=$1
             ORDER BY 1",
        )
        .await
    }
}
/// The same records, or only what differs.
fn alike(now: &[Value], before: &[Value]) {
    let only = |a: &[Value], b: &[Value]| {
        a.iter()
            .filter(|r| !b.contains(r))
            .cloned()
            .collect::<Vec<_>>()
    };
    let (new, gone) = (only(now, before), only(before, now));
    assert!(
        new.is_empty() && gone.is_empty(),
        "now {}\nbefore {}",
        json!(new),
        json!(gone)
    );
}
fn count(run: &Value, of: &str) -> [u64; 5] {
    let all = run["counts"].as_array().unwrap();
    let one = all
        .iter()
        .find(|c| c["of"] == of)
        .unwrap_or_else(|| panic!("no {of} in {run}"));
    ["all", "new", "changed", "same", "left_out"].map(|k| one[k].as_u64().unwrap())
}
fn whys(run: &Value) -> Vec<(String, String)> {
    let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
    run["problems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (text(&p["why"]), text(&p["with"])))
        .collect()
}

const COMPANIES: &str = "Record ID|Company name|Company Domain Name|City|Number of Employees|Company owner|Parent Company ID|Branche Intern
501|Nordlicht Werke GmbH|nordlicht.example|Kiel|1.200|Bob Berg||Schiffbau
502|Holm Studio||Bonn|12|Nobody Here|501|Design";
const CONTACTS: &str = "Record ID|First Name|Last Name|Email|Phone Number|Associated Company ID|Contact owner|Create Date|Unsubscribed from all email|Kundennummer
901|Ida|Holm|ida@nordlicht.example|+49 431 1|501|Bob Berg|2021-03-04 09:30||0071
902|Jon|Lund|jon@holm.example||502; 501|||true|0072
903|||kai@else.example||||||
904||||+49 1|||||";
const DEALS: &str = "Record ID|Deal Name|Amount|Deal Stage|Pipeline|Close Date|Create Date|Deal owner|Associated Company IDs|Associated Contact IDs
701|New hall|12.500,50|Angebot raus|Neukunden|2030-02-01|2022-01-10 10:00|Bob Berg|501|901
702|Old hall|900,00|Abgeschlossen und gewonnen|Neukunden|2022-05-01 12:00|2022-01-10 10:00||501|901;902
703|No hall|1,00|Abgeschlossen und verloren|Neukunden|2022-06-01|2022-01-10 10:00||502|999";
const NOTES: &str = "Record ID|Activity type|Activity date|Note body|Associated Contact IDs|Associated Deal IDs|Activity assigned to
801|Call|2022-02-01 08:00|They want it in blue.|901|701|Bob Berg
802|Note|2022-02-02 08:00|Sent the plan.|901;902||Nobody Here
803|Note|2022-02-02 08:00|About nobody.|999||";
const TASKS: &str =
    "Record ID|Task title|Due date|Task status|Task type|Assigned to|Associated Contact IDs
601|Call back|2030-01-02 14:30|Not started|Call|Bob Berg|901
602|Send the plan|2022-02-02|Completed|Email||902";
const ALL: [(&str, &str); 5] = [
    ("company", COMPANIES),
    ("contact", CONTACTS),
    ("deal", DEALS),
    ("note", NOTES),
    ("task", TASKS),
];

#[tokio::test]
async fn files_come_over_as_the_look_said_and_only_once() {
    let w = World::new().await;
    let look = w.files(w.ada, json!({"name": "export.zip"}), &ALL).await;
    // The look writes nothing.
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1")
            .await,
        0
    );
    assert_eq!(
        w.count("SELECT count(*) FROM crm_pipelines WHERE workspace_id=$1")
            .await,
        1
    );
    let done = w.write(w.ada, &look).await;
    assert_eq!(count(&done, "company"), [2, 2, 0, 0, 0]);
    assert_eq!(count(&done, "contact"), [4, 3, 0, 0, 1]);
    assert_eq!(count(&done, "deal"), [3, 3, 0, 0, 0]);
    assert_eq!(count(&done, "note"), [3, 2, 0, 0, 1]);
    assert_eq!(count(&done, "task"), [2, 2, 0, 0, 0]);
    assert_eq!(count(&done, "pipeline"), [1, 1, 0, 0, 0]);
    let why = whys(&done);
    for one in [
        ("no_name", ""),
        ("about_nobody", ""),
        ("missing", "contact 999"),
    ] {
        assert!(
            why.contains(&(one.0.into(), one.1.into())),
            "{one:?} in {why:?}"
        );
    }

    let nord = w
        .one("SELECT * FROM companies WHERE workspace_id=$1 AND name='Nordlicht Werke GmbH'")
        .await;
    assert_eq!(
        (&nord["domain"], &nord["size"], &nord["owner_id"]),
        (
            &json!("nordlicht.example"),
            &json!(1200),
            &json!(w.bob.actor)
        )
    );
    assert_eq!(
        (&nord["source"], &nord["creator_id"]),
        (&json!("hubspot"), &json!(w.ada.actor))
    );
    assert_eq!(nord["fields"], json!({"branche_intern": "Schiffbau"}));
    let holm = w
        .one("SELECT * FROM companies WHERE workspace_id=$1 AND name='Holm Studio'")
        .await;
    assert_eq!(
        (&holm["parent_id"], &holm["owner_id"]),
        (&nord["id"], &Value::Null)
    );
    let ida = w
        .one("SELECT * FROM contacts WHERE workspace_id=$1 AND name='Ida Holm'")
        .await;
    assert_eq!(
        (&ida["companies"], &ida["email"]),
        (&json!([nord["id"]]), &json!("ida@nordlicht.example"))
    );
    // What the clock showed there in winter, and a number that is a name.
    assert_eq!(ida["created_at"], "2021-03-04T08:30:00+00:00");
    assert_eq!(ida["fields"], json!({"kundennummer": "0071"}));
    // The last thing was a note, the last contact a call.
    assert_eq!(
        (&ida["last_at"], &ida["contacted_at"]),
        (
            &json!("2022-02-02T07:00:00+00:00"),
            &json!("2022-02-01T07:00:00+00:00")
        )
    );
    let jon = w
        .one("SELECT * FROM contacts WHERE workspace_id=$1 AND name='Jon Lund'")
        .await;
    assert_eq!(
        (&jon["companies"], &jon["no_mail"]),
        (&json!([holm["id"], nord["id"]]), &json!(true))
    );
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND name='kai'")
            .await,
        1
    );

    let hall = w.one("SELECT d.*,s->>'name' AS stage FROM deals d JOIN crm_pipelines p USING(workspace_id) CROSS JOIN LATERAL jsonb_array_elements(p.stages) s
        WHERE d.workspace_id=$1 AND p.id=d.pipeline_id AND s->>'id'=d.stage_id::text AND d.name='New hall'").await;
    assert_eq!(
        (&hall["cents"], &hall["currency"], &hall["stage"]),
        (&json!(1_250_050), &json!("EUR"), &json!("Angebot raus"))
    );
    assert_eq!(
        (&hall["state"], &hall["close_on"], &hall["contacts"]),
        (&json!("open"), &json!("2030-02-01"), &json!([ida["id"]]))
    );
    let ends = w.rows("SELECT state,closed_at FROM deals WHERE workspace_id=$1 AND state<>'open' ORDER BY closed_at").await;
    assert_eq!(
        ends[0],
        json!({"state": "won", "closed_at": "2022-05-01T10:00:00+00:00"})
    );
    assert_eq!(ends[1]["state"], "lost");
    // One line for each deal, and no stage did anything by itself.
    assert_eq!(w.count("SELECT count(*) FROM deal_moves WHERE workspace_id=$1 AND NOT acted AND from_stage IS NULL").await, 3);

    let call = w
        .one("SELECT * FROM contact_notes WHERE workspace_id=$1 AND kind='call'")
        .await;
    assert_eq!(
        (&call["contact_id"], &call["contacts"], &call["deals"]),
        (&ida["id"], &json!([ida["id"]]), &json!([hall["id"]]))
    );
    assert_eq!(
        (&call["author_id"], &call["source"]),
        (&json!(w.bob.actor), &json!("hubspot"))
    );
    // Whoever wrote it and is not here keeps the name.
    let note = w
        .one("SELECT * FROM contact_notes WHERE workspace_id=$1 AND kind='note'")
        .await;
    assert_eq!(
        (&note["sender"], &note["author_id"]),
        (&json!("Nobody Here"), &json!(w.ada.actor))
    );
    let task = w
        .one("SELECT * FROM issues WHERE workspace_id=$1 AND task='call'")
        .await;
    assert_eq!(
        (&task["due_on"], &task["due_time"], &task["status"]),
        (&json!("2030-01-02"), &json!("14:30"), &json!("todo"))
    );
    assert_eq!(
        (&task["about_contacts"], &task["assignee_id"]),
        (&json!([ida["id"]]), &json!(w.bob.actor))
    );
    assert_eq!(w.count("SELECT count(*) FROM issues WHERE workspace_id=$1 AND status='done' AND due_time IS NULL").await, 1);
    // Nobody is told about old work.
    assert_eq!(
        w.count("SELECT count(*) FROM sync_log WHERE workspace_id=$1 AND signals<>'[]'")
            .await,
        0
    );
    // The rows of somebody's customers do not lie around.
    assert_eq!(
        w.count("SELECT count(*) FROM import_rows WHERE workspace_id=$1")
            .await,
        0
    );

    // The same files once more: nothing new, nothing written.
    let before = w.all().await;
    let look = w
        .files(w.ada, json!({"name": "export (1).zip"}), &ALL)
        .await;
    let done = w.write(w.ada, &look).await;
    for (of, all, out) in [
        ("company", 2, 0),
        ("contact", 4, 1),
        ("deal", 3, 0),
        ("note", 3, 1),
        ("task", 2, 0),
        ("pipeline", 1, 0),
        ("field", 2, 0),
    ] {
        assert_eq!(count(&done, of), [all, 0, 0, all - out, out], "{of}");
    }
    alike(&w.all().await, &before);
}

#[tokio::test]
async fn what_a_person_wrote_stays_and_a_run_can_be_taken_back() {
    let w = World::new().await;
    let ida = new_id();
    let save = json!({"id": ida, "expected": "0", "name": "Ida H.", "email": "IDA@nordlicht.example", "scope": "workspace"});
    w.call(w.ada, "contact.save", save).await.unwrap();
    w.sql("UPDATE contacts SET by_hand='{name,email}',companies='{}',company=NULL WHERE workspace_id=$1").await;
    // The address brought a company with it. Here it is one that somebody wrote down by its name.
    w.sql("UPDATE companies SET name='nordlicht werke gmbh',city='Husum',domain=NULL WHERE workspace_id=$1").await;
    let before = w.all().await;

    let look = w.files(w.ada, json!({}), &ALL).await;
    assert_eq!(count(&look, "contact"), [4, 2, 1, 0, 1]);
    assert_eq!(count(&look, "company"), [2, 1, 1, 0, 0]);
    let first = w.write(w.ada, &look).await;
    let why = whys(&first);
    assert!(
        why.contains(&("kept_here".into(), "name".into())),
        "{why:?}"
    );
    let now = w.one("SELECT name,phone,rev FROM contacts WHERE workspace_id=$1 AND lower(email)='ida@nordlicht.example'").await;
    assert_eq!(
        (&now["name"], &now["phone"]),
        (&json!("Ida H."), &json!("+49 431 1"))
    );
    let firm = w.one("SELECT city,domain FROM companies WHERE workspace_id=$1 AND lower(name)='nordlicht werke gmbh'").await;
    assert_eq!(
        firm,
        json!({"city": "Husum", "domain": "nordlicht.example"})
    );

    // Changed there: what nobody touched here follows, the rest stays.
    let there = CONTACTS
        .replace("+49 431 1", "+49 431 2")
        .replace("|Lund|", "|Lunde|");
    w.sql("UPDATE contacts SET phone='+49 999',by_hand='{name,email,phone}',rev=rev+1 WHERE workspace_id=$1 AND name='Ida H.'").await;
    let look = w.files(w.ada, json!({}), &[("contact", &there)]).await;
    assert_eq!(count(&look, "contact"), [4, 0, 1, 2, 1]);
    assert!(
        whys(&look).contains(&("kept_here".into(), "phone".into())),
        "{look}"
    );
    let second = w.write(w.ada, &look).await;
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND name='Jon Lunde'")
            .await,
        1
    );
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND phone='+49 999'")
            .await,
        1
    );

    // The older one cannot go before the newer one.
    let older = json!({"run": {"id": first["id"], "step": "undo"}});
    assert_eq!(
        w.call(w.ada, "crm.import", older).await,
        Err(InvalidTransition)
    );
    w.undo(w.ada, &second).await;
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND name='Jon Lund'")
            .await,
        1
    );
    // Somebody wrote in a deal of the run, and kept a contact of it by that.
    w.sql("UPDATE deals SET next='Call them',rev=rev+1 WHERE workspace_id=$1 AND name='Old hall'")
        .await;
    let undone = w.undo(w.ada, &first).await;
    let why: Vec<String> = whys(&undone).into_iter().map(|(why, _)| why).collect();
    assert!(
        why.contains(&"changed_since".into()) && why.contains(&"used_since".into()),
        "{why:?}"
    );
    let left = w
        .rows(
            "SELECT name FROM contacts WHERE workspace_id=$1 AND archived_at IS NULL ORDER BY name",
        )
        .await;
    assert_eq!(
        left,
        [json!({"name": "Ida H."}), json!({"name": "Jon Lund"})]
    );
    let ida = w
        .one("SELECT phone,companies,last_at FROM contacts WHERE workspace_id=$1 AND name='Ida H.'")
        .await;
    assert_eq!(
        ida,
        json!({"phone": "+49 999", "companies": [], "last_at": null})
    );
    assert_eq!(
        w.count("SELECT count(*) FROM contact_notes WHERE workspace_id=$1 AND archived_at IS NULL")
            .await,
        0
    );
    assert_eq!(
        w.count("SELECT count(*) FROM issues WHERE workspace_id=$1 AND archived_at IS NULL")
            .await,
        0
    );

    // Without that everything is as it was before the first run.
    w.sql("UPDATE contacts SET phone=NULL,by_hand='{name,email}' WHERE workspace_id=$1 AND name='Ida H.'").await;
    w.sql("UPDATE deals SET archived_at=now() WHERE workspace_id=$1")
        .await;
    w.sql("UPDATE contacts SET archived_at=now() WHERE workspace_id=$1 AND name='Jon Lund'")
        .await;
    w.sql("UPDATE companies SET archived_at=now() WHERE workspace_id=$1 AND name='Holm Studio'")
        .await;
    w.sql("UPDATE companies SET domain=NULL,size=NULL,owner_id=NULL,fields='{}' WHERE workspace_id=$1").await;
    let kept = w.all().await;
    let of = |all: &[Value], key: &str| {
        all.iter()
            .filter(|r| r["r"].get(key).is_some())
            .cloned()
            .collect::<Vec<_>>()
    };
    assert_eq!(of(&kept, "domains"), of(&before, "domains"));
    assert_eq!(of(&kept, "emails"), of(&before, "emails"));
}

/// Everybody writes the legal form differently, and it is one company all the same.
#[tokio::test]
async fn a_company_is_found_without_its_legal_form() {
    let w = World::new().await;
    w.sql("INSERT INTO companies(workspace_id,creator_id,name) SELECT $1,id,'Acme' FROM actors WHERE workspace_id=$1 AND handle='ada'").await;
    let firms = "Record ID|Company name\n1|Lund Bau GmbH\n2|Holm AG\n3|Holm GmbH";
    let people = "Record ID|First name|Company\n1|Ida|ACME GmbH\n2|Jon|Lund Bau\n3|Kai|Holm AG\n4|Mia|acme\n5|Leo|Nord & Co. KG\n6|Pia|Nord";
    let look = w
        .files(w.ada, json!({}), &[("company", firms), ("contact", people)])
        .await;
    w.write(w.ada, &look).await;
    let all = w
        .rows("SELECT c.name,(SELECT string_agg(k.name,' ' ORDER BY k.name) FROM contacts k WHERE k.workspace_id=$1 AND k.companies=ARRAY[c.id]) AS who
            FROM companies c WHERE c.workspace_id=$1 AND archived_at IS NULL ORDER BY lower(c.name)")
        .await;
    let is = |name: &str, who: Value| json!({"name": name, "who": who});
    assert_eq!(
        all[..4],
        [
            is("Acme", "Ida Mia".into()),
            is("Holm AG", "Kai".into()),
            is("Holm GmbH", Value::Null),
            is("Lund Bau GmbH", "Jon".into()),
        ]
    );
    assert_eq!(
        (all.len(), &all[4]["who"]),
        (5, &json!("Leo Pia")),
        "{all:?}"
    );
}

#[tokio::test]
async fn a_whole_run_goes_without_a_trace() {
    let w = World::new().await;
    // The settings and the first pipeline are there from the first use on.
    w.call(w.ada, "crm.setup", json!({})).await.unwrap();
    let before = w.all().await;
    let look = w.files(w.ada, json!({}), &ALL).await;
    let run = w.write(w.ada, &look).await;
    let undone = w.undo(w.ada, &run).await;
    assert_eq!(whys(&undone), []);
    alike(&w.all().await, &before);
    // It can come again afterwards.
    let look = w.files(w.ada, json!({}), &ALL).await;
    assert_eq!(count(&look, "contact"), [4, 3, 0, 0, 1]);
    // And a look goes as well.
    let gone = w.undo(w.ada, &look).await;
    assert_eq!(gone["state"], "undone");
    alike(&w.all().await, &before);
}

#[tokio::test]
async fn a_run_stops_and_goes_on() {
    let w = World::new().await;
    let mut text = "Name|Email|Company|Notes intern".to_owned();
    for n in 0..620 {
        text += &format!("\nPerson {n}|p{n}@firm{}.example|Firm {}|x", n % 40, n % 40);
    }
    // The last one is somebody who came before.
    text += "\nPerson 7 again|P7@firm7.example|firm  7|x";
    let look = w
        .files(w.ada, json!({"name": "people.csv"}), &[("contact", &text)])
        .await;
    assert_eq!(count(&look, "contact"), [621, 620, 0, 1, 0]);
    assert_eq!(count(&look, "company"), [40, 40, 0, 0, 0]);
    let run = look["id"].as_str().unwrap();
    w.step(w.ada, run, "write").await;
    // Fields, companies and the first contacts.
    for _ in 0..3 {
        import::advance(&w.core, w.ada.workspace, run.parse().unwrap())
            .await
            .unwrap();
    }
    let stopped = w.step(w.ada, run, "stop").await;
    assert_eq!(
        (&stopped["state"], count(&stopped, "contact")[1]),
        (&json!("stopped"), 250)
    );
    w.drive(run).await;
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1")
            .await,
        250
    );
    // Whoever signs out and in again goes on with it.
    w.sql("UPDATE connections SET revoked_at=now() WHERE workspace_id=$1 AND actor_id=(SELECT id FROM actors WHERE workspace_id=$1 AND handle='ada')").await;
    let connection: Id = sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'new','test','') RETURNING id",
    )
    .bind(w.ada.workspace)
    .bind(w.ada.actor)
    .fetch_one(&w.admin)
    .await
    .unwrap();
    let ada = Principal {
        connection,
        ..w.ada
    };
    let done = w.write(ada, &look).await;
    assert_eq!(done["counts"], look["counts"]);
    assert_eq!(
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1")
            .await,
        620
    );
    // Each of them works where the file says, and the domain of their mails is the one of the company.
    assert_eq!(w.count("SELECT count(*) FROM contacts k JOIN companies c ON c.workspace_id=$1 AND c.id=k.companies[1] AND c.name=k.company
        AND c.domain=split_part(k.email,'@',2) WHERE k.workspace_id=$1").await, 620);
}

/// When the sign-in ends the run stops between two steps, and nothing is lost of it. The person behind
/// an agent goes on with it.
#[tokio::test]
async fn a_run_stops_with_the_sign_in_of_an_agent_and_its_person_goes_on() {
    let w = World::new().await;
    let bot: Id = sqlx::query_scalar(
        "INSERT INTO actors(workspace_id,kind,name,handle,owner_id) VALUES($1,'agent','Codex','codex',$2) RETURNING id",
    )
    .bind(w.ada.workspace)
    .bind(w.ada.actor)
    .fetch_one(&w.admin)
    .await
    .unwrap();
    let connection: Id = sqlx::query_scalar(
        "INSERT INTO connections(workspace_id,actor_id,device_label,client_id,proof_public_key) VALUES($1,$2,'box','test','') RETURNING id",
    )
    .bind(w.ada.workspace)
    .bind(bot)
    .fetch_one(&w.admin)
    .await
    .unwrap();
    let codex = Principal {
        actor: bot,
        connection,
        ..w.ada
    };
    let mut text = "Name|Email".to_owned();
    for n in 0..620 {
        text += &format!("\nPerson {n}|p{n}@firm.example");
    }
    let look = w.files(codex, json!({}), &[("contact", &text)]).await;
    let id = look["id"].as_str().unwrap();
    w.step(codex, id, "write").await;
    import::advance(&w.core, w.ada.workspace, id.parse().unwrap())
        .await
        .unwrap();
    let made = "SELECT count(*) FROM contacts WHERE workspace_id=$1";
    let some = w.count(made).await;
    assert!((1..620).contains(&some), "{some}");
    // Another person has nothing to say about it.
    let peek = json!({"run": {"id": id, "step": "write"}});
    assert_eq!(w.call(w.bob, "crm.import", peek).await, Err(NotFound));

    w.sql("UPDATE connections SET revoked_at=now() WHERE workspace_id=$1 AND device_label='box'")
        .await;
    w.drive(id).await;
    let stands = w.step(w.ada, id, "look").await;
    assert_eq!(
        (&stands["state"], &stands["waits_for"]["why"]),
        (&json!("stopped"), &json!("signed_out"))
    );
    assert_eq!(w.count(made).await, some);

    let done = w.write(w.ada, &look).await;
    assert_eq!(done["counts"], look["counts"]);
    assert_eq!(done["by"], json!(w.ada.actor));
    assert_eq!(w.count(made).await, 620);
    w.undo(w.ada, &done).await;
    let left =
        w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND archived_at IS NULL");
    assert_eq!(left.await, 0);
}

#[tokio::test]
async fn who_may_bring_what() {
    let w = World::new().await;
    // A member has no right to make fields and pipelines, everything else comes.
    let look = w.files(w.bob, json!({}), &ALL).await;
    assert_eq!(
        (count(&look, "field"), count(&look, "pipeline")),
        ([2, 0, 0, 0, 2], [1, 0, 0, 0, 1])
    );
    assert_eq!(count(&look, "deal"), [3, 3, 0, 0, 0]);
    assert!(
        whys(&look).contains(&("admin_only".into(), "Branche Intern".into())),
        "{look}"
    );
    w.write(w.bob, &look).await;
    assert_eq!(
        w.count("SELECT count(*) FROM companies WHERE workspace_id=$1 AND fields<>'{}'")
            .await,
        0
    );

    // Private customers are a world of their own: they never meet the shared ones.
    let look = w.files(w.ada, json!({"scope": "private"}), &ALL).await;
    assert_eq!(count(&look, "contact"), [4, 3, 0, 0, 1]);
    let run = w.write(w.ada, &look).await;
    assert_eq!(w.count("SELECT count(*) FROM contacts WHERE workspace_id=$1 AND scope='private' AND creator_id=(SELECT id FROM actors WHERE workspace_id=$1 AND handle='ada')").await, 3);
    assert_eq!(w.count("SELECT count(*) FROM deals d JOIN contacts k ON k.workspace_id=$1 AND k.id=ANY(d.contacts) WHERE d.workspace_id=$1 AND d.scope<>k.scope").await, 0);
    assert_eq!(w.count("SELECT count(*) FROM contacts k JOIN companies c ON c.workspace_id=$1 AND c.id=ANY(k.companies) WHERE k.workspace_id=$1 AND c.scope<>k.scope").await, 0);
    // Nobody else learns of the run, an admin neither.
    let peek = json!({"run": {"id": run["id"], "step": "look"}});
    assert_eq!(w.call(w.bob, "crm.import", peek).await, Err(NotFound));
    assert_eq!(
        w.call(w.bob, "crm.import", json!({})).await.unwrap()["runs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        w.call(w.ada, "crm.import", json!({})).await.unwrap()["runs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
}

/// What the reader of HubSpot hands over, with the names from inside.
#[tokio::test]
async fn an_account_and_its_export_are_the_same_customers() {
    let w = World::new().await;
    let run = new_id();
    let key = json!({"ref": "tools/HUBSPOT", "version": "1"});
    let start = json!({"start": {"id": run, "source": "hubspot", "key": key}});
    let started = w.call(w.ada, "crm.import", start.clone()).await;
    assert!(started.is_ok(), "{started:?}: {start}");
    let outside = |of, id: &str, data: Value| Outside {
        of,
        id: id.into(),
        data: data.as_object().cloned().unwrap_or_else(Map::new),
    };
    let known = |of, column: &str, field: &str| Known {
        of,
        column: column.into(),
        field: field.into(),
        name: column.into(),
        r#type: None,
        options: vec![],
    };
    use ImportKind::*;
    let stages = json!({"name": "Sales there", "stages": [
        {"outside": "s1", "name": "First talk", "kind": "open", "probability": 20},
        {"outside": "s2", "name": "Closed won", "kind": "won"},
        {"outside": "s3", "name": "Closed lost", "kind": "lost"}]});
    let batch = Batch {
        account: Some("4711".into()),
        people: vec![("77".into(), "Bob".into(), Some("BOB@example.test".into()))],
        columns: vec![
            known(Contact, "firstname", "first_name"),
            known(Contact, "email", "email"),
            known(Contact, "hubspot_owner_id", "owner"),
            known(Deal, "dealname", "name"),
            known(Deal, "dealstage", "stage"),
            known(Deal, "pipeline", "pipeline"),
        ],
        rows: vec![
            outside(Pipeline, "default", stages),
            outside(
                Contact,
                "901",
                json!({"firstname": "Ida", "email": "ida@nordlicht.example", "hubspot_owner_id": "77"}),
            ),
            outside(
                Deal,
                "701",
                json!({"dealname": "New hall", "dealstage": "s1", "pipeline": "default", "=contacts": "901"}),
            ),
        ],
        place: json!({"after": 1}),
        ..Batch::default()
    };
    let (ws, id_) = (w.ada.workspace, run.parse().unwrap());
    assert_eq!(import::advance(&w.core, ws, id_).await.unwrap(), Next::Read);
    assert_eq!(
        import::reading(&w.core, ws, id_)
            .await
            .unwrap()
            .unwrap()
            .place,
        Value::Null
    );
    assert!(import::take(&w.core, ws, id_, batch).await.unwrap());
    assert_eq!(
        import::reading(&w.core, ws, id_)
            .await
            .unwrap()
            .unwrap()
            .place,
        json!({"after": 1})
    );
    // The key has to be given again, and then it goes on.
    import::halt(&w.core, ws, id_, ImportWhy::KeyNotReleased, None, false)
        .await
        .unwrap();
    let look = w.step(w.ada, &run, "look").await;
    assert_eq!(
        (&look["state"], &look["waits_for"]["why"]),
        (&json!("stopped"), &json!("key_not_released"))
    );
    w.step(w.ada, &run, "write").await;
    assert!(
        import::take(
            &w.core,
            ws,
            id_,
            Batch {
                from: json!({"after": 1}),
                last: true,
                ..Batch::default()
            }
        )
        .await
        .unwrap()
    );
    w.drive(&run).await;
    let look = w.step(w.ada, &run, "look").await;
    assert_eq!(
        (&look["people"][0]["is"], &look["account"]),
        (&json!(w.bob.actor), &json!("4711"))
    );
    w.write(w.ada, &look).await;
    let deal = w
        .one("SELECT contacts,state FROM deals WHERE workspace_id=$1")
        .await;
    let ida = w
        .one("SELECT id,owner_id FROM contacts WHERE workspace_id=$1")
        .await;
    assert_eq!(
        (&deal["contacts"], &ida["owner_id"]),
        (&json!([ida["id"]]), &json!(w.bob.actor))
    );

    // An export of the same account finds them by their ids, even with another address.
    let file = "Record ID|First Name|Email\n901|Ida|ida@new.example";
    let look = w.files(w.ada, json!({}), &[("contact", file)]).await;
    assert_eq!(count(&look, "contact"), [1, 0, 1, 0, 0]);
    w.write(w.ada, &look).await;
    let ida = w
        .one("SELECT email,emails FROM contacts WHERE workspace_id=$1")
        .await;
    assert_eq!(
        ida,
        json!({"email": "ida@new.example", "emails": ["ida@nordlicht.example"]})
    );
    let _ = id(&json!(run));
}

/// How long a real move takes, and how long one step holds the workspace. Run it with --ignored --nocapture.
#[tokio::test]
#[ignore = "measures a run of 25,000 records"]
async fn a_large_account_in_small_steps() {
    let w = World::new().await;
    let (mut firms, mut people, mut calls) = (
        "Record ID|Company name".to_owned(),
        "Record ID|First name|Last name|Email|Associated Company IDs".to_owned(),
        "Record ID|Activity type|Activity date|Note body|Associated Contact IDs".to_owned(),
    );
    for n in 0..500 {
        firms += &format!("\n{n}|Firm {n} GmbH");
    }
    for n in 0..4500 {
        people += &format!(
            "\n{n}|Person|No {n}|p{n}@mail{}.example|{}",
            n % 500,
            n % 500
        );
    }
    for n in 0..20_000 {
        calls += &format!(
            "\n{n}|Note|2024-01-02 10:00|{} {n}|{}",
            "We talked about the offer and the next steps. ".repeat(8),
            n % 4500
        );
    }
    let start = std::time::Instant::now();
    let look = w
        .files(
            w.ada,
            json!({}),
            &[("company", &firms), ("contact", &people), ("note", &calls)],
        )
        .await;
    println!("sent and looked through after {:?}", start.elapsed());
    let run: Id = look["id"].as_str().unwrap().parse().unwrap();
    w.step(w.ada, &run.to_string(), "write").await;
    let (start, mut longest, mut steps) = (std::time::Instant::now(), Duration::ZERO, 0);
    loop {
        let one = std::time::Instant::now();
        let next = import::advance(&w.core, w.ada.workspace, run)
            .await
            .unwrap();
        longest = longest.max(one.elapsed());
        steps += 1;
        if next == Next::Rest {
            break;
        }
    }
    println!(
        "written after {:?} in {steps} steps, the longest took {longest:?}",
        start.elapsed()
    );
    assert_eq!(
        w.count("SELECT count(*) FROM contact_notes WHERE workspace_id=$1")
            .await,
        20_000
    );
    // Nobody else can write while a step runs.
    assert!(longest < Duration::from_secs(20), "{longest:?}");
    let start = std::time::Instant::now();
    w.step(w.ada, &run.to_string(), "undo").await;
    w.drive(&run.to_string()).await;
    println!("taken back after {:?}", start.elapsed());
}
