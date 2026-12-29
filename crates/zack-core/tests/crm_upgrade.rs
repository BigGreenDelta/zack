//! A team of 1.0 with its contacts, from a database that ends with 0100: what 1.1 makes of them,
//! once. Every name and address here is invented.
use serde_json::{Value, json};
use sqlx::{
    PgPool,
    postgres::{PgConnectOptions, PgPoolOptions},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::Instant;
use zack_core::{Core, Envelope, Output, Principal, access::PRIVATE_SCOPE, sweep, sync};
use zack_proto::*;

fn url() -> String {
    std::env::var("DATABASE_URL")
        .unwrap_or_else(|_| "postgres://zack:zack@127.0.0.1:54517/zack_v2".into())
}
fn s(v: &Value) -> &str {
    v.as_str().unwrap_or_else(|| panic!("no text: {v}"))
}

/// The database of a server that ran 1.0 until now, with three people and an agent.
struct Team {
    server: PgPool,
    name: String,
    dir: PathBuf,
    admin: PgPool,
    /// Two servers at once.
    cores: [Core; 2],
    ws: Id,
    ada: Principal,
    bob: Principal,
    bob_agent: Principal,
    projects: BTreeMap<&'static str, Id>,
    contacts: BTreeMap<String, Id>,
}
/// A contact as 1.0 kept it.
#[derive(Clone, Copy)]
struct Old<'a> {
    name: &'a str,
    company: Option<&'a str>,
    email: Option<&'a str>,
    stage: &'a str,
    project: &'static str,
    private: bool,
    by: char,
    owner: Option<char>,
    next: Option<Id>,
    archived: bool,
}
const PLAIN: Old<'static> = Old {
    name: "",
    company: None,
    email: None,
    stage: "lead",
    project: "North",
    private: false,
    by: 'a',
    owner: None,
    next: None,
    archived: false,
};
fn migrations() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../migrations")
}
impl Team {
    async fn new() -> Self {
        let name = format!("zack_upgrade_{}", Id::new_v4().simple());
        let server = PgPool::connect(&url()).await.expect("local Postgres");
        sqlx::query(&format!("CREATE DATABASE {name}"))
            .execute(&server)
            .await
            .unwrap();
        let dir = std::env::temp_dir().join(&name);
        std::fs::create_dir(&dir).unwrap();
        for file in std::fs::read_dir(migrations()).unwrap() {
            let file = file.unwrap();
            if file.file_name().to_string_lossy().as_ref() < "0101" {
                std::fs::copy(file.path(), dir.join(file.file_name())).unwrap();
            }
        }
        let options: PgConnectOptions = url().parse().unwrap();
        let options = options.database(&name);
        let admin = PgPoolOptions::new()
            .max_connections(2)
            .connect_with(options.clone())
            .await
            .unwrap();
        zack_core::run_migrations(&admin, &dir).await.unwrap();
        // The requests run as the runtime role, so row security is part of every assertion.
        let runtime = options.options([("role", "zack_runtime")]);
        let pool = || PgPoolOptions::new().max_connections(3);
        let cores = [
            Core::new(pool().connect_with(runtime.clone()).await.unwrap(), None),
            Core::new(pool().connect_with(runtime).await.unwrap(), None),
        ];
        let ws: Id = sqlx::query_scalar("INSERT INTO workspaces(slug) VALUES('team') RETURNING id")
            .fetch_one(&admin)
            .await
            .unwrap();
        let nobody = Principal {
            workspace: ws,
            actor: Id::nil(),
            connection: Id::nil(),
            private: true,
        };
        let mut team = Self {
            server,
            name,
            dir,
            admin,
            cores,
            ws,
            ada: nobody,
            bob: nobody,
            bob_agent: nobody,
            projects: BTreeMap::new(),
            contacts: BTreeMap::new(),
        };
        team.ada = team.actor("ada", None).await;
        team.bob = team.actor("bob", None).await;
        team.bob_agent = team.actor("bob-agent", Some(team.bob.actor)).await;
        for name in ["North", "South", "Closed"] {
            let id = sqlx::query_scalar(
                "INSERT INTO projects(workspace_id,name,slug,tier,archived_at) VALUES($1,$2,lower($2),'firma',CASE WHEN $2='Closed' THEN now() END) RETURNING id",
            )
            .bind(ws)
            .bind(name)
            .fetch_one(&team.admin)
            .await
            .unwrap();
            team.projects.insert(name, id);
        }
        team
    }
    async fn actor(&self, handle: &str, owner: Option<Id>) -> Principal {
        let (actor, connection): (Id, Id) = sqlx::query_as(
            "WITH a AS (INSERT INTO actors(workspace_id,name,handle,kind,role,owner_id)
               VALUES($1,initcap($2),$2,CASE WHEN $3::uuid IS NULL THEN 'human' ELSE 'agent' END,CASE WHEN $2='ada' THEN 'owner' ELSE 'member' END,$3) RETURNING id)
             SELECT id,gen_random_uuid() FROM a",
        )
        .bind(self.ws)
        .bind(handle)
        .bind(owner)
        .fetch_one(&self.admin)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO connections(workspace_id,id,actor_id,device_label,client_id,proof_public_key,scopes) VALUES($1,$2,$3,'test','test','',$4)",
        )
        .bind(self.ws)
        .bind(connection)
        .bind(actor)
        .bind(vec![PRIVATE_SCOPE])
        .execute(&self.admin)
        .await
        .unwrap();
        Principal {
            workspace: self.ws,
            actor,
            connection,
            private: true,
        }
    }
    fn who(&self, short: char) -> Id {
        match short {
            'a' => self.ada.actor,
            'b' => self.bob.actor,
            _ => self.bob_agent.actor,
        }
    }
    async fn issue(&self, title: &str, by: char, private: bool, archived: bool) -> Id {
        sqlx::query_scalar(
            "WITH n AS (UPDATE workspaces SET next_issue_number=next_issue_number+1 WHERE id=$1 RETURNING next_issue_number-1 AS n)
             INSERT INTO issues(workspace_id,number,title,creator_id,project_id,status,scope,archived_at)
             SELECT $1,n,$2,$3,$4,'todo',CASE WHEN $5 THEN 'private' ELSE 'workspace' END,CASE WHEN $6 THEN now() END FROM n RETURNING id",
        )
        .bind(self.ws)
        .bind(title)
        .bind(self.who(by))
        .bind(self.projects["North"])
        .bind(private)
        .bind(archived)
        .fetch_one(&self.admin)
        .await
        .unwrap()
    }
    async fn add(&mut self, old: Old<'_>) {
        let minutes = self.contacts.len() as i32;
        let id: Id = sqlx::query_scalar(
            "INSERT INTO contacts(workspace_id,project_id,creator_id,owner_id,next_id,name,company,email,stage,scope,archived_at,created_at)
             VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,CASE WHEN $10 THEN 'private' ELSE 'workspace' END,CASE WHEN $11 THEN now() END,
               '2026-06-01T08:00:00Z'::timestamptz+$12*interval '1 minute') RETURNING id",
        )
        .bind(self.ws)
        .bind(self.projects[old.project])
        .bind(self.who(old.by))
        .bind(old.owner.map(|o| self.who(o)))
        .bind(old.next)
        .bind(old.name)
        .bind(old.company)
        .bind(old.email)
        .bind(old.stage)
        .bind(old.private)
        .bind(old.archived)
        .bind(minutes)
        .fetch_one(&self.admin)
        .await
        .unwrap();
        assert!(self.contacts.insert(old.name.into(), id).is_none());
    }
    /// The save of 1.0 that brought a contact into its stage.
    async fn moved(&self, contact: &str, by: Principal, stage: &str, at: &str) {
        let subject = format!("contact:{}", self.contacts[contact]);
        let changes = json!([{"subject":subject,"field":"stage","before":"lead","after":stage}]);
        sqlx::query(
            "INSERT INTO audit_events(workspace_id,actor_id,connection_id,sync_seq,op,subjects,safe_changes,undoable,created_at)
             VALUES($1,$2,$3,0,'contact.save',ARRAY[$4],$5,true,$6::timestamptz)",
        )
        .bind(self.ws)
        .bind(by.actor)
        .bind(by.connection)
        .bind(subject)
        .bind(changes)
        .bind(at)
        .execute(&self.admin)
        .await
        .unwrap();
    }
    async fn rows(&self, sql: &str) -> Vec<Value> {
        sqlx::query_scalar(&format!("SELECT to_jsonb(x) FROM ({sql}) x"))
            .bind(self.ws)
            .fetch_all(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }
    async fn count(&self, sql: &str) -> i64 {
        sqlx::query_scalar(sql)
            .bind(self.ws)
            .fetch_one(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }
    async fn sql(&self, sql: &str) {
        sqlx::query(sql)
            .execute(&self.admin)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"));
    }
    /// What 1.0 knows of its contacts and what was said with them.
    async fn before(&self) -> Vec<Value> {
        self.rows(
            "SELECT k.id,k.rev,k.project_id,k.creator_id,k.owner_id,k.next_id,k.name,k.email,k.phone,k.stage,k.scope,k.archived_at,k.created_at,
               ARRAY(SELECT to_jsonb(n)-'companies'-'deals'-'contacts' FROM (SELECT id,rev,contact_id,author_id,kind,at,text,attendees,archived_at,created_at
                 FROM contact_notes WHERE contact_id=k.id) n ORDER BY n.id) AS notes
             FROM contacts k WHERE k.workspace_id=$1 ORDER BY k.id",
        )
        .await
    }
    /// Everything that the update can write.
    async fn everything(&self) -> Vec<Value> {
        self.rows(
            "SELECT to_jsonb(k) AS r FROM contacts k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM companies k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM deals k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM contact_notes k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM issues k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM crm_pipelines k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM crm_settings k WHERE workspace_id=$1
             UNION ALL SELECT to_jsonb(k) FROM audit_events k WHERE workspace_id=$1
             UNION ALL SELECT jsonb_build_object('seq',sync_seq) FROM workspaces WHERE id=$1 ORDER BY 1",
        )
        .await
    }
    async fn call(
        &self,
        who: Principal,
        op: &str,
        input: Value,
        crm: bool,
    ) -> Result<Value, ErrorCode> {
        let op = operation(op).unwrap();
        let input = op.parse(input.to_string().as_bytes(), who.private)?;
        let envelope = Envelope {
            input,
            idempotency_key: (op.kind != Kind::Read).then(|| Id::new_v4().to_string()),
        };
        let until = Instant::now() + Duration::from_secs(60);
        let done = self.cores[0].dispatch_for(who, envelope, until, None, crm);
        match done.await? {
            Output::Public(v) => Ok(v),
            _ => panic!("no secret here"),
        }
    }
    async fn ok(&self, who: Principal, op: &str, input: Value) -> Value {
        let shown = input.to_string();
        let done = self.call(who, op, input, true).await;
        done.unwrap_or_else(|e| panic!("{op}: {e:?}: {shown}"))
    }
    /// Every item of a list.
    async fn all(&self, who: Principal, op: &str, mut input: Value, crm: bool) -> Vec<Value> {
        let mut all = vec![];
        input["limit"] = json!(100);
        loop {
            let page = self.call(who, op, input.clone(), crm).await.unwrap();
            all.extend(page["items"].as_array().unwrap().iter().cloned());
            if page["cursor"].is_null() {
                return all;
            }
            input["cursor"] = page["cursor"].clone();
        }
    }
    async fn page(&self, who: Principal, since: Seq, crm: bool) -> Value {
        let pool = &self.cores[0].pool;
        let epoch = self
            .rows("SELECT access_epoch FROM workspaces WHERE id=$1")
            .await;
        let epoch = Seq::new(epoch[0]["access_epoch"].as_i64().unwrap()).unwrap();
        let page = sync::sync_page_for(pool, who, since, Some(epoch), Some(500), None, crm).await;
        serde_json::to_value(page.unwrap()).unwrap()
    }
    /// The customer of a contact: firm, stage and the rest of the deal.
    async fn customer(&self, contact: &str) -> Value {
        let id = self.contacts[contact];
        let mut found = self
            .rows(&format!(
                "SELECT d.*,c.name AS firm,c.domain,c.owner_id AS firm_owner,c.by_hand AS firm_hand,c.creator_id AS firm_creator,p.stages->x.n->>'name' AS stage
                 FROM deals d LEFT JOIN companies c ON c.workspace_id=$1 AND c.id=d.companies[1]
                 JOIN crm_pipelines p ON p.workspace_id=$1 AND p.id=d.pipeline_id
                 JOIN LATERAL (SELECT i::int AS n FROM generate_series(0,4) i WHERE p.stages->i->>'id'=d.stage_id::text) x ON true
                 WHERE d.workspace_id=$1 AND d.contacts @> ARRAY['{id}'::uuid]"
            ))
            .await;
        assert_eq!(found.len(), 1, "{contact}: {found:?}");
        found.remove(0)
    }
    /// The names on a deal.
    fn on(&self, deal: &Value) -> BTreeSet<&str> {
        let all = deal["contacts"].as_array().unwrap();
        let by = |id: &Value| {
            let mut all = self.contacts.iter();
            let found = all.find(|(_, one)| one.to_string() == s(id));
            &**found.unwrap().0
        };
        all.iter().map(by).collect()
    }
    async fn end(self) {
        self.admin.close().await;
        for core in &self.cores {
            core.pool.close().await;
        }
        sqlx::query(&format!("DROP DATABASE {} WITH (FORCE)", self.name))
            .execute(&self.server)
            .await
            .unwrap();
        std::fs::remove_dir_all(&self.dir).unwrap();
    }
}

/// 120 contacts of all kinds.
async fn seed(t: &mut Team) {
    let shared = t.issue("Call the optician", 'a', false, false).await;
    let secret = t.issue("Think about the price", 'b', true, false).await;
    let common = t.issue("Order the samples", 'a', false, false).await;
    let old = t.issue("Long done", 'a', false, true).await;
    let firm = |name, company, stage| Old {
        name,
        company: Some(company),
        stage,
        ..PLAIN
    };
    for one in [
        // One firm in three spellings, in two projects, with a private address among its own.
        Old {
            email: Some("lena@nordwind.example"),
            by: 'b',
            ..firm("Lena Brandt", "Nordwind Optik GmbH", "lead")
        },
        Old {
            email: Some("Omar@Nordwind.example"),
            owner: Some('b'),
            next: Some(shared),
            project: "South",
            ..firm("Omar Falk", "nordwind optik", "offer")
        },
        Old {
            email: Some("mia.wolff@gmail.com"),
            owner: Some('a'),
            next: Some(secret),
            ..firm("Mia Wolff", " NORDWIND  Optik G.m.b.H.", "won")
        },
        Old {
            archived: true,
            email: Some("old@nordwind.example"),
            ..firm("Rolf Alt", "Nordwind Optik GmbH", "offer")
        },
        // The same name, but only for one person each. The agent of Bob belongs to Bob.
        Old {
            private: true,
            email: Some("quiet@nordwind.example"),
            next: Some(common),
            ..firm("Ada Quiet", "Nordwind Optik", "won")
        },
        Old {
            private: true,
            by: 'b',
            owner: Some('b'),
            next: Some(secret),
            ..firm("Bob Quiet", "Nordwind Optik GmbH", "lost")
        },
        Old {
            private: true,
            by: 'x',
            ..firm("Bot Quiet", "NORDWIND OPTIK", "talking")
        },
        // Lost by all, and won by one.
        firm("Paul Kern", "Süd Bau KG", "lost"),
        firm("Pia Kern", "Sued Bau", "lost"),
        firm("Petra Kern", "Süd-Bau", "lost"),
        firm("Wim Hald", "Welle AG", "lost"),
        firm("Wera Hald", "welle", "won"),
        // Two domains say nothing, and one domain is one firm's.
        Old {
            email: Some("tom@taube.example"),
            ..firm("Tom Taub", "Taube", "lead")
        },
        Old {
            email: Some("tea@taube-shop.example"),
            ..firm("Tea Taub", "Taube", "lead")
        },
        Old {
            email: Some("a@hafen.example"),
            ..firm("Alma Port", "Hafen Handel", "lead")
        },
        Old {
            email: Some("b@hafen.example"),
            ..firm("Bela Port", "Hafen Logistik", "lead")
        },
        Old {
            email: Some("c@hafen.example"),
            ..firm("Cleo Port", "Hafen Logistik", "talking")
        },
        // No firm at all, or a dash for one.
        Old {
            email: Some("solo@solo.example"),
            stage: "talking",
            name: "Sina Solo",
            next: Some(common),
            ..PLAIN
        },
        firm("Dirk Dash", " - ", "offer"),
        Old {
            name: "Nora Next",
            next: Some(old),
            company: Some("  "),
            ..PLAIN
        },
        Old {
            name: "Cara Closed",
            project: "Closed",
            stage: "won",
            ..PLAIN
        },
        // Put away, alone and with the whole firm.
        Old {
            name: "Gone Alone",
            archived: true,
            ..PLAIN
        },
        Old {
            archived: true,
            ..firm("Gone Firm", "Gone Ltd", "won")
        },
        Old {
            private: true,
            name: "Ada Alone",
            stage: "offer",
            ..PLAIN
        },
    ] {
        t.add(one).await;
    }
    // And the rest of a team that has worked for a while.
    let stages = ["lead", "talking", "offer", "won", "lost"];
    for n in t.contacts.len()..120 {
        let (name, small) = (format!("Person {n}"), format!("harbour {} ltd", n % 17));
        let large = format!("Harbour  {} Ltd.", n % 17);
        let mail = format!("p{n}@harbour{}.example", n % 17);
        t.add(Old {
            name: &name,
            company: match n % 4 {
                0 => None,
                1 => Some(&small),
                _ => Some(&large),
            },
            email: (n % 3 == 0).then_some(&mail),
            stage: stages[n % 5],
            project: ["North", "South"][n % 2],
            private: n % 11 == 0,
            by: ['a', 'b', 'x'][n % 3],
            ..PLAIN
        })
        .await;
    }
    assert_eq!(t.contacts.len(), 120);
    t.moved("Omar Falk", t.bob_agent, "talking", "2026-07-01T10:00:00Z")
        .await;
    t.moved("Omar Falk", t.bob, "offer", "2026-08-02T10:00:00Z")
        .await;
    t.moved("Wera Hald", t.bob_agent, "won", "2026-09-03T10:00:00Z")
        .await;
    sqlx::query(
        "INSERT INTO contact_notes(workspace_id,contact_id,author_id,kind,at,text,archived_at)
         SELECT $1,k.id,$2,CASE WHEN m=1 THEN 'meeting' ELSE 'note' END,'2026-10-01T10:00:00Z'::timestamptz+m*interval '1 day','Said '||m,
           CASE WHEN m=3 THEN now() END
         FROM contacts k,generate_series(1,3) m WHERE k.name NOT LIKE '%7'",
    )
    .bind(t.ws)
    .bind(t.ada.actor)
    .execute(&t.admin)
    .await
    .unwrap();
}

const SHARED: &str = "SELECT count(*) FROM (
    SELECT unnest(companies) AS c,NULL::uuid AS k,NULL::uuid AS d FROM contacts WHERE workspace_id=$1 AND scope='workspace'
    UNION ALL SELECT unnest(companies),NULL,NULL FROM deals WHERE workspace_id=$1 AND scope='workspace'
    UNION ALL SELECT NULL,unnest(contacts),NULL FROM deals WHERE workspace_id=$1 AND scope='workspace'
    UNION ALL SELECT unnest(about_companies),NULL,NULL FROM issues WHERE workspace_id=$1 AND scope='workspace'
    UNION ALL SELECT NULL,unnest(about_contacts),NULL FROM issues WHERE workspace_id=$1 AND scope='workspace'
    UNION ALL SELECT NULL,NULL,unnest(about_deals) FROM issues WHERE workspace_id=$1 AND scope='workspace') n
  WHERE EXISTS(SELECT FROM companies x WHERE x.id=n.c AND x.scope='private') OR EXISTS(SELECT FROM contacts x WHERE x.id=n.k AND x.scope='private')
     OR EXISTS(SELECT FROM deals x WHERE x.id=n.d AND x.scope='private')";

