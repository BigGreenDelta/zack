//! Only GitHub is made up. The real pages, session cookies, grants, runtime role and sweep run here.
use super::*;
use axum::{
    Json,
    extract::State,
    response::{IntoResponse, Response},
};
use std::{collections::HashMap, sync::Mutex};

const SETTINGS: &str = "/login/github";
const CALLBACK: &str = "/login/github/callback";
const TOKEN: &str = "synthetic-membership-canary";
const NEXT: &str = "synthetic-refresh-canary";
const BUTTON: &str = "Sign in with GitHub";

struct GitHub {
    member: u16,
    pending: bool,
    renamed: bool,
    lost_scope: bool,
    user: i64,
    login: &'static str,
    email: &'static str,
    verified: bool,
    challenge: String,
    renewed: bool,
    refresh_error: Option<&'static str>,
}
type Fake = Arc<Mutex<GitHub>>;

async fn github(State(fake): State<Fake>, request: Request<Body>) -> Response {
    let (parts, body) = request.into_parts();
    let body = to_bytes(body, 4096).await.unwrap();
    let mut g = fake.lock().unwrap();
    let org = json!({"login":"the-team","id":41});
    let path = parts.uri.path();
    if path.starts_with("/user") {
        let access = if g.renewed { "replacement" } else { TOKEN };
        assert_eq!(parts.headers["authorization"], format!("Bearer {access}"));
    }
    let result = match path {
        "/orgs/the-team" if g.renamed => json!({"login":"the-team","id":99}),
        "/orgs/the-team" => org,
        "/orgs/other" => json!({"login":"other","id":42}),
        "/login/oauth/access_token" => {
            let data = String::from_utf8(body.to_vec()).unwrap();
            assert!(data.contains("client_secret=synthetic-client"));
            if data.contains("grant_type=refresh_token") {
                assert!(data.contains(NEXT));
                if let Some(error) = g.refresh_error {
                    return Json(json!({"error": error})).into_response();
                }
                g.renewed = true;
                json!({"access_token":"replacement","refresh_token":"again","expires_in":28800})
            } else {
                let verifier = data
                    .split("code_verifier=")
                    .nth(1)
                    .unwrap()
                    .split('&')
                    .next()
                    .unwrap();
                assert_eq!(g.challenge, keys::b64(&keys::sha256(verifier.as_bytes())));
                g.renewed = false;
                json!({"access_token":TOKEN,"refresh_token":NEXT,"expires_in":90})
            }
        }
        "/user" => json!({"id":g.user,"login":g.login}),
        "/user/emails" => json!([{"email":g.email,"primary":true,"verified":g.verified}]),
        "/user/memberships/orgs" => {
            if !g.renamed {
                json!([])
            } else if parts.uri.query() == Some("state=active&per_page=100&page=1") {
                json!(vec![
                    json!({"state":"active","organization":{"login":"other","id":42}});
                    100
                ])
            } else {
                assert_eq!(parts.uri.query(), Some("state=active&per_page=100&page=2"));
                json!([{"state":"active","organization":{"login":"new-team","id":41}}])
            }
        }
        "/user/memberships/orgs/new-team" => {
            assert!(g.renamed);
            json!({"state":"active","organization":{"login":"new-team","id":41}})
        }
        "/user/memberships/orgs/the-team" => {
            if g.lost_scope {
                return (
                    StatusCode::FORBIDDEN,
                    [("x-oauth-scopes", "user:email")],
                    Json(json!({"message":"Resource not accessible by integration"})),
                )
                    .into_response();
            }
            if g.member != 200 {
                return (StatusCode::from_u16(g.member).unwrap(), TOKEN).into_response();
            }
            json!({"state":if g.pending{"pending"}else{"active"},"role":"admin","organization":org})
        }
        _ => panic!("unexpected GitHub request"),
    };
    Json(result).into_response()
}

