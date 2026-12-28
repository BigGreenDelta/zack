//! Exercise the real path chooser with an isolated home, including on restart.
use super::*;

async fn approve(stack: &Stack, origin: &str, path: &Path) -> sync::Login {
    let (key, tokens) = stack.desktop().await;
    let profile = json!({
        "origin":origin, "workspace_id":stack.ws, "actor_id":tokens["actor_id"],
        "connection_id":tokens["connection_id"], "access_token":tokens["access_token"],
        "proof_private_key_b64":URL_SAFE_NO_PAD.encode(key.to_bytes()),
    });
    fs::write(path, profile.to_string()).unwrap();
    sync::Login::from_profile(path).unwrap()
}

fn launch(login: sync::Login) -> Window {
    Window::new(
        State::live(zack_app::app::open(login).unwrap()),
        views::view,
        (1440., 900.),
        rune::Env::new(true, 1.),
    )
}

#[tokio::test]
async fn signing_in_again_finds_the_same_persons_work() {
    // Changing the environment of the whole test runner would redirect other windows too.
    if std::env::var_os("ZACK_TEST_NEW_CONNECTION").is_none() {
        let home = Temp::new();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "writes::recovery::same_person::signing_in_again_finds_the_same_persons_work",
                "--nocapture",
            ])
            .env("ZACK_TEST_NEW_CONNECTION", "1")
            .env("XDG_DATA_HOME", &home.0)
            .env("HOME", &home.0)
            .env("XDG_CONFIG_HOME", &home.0)
            .status()
            .await
            .unwrap();
        assert!(status.success());
        return;
    }
    let stack = Stack::new().await;
    let issue = stack.issue("Original").await;
    let id = &issue["id"];
    let (relay, rules) = intercept(&stack).await;
    let home = Temp::new();
    let path = home.0.join("profile.json");
    let first = approve(&stack, &relay.origin, &path).await;
    let mut ui = launch(first.clone());
    until(&mut ui, "snapshot", |s| s.db.issue("Z-1").is_some()).await;
    ui.state.apply(Act::Open("Z-1".into()));
    ui.state.comment.text = "Still typing".into();
    stack
        .op(
            "issue.update",
            json!({"id":id,"expected":"1","patch":{"title":"Theirs"}}),
        )
        .await;
    ui.state.live.as_mut().unwrap().send(
        "issue.update",
        "1".into(),
        json!({"id":id,"expected":"1","patch":{"title":"Mine"}}),
    );
    until(&mut ui, "open question", |s| {
        matches!(s.ov, Some(Overlay::Conflict(_)))
    })
    .await;
    rules.lock().unwrap().lose_comment = true;
    let comment = Id::new_v4();
    let lost = ui.state.live.as_mut().unwrap().send(
        "issue.comment",
        "0".into(),
        json!({"issue":id,"id":comment,"body":"One receipt"}),
    );
    until(&mut ui, "lost reply", |s| s.offline && s.queued == 1).await;
    rules.lock().unwrap().block = Some("/issue.comment");
    ui.state.live.as_mut().unwrap().send(
        "issue.comment",
        "0".into(),
        json!({"issue":id,"id":Id::new_v4(),"body":"Queued"}),
    );
    until(&mut ui, "both waiting", |s| s.queued == 2).await;
    sqlx::query("UPDATE connections SET revoked_at=now() WHERE workspace_id=$1 AND id=$2")
        .bind(stack.ws)
        .bind(first.profile.as_ref().unwrap().connection_id)
        .execute(&stack.pool)
        .await
        .unwrap();
    rules.lock().unwrap().block = None;
    ui.state.live.as_mut().unwrap().vault(false);
    until(&mut ui, "login ended", |s| s.locked.is_some()).await;
    drop(ui);

    let second = approve(&stack, &relay.origin, &path).await;
    assert_ne!(
        first.identity().connection_id,
        second.identity().connection_id
    );
    assert_eq!(first.identity().actor_id, second.identity().actor_id);
    for cold in [false, true] {
        let mut ui = launch(sync::Login::from_profile(&path).unwrap());
        until(&mut ui, "reopened", |s| {
            s.db.issue("Z-1").is_some() && !s.offline && s.queued == 0
        })
        .await;
        assert!(
            matches!(&ui.state.ov,Some(Overlay::Conflict(p)) if p.input["patch"]["title"]=="Mine")
        );
        assert_eq!(stack.count("SELECT count(*) FROM comments WHERE workspace_id=$1 AND body IN ('One receipt','Queued')").await,2);
        let receipts: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM operation_receipts WHERE workspace_id=$1 AND idempotency_key=$2",
        )
        .bind(stack.ws)
        .bind(&lost)
        .fetch_one(&stack.pool)
        .await
        .unwrap();
        assert_eq!(receipts, 1);
        if cold {
            ui.state.apply(Act::CloseOverlay);
            ui.state.apply(Act::Open("Z-1".into()));
            assert_eq!(ui.state.comment.text, "Still typing");
        }
    }
}