#[tokio::test]
async fn a_team_of_1_0_finds_its_contacts_as_customers() {
    let mut t = Team::new().await;
    seed(&mut t).await;
    let before = t.before().await;
    // The team speaks German, as far as anybody said it.
    t.sql("UPDATE actors SET digest_language='de-DE' WHERE handle='ada'")
        .await;
    for _ in 0..2 {
        zack_core::run_migrations(&t.admin, &migrations())
            .await
            .unwrap();
        assert_eq!(t.before().await, before);
    }
    // These are signed in from before, with 1.1 and with 1.0.
    let input =
        json!({"id":Id::new_v4(),"fields":{"title":"The first of the day"},"mode":"commit"});
    t.ok(t.ada, "issue.create", input).await;
    let since = t.page(t.bob, Seq::ZERO, true).await["high_water"].clone();
    let since: Seq = serde_json::from_value(since).unwrap();

    // Something breaks in the middle: nothing of it stays, and the rest of the sweep goes on.
    let untouched = t.everything().await;
    t.sql("ALTER TABLE deals ADD CONSTRAINT broken CHECK (name<>'Person 100')")
        .await;
    let report = sweep::sweep_workspace(&t.cores[0], t.ws).await.unwrap();
    assert_eq!((report.failed, report.customers), (1, 0));
    assert!(report.dates > 0);
    assert_eq!(
        t.count(
            "SELECT (SELECT count(*) FROM companies WHERE workspace_id=$1)+(SELECT count(*) FROM deals WHERE workspace_id=$1)
               +(SELECT count(*) FROM crm_pipelines WHERE workspace_id=$1)+(SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op LIKE 'sweep.%')"
        )
        .await,
        0
    );
    assert_eq!(t.before().await, before);
    assert_ne!(t.everything().await, untouched, "the dates came");
    t.sql("ALTER TABLE deals DROP CONSTRAINT broken").await;

    // Two servers start at the same time, and somebody asks in that moment.
    let [one, two] = &t.cores;
    let (a, b, asked) = tokio::join!(
        sweep::sweep_workspace(one, t.ws),
        sweep::sweep_workspace(two, t.ws),
        t.ok(t.bob, "crm.setup", json!({})),
    );
    let (a, b) = (a.unwrap(), b.unwrap());
    assert_eq!(a.failed + b.failed, 0);
    assert!([0, 120].contains(&(a.customers + b.customers)));
    let setup = t.ok(t.ada, "crm.setup", json!({})).await;
    assert_eq!(setup["pipelines"].as_array().unwrap().len(), 1);
    assert_eq!(setup["pipelines"][0]["id"], asked["pipelines"][0]["id"]);
    // Whoever came first said the words. Bob never said which language he reads.
    let names: Vec<&str> = setup["pipelines"][0]["stages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| s(&x["name"]))
        .collect();
    assert_eq!(
        names,
        ["Lead", "Im Gespräch", "Angebot", "Gewonnen", "Verloren"]
    );

    // Ids, revisions, stages, notes and history are what they were.
    assert_eq!(t.before().await, before);
    assert_eq!(
        t.count("SELECT count(*) FROM audit_events WHERE workspace_id=$1 AND op='contact.save'")
            .await,
        3
    );
    // Nobody vanished: everybody who was in the list is on exactly one deal, in a stage.
    let lost = "SELECT count(*) FROM contacts k WHERE k.workspace_id=$1 AND k.archived_at IS NULL
        AND (SELECT count(*) FROM deals d WHERE d.workspace_id=$1 AND d.contacts @> ARRAY[k.id] AND d.archived_at IS NULL)<>1";
    assert_eq!(t.count(lost).await, 0);
    let kept = "SELECT count(*) FROM deals d JOIN contacts k ON k.id=ANY(d.contacts) WHERE d.workspace_id=$1 AND k.archived_at IS NOT NULL";
    assert_eq!(t.count(kept).await, 0);
    // Private and shared never meet, and neither do two people.
    assert_eq!(t.count(SHARED).await, 0);
    let mixed = "SELECT count(*) FROM (SELECT c.id,c.scope,c.creator_id,k.scope AS s,k.creator_id AS w FROM contacts k JOIN companies c ON c.id=ANY(k.companies) WHERE k.workspace_id=$1
          UNION ALL SELECT d.id,d.scope,d.creator_id,k.scope,k.creator_id FROM deals d JOIN contacts k ON k.id=ANY(d.contacts) WHERE d.workspace_id=$1) x
        JOIN actors a ON a.id=x.creator_id JOIN actors b ON b.id=x.w
        WHERE x.scope<>x.s OR x.scope='private' AND COALESCE(a.owner_id,a.id)<>COALESCE(b.owner_id,b.id)";
    assert_eq!(t.count(mixed).await, 0);
    let twice = "SELECT count(*) FROM (SELECT domain FROM companies WHERE workspace_id=$1 AND domain IS NOT NULL GROUP BY domain HAVING count(*)>1) x";
    assert_eq!(t.count(twice).await, 0);

    // One firm of three spellings, where its people stood.
    let nord = t.customer("Omar Falk").await;
    assert_eq!(
        t.on(&nord),
        BTreeSet::from(["Lena Brandt", "Mia Wolff", "Omar Falk"])
    );
    let (ada, bob) = (json!(t.ada.actor), json!(t.bob.actor));
    for (field, value) in [
        ("firm", json!("Nordwind Optik GmbH")),
        ("name", json!("Nordwind Optik GmbH")),
        ("domain", json!("nordwind.example")),
        ("stage", json!("Angebot")),
        ("state", json!("open")),
        ("owner_id", bob.clone()),
        ("firm_owner", bob.clone()),
        ("project_id", json!(t.projects["South"])),
        ("stage_since", json!("2026-08-02T10:00:00+00:00")),
        ("closed_at", Value::Null),
        ("created_at", json!("2026-06-01T08:00:00+00:00")),
        ("by_hand", json!(["stage"])),
        ("last_at", json!("2026-10-03T10:00:00+00:00")),
        ("contacted_at", json!("2026-10-02T10:00:00+00:00")),
    ] {
        assert_eq!(nord[field], value, "{field}");
    }
    let rolf = t
        .rows("SELECT companies,company,archived_at IS NOT NULL AS gone FROM contacts WHERE workspace_id=$1 AND name='Rolf Alt'")
        .await;
    assert_eq!(
        rolf[0],
        json!({"companies":nord["companies"],"company":"Nordwind Optik GmbH","gone":true})
    );
    // Each of the private ones is another firm, and says nothing of the shared one.
    let mine = t.customer("Ada Quiet").await;
    let bobs = t.customer("Bob Quiet").await;
    assert_eq!(t.on(&mine), BTreeSet::from(["Ada Quiet"]));
    assert_eq!(t.on(&bobs), BTreeSet::from(["Bob Quiet", "Bot Quiet"]));
    assert_eq!(
        (&mine["stage"], &mine["domain"], &mine["scope"]),
        (&json!("Gewonnen"), &Value::Null, &json!("private"))
    );
    assert_eq!(
        (&bobs["stage"], &bobs["owner_id"]),
        (&json!("Im Gespräch"), &bob)
    );
    // Lost if all are, and won if nothing is open. The day is the one when it happened.
    let south = t.customer("Pia Kern").await;
    assert_eq!(
        (&south["stage"], &south["firm"]),
        (&json!("Verloren"), &json!("Süd Bau KG"))
    );
    assert_eq!(
        t.on(&south),
        BTreeSet::from(["Paul Kern", "Petra Kern", "Pia Kern"])
    );
    let wave = t.customer("Wim Hald").await;
    assert_eq!(
        (&wave["stage"], &wave["closed_at"], &wave["close_on"]),
        (
            &json!("Gewonnen"),
            &json!("2026-09-03T10:00:00+00:00"),
            &json!("2026-09-03")
        )
    );
    // An agent moved it there, so that is no person's word.
    assert_eq!(wave["by_hand"], json!([]));
    for (contact, firm, domain, stage) in [
        ("Tom Taub", json!("Taube"), Value::Null, "Lead"),
        ("Alma Port", json!("Hafen Handel"), Value::Null, "Lead"),
        (
            "Bela Port",
            json!("Hafen Logistik"),
            json!("hafen.example"),
            "Im Gespräch",
        ),
        ("Sina Solo", Value::Null, Value::Null, "Im Gespräch"),
        ("Dirk Dash", Value::Null, Value::Null, "Angebot"),
        ("Nora Next", Value::Null, Value::Null, "Lead"),
        ("Cara Closed", Value::Null, Value::Null, "Gewonnen"),
        ("Ada Alone", Value::Null, Value::Null, "Angebot"),
    ] {
        let deal = t.customer(contact).await;
        assert_eq!(
            (&deal["firm"], &deal["domain"], &deal["stage"]),
            (&firm, &domain, &json!(stage)),
            "{contact}"
        );
        if firm.is_null() {
            assert_eq!(deal["name"], json!(contact));
        }
    }
    let gone = "SELECT count(*) FROM companies WHERE workspace_id=$1 AND name='Gone Ltd'";
    assert_eq!(t.count(gone).await, 0);

    // The next issues are about their customers, and a shared one names nobody who is private.
    let about = |title: &'static str| {
        let sql = format!(
            "SELECT about_contacts,about_companies,about_deals,rev FROM issues WHERE workspace_id=$1 AND title='{title}'"
        );
        let t = &t;
        async move { t.rows(&sql).await.remove(0) }
    };
    let id = |name: &str| json!(t.contacts[name]);
    let solo = t.customer("Sina Solo").await;
    for (title, contacts, companies, deals) in [
        (
            "Call the optician",
            json!([id("Omar Falk")]),
            nord["companies"].clone(),
            json!([nord["id"]]),
        ),
        (
            "Order the samples",
            json!([id("Sina Solo")]),
            json!([]),
            json!([solo["id"]]),
        ),
        (
            "Think about the price",
            json!([id("Mia Wolff"), id("Bob Quiet")]),
            json!([nord["companies"][0], bobs["companies"][0]]),
            json!([nord["id"], bobs["id"]]),
        ),
        ("Long done", json!([]), json!([]), json!([])),
    ] {
        let is = about(title).await;
        let set = |v: &Value| -> BTreeSet<String> {
            v.as_array()
                .unwrap()
                .iter()
                .map(|v| s(v).to_owned())
                .collect()
        };
        assert_eq!(set(&is["about_contacts"]), set(&contacts), "{title}");
        assert_eq!(set(&is["about_companies"]), set(&companies), "{title}");
        assert_eq!(set(&is["about_deals"]), set(&deals), "{title}");
        assert_eq!(is["rev"], 1);
    }

    // The history says that the update did it, each part to those who may read it.
    let about_nord = json!({"subject":format!("deal:{}", s(&nord["id"])),"limit":10});
    let told = t.ok(t.bob, "event.list", about_nord).await;
    assert_eq!(told["items"].as_array().unwrap().len(), 1);
    assert_eq!(
        (&told["items"][0]["op"], &told["items"][0]["undoable"]),
        (&json!("sweep.customers"), &json!(false))
    );
    let rows = t
        .rows(
            "SELECT id,name FROM contacts WHERE workspace_id=$1 AND scope='private'
            AND creator_id=(SELECT id FROM actors WHERE workspace_id=$1 AND handle='ada')
          UNION ALL SELECT id,name FROM companies WHERE workspace_id=$1 AND scope='private'
            AND creator_id=(SELECT id FROM actors WHERE workspace_id=$1 AND handle='ada')
          UNION ALL SELECT id,name FROM deals WHERE workspace_id=$1 AND scope='private'
            AND creator_id=(SELECT id FROM actors WHERE workspace_id=$1 AND handle='ada')",
        )
        .await;
    let hers: Vec<&str> = rows.iter().map(|r| s(&r["id"])).collect();
    assert!(hers.len() > 6);
    let history = json!(t.all(t.bob, "event.list", json!({}), true).await).to_string();
    let frames = t.page(t.bob, since, true).await;
    let old = t.page(t.bob, since, false).await;
    let phone = t.page(t.bob, Seq::ZERO, true).await;
    for (place, text) in [
        ("history", history),
        ("frames", frames.to_string()),
        ("1.0", old.to_string()),
        ("snapshot", phone.to_string()),
    ] {
        for id in &hers {
            assert!(!text.contains(id), "{place} tells of {id}");
        }
    }
    let news = |page: &Value, kind: &str| -> BTreeSet<String> {
        let all = page["frames"].as_array().unwrap().iter();
        let all = all.flat_map(|f| f["changes"].as_array().unwrap());
        all.filter(|c| c["row"]["kind"] == kind)
            .map(|c| s(&c["row"]["id"]).to_owned())
            .collect()
    };
    assert_eq!(frames["mode"], "delta", "{frames}");
    let seen = "SELECT count(*) FROM deals d JOIN actors a ON a.id=d.creator_id WHERE d.workspace_id=$1 AND (d.scope='workspace' OR COALESCE(a.owner_id,a.id)=(SELECT id FROM actors WHERE handle='bob'))";
    assert_eq!(
        news(&frames, "deal").len() as i64,
        t.count(seen).await,
        "a program that is signed in gets every customer"
    );
    assert!(news(&frames, "contact").contains(s(&id("Omar Falk"))));
    assert!(news(&frames, "contact_note").len() > 50);
    assert!(news(&old, "contact").contains(s(&id("Omar Falk"))));

    // It never runs again, however often a server starts or somebody asks.
    let done = t.everything().await;
    for _ in 0..2 {
        zack_core::run_migrations(&t.admin, &migrations())
            .await
            .unwrap();
        let [one, two] = &t.cores;
        let (a, b) = tokio::join!(
            sweep::sweep_workspace(one, t.ws),
            sweep::sweep_workspace(two, t.ws)
        );
        assert_eq!((a.unwrap().customers, b.unwrap().customers), (0, 0));
        t.ok(t.ada, "crm.setup", json!({})).await;
    }
    assert_eq!(t.everything().await, done);

    // A program of 1.0 still has its contacts with their stages.
    let list = t.all(t.bob, "contact.list", json!({}), false).await;
    let omar = list.iter().find(|c| c["contact"]["name"] == "Omar Falk");
    let omar = &omar.unwrap()["contact"];
    assert_eq!(
        (&omar["stage"], &omar["company"], &omar["rev"]),
        (&json!("offer"), &json!("Nordwind Optik GmbH"), &json!("1"))
    );
    // What it wrote before it heard of the update still fits. The customer stays where it is.
    let input = json!({"id":omar["id"],"expected":"1","project":omar["project"],"name":"Omar Falk","company":"nordwind optik",
        "stage":"won"});
    let saved = t.call(t.bob, "contact.save", input, false).await.unwrap();
    assert_eq!(
        (&saved["stage"], &saved["rev"]),
        (&json!("won"), &json!("2"))
    );
    assert_eq!(t.customer("Omar Falk").await["stage"], json!("Angebot"));
    // The stage is Bob's word: an agent moves the customer only if a person told it to.
    let won = setup["pipelines"][0]["stages"][3]["id"].clone();
    let input = json!({"id":nord["id"],"expected":"1","stage":won});
    let done = t.call(t.bob_agent, "deal.save", input.clone(), true).await;
    assert_eq!(done, Err(ErrorCode::InvalidTransition));
    assert_eq!(t.ok(t.bob, "deal.save", input).await["stage"], won, "{ada}");
    t.end().await;
}