async fn setup() -> (Lab, Fake, String) {
    let fake = Arc::new(Mutex::new(GitHub {
        member: 200,
        pending: false,
        renamed: false,
        lost_scope: false,
        user: 510,
        login: "leaf",
        email: "leaf@example.test",
        verified: true,
        challenge: String::new(),
        renewed: false,
        refresh_error: None,
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let api = Router::new().fallback(github).with_state(fake.clone());
    tokio::spawn(async move { axum::serve(listener, api).await.unwrap() });
    let lab = Lab::with(
        ServerConfig {
            github_url: Some(base.clone()),
            github_api_url: Some(base),
            github_client_id: Some("client".into()),
            github_client_secret: Some("synthetic-client".into()),
            ..Default::default()
        },
        false,
    )
    .await;
    let owner = lab.owner().await;
    assert!(!lab.get("/", "").await.is(200).body.contains(BUTTON));
    lab.act(SETTINGS, &owner, &[("action", "set"), ("name", "the-team")])
        .await
        .is(303);
    (lab, fake, owner)
}

async fn begin(lab: &Lab, fake: &Fake, path: &str, session: &str) -> (String, String) {
    let page = lab.get(path, session).await.is(200);
    let (cookie, action) = if session.is_empty() {
        assert!(page.body.contains(BUTTON));
        (page.cookie("zack_pre"), "github")
    } else {
        (session.to_owned(), "connect")
    };
    let response = lab
        .submit(
            path,
            &cookie,
            &[
                ("csrf", &page.hidden("csrf")),
                ("action", action),
                ("next", "//elsewhere.test"),
            ],
        )
        .await
        .is(200);
    let url = response
        .body
        .split("0;url=")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .replace("&amp;", "&");
    let url = reqwest::Url::parse(&url).unwrap();
    let query: HashMap<_, _> = url.query_pairs().collect();
    assert_eq!(query["scope"], "read:org user:email");
    assert_eq!(query["redirect_uri"], format!("{ORIGIN}{CALLBACK}"));
    assert_eq!(query["code_challenge_method"], "S256");
    fake.lock().unwrap().challenge = query["code_challenge"].to_string();
    (
        cookie,
        format!(
            "{CALLBACK}?state={}&code=ok&next=//elsewhere.test",
            query["state"]
        ),
    )
}

async fn login(lab: &Lab, fake: &Fake) -> Res {
    let (browser, callback) = begin(lab, fake, "/", "").await;
    let response = lab.get(&callback, &browser).await;
    assert!(!response.body.contains(TOKEN));
    if response.status == 303 {
        assert_eq!(response.header("location"), "/")
    }
    response
}

#[tokio::test]
async fn only_an_active_private_member_in_the_original_browser_gets_in() {
    let (lab, fake, owner) = setup().await;
    for (status, want) in [(404, 403), (503, 503), (429, 503)] {
        fake.lock().unwrap().member = status;
        login(&lab, &fake).await.is(want);
    }
    fake.lock().unwrap().member = 200;
    fake.lock().unwrap().pending = true;
    login(&lab, &fake).await.is(403);
    assert_eq!(lab.count(JOINED).await, 1);
    fake.lock().unwrap().pending = false;
    let (browser, callback) = begin(&lab, &fake, "/", "").await;
    let stranger = lab.get("/", "").await.cookie("zack_pre");
    lab.get(&callback, &stranger).await.is(410);
    let session = lab
        .get(&callback, &browser)
        .await
        .is(303)
        .cookie("zack_session");
    lab.get(&callback, &browser).await.is(410);
    lab.get("/api/v1/ops", &session).await.is(200);
    assert_eq!(
        lab.count("SELECT count(*) FROM actors WHERE name='leaf' AND role='member'")
            .await,
        1
    );
    fake.lock().unwrap().login = "twig";
    login(&lab, &fake).await.is(303);
    lab.get(SETTINGS, &owner).await.is(200).says("@twig");
    assert_eq!(lab.count(JOINED).await, 2);
    for table in ["github_sign_ins", "audit_events", "auth_challenges"] {
        assert_eq!(
            lab.count(&format!(
                "SELECT count(*) FROM {table} t WHERE t::text LIKE '%canary%'"
            ))
            .await,
            0
        );
    }
    lab.remove(lab.person("leaf").await, &owner).await;
    fake.lock().unwrap().email = "other@example.test";
    login(&lab, &fake).await.is(403);
    assert_eq!(
        lab.count("SELECT count(*) FROM github_sign_ins WHERE envelope IS NOT NULL")
            .await,
        0
    );
    lab.done().await;
}

#[tokio::test]
async fn addresses_never_upgrade_a_member_or_give_away_an_owner() {
    let (lab, fake, owner) = setup().await;
    let (id, member) = lab.colleague(&owner, "Noor", "member").await;
    let (_, admin) = lab.colleague(&owner, "Tim", "admin").await;
    for cookie in [&admin, &member] {
        lab.act(SETTINGS, cookie, &[("action", "set"), ("name", "")])
            .await
            .is(403);
        assert!(!lab.get(SETTINGS, cookie).await.body.contains("the-team"));
    }
    for email in ["mara@example.test", "tim@example.test"] {
        fake.lock().unwrap().email = email;
        login(&lab, &fake).await.is(409);
    }
    fake.lock().unwrap().email = "NOOR@example.test";
    fake.lock().unwrap().verified = false;
    login(&lab, &fake).await.is(303);
    assert_eq!(
        lab.count("SELECT count(*) FROM actors WHERE name='leaf' AND verified_email IS NULL")
            .await,
        1
    );
    fake.lock().unwrap().verified = true;
    fake.lock().unwrap().user = 511;
    login(&lab, &fake).await.is(303);
    assert_eq!(
        lab.count(&format!(
            "SELECT count(*) FROM github_sign_ins WHERE actor_id='{id}' AND github_id=511"
        ))
        .await,
        1
    );
    lab.get(SETTINGS, &member)
        .await
        .is(200)
        .says("This server sends no codes");
    lab.act(SETTINGS, &member, &[("action", "disconnect")])
        .await
        .is(303);
    login(&lab, &fake).await.is(409);
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &member).await;
    lab.get(&path, &owner).await.is(410);
    lab.get(&path, &cookie).await.is(303);
    lab.act(SETTINGS, &owner, &[("action", "set"), ("name", "")])
        .await
        .is(303);
    assert!(!lab.get("/", "").await.body.contains(BUTTON));
    lab.done().await;
}

#[tokio::test]
async fn joining_through_github_requires_membership_even_with_a_verified_email() {
    let (lab, fake, _) = setup().await;
    login(&lab, &fake).await.is(303);
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    let agent = lab.agent(&session).await;
    let page = lab
        .get(SETTINGS, &session)
        .await
        .is(200)
        .says("You joined through GitHub");
    assert!(!page.body.contains("value=\"disconnect\""));
    lab.act(SETTINGS, &session, &[("action", "disconnect")])
        .await
        .is(403);
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.op(&agent, "issue.list", json!({})).await.is(401);
    let reply = server_link(&lab, "leaf@example.test").await;
    assert!(!reply.headers.contains_key(header::SET_COOKIE));
    lab.done().await;
}

#[tokio::test]
async fn a_refused_refresh_gets_one_day_from_the_last_successful_check() {
    let (lab, fake, _) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    fake.lock().unwrap().refresh_error = Some("bad_refresh_token");
    lab.exec("UPDATE github_sign_ins SET last_success_at=now()-interval '23 hours'")
        .await;
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(200);
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM github_sign_ins WHERE status='unavailable'
        AND last_success_at <= now()-interval '23 hours' AND envelope IS NOT NULL"
        )
        .await,
        1
    );
    lab.exec("UPDATE github_sign_ins SET last_success_at=now()-interval '24 hours'")
        .await;
    fake.lock().unwrap().refresh_error = Some("invalid_grant");
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(401);
    assert_eq!(
        lab.count(
            "SELECT count(*) FROM github_sign_ins WHERE status='refused' AND envelope IS NULL"
        )
        .await,
        1
    );
    lab.done().await;
}

