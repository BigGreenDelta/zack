//! What is left when a sign-in ends, and what one can do that may only read.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

async fn signed(lab: &Lab, who: &Device, method: &str, path: &str, body: &str) -> Res {
    let bearer = who.bearer();
    let idem = Id::new_v4().to_string();
    let extra = [
        ("authorization", bearer.as_str()),
        ("idempotency-key", idem.as_str()),
        ("accept", "application/json, text/event-stream"),
    ];
    let (kind, token) = ("application/json", who.text("access_token"));
    lab.proven(&who.key, method, path, kind, body.into(), token, &extra)
        .await
}

/// Every table with a column for a connection, and what of it would still be open. Nothing is open in
/// the ones that only say who did something, and the rest says why. A new table has to be added here.
const TABLES: &[(&str, &str)] = &[
    ("agent_sessions", "listener OR state<>'idle'"),
    ("audit_events", ""),
    // An import goes on over another sign-in of the same one. Without one it stops between two steps, and
    // the person behind it goes on with it, see `a_run_stops_with_the_sign_in_of_an_agent`.
    ("crm_imports", ""),
    // Who chose the project of a repository. It is the choice of the workspace and goes with GitHub.
    ("github_repositories", ""),
    ("hub_calls", ""),
    ("key_batches", ""),
    ("key_calls", ""),
    ("key_leases", "state='active' AND revoked_at IS NULL"),
    ("machines", "removed_at IS NULL OR screen IS NOT NULL"),
    (
        "one_use_secrets",
        "consumed_at IS NULL AND revoked_at IS NULL",
    ),
    ("operation_receipts", ""),
    ("push_devices", "true"),
    // A question stays with its person and is answered to the agent, wherever that is then.
    ("requests", ""),
    // The issue waits for whoever goes on with it, with the last that was said.
    ("runs", ""),
    ("shelves", "closed_at IS NULL"),
    ("token_families", "revoked_at IS NULL"),
    // Which folder a computer had. Without `starts_work` it means nothing.
    ("work_folders", ""),
];

impl Lab {
    /// Whatever can hang on a connection hangs on this one.
    async fn load(&self, who: &Device, person: Id) {
        let connection = who.id("connection_id");
        let beat = json!({"session_id":Id::new_v4(),"state":"working","listener":true});
        let idem = format!("ends-{}", Id::new_v4());
        who.op(self, "session.beat", beat, &idem).await.is(200);
        for sql in [
            "UPDATE connections SET starts_work=true,host='box' WHERE workspace_id=$1 AND id=$2 AND $3::uuid IS NOT NULL",
            "INSERT INTO session_nudges(workspace_id,session_row,actor_id,nudge)
               SELECT $1,id,$3,'stop' FROM agent_sessions WHERE workspace_id=$1 AND connection_id=$2",
            "INSERT INTO shelves(workspace_id,owner_id,name,kind,place,connection_id) VALUES($1,$3,'Papers','computer','/home/ada/Papers',$2)",
            "INSERT INTO passes(workspace_id,object_kind,object_id,to_kind,to_actor,level,given_by,decision)
               SELECT $1,'shelf',id,'person',$3,'look',$3,'test' FROM shelves WHERE workspace_id=$1 AND connection_id=$2",
            "INSERT INTO machines(workspace_id,person_id,connection_id,key,system,root,name,signed_by,signed_ms,signature,reaches,screen)
               VALUES($1,$3,$2,sha256(gen_random_uuid()::text::bytea),'linux',false,'box',sha256('a'),1,sha256('a')||sha256('b'),true,'{}')",
            "INSERT INTO push_devices(workspace_id,connection_id,actor_id,endpoint,public_key,secret,told)
               SELECT $1,$2,actor_id,'https://push.example.test/'||$3,sha256('a')||sha256('b')||'x',substr(sha256('a'),1,16),'{}' FROM connections
               WHERE workspace_id=$1 AND id=$2",
            "INSERT INTO hub_sign_ins(workspace_id,state_digest,slug,actor_id,family_id,epoch,envelope,expires_at)
               SELECT $1,sha256(id::text::bytea),'linear',$3,id,1,ARRAY['a','b','c','d','e']::bytea[],now()+interval '1 hour'
               FROM token_families WHERE workspace_id=$1 AND connection_id=$2",
        ] {
            sqlx::query(sql)
                .bind(self.ws)
                .bind(connection)
                .bind(person)
                .execute(&self.pool)
                .await
                .unwrap_or_else(|error| panic!("{sql}: {error}"));
        }
    }
    /// What is still open of this connection, as `table: rows`.
    async fn open(&self, connection: Id) -> Vec<String> {
        let one = async |sql: &str| -> i64 {
            sqlx::query_scalar(sql)
                .bind(self.ws)
                .bind(connection)
                .fetch_one(&self.pool)
                .await
                .unwrap_or_else(|error| panic!("{sql}: {error}"))
        };
        let columns: Vec<(String, String)> = sqlx::query_as(
            "SELECT c.table_name::text,c.column_name::text FROM information_schema.columns c
             JOIN information_schema.tables t USING(table_schema,table_name)
             WHERE c.table_schema='public' AND t.table_type='BASE TABLE' AND c.column_name LIKE '%connection_id'
             ORDER BY 1,2",
        )
        .fetch_all(&self.pool)
        .await
        .unwrap();
        let found: BTreeSet<&str> = columns.iter().map(|c| &*c.0).collect();
        let known: BTreeMap<_, _> = TABLES.iter().copied().collect();
        assert_eq!(found, known.keys().copied().collect());
        let mut open = vec![];
        for (table, column) in &columns {
            let what = known[&**table];
            // Whoever called for a key is not the one that has it.
            if what.is_empty() || column.starts_with("caller") {
                continue;
            }
            let sql = format!(
                "SELECT count(*) FROM {table} WHERE workspace_id=$1 AND {column}=$2 AND ({what})"
            );
            open.push((table.clone(), one(&sql).await));
        }
        for (name, sql) in [
            (
                "connections",
                "SELECT count(*) FROM connections WHERE workspace_id=$1 AND id=$2 AND (revoked_at IS NULL OR starts_work)",
            ),
            (
                "session_nudges",
                "SELECT count(*) FROM session_nudges n JOIN agent_sessions s ON s.id=n.session_row WHERE n.workspace_id=$1 AND s.connection_id=$2",
            ),
            (
                "passes",
                "SELECT count(*) FROM passes p JOIN shelves s ON s.id=p.object_id WHERE p.workspace_id=$1 AND s.connection_id=$2 AND p.ended_at IS NULL",
            ),
            (
                "hub_sign_ins",
                "SELECT count(*) FROM hub_sign_ins h JOIN token_families f ON f.id=h.family_id WHERE h.workspace_id=$1 AND f.connection_id=$2",
            ),
        ] {
            open.push((name.into(), one(sql).await));
        }
        open.retain(|(_, n)| *n > 0);
        open.into_iter().map(|(t, n)| format!("{t}: {n}")).collect()
    }
}