/// Somebody saves before the first sweep, a program of 1.0 even. The save lands on what the update
/// made, whoever's language comes first.
#[tokio::test]
async fn the_first_save_brings_the_customers_with_it() {
    let mut t = Team::new().await;
    for n in 0..3 {
        let (name, mail) = (format!("Kim {n}"), format!("kim{n}@lotus.example"));
        t.add(Old {
            name: &name,
            company: Some(["Lotus Ltd", "lotus", "Other"][n]),
            email: Some(&mail),
            stage: ["talking", "lead", "won"][n],
            ..PLAIN
        })
        .await;
    }
    zack_core::run_migrations(&t.admin, &migrations())
        .await
        .unwrap();
    let kim = t.contacts["Kim 1"];
    let save = json!({"id":kim,"expected":"1","phone":"+49 30 1"});
    let saved = t.call(t.ada, "contact.save", save, false).await.unwrap();
    assert_eq!(
        (&saved["phone"], &saved["rev"]),
        (&json!("+49 30 1"), &json!("2"))
    );
    let lotus = t.customer("Kim 1").await;
    assert_eq!(t.on(&lotus), BTreeSet::from(["Kim 0", "Kim 1"]));
    assert_eq!(
        (&lotus["firm"], &lotus["domain"], &lotus["stage"]),
        (
            &json!("Lotus Ltd"),
            &json!("lotus.example"),
            &json!("Talking")
        )
    );
    // Nobody's language was known. The first one who has one gets their words, on the same stages.
    t.sql("UPDATE actors SET digest_language='de' WHERE handle='bob'")
        .await;
    let setup = t.ok(t.bob, "crm.setup", json!({})).await;
    let stages = &setup["pipelines"][0]["stages"];
    assert_eq!(stages[1]["name"], "Im Gespräch");
    assert_eq!(stages[1]["id"], lotus["stage_id"]);
    assert_eq!(
        sweep::sweep_workspace(&t.cores[0], t.ws)
            .await
            .unwrap()
            .customers,
        0
    );
    // A new contact is an ordinary one again.
    let new = json!({"id":Id::new_v4(),"expected":"0","name":"Lou"});
    t.ok(t.ada, "contact.save", new).await;
    let count = "SELECT count(*) FROM deals WHERE workspace_id=$1";
    assert_eq!(t.count(count).await, 2);
    t.end().await;
}