#[tokio::test]
async fn lost_membership_permission_expires_but_an_outage_does_not() {
    let (lab, fake, _) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    fake.lock().unwrap().lost_scope = true;
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(200);
    assert_eq!(
        lab.count("SELECT count(*) FROM github_sign_ins WHERE status='unavailable'")
            .await,
        1
    );
    lab.exec("UPDATE github_sign_ins SET last_success_at=now()-interval '25 hours'")
        .await;
    fake.lock().unwrap().lost_scope = false;
    for status in [503, 429] {
        fake.lock().unwrap().member = status;
        zack_server::sweep::once(&lab.app).await;
        lab.get("/api/v1/ops", &session).await.is(200);
    }
    fake.lock().unwrap().member = 403;
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.done().await;
}

#[tokio::test]
async fn outages_keep_sessions_and_refusals_end_exactly_one_person_and_their_agents() {
    let (lab, fake, owner) = setup().await;
    let (_, invited) = lab.colleague(&owner, "Noor", "member").await;
    for refusal in [404, 401] {
        fake.lock().unwrap().member = 200;
        let session = login(&lab, &fake).await.is(303).cookie("zack_session");
        let agent = lab.agent(&session).await;
        assert!(fake.lock().unwrap().renewed);
        fake.lock().unwrap().member = 503;
        zack_server::sweep::once(&lab.app).await;
        lab.get("/api/v1/ops", &session).await.is(200);
        lab.op(&agent, "issue.list", json!({})).await.is(200);
        assert_eq!(
            lab.count("SELECT count(*) FROM github_sign_ins WHERE status='unavailable'")
                .await,
            1
        );
        fake.lock().unwrap().member = refusal;
        zack_server::sweep::once(&lab.app).await;
        lab.get("/api/v1/ops", &session).await.is(401);
        lab.op(&agent, "issue.list", json!({})).await.is(401);
        lab.get("/api/v1/ops", &invited).await.is(200);
        assert_eq!(
            lab.count("SELECT count(*) FROM actors WHERE name='leaf' AND enabled")
                .await,
            1
        );
    }
    assert_eq!(
        lab.count("SELECT count(*) FROM audit_events WHERE op='github.refused'")
            .await,
        2
    );
    lab.done().await;
}

