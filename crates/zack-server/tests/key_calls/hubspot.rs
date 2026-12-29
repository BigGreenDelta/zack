//! Customers come over from HubSpot: the real router, worker, Postgres and TLS, against a small fake that
//! answers in the shape HubSpot documents. Every person, firm and number in it is invented.
use super::super::hub::Tls;
use super::*;
use axum::{Json, extract::State, response::IntoResponse, response::Response};
use std::{collections::VecDeque, time::Instant};
use tokio::sync::watch;

const HUB: &str = "api.hubapi.com";

/// What somebody asked the fake, and when.
struct Asked {
    at: Instant,
    line: String,
    fine: bool,
}
type Record = (String, Value);
/// What is linked, and its id.
type End = (&'static str, String);
#[derive(Default)]
struct Account {
    asked: Vec<Asked>,
    /// Answers that come before the right ones.
    first: VecDeque<(u16, Option<&'static str>, Value)>,
    /// The key does not open addresses with this in them.
    closed: Vec<&'static str>,
    /// Another key than the one that is stored.
    renewed: bool,
    properties: HashMap<&'static str, Vec<Value>>,
    records: HashMap<&'static str, Vec<Record>>,
    /// from, to, and whether it is the main one.
    links: Vec<(End, End, bool)>,
    size: usize,
}
fn property(name: &str, label: &str, kind: &str, field: &str, more: Value) -> Value {
    let mut all = json!({"name": name, "label": label, "type": kind, "fieldType": field, "groupName": "info", "options": [],
        "hubspotDefined": true, "calculated": false, "hidden": false, "archived": false});
    all.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    all
}
impl Account {
    fn new() -> Self {
        let own = json!({"hubspotDefined": false});
        let text = |name: &str| property(name, name, "string", "text", json!({}));
        let mut contacts: Vec<Value> = [
            "firstname",
            "lastname",
            "email",
            "phone",
            "createdate",
            "hubspot_owner_id",
            "company",
        ]
        .map(text)
        .into();
        contacts.extend([
            property("lifecyclestage", "Lifecycle stage", "enumeration", "radio",
                json!({"options": [{"label": "Customer", "value": "customer"}, {"label": "Lead", "value": "lead"}]})),
            property("hs_lead_status", "Lead status", "enumeration", "radio", json!({"options": [{"label": "Open", "value": "OPEN"}]})),
            property("num_notes", "Number of notes", "number", "number", json!({})),
            property("coffee_order", "Coffee order", "enumeration", "select",
                json!({"hubspotDefined": false, "options": [{"label": "Flat white", "value": "flat_white"}, {"label": "Tee", "value": "tee"}]})),
            property("met_on", "Met on", "date", "date", own.clone()),
            property("score", "Our score", "number", "calculation_equation", json!({"hubspotDefined": false, "calculated": true})),
        ]);
        let mut companies: Vec<Value> = ["name", "domain", "city", "createdate"].map(text).into();
        companies.push(property(
            "industry",
            "Industry",
            "enumeration",
            "select",
            json!({"options": [{"label": "Machinery", "value": "MACHINERY"}]}),
        ));
        let deals = [
            "dealname",
            "amount",
            "deal_currency_code",
            "pipeline",
            "dealstage",
            "closedate",
            "createdate",
            "hubspot_owner_id",
        ]
        .map(text)
        .into();

        let mut people = vec![(
            "1".to_owned(),
            json!({"firstname": "Ida", "lastname": "Holm", "email": "ida@nordlicht.example",
            "phone": "+49 40 1", "createdate": "2021-03-04T05:06:07.080Z", "hubspot_owner_id": "71", "coffee_order": "flat_white",
            "met_on": "2021-03-01", "lifecyclestage": "customer", "hs_lead_status": "OPEN", "num_notes": "4", "score": "9"}),
        )];
        for n in 2..=230 {
            people.push((n.to_string(), json!({"firstname": "Person", "lastname": format!("Nr {n}"), "email": format!("p{n}@example.test")})));
        }
        let records = HashMap::from([
            ("contacts", people),
            (
                "companies",
                vec![
                    (
                        "501".into(),
                        json!({"name": "Nordlicht Werke", "domain": "nordlicht.example", "city": "Husum", "industry": "MACHINERY"}),
                    ),
                    (
                        "502".into(),
                        json!({"name": "Lund Bau", "domain": "lund.example", "hs_parent_company_id": "501"}),
                    ),
                ],
            ),
            (
                "deals",
                vec![
                    (
                        "901".into(),
                        json!({"dealname": "Halle 4", "amount": "12500.50", "deal_currency_code": "EUR", "pipeline": "default",
                    "dealstage": "77", "closedate": "2026-11-30T00:00:00Z", "hubspot_owner_id": "71", "createdate": "2026-01-02T03:04:05Z"}),
                    ),
                    (
                        "902".into(),
                        json!({"dealname": "Halle 3", "amount": "900", "deal_currency_code": "EUR", "pipeline": "default",
                    "dealstage": "closedwon", "closedate": "2025-05-06T07:00:00Z", "createdate": "2025-01-02T03:04:05Z"}),
                    ),
                ],
            ),
            (
                "notes",
                vec![(
                    "31".into(),
                    json!({"hs_timestamp": "2024-02-03T04:05:06Z", "hubspot_owner_id": "72", "hs_attachment_ids": "8;9",
                // Somebody wrote down the very key that opens this account.
                "hs_note_body": format!("<div><p>Wants a <b>crane</b> &amp; a gate.</p><p>{KEY}</p></div>")}),
                )],
            ),
            (
                "calls",
                vec![(
                    "31".into(),
                    json!({"hs_timestamp": "2024-03-03T04:05:06Z", "hs_call_title": "Price", "hs_call_body": "<p>Too high</p>",
                "hs_call_direction": "OUTBOUND", "hs_call_duration": "240000", "hs_call_disposition": "f240bbac-87c9-4f6e-bf70-924b57d47db7"}),
                )],
            ),
            (
                "meetings",
                vec![(
                    "41".into(),
                    json!({"hs_timestamp": "2024-04-03T10:00:00Z", "hs_meeting_title": "Visit",
                "hs_meeting_start_time": "2024-04-03T10:00:00Z", "hs_meeting_end_time": "2024-04-03T11:30:00Z", "hs_meeting_outcome": "COMPLETED"}),
                )],
            ),
            (
                "tasks",
                vec![(
                    "61".into(),
                    json!({"hs_timestamp": "2027-01-05T09:00:00Z", "hs_task_subject": "Send the offer", "hs_task_status": "NOT_STARTED",
                "hs_task_priority": "HIGH", "hs_task_type": "EMAIL", "hubspot_owner_id": "71"}),
                )],
            ),
            (
                "emails",
                vec![(
                    "81".into(),
                    json!({"hs_timestamp": "2024-05-03T04:05:06Z", "hs_email_subject": "Offer", "hs_email_text": "Here it is."}),
                )],
            ),
        ]);
        let link = |from: (&'static str, &str), to: (&'static str, &str), main| {
            ((from.0, from.1.into()), (to.0, to.1.into()), main)
        };
        let mut links = vec![
            link(("contacts", "1"), ("companies", "502"), false),
            link(("contacts", "1"), ("companies", "501"), true),
            link(("deals", "901"), ("companies", "501"), true),
            link(("tasks", "61"), ("contacts", "1"), false),
            link(("notes", "31"), ("companies", "501"), false),
        ];
        // More than one page of them for a single record.
        links.extend((1..=45).map(|n| link(("deals", "901"), ("contacts", &n.to_string()), false)));
        links.extend(["notes", "calls", "meetings", "emails"].map(|k| {
            link(
                (
                    k,
                    if k == "meetings" {
                        "41"
                    } else if k == "emails" {
                        "81"
                    } else {
                        "31"
                    },
                ),
                ("contacts", "1"),
                false,
            )
        }));
        Self {
            records,
            links,
            size: 40,
            properties: HashMap::from([
                ("contacts", contacts),
                ("companies", companies),
                ("deals", deals),
            ]),
            ..Self::default()
        }
    }
    fn record(&self, (id, held): &Record, asks: &[String]) -> Value {
        let mut said = json!({"hs_object_id": id, "createdate": null, "lastmodifieddate": "2026-01-01T00:00:00Z"});
        for name in asks {
            said[name] = held[name].clone();
        }
        json!({"id": id, "properties": said, "createdAt": "2026-01-01T00:00:00Z", "updatedAt": "2026-01-01T00:00:00Z", "archived": false})
    }
    fn answer(&self, path: &[&str], query: &HashMap<String, String>, body: &Value) -> Value {
        let limit = |most: usize| {
            query["limit"]
                .parse::<usize>()
                .unwrap()
                .min(most)
                .min(self.size)
        };
        let kind = |name: &str| *self.records.keys().find(|k| **k == name).unwrap();
        match path {
            ["account-info", "2026-09", "details"] => {
                json!({"portalId": 4711, "timeZone": "Europe/Berlin", "companyCurrency": "EUR"})
            }
            ["crm", "owners", "2026-09"] if query["archived"] == "true" => {
                json!({"results": [{"id": "72", "email": "gone@example.test", "firstName": "Gerd", "lastName": "Gone", "archived": true}]})
            }
            ["crm", "owners", "2026-09"] => {
                json!({"results": [{"id": "71", "email": "MARA@example.test", "firstName": "Mara", "lastName": "", "archived": false}]})
            }
            ["crm", "properties", "2026-09", of] => json!({"results": self.properties[of]}),
            ["crm", "pipelines", "2026-09", "deals"] => {
                let stage = |id: &str, label: &str, order, metadata: Value| json!({"id": id, "label": label, "displayOrder": order, "metadata": metadata});
                json!({"results": [{"id": "default", "label": "Sales", "displayOrder": 0, "stages": [
                    stage("closedlost", "Lost it", 3, json!({"isClosed": "true", "probability": "0.0"})),
                    stage("77", "Offer sent", 1, json!({"isClosed": "false", "probability": "0.4"})),
                    stage("closedwon", "Won it", 2, json!({"probability": "1.0"})),
                    stage("70", "First talk", 0, json!({"isClosed": "false", "probability": "0.1"})),
                ]}]})
            }
            ["crm", "objects", "2026-09", of] => {
                let all = &self.records[kind(of)];
                let from = query
                    .get("after")
                    .map_or(0, |a| a.parse::<usize>().unwrap());
                let to = all.len().min(from + limit(100));
                let asks: Vec<String> = query
                    .get("properties")
                    .map_or(vec![], |p| p.split(',').map(str::to_owned).collect());
                let results: Vec<_> = all[from..to]
                    .iter()
                    .map(|r| self.record(r, &asks))
                    .collect();
                match to < all.len() {
                    true => {
                        json!({"results": results, "paging": {"next": {"after": to.to_string(), "link": "https://api.hubapi.com/more"}}})
                    }
                    false => json!({"results": results}),
                }
            }
            ["crm", "objects", "2026-09", of, "batch", "read"] => {
                let asks: Vec<String> = serde_json::from_value(body["properties"].clone()).unwrap();
                let ids = body["inputs"].as_array().unwrap();
                assert!(ids.len() <= 100);
                let all = &self.records[kind(of)];
                let found = ids
                    .iter()
                    .filter_map(|i| all.iter().find(|(id, _)| i["id"] == *id));
                json!({"status": "COMPLETE", "results": found.map(|r| self.record(r, &asks)).collect::<Vec<_>>()})
            }
            ["crm", "associations", "2026-09", from, to, "batch", "read"] => {
                let ids = body["inputs"].as_array().unwrap();
                assert!(ids.len() <= 1000);
                let mut results = vec![];
                for input in ids {
                    let start = input["after"]
                        .as_str()
                        .map_or(0, |a| a.parse::<usize>().unwrap());
                    let mine = self
                        .links
                        .iter()
                        .filter(|(f, t, _)| f.0 == *from && t.0 == *to && input["id"] == f.1);
                    let all: Vec<_> = mine.collect();
                    if all.is_empty() {
                        continue;
                    }
                    let end = all.len().min(start + self.size);
                    let to: Vec<_> = all[start..end].iter().map(|(_, t, main)| {
                        let mut types = vec![json!({"category": "HUBSPOT_DEFINED", "typeId": 449, "label": null})];
                        if *main {
                            types.push(json!({"category": "HUBSPOT_DEFINED", "typeId": 1, "label": "Primary"}));
                        }
                        // Here an id is a number, and everywhere else a text.
                        json!({"toObjectId": t.1.parse::<u64>().unwrap(), "associationTypes": types})
                    }).collect();
                    let mut one = json!({"from": {"id": input["id"]}, "to": to});
                    if end < all.len() {
                        one["paging"] = json!({"next": {"after": end.to_string()}});
                    }
                    results.push(one);
                }
                json!({"status": "COMPLETE", "results": results})
            }
            _ => panic!("nobody documented {path:?}"),
        }
    }
}
async fn hubspot(State(account): State<Arc<Mutex<Account>>>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, 1 << 22).await.unwrap();
    let mut account = account.lock().unwrap();
    let sent = parts
        .headers
        .get(header::AUTHORIZATION)
        .map(|v| v.to_str().unwrap().to_owned());
    let fine = sent == Some(format!("Bearer {KEY}")) && parts.headers[header::HOST] == HUB;
    let line = format!("{} {}", parts.method, parts.uri);
    assert!(line.len() < 8000);
    account.asked.push(Asked {
        at: Instant::now(),
        line,
        fine,
    });
    let refuse = |status: u16, category: &str| {
        let body =
            json!({"status": "error", "category": category, "message": format!("no {sent:?}")});
        (StatusCode::from_u16(status).unwrap(), Json(body)).into_response()
    };
    if let Some((status, wait, body)) = account.first.pop_front() {
        let mut answer = (StatusCode::from_u16(status).unwrap(), Json(body)).into_response();
        if let Some(wait) = wait {
            answer
                .headers_mut()
                .insert(header::RETRY_AFTER, wait.parse().unwrap());
        }
        return answer;
    }
    if !fine || account.renewed {
        return refuse(401, "INVALID_AUTHENTICATION");
    }
    let path = parts.uri.path();
    if account.closed.iter().any(|c| path.contains(c)) {
        return refuse(403, "MISSING_SCOPES");
    }
    let whole = reqwest::Url::parse(&format!("https://{HUB}{}", parts.uri)).unwrap();
    let query = whole.query_pairs().into_owned().collect();
    let body = serde_json::from_slice(&body).unwrap_or_default();
    let path: Vec<&str> = path.trim_matches('/').split('/').collect();
    Json(account.answer(&path, &query, &body)).into_response()
}

/// A team whose key opens the fake, and a server that works on imports.
struct Move {
    shop: Shop,
    account: Arc<Mutex<Account>>,
    outside: Outside,
    stop: watch::Sender<bool>,
    /// The command line does it, and not the person in the window.
    by_agent: bool,
}
impl Move {
    async fn new(account: Account, by_agent: bool) -> Self {
        let account = Arc::new(Mutex::new(account));
        let mut held = None;
        let shop = Shop::with("bearer", HUB, |pki, _| {
            let tcp = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            tcp.set_nonblocking(true).unwrap();
            let at = tcp.local_addr().unwrap();
            let listener = Tls {
                tcp: TcpListener::from_std(tcp).unwrap(),
                tls: pki.acceptor(),
            };
            let router = Router::new().fallback(hubspot).with_state(account.clone());
            tokio::spawn(async move { axum::serve(listener, router).await });
            let outside = Outside {
                root: Some(pki.root.clone()),
                names: [(HUB.to_owned(), vec![at])].into(),
                open: vec![at],
            };
            held = Some(outside.clone());
            outside
        })
        .await;
        let (stop, _) = watch::channel(false);
        let mut this = Self {
            shop,
            account,
            outside: held.unwrap(),
            stop,
            by_agent,
        };
        this.restart();
        this
    }
    /// The server stops where it is, and another one begins.
    fn restart(&mut self) {
        let (stop, stopping) = watch::channel(false);
        let _ = std::mem::replace(&mut self.stop, stop).send(true);
        let mut core = Core::new(self.shop.lab.core.pool.clone(), Some(root()));
        core.public_origin = ORIGIN.into();
        core.dev_mode = true;
        let config = ServerConfig {
            outside: Some(self.outside.clone()),
            stopping: Some(stopping),
            ..ServerConfig::default()
        };
        self.shop.lab = self.shop.lab.restarted(core, config);
    }
    fn fake(&self) -> std::sync::MutexGuard<'_, Account> {
        self.account.lock().unwrap()
    }
    fn who(&self) -> &Device {
        if self.by_agent {
            &self.shop.agent
        } else {
            &self.shop.app
        }
    }
    async fn release(&self) {
        self.shop
            .release_to(self.who(), std::slice::from_ref(&self.shop.key), false)
            .await;
    }
    async fn import(&self, input: Value) -> Value {
        let idem = format!("import-{}", Id::new_v4());
        let reply = self
            .who()
            .op(&self.shop.lab, "crm.import", input, &idem)
            .await
            .is(200);
        assert!(!reply.body.contains("CANARY"), "{}", reply.body);
        reply.json()["data"]["runs"][0].take()
    }
    async fn begin(&self, mails: bool) -> String {
        let run = Id::new_v4().to_string();
        self.import(json!({"start": {"id": run, "source": "hubspot", "key": self.shop.key, "mails": mails}})).await;
        run
    }
    async fn step(&self, run: &str, step: &str) -> Value {
        self.import(json!({"run": {"id": run, "step": step}})).await
    }
    /// How it stands once this is true.
    async fn until(&self, run: &str, what: impl Fn(&Value) -> bool) -> Value {
        let mut now = Value::Null;
        for _ in 0..600 {
            now = self.step(run, "look").await;
            if what(&now) {
                return now;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("it never comes so far: {now}");
    }
    async fn state(&self, run: &str, state: &str) -> Value {
        self.until(run, |r| r["state"] == state).await
    }
    async fn row(&self, sql: &str) -> Value {
        let one = format!("SELECT to_jsonb(x) FROM ({sql}) x");
        let row = sqlx::query_scalar(&one).bind(self.shop.lab.ws);
        row.fetch_one(&self.shop.lab.pool)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
    }
}
fn count<'a>(run: &'a Value, of: &str) -> &'a Value {
    run["counts"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["of"] == of)
        .unwrap()
}