#[tokio::test]
async fn nothing_of_a_sign_in_is_left_when_it_ends() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    for way in ["itself", "elsewhere", "removed", "beside", "person"] {
        let (id, email) = lab.human(&format!("ada-{way}"), "member").await;
        let ada = lab.sign_in(&email).await;
        let agent = lab.connect(&ada, "Codex", "zack-cli").await;
        let connection = agent.id("connection_id");
        lab.load(&agent, id).await;
        let before = lab.open(connection).await;
        assert!(before.len() >= 9, "{way}: {before:?}");
        // What the button of the computer takes along, and one of the same person on another one.
        let second = lab.connect(&ada, "Claude Code", "zack-cli").await;
        let far = lab.connect(&ada, "Cursor", "zack-cli").await;
        sqlx::query("UPDATE connections SET host=CASE WHEN id=$2 THEN 'box' ELSE 'far' END WHERE workspace_id=$1 AND id IN ($2,$3)")
            .bind(lab.ws)
            .bind(second.id("connection_id"))
            .bind(far.id("connection_id"))
            .execute(&lab.pool)
            .await
            .unwrap();
        let machine: Id = sqlx::query_scalar(
            "SELECT id FROM machines WHERE workspace_id=$1 AND connection_id=$2",
        )
        .bind(lab.ws)
        .bind(connection)
        .fetch_one(&lab.pool)
        .await
        .unwrap();

        let asked = signed(&lab, &agent, "GET", "/api/v1/folders/asked", "");
        let also = signed(&lab, &second, "GET", "/api/v1/folders/asked", "");
        let end = async {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let press = async |path: &str, cookie: &str, fields: &[(&str, &str)]| {
                let page = lab.get(path, cookie).await.is(200);
                let csrf = page.hidden("csrf");
                let all: Vec<_> = fields.iter().copied().chain([("csrf", &*csrf)]).collect();
                lab.submit(path, cookie, &all).await.is(303);
                page.body
            };
            let id = machine.to_string();
            match way {
                "itself" => {
                    signed(&lab, &agent, "POST", "/oauth/revoke", "")
                        .await
                        .is(200);
                }
                "elsewhere" => {
                    let action = format!("end:{connection}");
                    press("/", &ada, &[("action", &action)]).await;
                }
                "removed" => {
                    let action = format!("remove:machine:{id}:");
                    press("/access", &ada, &[("action", &action)]).await;
                }
                "beside" => {
                    let others = format!("others-{id}");
                    let action = format!("remove:machine:{id}:");
                    let fields = [("action", &*action), (&*others, "1")];
                    let page = press("/access", &ada, &fields).await;
                    let line = format!("name=\"{others}\" value=\"1\" checked");
                    assert!(page.contains(&line), "{page}");
                    assert!(page.contains("Sign out there too: Claude Code<"), "{page}");
                }
                _ => {
                    let path = format!("/people/{}", self::person(&lab, &email).await);
                    let page = lab.get(&path, &cookie).await.is(200);
                    let csrf = page.hidden("csrf");
                    let name = format!("ada-{way}");
                    let fields = [("csrf", &*csrf), ("action", "remove"), ("name", &*name)];
                    lab.submit(&path, &cookie, &fields).await.is(303);
                }
            }
            // The other one still waits, so somebody has to tell it that this is over.
            if !["beside", "person"].contains(&way) {
                signed(&lab, &second, "POST", "/oauth/revoke", "")
                    .await
                    .is(200);
            }
            std::time::Instant::now()
        };
        let (first, second_, ended) = tokio::join!(asked, also, end);
        assert!(ended.elapsed() < Duration::from_secs(5), "{way}");
        for reply in [first, second_] {
            assert_eq!(reply.status, 401, "{way}: {}", reply.body);
            assert!(!reply.body.contains("Papers"), "{way}: {}", reply.body);
        }
        assert_eq!(lab.open(connection).await, Vec::<String>::new(), "{way}");
        let there = signed(&lab, &far, "GET", "/api/v1/runner", "").await.status;
        assert_eq!(there, if way == "person" { 401 } else { 200 }, "{way}");
    }
}
async fn person(lab: &Lab, email: &str) -> Id {
    sqlx::query_scalar("SELECT id FROM actors WHERE workspace_id=$1 AND verified_email=$2")
        .bind(lab.ws)
        .bind(email)
        .fetch_one(&lab.pool)
        .await
        .unwrap()
}