#[tokio::test]
async fn github_returns_to_device_consent_on_the_computer_or_a_phone() {
    let (lab, fake, _) = setup().await;
    for (client, phone) in [("zack-app", false), ("zack-cli", true)] {
        let bytes = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new()).unwrap();
        let key = Ed25519KeyPair::from_pkcs8(bytes.as_ref()).unwrap();
        let state = "s".repeat(43);
        let challenge = keys::b64(&keys::sha256(VERIFIER.as_bytes()));
        let public = keys::b64(key.public_key().as_ref());
        let request = Request::post("/oauth/device/code").header(header::CONTENT_TYPE, FORM);
        let fields = [
            ("client_id", client),
            ("label", "laptop"),
            ("proof_public_key", &public),
            ("code_challenge", &challenge),
            ("redirect_uri", "http://127.0.0.1:41000/zack"),
            ("state", &state),
        ];
        let asked = lab
            .send(request.body(Body::from(form(&fields))).unwrap())
            .await
            .is(200)
            .json();
        let path = card_of(&asked);
        let (cookie, callback) = begin(&lab, &fake, &path, "").await;
        let mut request = Request::get(&callback).header(header::COOKIE, &cookie);
        if phone {
            request = request.header(
                header::USER_AGENT,
                "Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) Mobile",
            )
        }
        let back = lab.send(request.body(Body::empty()).unwrap()).await.is(303);
        assert_eq!(back.header("location"), path);
        let session = back.cookie("zack_session");
        assert_eq!(
            lab.count(
                "SELECT count(*) FROM auth_challenges WHERE kind='device' AND state='pending'"
            )
            .await,
            1
        );
        let mut fields = vec![
            ("grant_type", DEVICE),
            ("client_id", client),
            ("device_code", asked["device_code"].as_str().unwrap()),
            ("code_verifier", VERIFIER),
        ];
        let reply;
        if phone {
            let typed = asked["user_code"].as_str().unwrap();
            lab.act(&path, &session, &[("action", "approve"), ("code", typed)])
                .await
                .is(303);
        } else {
            reply = lab
                .act(&path, &session, &[("action", "approve")])
                .await
                .is(200);
            let code = reply
                .body
                .split("?code=")
                .nth(1)
                .unwrap()
                .split('&')
                .next()
                .unwrap();
            fields.push(("code", code));
        }
        let tokens = lab
            .proven(&key, "/oauth/token", FORM, form(&fields), "", "")
            .await
            .is(200)
            .json();
        assert!(tokens["access_token"].is_string());
    }
    assert_eq!(lab.count("SELECT count(*) FROM connections WHERE client_id IN ('zack-app','zack-cli') AND revoked_at IS NULL").await,2);
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    assert_eq!(lab.count("SELECT count(*) FROM connections WHERE client_id IN ('zack-app','zack-cli') AND revoked_at IS NULL").await,0);
    lab.done().await;
}