/// What the run says for this reason.
fn said(run: &Value, why: &str) -> Vec<String> {
    let all = run["problems"].as_array().unwrap().iter();
    let all = all.filter(|p| p["why"] == why);
    all.map(|p| p["says"].as_str().unwrap().to_owned())
        .collect()
}

#[tokio::test]
async fn an_account_comes_over_with_everything_that_belongs_together() {
    let m = Move::new(Account::new(), false).await;
    m.release().await;
    let run = m.begin(true).await;
    let look = m.state(&run, "ready").await;
    assert_eq!(look["account"], "4711");
    assert_eq!(count(&look, "contact")["new"], 230);
    assert_eq!(count(&look, "company")["new"], 2);
    assert_eq!(count(&look, "deal")["new"], 2);
    assert_eq!(count(&look, "note")["new"], 4);
    assert_eq!(count(&look, "task")["new"], 1);
    // The one who is here is found by the address, the one who left is only named.
    let people = look["people"].as_array().unwrap();
    assert!(
        people
            .iter()
            .any(|p| p["outside"] == "72" && p["name"] == "Gerd Gone" && p["is"].is_null()),
        "{people:?}"
    );
    let files = look["problems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["why"] == "files")
        .unwrap();
    assert_eq!(files["says"], "2 files stay in HubSpot.");
    let parents = said(&look, "parents");
    assert_eq!(
        parents,
        ["Which company belongs to which stays in HubSpot."]
    );
    // The stage of a customer is its deal, so these two go nowhere unless somebody wants one.
    let columns = look["columns"].as_array().unwrap();
    let goes = |name: &str| {
        let all = columns.iter().filter(|c| c["column"] == name);
        all.map(|c| c["field"].as_str().unwrap())
            .collect::<Vec<_>>()
    };
    assert_eq!(goes("lifecyclestage"), ["-"]);
    assert_eq!(goes("hs_lead_status"), ["-"]);
    assert_eq!(goes("industry"), ["-"]);
    assert_eq!(goes("coffee_order"), ["fields.coffee_order"]);
    assert_eq!(goes("num_notes"), Vec::<&str>::new());
    m.import(json!({"run": {"id": run, "step": "look", "into": [
        {"of": "contact", "column": "lifecyclestage", "field": "fields.phase"}]}}))
        .await;
    let look = m.state(&run, "ready").await;
    // Nothing is here before somebody says so.
    assert_eq!(
        m.shop
            .lab
            .count("SELECT count(*) FROM contacts WHERE workspace_id=$1")
            .await,
        0
    );

    m.step(&run, "write").await;
    let done = m.state(&run, "done").await;
    assert_eq!(done["counts"], look["counts"]);
    let ida = m
        .row("SELECT * FROM contacts WHERE workspace_id=$1 AND name='Ida Holm'")
        .await;
    assert_eq!(ida["fields"]["coffee_order"], "flat_white", "{ida}");
    assert_eq!(ida["fields"]["met_on"], "2021-03-01");
    assert_eq!(ida["fields"]["phase"], "customer");
    assert!(!ida["fields"].to_string().contains("OPEN"), "{ida}");
    assert!(ida["fields"].get("score").is_none() && ida["fields"].get("num_notes").is_none());
    assert!(
        ida["created_at"]
            .as_str()
            .unwrap()
            .starts_with("2021-03-04T05:06:07"),
        "{ida}"
    );
    // The main company is the first one, wherever it stood in the answer.
    let firm = m.row("SELECT c.name,c.fields FROM contacts k JOIN companies c ON c.workspace_id=$1 AND c.id=k.companies[1] WHERE k.workspace_id=$1 AND k.name='Ida Holm'").await;
    assert_eq!(firm, json!({"name": "Nordlicht Werke", "fields": {}}));
    let hall = m.row("SELECT d.*,s->>'name' AS stage_name FROM deals d JOIN crm_pipelines p ON p.workspace_id=$1 AND p.id=d.pipeline_id CROSS JOIN LATERAL jsonb_array_elements(p.stages) s
        WHERE d.workspace_id=$1 AND d.name='Halle 4' AND s->>'id'=d.stage_id::text").await;
    assert_eq!(
        (&hall["stage_name"], &hall["state"]),
        (&json!("Offer sent"), &json!("open")),
        "{hall}"
    );
    assert_eq!(
        hall["contacts"].as_array().unwrap().len(),
        45,
        "all pages of its links"
    );
    let won = m
        .row("SELECT state,closed_at FROM deals WHERE workspace_id=$1 AND name='Halle 3'")
        .await;
    assert_eq!(won["state"], "won", "{won}");
    assert!(
        won["closed_at"].as_str().unwrap().starts_with("2025-05-06"),
        "{won}"
    );
    // A note and a call of the same number are two.
    let note = m
        .row("SELECT text,kind,at FROM contact_notes WHERE workspace_id=$1 AND kind='note'")
        .await;
    let words = note["text"].as_str().unwrap();
    assert!(
        words.contains("Wants a crane & a gate.")
            && !words.contains("CANARY")
            && !words.contains('<'),
        "{words}"
    );
    let call = m
        .row("SELECT * FROM contact_notes WHERE workspace_id=$1 AND kind='call'")
        .await;
    assert!(
        call["at"]
            .as_str()
            .unwrap()
            .starts_with("2024-03-03T04:05:06"),
        "{call}"
    );
    m.row("SELECT * FROM contact_notes WHERE workspace_id=$1 AND kind='meeting'")
        .await;
    m.row("SELECT * FROM contact_notes WHERE workspace_id=$1 AND kind='email'")
        .await;
    m.row(
        "SELECT * FROM issues WHERE workspace_id=$1 AND title='Send the offer' AND status<>'done'",
    )
    .await;

    // Again it brings nothing twice.
    let again = m.begin(true).await;
    let look = m.state(&again, "ready").await;
    for of in ["contact", "company", "deal", "note", "task"] {
        let c = count(&look, of);
        assert_eq!(
            (&c["new"], &c["changed"], &c["left_out"]),
            (&json!(0), &json!(0), &json!(0)),
            "{c}"
        );
    }

    let fake = m.fake();
    assert!(
        fake.asked.iter().all(|a| a.fine),
        "the key and the host of every request"
    );
    assert!(
        !fake
            .asked
            .iter()
            .any(|a| a.line.contains("score") || a.line.contains("CANARY"))
    );
    // Never more than HubSpot takes in a second, whatever goes on besides.
    let most = fake
        .asked
        .iter()
        .map(|a| {
            fake.asked
                .iter()
                .filter(|b| b.at >= a.at && b.at - a.at < Duration::from_secs(1))
                .count()
        })
        .max();
    assert!(most <= Some(10), "{most:?}");
}

#[tokio::test]
async fn it_waits_goes_on_and_says_which_right_is_missing() {
    let mut account = Account::new();
    account.closed = vec![
        "/crm/properties/2026-09/deals",
        "/objects/2026-09/deals",
        "/associations/2026-09/deals",
        "/2026-09/notes/deals",
        "/pipelines/",
    ];
    // Pages of twenty, so that the server stops in the middle of the people.
    account.size = 20;
    account.first = [
        (
            429,
            Some("1"),
            json!({"policyName": "TEN_SECONDLY_ROLLING"}),
        ),
        (502, None, json!("bad gateway")),
    ]
    .into();
    let mut m = Move::new(account, true).await;

    // Nobody released the key yet.
    let run = m.begin(false).await;
    let waits = m.state(&run, "stopped").await;
    assert_eq!(waits["waits_for"]["why"], "key_not_released", "{waits}");
    assert!(m.fake().asked.is_empty());
    m.release().await;

    // HubSpot does not know the key any more.
    m.fake().renewed = true;
    m.step(&run, "write").await;
    let waits = m.state(&run, "stopped").await;
    assert_eq!(waits["waits_for"]["why"], "key_wrong", "{waits}");
    let asked = m.fake().asked.len();
    assert_eq!(
        asked, 3,
        "it waited, tried again, and stopped at the refusal"
    );
    {
        let fake = m.fake();
        assert!(
            fake.asked[1].at - fake.asked[0].at >= Duration::from_secs(1),
            "as long as HubSpot said"
        );
    }
    m.fake().renewed = false;

    m.step(&run, "write").await;
    m.until(&run, |r| {
        r["counts"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["of"] == "contact" && c["all"] == 200)
    })
    .await;
    m.restart();
    let look = m.state(&run, "ready").await;
    assert_eq!(count(&look, "contact")["new"], 230);
    let missing: Vec<_> = look["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["why"] == "no_right")
        .collect();
    assert_eq!(missing.len(), 1, "{missing:?}");
    assert_eq!(
        missing[0]["says"],
        "The key has no right to read this. Add crm.objects.deals.read to it in HubSpot."
    );
    assert!(
        !m.fake()
            .asked
            .iter()
            .any(|a| a.line.contains("/2026-09/emails")),
        "nobody asked for mails"
    );
    // An agent makes no fields, here as little as anywhere else.
    let admin: Vec<_> = look["problems"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|p| p["why"] == "admin_only")
        .collect();
    assert!(
        admin
            .iter()
            .any(|p| p["says"] == "Only an admin can make Coffee order."),
        "{look}"
    );
    // The person sees what their agent does.
    let seen = m
        .shop
        .app
        .op(&m.shop.lab, "crm.import", json!({}), "import-seen-000001")
        .await
        .is(200)
        .json();
    assert_eq!(seen["data"]["runs"][0]["id"], run);

    // The day is over there. That passes by itself.
    m.fake()
        .first
        .push_back((429, None, json!({"policyName": "DAILY"})));
    let late = m.begin(false).await;
    let waits = m.until(&late, |r| !r["waits"].is_null()).await;
    assert_eq!(
        (&waits["waits_for"]["why"], &waits["state"]),
        (&json!("day_over"), &json!("reading")),
        "{waits}"
    );
}

/// The key reads deals and people, and not which of them belong together.
#[tokio::test]
async fn links_that_the_key_does_not_open_are_said_once() {
    let mut account = Account::new();
    account.closed = vec!["/associations/2026-09/deals/contacts"];
    // Several pages of deals, and each of them asks for its links.
    account.size = 1;
    account.records.get_mut("contacts").unwrap().truncate(3);
    let m = Move::new(account, false).await;
    m.release().await;
    let run = m.begin(false).await;
    let look = m.state(&run, "ready").await;
    assert_eq!(count(&look, "deal")["new"], 2);
    assert_eq!(
        said(&look, "no_links"),
        [
            "The key has no right to read what belongs to it. Add crm.objects.contacts.read to it in HubSpot, then import again."
        ]
    );
    m.step(&run, "write").await;
    let done = m.state(&run, "done").await;
    assert_eq!(said(&done, "no_links").len(), 1);
    let hall = m
        .row("SELECT cardinality(contacts) AS people,cardinality(companies) AS firms FROM deals WHERE workspace_id=$1 AND name='Halle 4'")
        .await;
    assert_eq!(hall, json!({"people": 0, "firms": 1}));

    // With the right it is all there.
    m.fake().closed.clear();
    let again = m.begin(false).await;
    let look = m.state(&again, "ready").await;
    assert_eq!(said(&look, "no_links"), Vec::<String>::new());
    m.step(&again, "write").await;
    m.state(&again, "done").await;
    m.row(
        "SELECT * FROM deals WHERE workspace_id=$1 AND name='Halle 4' AND cardinality(contacts)=3",
    )
    .await;
}

#[tokio::test]
async fn an_account_with_very_many_fields_comes_in_whole() {
    let mut account = Account::new();
    let long = |n: usize| format!("field_{n:02}_{}", "x".repeat(90));
    let own = json!({"hubspotDefined": false});
    let more = (0..60).map(|n| {
        property(
            &long(n),
            &format!("Field {n}"),
            "string",
            "text",
            own.clone(),
        )
    });
    account
        .properties
        .get_mut("companies")
        .unwrap()
        .extend(more);
    account.records.get_mut("companies").unwrap()[0].1[long(59)] = "the last one".into();
    let m = Move::new(account, false).await;
    m.release().await;
    let run = m.begin(false).await;
    m.state(&run, "ready").await;
    m.step(&run, "write").await;
    m.state(&run, "done").await;
    let nord = m
        .row("SELECT fields FROM companies WHERE workspace_id=$1 AND name='Nordlicht Werke'")
        .await;
    assert!(
        nord["fields"]
            .as_object()
            .unwrap()
            .values()
            .any(|v| v == "the last one"),
        "{nord}"
    );
    assert!(
        m.fake()
            .asked
            .iter()
            .any(|a| a.line.starts_with("POST") && a.line.contains("companies/batch/read"))
    );
}
