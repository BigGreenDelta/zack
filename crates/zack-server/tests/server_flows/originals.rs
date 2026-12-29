//! The file a page was made from is as open as the page, for everybody and on every way.
use super::*;
use zack_proto::original;

const WORDS: &str = "%PDF-1.7 what the lawyer wrote";

async fn keep(lab: &Lab, by: &Device, page: Id, name: &str, words: &str) -> Res {
    let target = format!("{}?name={}", original::path(page), original::escaped(name));
    let (bearer, token) = (by.bearer(), by.text("access_token"));
    let extra = [("authorization", bearer.as_str())];
    let kind = "application/octet-stream";
    lab.proven(&by.key, "PUT", &target, kind, words.into(), token, &extra)
        .await
}
async fn save(lab: &Lab, by: &Device, page: Id, rev: &str, scope: &str, gone: bool) -> Res {
    let input = json!({"id": page, "expected": rev, "slug": format!("p-{page}"), "title": "Contract",
        "markdown": format!("[Contract.pdf]({})", original::path(page)), "purpose": "knowledge",
        "scope": scope, "archived": gone});
    let idem = Id::new_v4().to_string();
    by.op(lab, "page.save", input, &idem).await
}

#[tokio::test]
async fn an_original_is_as_open_as_its_page() {
    let lab = Lab::new().await;
    let (_, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&mara, "Codex", "zack-cli").await;
    let (_, email) = lab.human("bob", "member").await;
    let bob = lab.sign_in(&email).await;
    let other = lab.connect(&bob, "Zack for Windows", "zack-app").await;

    let page = Id::new_v4();
    let path = original::path(page);
    keep(&lab, &app, page, "Vertrag März.pdf", WORDS)
        .await
        .is(200);
    // Without its page it is nobody's yet.
    app.read(&lab, &path).await.is(404);
    save(&lab, &app, page, "0", "private", false).await.is(200);
    let sent = app.read(&lab, &path).await.is(200);
    assert_eq!(sent.body, WORDS);
    assert_eq!(sent.header("content-type"), "application/pdf");
    let named = "attachment; filename*=UTF-8''Vertrag%20M%C3%A4rz.pdf";
    assert_eq!(sent.header("content-disposition"), named);
    assert!(sent.header("content-security-policy").contains("sandbox"));
    lab.get(&path, &mara).await.is(200);
    for seen in [other.read(&lab, &path).await, lab.get(&path, &bob).await] {
        assert!(!seen.is(404).body.contains("lawyer"));
    }
    lab.get(&path, "").await.is(401);

    save(&lab, &app, page, "1", "workspace", false)
        .await
        .is(200);
    other.read(&lab, &path).await.is(200);
    agent.read(&lab, &path).await.is(200);
    let seen = lab.get(&format!("/wiki/p-{page}"), &bob).await.is(200);
    assert!(
        seen.body.contains(&format!("href=\"{path}\"")),
        "{}",
        seen.body
    );
    // Private again, and then put away.
    save(&lab, &app, page, "2", "private", false).await.is(200);
    other.read(&lab, &path).await.is(404);
    save(&lab, &app, page, "3", "private", true).await.is(200);
    app.read(&lab, &path).await.is(404);
}

#[tokio::test]
async fn only_the_owner_of_a_page_adds_its_original_and_only_once() {
    let lab = Lab::new().await;
    let (_, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&mara, "Codex", "zack-cli").await;
    let (_, email) = lab.human("bob", "member").await;
    let bob = lab.sign_in(&email).await;
    let other = lab.connect(&bob, "Zack for Windows", "zack-app").await;

    let page = Id::new_v4();
    save(&lab, &app, page, "0", "workspace", false)
        .await
        .is(200);
    keep(&lab, &other, page, "a.pdf", "not mine").await.is(404);
    keep(&lab, &agent, page, "a.pdf", "an agent").await.is(403);
    keep(&lab, &app, page, "a.exe", "a program").await.is(400);
    keep(&lab, &app, page, "../a.pdf", "a path").await.is(400);
    keep(&lab, &app, page, "a.pdf", WORDS).await.is(200);
    // The answer got lost and the app sends it again.
    keep(&lab, &app, page, "a.pdf", WORDS).await.is(200);
    keep(&lab, &app, page, "a.pdf", "other words").await.is(400);
    assert_eq!(
        app.read(&lab, &original::path(page)).await.is(200).body,
        WORDS
    );

    // A file whose page never came goes after a day, and the one with a page stays.
    keep(&lab, &app, Id::new_v4(), "lost.pdf", WORDS)
        .await
        .is(200);
    let files = "SELECT count(*) FROM files WHERE workspace_id=$1";
    assert_eq!(lab.count(files).await, 2);
    sqlx::query(
        "UPDATE files SET created_at=created_at - interval '48 hours',
            deleted_at=deleted_at - interval '48 hours' WHERE workspace_id=$1",
    )
    .bind(lab.ws)
    .execute(&lab.pool)
    .await
    .unwrap();
    keep(&lab, &app, page, "a.pdf", WORDS).await.is(200);
    assert_eq!(lab.count(files).await, 1);

    // A copied sign-in has no key to sign with, and a browser does not send files.
    let target = format!("{}?name=b.pdf", original::path(Id::new_v4()));
    let bare = Request::put(&target).header(header::AUTHORIZATION, app.bearer());
    let sent = lab.send(bare.body(Body::from(WORDS)).unwrap()).await;
    assert!([401, 403].contains(&sent.status.as_u16()), "{}", sent.body);
    let web = Request::put(&target)
        .header(header::COOKIE, &mara)
        .header("sec-fetch-site", "same-origin");
    lab.send(web.body(Body::from(WORDS)).unwrap()).await.is(401);
    let large = "x".repeat(original::MOST + 1);
    keep(&lab, &app, Id::new_v4(), "b.pdf", &large)
        .await
        .is(413);
    assert_eq!(lab.count(files).await, 1);
}