#[tokio::test]
async fn an_old_page_cannot_admit_somebody_after_a_change_or_removal() {
    let (lab, fake, owner) = setup().await;
    let (browser, callback) = begin(&lab, &fake, "/", "").await;
    lab.exec("UPDATE auth_challenges SET expires_at=now() WHERE kind='oauth_state'")
        .await;
    lab.get(&callback, &browser).await.is(410);
    let (browser, callback) = begin(&lab, &fake, "/", "").await;
    lab.act(SETTINGS, &owner, &[("action", "set"), ("name", "")])
        .await
        .is(303);
    lab.act(SETTINGS, &owner, &[("action", "set"), ("name", "the-team")])
        .await
        .is(303);
    lab.get(&callback, &browser).await.is(410);
    let (id, _) = lab.colleague(&owner, "Leaf", "member").await;
    lab.remove(id, &owner).await;
    login(&lab, &fake).await.is(403);
    assert_eq!(lab.count(JOINED).await, 1);
    lab.done().await;
}

#[tokio::test]
async fn the_button_and_check_are_in_the_browsers_language() {
    let (lab, fake, owner) = setup().await;
    let german = async |path: &str, cookie: &str| {
        let request = Request::get(path)
            .header(header::COOKIE, cookie)
            .header(header::ACCEPT_LANGUAGE, "de");
        lab.send(request.body(Body::empty()).unwrap()).await
    };
    german("/", "").await.is(200).says("Mit GitHub anmelden");
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    german(SETTINGS, &session)
        .await
        .is(200)
        .says("Du bist über GitHub beigetreten");
    german(SETTINGS, &owner)
        .await
        .is(200)
        .says("Aktives Mitglied")
        .says("GitHub-Organisation");
    lab.done().await;
}

#[tokio::test]
async fn reapplying_the_migration_keeps_the_same_person_and_membership_check() {
    let (lab, fake, _) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    let mut tx = lab.pool.begin().await.unwrap();
    sqlx::raw_sql(include_str!(
        "../../../../migrations/9015_github_sign_in.sql"
    ))
    .execute(&mut *tx)
    .await
    .unwrap();
    tx.commit().await.unwrap();
    assert_eq!(
        lab.count("SELECT count(*) FROM github_sign_ins WHERE created_actor")
            .await,
        1
    );
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.done().await;
}

#[tokio::test]
async fn only_the_owner_can_clear_another_persons_link_or_release_a_removed_id() {
    let (lab, fake, owner) = setup().await;
    let (_, admin) = lab.colleague(&owner, "Tim", "admin").await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    let person = lab.person("leaf").await;
    let link = lab
        .get(SETTINGS, &owner)
        .await
        .is(200)
        .says("Membership checks stop")
        .hidden("connection");
    let disconnect = [("action", "disconnect"), ("connection", link.as_str())];
    lab.act(SETTINGS, &admin, &disconnect).await.is(403);
    lab.act(SETTINGS, &session, &disconnect).await.is(403);
    lab.act(SETTINGS, &owner, &disconnect).await.is(303);
    lab.get("/api/v1/ops", &session).await.is(200);
    lab.get(SETTINGS, &owner)
        .await
        .is(200)
        .says("Disconnected.");
    login(&lab, &fake).await.is(409);
    fake.lock().unwrap().user = 511;
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &session).await;
    lab.get(&path, &cookie).await.is(303);
    lab.act(SETTINGS, &owner, &disconnect).await.is(403);
    lab.act(SETTINGS, &session, &[("action", "disconnect")])
        .await
        .is(403);
    lab.remove(person, &owner).await;
    let (new, invited) = lab.colleague(&owner, "Leaf", "member").await;
    assert_ne!(new, person);
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &invited).await;
    lab.get(&path, &cookie).await.is(403);
    let removed = lab
        .get(SETTINGS, &owner)
        .await
        .is(200)
        .says("Removed from the team")
        .hidden("connection");
    let release = [("action", "release"), ("connection", removed.as_str())];
    lab.act(SETTINGS, &admin, &release).await.is(403);
    lab.act(SETTINGS, &owner, &release).await.is(303);
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &invited).await;
    lab.get(&path, &cookie).await.is(303);
    assert_eq!(
        lab.count(&format!(
            "SELECT count(*) FROM github_sign_ins WHERE github_id=511 AND actor_id='{new}'"
        ))
        .await,
        1
    );
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.done().await;
}

