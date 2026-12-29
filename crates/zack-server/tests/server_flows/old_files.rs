//! Files of version 1 open at the address that old texts link to, for whoever may read such a text.
use super::*;
use zack_proto::original;

/// A file as the import leaves it.
async fn came(lab: &Lab, by: Id, name: &str, mime: &str, owners: bool) -> Id {
    let id = Id::new_v4();
    sqlx::query(
        "WITH f AS (INSERT INTO files(workspace_id,id,name,mime,size,data,owner_only,created_by)
            VALUES($1,$2,$3,$4,octet_length($5),$5,$6,$7))
         INSERT INTO migration_map(workspace_id,source_instance,source_table,source_id,target_ref,digest)
            VALUES($1,'v1','file',$2::text,'file:'||$2::text,'')",
    )
    .bind(lab.ws)
    .bind(id)
    .bind(name)
    .bind(mime)
    .bind(name.as_bytes())
    .bind(owners)
    .bind(by)
    .execute(&lab.pool)
    .await
    .unwrap();
    id
}
/// A record of the archive about a file, for one person or for the owners.
async fn archive(lab: &Lab, file: Id, reader: Option<Id>, subject: &str) {
    sqlx::query(
        "INSERT INTO legacy_records(workspace_id,id,source_table,source_id,private_to,subject,data)
         VALUES($1,$2,'event',$2::text,$3,$4,jsonb_build_object('file',$5::text))",
    )
    .bind(lab.ws)
    .bind(Id::new_v4())
    .bind(reader)
    .bind(subject)
    .bind(file)
    .execute(&lab.pool)
    .await
    .unwrap();
}

#[tokio::test]
async fn a_file_of_version_1_is_as_open_as_the_texts_that_link_to_it() {
    let lab = Lab::new().await;
    let (owner, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&mara, "Codex", "zack-cli").await;
    let (member, email) = lab.human("bob", "member").await;
    let bob = lab.sign_in(&email).await;
    let other = lab.connect(&bob, "Zack for Windows", "zack-app").await;
    let [paged, asked, said, alone] = [
        came(&lab, owner, "Plan März.pdf", "application/pdf", false).await,
        came(&lab, owner, "shot.png", "image/png", false).await,
        came(&lab, owner, "page.html", "text/html", false).await,
        came(&lab, owner, "drawing.svg", "image/svg+xml", false).await,
    ];

    // Nothing links to them, and nobody is told that they are there.
    for id in [paged, asked, said, alone] {
        for who in [&app, &other, &agent] {
            who.read(&lab, &original::old_path(id)).await.is(404);
        }
    }
    let page = Id::new_v4();
    let save = async |rev: &str, scope: &str| {
        let input = json!({"id": page, "expected": rev, "slug": format!("p-{page}"), "title": "Plan",
            "markdown": format!("![Plan]({})", original::old_path(paged)), "purpose": "knowledge", "scope": scope});
        let idem = Id::new_v4().to_string();
        app.op(&lab, "page.save", input, &idem).await.is(200);
    };
    let path = original::old_path(paged);
    save("0", "private").await;
    let sent = app.read(&lab, &path).await.is(200);
    assert_eq!(sent.body, "Plan März.pdf");
    assert_eq!(sent.header("content-type"), "application/pdf");
    let named = "inline; filename*=UTF-8''Plan%20M%C3%A4rz.pdf";
    assert_eq!(sent.header("content-disposition"), named);
    assert_eq!(sent.header("x-content-type-options"), "nosniff");
    lab.get(&path, &mara).await.is(200);
    let no = lab.get(&path, &bob).await.is(404).body.clone();
    let none = original::old_path(Id::new_v4());
    assert_eq!(lab.get(&none, &bob).await.is(404).body, no);
    other.read(&lab, &path).await.is(404);
    lab.get(&path, "").await.is(401);
    lab.get("/api/v1/files/x", &mara).await.is(404);
    // What the archive said on the day of the import does not open what is private now.
    archive(&lab, paged, Some(member), &format!("file:{paged}")).await;
    other.read(&lab, &path).await.is(404);

    save("1", "workspace").await;
    other.read(&lab, &path).await.is(200);
    let seen = lab.get(&format!("/wiki/p-{page}"), &bob).await.is(200);
    assert!(seen.body.contains(&format!("href=\"{path}\"")));
    save("2", "private").await;
    lab.get(&path, &bob).await.is(404);

    // An issue and a comment do the same.
    let issue = Id::new_v4();
    let fields = json!({"title": "Draw", "scope": "private",
        "body": format!("[shot](https://zack.test{})", original::old_path(asked))});
    let input = json!({"id": issue, "mode": "commit", "fields": fields});
    let idem = Id::new_v4().to_string();
    app.op(&lab, "issue.create", input, &idem).await.is(200);
    let words = format!("See [it]({})", original::old_path(said));
    let input = json!({"id": Id::new_v4(), "issue": issue, "body": words});
    let idem = Id::new_v4().to_string();
    app.op(&lab, "issue.comment", input, &idem).await.is(200);
    for (id, how) in [(asked, "inline"), (said, "attachment")] {
        let path = original::old_path(id);
        let sent = lab.get(&path, &mara).await.is(200);
        assert!(sent.header("content-disposition").starts_with(how));
        assert!(sent.header("content-security-policy").contains("sandbox"));
        lab.get(&path, &bob).await.is(404);
    }

    // Nothing links to this one, so its reader is whom the archive names.
    archive(
        &lab,
        alone,
        Some(member),
        &format!("meeting:{}", Id::new_v4()),
    )
    .await;
    let path = original::old_path(alone);
    let sent = lab.get(&path, &bob).await.is(200);
    assert!(sent.header("content-disposition").starts_with("attachment"));
    lab.get(&path, &mara).await.is(404);
    archive(&lab, alone, None, &format!("file:{alone}")).await;
    lab.get(&path, &mara).await.is(200);
}

#[tokio::test]
async fn what_only_owners_could_fetch_stays_with_them() {
    let lab = Lab::new().await;
    let (owner, mara) = lab.owner().await;
    let app = lab.connect(&mara, "Zack for Mac", "zack-app").await;
    let (member, email) = lab.human("bob", "member").await;
    let bob = lab.sign_in(&email).await;
    let file = came(&lab, owner, "hours.csv", "text/csv", true).await;
    let path = original::old_path(file);
    let page = Id::new_v4();
    let input = json!({"id": page, "expected": "0", "slug": format!("p-{page}"), "title": "Hours",
        "markdown": format!("[hours]({path})"), "purpose": "knowledge", "scope": "workspace"});
    let idem = Id::new_v4().to_string();
    app.op(&lab, "page.save", input, &idem).await.is(200);
    archive(&lab, file, Some(member), &format!("file:{file}")).await;
    lab.get(&path, &bob).await.is(404);
    lab.get(&path, &mara).await.is(200);
    // A file that did not come from version 1 has its own address and no other.
    let sql = "DELETE FROM migration_map WHERE workspace_id=$1";
    sqlx::query(sql)
        .bind(lab.ws)
        .execute(&lab.pool)
        .await
        .unwrap();
    lab.get(&path, &mara).await.is(404);
}