/// An agent that waits for a file on a computer hears at once that the computer is gone.
#[tokio::test]
async fn a_job_for_a_computer_that_ended_is_given_to_nobody() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let there = lab.connect(&cookie, "Codex", "zack-cli").await;
    let asks = lab.connect(&cookie, "Claude Code", "zack-cli").await;
    lab.load(&there, owner).await;
    let shelf: Id = sqlx::query_scalar("SELECT id FROM shelves WHERE workspace_id=$1")
        .bind(lab.ws)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    lab.exec("UPDATE passes SET to_kind='everyone',to_actor=NULL WHERE workspace_id=$1")
        .await;
    let poll = async || signed(&lab, &there, "GET", "/api/v1/folders/asked", "").await;
    let read = async {
        tokio::time::sleep(Duration::from_millis(400)).await;
        let input = json!({ "ref": format!("{shelf}/a.txt") }).to_string();
        let began = std::time::Instant::now();
        let reply = signed(&lab, &asks, "POST", "/api/v1/op/file.read", &input).await;
        (reply, began.elapsed())
    };
    let work = async {
        // It takes the job, ends, and asks again.
        let first = poll().await.is(200);
        signed(&lab, &there, "POST", "/oauth/revoke", "")
            .await
            .is(200);
        let late = json!({ "entries": [] }).to_string();
        let job = first.json()["job"]["id"].as_str().unwrap().to_owned();
        let to = format!("/api/v1/folders/answer?job={job}&outcome=done");
        signed(&lab, &there, "POST", &to, &late).await.is(401);
        poll().await.is(401);
    };
    let ((reply, took), ()) = tokio::join!(read, work);
    assert_ne!(reply.status, 200, "{}", reply.body);
    assert!(took < Duration::from_secs(10), "{took:?}");
}