#[tokio::test]
async fn the_same_github_id_can_return_without_email_after_the_organization_is_enabled_again() {
    let (lab, fake, owner) = setup().await;
    fake.lock().unwrap().verified = false;
    login(&lab, &fake).await.is(303);
    let actor = lab.person("leaf").await;
    for name in ["", "the-team"] {
        lab.act(SETTINGS, &owner, &[("action", "set"), ("name", name)])
            .await
            .is(303);
    }
    fake.lock().unwrap().member = 404;
    login(&lab, &fake).await.is(403);
    fake.lock().unwrap().member = 200;
    login(&lab, &fake).await.is(303);
    assert_eq!(
        lab.count(&format!(
            "SELECT count(*) FROM github_sign_ins WHERE actor_id='{actor}' AND status='active'"
        ))
        .await,
        1
    );
    lab.done().await;
}

async fn valid_code(lab: &Lab) -> Res {
    let id = Id::new_v4();
    let ring = keys::KeyRing::new(lab.app.core.root.as_ref());
    let tag = ring.mac("otp", &[id.as_bytes(), b"123456"]);
    sqlx::query(
        "INSERT INTO auth_challenges(workspace_id,id,actor_id,kind,purpose,lookup_digest,verifier_digest,expires_at)
        SELECT g.workspace_id,$1,g.actor_id,'otp','login:'||a.verified_email,$2,$3,now()+interval '10 minutes'
        FROM github_sign_ins g JOIN actors a ON a.workspace_id=g.workspace_id AND a.id=g.actor_id",
    )
    .bind(id)
    .bind(keys::sha256(id.as_bytes()).as_slice())
    .bind(tag.as_slice())
    .execute(&lab.pool)
    .await
    .unwrap();
    let page = lab.get("/", "").await.is(200);
    lab.submit(
        "/",
        &page.cookie("zack_pre"),
        &[
            ("csrf", &page.hidden("csrf")),
            ("action", "verify"),
            ("challenge", &id.to_string()),
            ("otp", "123456"),
        ],
    )
    .await
}

#[tokio::test]
async fn changing_or_clearing_the_organization_keeps_refused_github_members_out() {
    let (lab, fake, owner) = setup().await;
    login(&lab, &fake).await.is(303);
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    for name in ["other", ""] {
        lab.act(SETTINGS, &owner, &[("action", "set"), ("name", name)])
            .await
            .is(303);
        let reply = valid_code(&lab)
            .await
            .is(403)
            .says("Membership or permission ended");
        assert!(!reply.header("set-cookie").contains("zack_session"));
        assert_eq!(reply.body.contains(BUTTON), !name.is_empty());
    }
    let link = lab
        .get(SETTINGS, &owner)
        .await
        .is(200)
        .says("Membership or permission ended")
        .says("can use a code or sign-in link again")
        .hidden("connection");
    lab.act(
        SETTINGS,
        &owner,
        &[("action", "disconnect"), ("connection", &link)],
    )
    .await
    .is(303);
    valid_code(&lab).await.is(303).cookie("zack_session");
    lab.done().await;
}

