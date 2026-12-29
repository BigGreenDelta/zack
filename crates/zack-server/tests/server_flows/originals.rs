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
    let files = "SELECT count(*) FROM files WHERE workspace_id=$1";
    assert_eq!(lab.count(files).await, 1);
}

async fn older(lab: &Lab, page: Id, days: i32) {
    sqlx::query(
        "UPDATE files SET created_at=created_at - $3 * interval '24 hours',
            deleted_at=deleted_at - $3 * interval '24 hours' WHERE workspace_id=$1 AND id=$2",
    )
    .bind(lab.ws)
    .bind(page)
    .bind(days)
    .execute(&lab.pool)
    .await
    .unwrap();
}

/// Nobody uploads anything in between: the hourly sweep does it alone.
#[tokio::test]
async fn the_sweep_takes_a_file_whose_page_never_came() {
    let lab = Lab::new().await;
    let (_, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    let [lost, paged, late] = [(); 3].map(|()| Id::new_v4());
    for (page, days) in [(lost, 40), (paged, 40), (late, 2)] {
        keep(&lab, &app, page, "a.pdf", WORDS).await.is(200);
        older(&lab, page, days).await;
    }
    save(&lab, &app, paged, "0", "private", false).await.is(200);
    let swept = zack_core::sweep::sweep_workspace(&lab.core, lab.ws).await;
    assert_eq!(swept.unwrap().failed, 0);
    let left: Vec<Id> = sqlx::query_scalar("SELECT id FROM files WHERE workspace_id=$1")
        .bind(lab.ws)
        .fetch_all(&lab.pool)
        .await
        .unwrap();
    assert!(!left.contains(&lost), "40 days without a page");
    assert!(left.contains(&paged) && left.contains(&late), "{left:?}");
    // The page was saved offline and comes two days later.
    save(&lab, &app, late, "0", "private", false).await.is(200);
    for page in [paged, late] {
        let sent = app.read(&lab, &original::path(page)).await.is(200);
        assert_eq!(sent.body, WORDS);
    }
}

/// The answer to the first one got lost. 15 MiB are left, and 10 MiB come twice.
#[tokio::test]
async fn the_same_file_again_needs_no_more_room() {
    let lab = Lab::new().await;
    let (owner, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    // 4 GiB less 15 MiB. The copies stay packed, so they are small on the disk.
    let one = "INSERT INTO files(workspace_id,name,mime,size,data,created_by)
        SELECT $1,'full','text/plain',$3<<20,convert_to(repeat('x',$3<<20),'UTF8'),$2";
    let copies = "INSERT INTO files(workspace_id,name,mime,size,data,created_by)
        SELECT f.workspace_id,'full',f.mime,f.size,f.data,f.created_by
            FROM files f, generate_series(1,62) WHERE f.workspace_id=$1";
    for (sql, size) in [(one, Some(64)), (copies, None), (one, Some(49))] {
        let mut fill = sqlx::query(sql).bind(lab.ws);
        if let Some(size) = size {
            fill = fill.bind(owner).bind(size);
        }
        fill.execute(&lab.pool).await.unwrap();
    }
    let (page, words) = (Id::new_v4(), "x".repeat(10 << 20));
    keep(&lab, &app, page, "a.pdf", &words).await.is(200);
    keep(&lab, &app, page, "a.pdf", &words).await.is(200);
    let size = "SELECT size::bigint FROM files WHERE workspace_id=$1 AND name='a.pdf'";
    assert_eq!(lab.count(size).await, 10 << 20);
    keep(&lab, &app, Id::new_v4(), "b.pdf", &words)
        .await
        .is(413);
}