/// Why a route that changes something does not ask for the right to write.
const OPEN: &[(&str, &str)] = &[
    ("POST /api/auth/email", "somebody signs in"),
    ("POST /api/auth/verify", "somebody signs in"),
    ("POST /oauth/device/code", "somebody signs in"),
    ("POST /oauth/token", "somebody signs in"),
    ("POST /oauth/revoke", "it signs itself out"),
    ("DELETE /mcp", "it ends its own session"),
    ("POST /api/v1/help/look", "it only looks"),
    ("POST /api/slack/events", "Slack signs"),
    ("POST /api/slack/actions", "Slack signs"),
    ("POST /api/slack/commands", "Slack signs"),
    ("POST /api/github/webhook", "GitHub signs"),
    ("POST /hooks/mail", "one's own mail server shows its secret"),
    ("POST /hooks/mail/resend", "Resend signs"),
    ("POST {HOOK}/{{workspace}}", "GitHub signs"),
];
/// Every route outside the pages that takes something in, as it stands in the source.
fn routes() -> BTreeSet<String> {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut folders = vec![src];
    let mut found = BTreeSet::new();
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap().to_owned();
            // The pages take the cookie of a person and nothing else.
            if name.starts_with("html") {
                continue;
            }
            if path.is_dir() {
                folders.push(path);
                continue;
            }
            if !name.ends_with(".rs") {
                continue;
            }
            let code = std::fs::read_to_string(&path).unwrap();
            for part in code.split(".route(").skip(1) {
                let mut depth = 1;
                let end = part.find(|c| {
                    depth += match c {
                        '(' => 1,
                        ')' => -1,
                        _ => 0,
                    };
                    depth == 0
                });
                let route = &part[..end.unwrap()];
                if route.contains("html::") || route.contains("slack::save") {
                    continue;
                }
                for method in ["post", "put", "delete", "patch", "any"] {
                    let takes = [format!("::{method}("), format!(".{method}(")];
                    if takes.iter().any(|takes| route.contains(takes)) {
                        let path = route.split('"').nth(1).unwrap();
                        found.insert(format!("{} {path}", method.to_uppercase()));
                    }
                }
            }
        }
    }
    found
}
#[tokio::test]
async fn a_sign_in_that_may_only_read_changes_nothing_on_any_route() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let id = Id::new_v4();
    let page = json!({"id":id,"expected":"0","slug":"a-page","title":"A","markdown":"a","purpose":"knowledge","scope":"private","archived":false});
    let call = json!({"ref":"ops/KEY","method":"GET","url":"https://example.com/"});
    let tool = json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":"zack_write",
        "arguments":{"op":"page.save","input":page,"idempotency_key":"only-reads-0000001"}}});
    // The body gets as far as the question who asks.
    let asked = |route: &str| -> (String, String) {
        let (path, body) = match route {
            "PUT /attachments/{file}" => (
                format!("/attachments/{id}?subject=issue&id={id}&name=a.pdf"),
                "%PDF".into(),
            ),
            "DELETE /attachments/{file}" => (format!("/attachments/{id}"), String::new()),
            "PUT /originals/{page}" => (format!("/originals/{id}?name=a.pdf"), "%PDF".into()),
            "POST /api/v1/op/{name}" => ("/api/v1/op/page.save".into(), page.to_string()),
            "POST /api/v1/sessions/{id}/nudge" => (
                format!("/api/v1/sessions/{id}/nudge"),
                r#"{"nudge":"stop"}"#.into(),
            ),
            "POST /api/v1/key/call" => ("/api/v1/key/call".into(), call.to_string()),
            "POST /api/v1/folders/answer" => (
                format!("/api/v1/folders/answer?job={id}&outcome=done"),
                "{}".into(),
            ),
            "POST /mcp" => ("/mcp".into(), tool.to_string()),
            other => (other.split_once(' ').unwrap().1.into(), "{}".into()),
        };
        (path, body)
    };
    let open: BTreeSet<_> = OPEN.iter().map(|(route, _)| route.to_string()).collect();
    let all = routes();
    assert!(all.is_superset(&open), "{:?}", open.difference(&all));
    let changing: Vec<_> = all.difference(&open).collect();
    assert!(changing.len() >= 25, "{changing:?}");
    let send = async |who: &Device, route: &str| {
        let (path, body) = asked(route);
        let method = route.split_once(' ').unwrap().0;
        signed(&lab, who, method, &path, &body).await
    };
    let refused = |reply: &Res| match reply.status {
        // MCP says it in its answer.
        StatusCode::OK => {
            reply.json()["result"]["isError"] == true && reply.body.contains("forbidden")
        }
        status => status == StatusCode::FORBIDDEN,
    };
    let state = async || {
        let sql = "SELECT sync_seq+(SELECT count(*) FROM files WHERE workspace_id=$1)
             +(SELECT count(*) FROM operation_receipts WHERE workspace_id=$1) FROM workspaces WHERE id=$1";
        lab.count(sql).await
    };
    lab.exec("UPDATE connections SET scopes='{read}' WHERE workspace_id=$1 AND client_id IN ('zack-app','zack-cli')")
        .await;
    let before = state().await;
    let mut wrong = vec![];
    for route in &changing {
        for who in [&app, &agent] {
            let reply = send(who, route).await;
            if !refused(&reply) {
                wrong.push(format!("{route}: {} {}", reply.status, reply.body));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(state().await, before);
    // It was the right to write that was missing, and nothing about the form of the question.
    lab.exec("UPDATE connections SET scopes='{read,write,keys}' WHERE workspace_id=$1 AND client_id IN ('zack-app','zack-cli')")
        .await;
    for route in &changing {
        let (app, agent) = (send(&app, route).await, send(&agent, route).await);
        if refused(&app) && refused(&agent) {
            wrong.push(format!("{route}: {}", agent.body));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