#[tokio::test]
async fn a_member_can_reconnect_after_a_rejected_renewal() {
    let (lab, fake, _) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    fake.lock().unwrap().refresh_error = Some("bad_refresh_token");
    zack_server::sweep::once(&lab.app).await;
    lab.get(SETTINGS, &session)
        .await
        .is(200)
        .says("within 24 hours")
        .says(r#"value="connect""#);
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &session).await;
    lab.get(&path, &cookie).await.is(303);
    let page = lab.get(SETTINGS, &session).await.is(200);
    assert!(!page.body.contains(r#"value="connect""#));
    assert_eq!(
        lab.count("SELECT count(*) FROM github_sign_ins WHERE created_actor AND status='active'")
            .await,
        1
    );
    lab.done().await;
}

#[tokio::test]
async fn an_expired_invitation_and_a_refused_membership_explain_the_next_step() {
    let (lab, fake, owner) = setup().await;
    lab.invite(&owner, "Leaf", "member", "leaf@example.test")
        .await;
    lab.exec("UPDATE invites SET expires_at=now() WHERE accepted_at IS NULL")
        .await;
    login(&lab, &fake)
        .await
        .is(409)
        .says("Your Zack invitation expired");
    fake.lock().unwrap().email = "twig@example.test";
    login(&lab, &fake).await.is(303);
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    valid_code(&lab)
        .await
        .is(403)
        .says("Membership or permission ended")
        .says(BUTTON);
    lab.done().await;
}

#[tokio::test]
async fn a_rename_keeps_the_session_and_follows_the_same_organization() {
    let (lab, fake, owner) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    fake.lock().unwrap().member = 404;
    fake.lock().unwrap().renamed = true;
    lab.act(SETTINGS, &owner, &[("action", "set"), ("name", "the-team")])
        .await
        .is(400);
    zack_server::sweep::once(&lab.app).await;
    lab.get("/api/v1/ops", &session).await.is(200);
    lab.get(SETTINGS, &owner).await.is(200).says("new-team");
    login(&lab, &fake).await.is(303);
    lab.done().await;
}

async fn server_link(lab: &Lab, email: &str) -> Res {
    let path = people::sign_in_link(&lab.runtime().await, ORIGIN, lab.ws, email)
        .await
        .unwrap()
        .unwrap();
    lab.join(path.strip_prefix(ORIGIN).unwrap(), &[]).await
}

#[tokio::test]
async fn a_refused_owner_who_joined_through_github_can_clear_the_organization_and_sign_in_again() {
    let (lab, fake, _) = setup().await;
    login(&lab, &fake).await.is(303);
    lab.exec("UPDATE actors SET role='owner' WHERE name='leaf'")
        .await;
    fake.lock().unwrap().member = 404;
    zack_server::sweep::once(&lab.app).await;
    valid_code(&lab).await.is(403);

    let session = server_link(&lab, "leaf@example.test")
        .await
        .is(303)
        .cookie("zack_session");
    lab.act(SETTINGS, &session, &[("action", "set"), ("name", "")])
        .await
        .is(303);
    valid_code(&lab).await.is(303).cookie("zack_session");
    lab.done().await;
}

#[tokio::test]
async fn a_server_link_always_lets_the_owner_back_in() {
    let (lab, fake, owner) = setup().await;
    let (cookie, path) = begin(&lab, &fake, SETTINGS, &owner).await;
    lab.get(&path, &cookie).await.is(303);
    for status in [503, 404] {
        fake.lock().unwrap().member = status;
        zack_server::sweep::once(&lab.app).await;
        if status == 404 {
            lab.get("/api/v1/ops", &owner).await.is(401);
        }
        let session = server_link(&lab, "mara@example.test")
            .await
            .is(303)
            .cookie("zack_session");
        lab.get(SETTINGS, &session).await.is(200).says("the-team");
    }
    lab.done().await;
}

#[tokio::test]
async fn a_link_cannot_bypass_the_check_and_the_vault_can_rotate() {
    let (mut lab, fake, _) = setup().await;
    let session = login(&lab, &fake).await.is(303).cookie("zack_session");
    let mut next = VaultRoot::new(2, [46; 32]);
    next.previous_keys.push((1, [42; 32]));
    let changed = zack_server::vault::rewrap(&lab.pool, &next, Some(lab.ws))
        .await
        .unwrap();
    assert_eq!(changed, 1);
    let mut core = Core::new(lab.runtime().await, Some(next));
    core.public_origin = ORIGIN.into();
    (lab.router, lab.app) = zack_server::router_and_app(Arc::new(core), lab.app.config.clone());
    lab.get("/api/v1/ops", &session).await.is(200);
    let path = people::sign_in_link(&lab.runtime().await, ORIGIN, lab.ws, "leaf@example.test")
        .await
        .unwrap()
        .unwrap();
    let path = path.strip_prefix(ORIGIN).unwrap();
    fake.lock().unwrap().member = 404;
    let reply = lab.join(path, &[]).await;
    assert!(!reply.headers.contains_key(header::SET_COOKIE));
    lab.get("/api/v1/ops", &session).await.is(401);
    lab.done().await;
}
