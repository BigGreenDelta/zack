//! A person with nothing but a phone: write, close, comment, edit, search, and reach
//! every item. All of it through the forms and links of the pages themselves.
use super::*;

/// The targets of all links that start like this, in the order of the page.
pub(super) fn links(page: &Res, start: &str) -> Vec<String> {
    let href = format!("href=\"{start}");
    page.body
        .match_indices(&href)
        .map(|(at, _)| {
            let rest = &page.body[at + 6..];
            rest.split('"').next().unwrap().replace("&amp;", "&")
        })
        .collect()
}
/// The link with this text.
pub(super) fn link(page: &Res, text: &str) -> Option<String> {
    let end = page.body.find(&format!("\">{text}</a>"))?;
    let start = page.body[..end].rfind("href=\"")? + 6;
    Some(page.body[start..end].replace("&amp;", "&"))
}
pub(super) fn unescaped(text: &str) -> String {
    text.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}
/// What a browser would send for the form with this action: its hidden and filled fields.
pub(super) fn filled(page: &Res, action: &str) -> Vec<(String, String)> {
    let start = format!("<form method=\"post\" action=\"{action}\"");
    // The last one: a question has a form for its options before the one for own words.
    let at = page.body.rfind(&start).expect(action);
    let form = &page.body[at..];
    let form = &form[..form.find("</form>").unwrap()];
    let value = |tag: &str, name: &str| {
        let rest = tag.split(&format!(" {name}=\"")).nth(1)?;
        Some(unescaped(rest.split('"').next()?))
    };
    // A value may hold any sign but a quote.
    let end = |tag: &str| {
        let mut quoted = false;
        let end = tag.find(|c| {
            quoted ^= c == '"';
            c == '>' && !quoted
        });
        end.unwrap()
    };
    let mut out = vec![];
    for (at, _) in form.match_indices("<input ") {
        let tag = &form[at..at + end(&form[at..])];
        if value(tag, "type").as_deref() != Some("checkbox") {
            out.push((
                value(tag, "name").unwrap(),
                value(tag, "value").unwrap_or_default(),
            ));
        }
    }
    for (at, _) in form.match_indices("<select ") {
        let tag = &form[at..at + form[at..].find("</select>").unwrap()];
        let chosen = tag.split("<option ").find(|o| o.contains(" selected"));
        let chosen = chosen.map_or(String::new(), |o| value(&format!(" {o}"), "value").unwrap());
        out.push((value(tag, "name").unwrap(), chosen));
    }
    for (at, _) in form.match_indices("<textarea ") {
        let tag = &form[at..at + form[at..].find("</textarea>").unwrap()];
        let text = tag.split_once(">\n").map_or("", |(_, text)| text);
        // Browsers send CRLF.
        out.push((
            value(tag, "name").unwrap(),
            unescaped(text).replace('\n', "\r\n"),
        ));
    }
    out
}
pub(super) fn with(
    mut fields: Vec<(String, String)>,
    changes: &[(&str, &str)],
) -> Vec<(String, String)> {
    for (name, value) in changes {
        fields.retain(|(n, _)| n != name);
        fields.push(((*name).into(), (*value).into()));
    }
    fields
}
impl Lab {
    pub(super) async fn press(&self, path: &str, cookie: &str, fields: &[(String, String)]) -> Res {
        let fields: Vec<_> = fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        self.submit(path, cookie, &fields).await
    }
    /// Follows a link of this name from page to page and collects the links that start so.
    async fn walk(&self, first: &str, cookie: &str, next: &str, collect: &str) -> Vec<String> {
        let mut found = vec![];
        let mut at = first.to_owned();
        for _ in 0..200 {
            let page = self.get(&at, cookie).await.is(200);
            check_page(&at, &page);
            found.extend(links(&page, collect));
            match link(&page, next) {
                Some(more) => at = more.split('#').next().unwrap().into(),
                None => return found,
            }
        }
        panic!("no end after {first}");
    }
    pub(super) async fn text(&self, sql: &str, id: Id) -> String {
        sqlx::query_scalar(sql)
            .bind(id)
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }
}
pub(super) fn place(reply: &Res) -> String {
    let path = reply.header("location").split(['?', '#']).next().unwrap();
    path.into()
}

#[tokio::test]
async fn an_issue_lives_its_whole_life_on_a_phone() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let agent_id = agent.text("actor_id").to_owned();
    // Two taps from the inbox to the title.
    let home = lab.get("/", &cookie).await.is(200);
    assert_eq!(link(&home, "New").as_deref(), Some("/issues/new"));
    let new = lab.get("/issues/new", &cookie).await.is(200);
    check_page("new issue", &new);
    assert!(new.body.contains("If empty, the first line of the details"));
    assert!(new.body.contains(" autofocus") && new.body.contains("Codex, agent of mara"));

    let blank = filled(&new, "/issues/new");
    let empty = with(
        blank.clone(),
        &[("title", "  "), ("text", " \r\n"), ("priority", "low")],
    );
    let page = lab.press("/issues/new", &cookie, &empty).await.is(400);
    check_page("new issue, no title", &page);
    assert!(
        page.body.contains("Give the issue a title.")
            && page.body.contains("<option value=\"low\" selected>")
    );
    let old = with(blank.clone(), &[("csrf", "AAAA"), ("title", "Late one")]);
    let page = lab.press("/issues/new", &cookie, &old).await.is(403);
    assert!(page.body.contains("value=\"Late one\"") && page.body.contains("open too long"));

    let good = with(
        blank,
        &[
            ("title", "Refund <fails>"),
            ("text", "First line\r\n\r\n- a \"step\""),
            ("assignee", &agent_id),
            ("priority", "high"),
        ],
    );
    // Both taps of one finger, and one more, make one issue.
    let (a, b) = tokio::join!(
        lab.press("/issues/new", &cookie, &good),
        lab.press("/issues/new", &cookie, &good)
    );
    let path = place(&a.is(303));
    assert_eq!(place(&b.is(303)), path);
    let again = lab.press("/issues/new", &cookie, &good).await.is(303);
    assert_eq!(place(&again), path);
    let issues = "SELECT count(*) FROM issues WHERE workspace_id=$1";
    assert_eq!(lab.count(issues).await, 1);
    let id: Id = path.rsplit('/').next().unwrap().parse().unwrap();
    let body = "SELECT body FROM issues WHERE id=$1";
    assert_eq!(lab.text(body, id).await, "First line\n\n- a \"step\"");

    let page = lab.get(&path, &cookie).await.is(200);
    check_page("issue", &page);
    for text in [
        "Refund &lt;fails&gt;",
        "Codex",
        "High",
        "Mark as done",
        "Edit",
    ] {
        assert!(page.body.contains(text), "{text}");
    }

    // An agent moves on while the form is open. Both changes stay.
    let edit = format!("{path}/edit");
    let form = lab.get(&edit, &cookie).await.is(200);
    check_page("edit issue", &form);
    let fields = filled(&form, &edit);
    let second = filled(&lab.get(&edit, &cookie).await.is(200), &edit);
    lab.exec("UPDATE issues SET body='Rewritten by the agent',rev=rev+1 WHERE workspace_id=$1")
        .await;
    let change = with(
        fields.clone(),
        &[("title", "Refund works"), ("priority", "low")],
    );
    lab.press(&edit, &cookie, &change).await.is(303);
    lab.press(&edit, &cookie, &change).await.is(303);
    let page = lab.get(&path, &cookie).await.is(200);
    for text in ["Refund works", "Low", "Rewritten by the agent", "Codex"] {
        assert!(page.body.contains(text), "{text}");
    }
    // The same field on both sides asks first and keeps what was typed.
    let clash = with(second, &[("text", "Mine")]);
    let page = lab.press(&edit, &cookie, &clash).await.is(409);
    check_page("edit issue, clash", &page);
    assert!(
        page.body.contains("Somebody else changed the details") && page.body.contains(">\nMine<")
    );
    assert_eq!(lab.text(body, id).await, "Rewritten by the agent");
    let sure = filled(&page, &edit);
    lab.press(&edit, &cookie, &sure).await.is(303);
    assert_eq!(lab.text(body, id).await, "Mine");

    // A comment, tapped twice.
    let page = lab.get(&path, &cookie).await.is(200);
    let say = format!("{path}/comments");
    let words = with(filled(&page, &say), &[("text", "On it <now>\r\n- today")]);
    let (a, b) = tokio::join!(
        lab.press(&say, &cookie, &words),
        lab.press(&say, &cookie, &words)
    );
    let (a, b) = (a.is(303), b.is(303));
    assert_eq!(a.header("location"), b.header("location"));
    // It opens at the comment, which says that it was sent.
    let sent = a
        .header("location")
        .strip_suffix("#saved")
        .unwrap()
        .to_owned();
    let page = lab.get(&sent, &cookie).await.is(200);
    check_page("comment, sent", &page);
    let said = page.body.split(" id=\"saved\"").nth(1).unwrap();
    assert!(said.find("role=\"status\">Sent<") < said.find("On it &lt;now&gt;"));
    let comments = "SELECT count(*) FROM comments WHERE workspace_id=$1";
    assert_eq!(lab.count(comments).await, 1);
    let nothing = with(words.clone(), &[("text", " ")]);
    lab.press(&say, &cookie, &nothing).await.is(400);
    let late = with(words, &[("csrf", ""), ("text", "Still here")]);
    let page = lab.press(&say, &cookie, &late).await.is(403);
    check_page("comment, late", &page);
    assert!(page.body.contains(">\nStill here</textarea>"));

    // Close it with one tap, and take that back with one.
    let step = format!("{path}/status");
    let page = lab.get(&path, &cookie).await.is(200);
    assert!(page.body.contains("On it &lt;now&gt;"));
    let done = with(filled(&page, &step), &[("status", "done")]);
    let (a, b) = tokio::join!(
        lab.press(&step, &cookie, &done),
        lab.press(&step, &cookie, &done)
    );
    a.is(303);
    b.is(303);
    let status = "SELECT status FROM issues WHERE id=$1";
    assert_eq!(lab.text(status, id).await, "done");
    let open = lab.get("/issues", &cookie).await.is(200);
    assert!(links(&open, &path).is_empty() && open.body.contains("No open issues."));
    let closed = lab.get("/issues?show=closed", &cookie).await.is(200);
    assert_eq!(links(&closed, &path).len(), 1);
    // A page from before is told what happened.
    let stale = with(done, &[("status", "canceled")]);
    let page = lab.press(&step, &cookie, &stale).await.is(409);
    assert!(page.body.contains("your tap changed nothing") && page.body.contains("Open it again"));
    let reopen = with(filled(&page, &step), &[("status", "todo")]);
    lab.press(&step, &cookie, &reopen).await.is(303);
    assert_eq!(lab.text(status, id).await, "todo");
    // The address of a form leads back to its page.
    for path in [&step, &say] {
        let back = lab.get(path, &cookie).await.is(303);
        assert_eq!(back.header("location"), format!("/issues/{id}"));
    }
}

#[tokio::test]
async fn nobody_writes_through_these_forms_but_the_person_who_opened_them() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let (noor, email) = lab.human("noor", "member").await;
    let theirs = lab.sign_in(&email).await;
    let hidden = lab.put_issue(noor, 7, "NOORSECRET", "private").await;
    let page = lab
        .put_page(noor, "diary", "NOORSECRET", "private", "NOORSECRET")
        .await;
    let forms = [
        (
            format!("/issues/{hidden}/edit"),
            format!("/issues/{hidden}/edit"),
        ),
        (
            format!("/issues/{hidden}/status"),
            format!("/issues/{hidden}"),
        ),
        (
            format!("/issues/{hidden}/comments"),
            format!("/issues/{hidden}"),
        ),
        (format!("/pages/{page}/edit"), format!("/pages/{page}/edit")),
    ];
    let counts = "SELECT (SELECT coalesce(sum(rev),0) FROM issues WHERE workspace_id=$1)::bigint
        +(SELECT sum(rev) FROM pages WHERE workspace_id=$1)::bigint+(SELECT count(*) FROM comments WHERE workspace_id=$1)";
    let before = lab.count(counts).await;
    for (action, seen) in forms {
        let open = lab.get(&seen, &theirs).await.is(200);
        let fields = with(
            filled(&open, &action),
            &[
                ("title", "Typed title"),
                ("text", "Typed <and> kept"),
                ("status", "done"),
            ],
        );
        // Somebody else, whatever they send.
        let reply = lab.press(&action, &cookie, &fields).await.is(404);
        assert!(!reply.body.contains("NOORSECRET"), "{action}");
        let reply = lab.get(&seen, &cookie).await.is(404);
        assert!(!reply.body.contains("NOORSECRET"), "{action}");
        // Another site.
        let pairs: Vec<_> = fields
            .iter()
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        let foreign = Request::post(&action)
            .header(header::CONTENT_TYPE, FORM)
            .header(header::COOKIE, &theirs)
            .header(header::ORIGIN, "https://evil.example")
            .body(Body::from(form(&pairs)))
            .unwrap();
        lab.send(foreign).await.is(403);
        // A token that was made for another form.
        let home = lab.get("/", &theirs).await.is(200);
        let other = with(fields.clone(), &[("csrf", &home.hidden("csrf"))]);
        lab.press(&action, &theirs, &other).await.is(403);
        // The session ended in the meantime. The text comes back to be copied.
        let gone = lab.press(&action, "", &fields).await.is(401);
        check_page("signed out while writing", &gone);
        assert!(gone.body.contains("Send sign-in code"));
        if !action.ends_with("status") {
            assert!(gone.body.contains("Typed &lt;and> kept"), "{action}");
        }
    }
    assert_eq!(lab.count(counts).await, before);
    // Signed out, every address offers the sign-in first.
    for path in ["/issues", "/issues/new", "/wiki", "/search"] {
        let page = lab.get(path, "").await.is(200);
        check_page(path, &page);
        assert!(
            page.body
                .contains(&format!("<form method=\"post\" action=\"{path}\">"))
        );
    }
}

#[tokio::test]
async fn every_item_can_be_reached() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    for n in 1..=47 {
        lab.put_issue(mara, n, &format!("Issue {n}"), "workspace")
            .await;
        lab.put_page(
            mara,
            &format!("p{n}"),
            &format!("Page {n}"),
            "workspace",
            "x",
        )
        .await;
    }
    // Many rows of the same moment, as an import leaves them.
    lab.exec("UPDATE issues SET updated_at='2026-01-01' WHERE workspace_id=$1 AND number>20")
        .await;
    lab.exec("UPDATE issues SET status='done' WHERE workspace_id=$1 AND number>44")
        .await;
    lab.exec("UPDATE pages SET updated_at='2026-01-01' WHERE workspace_id=$1")
        .await;
    let first = "SELECT id FROM issues WHERE workspace_id=$1 AND number=1";
    let first: Id = sqlx::query_scalar(first)
        .bind(lab.ws)
        .fetch_one(&lab.pool)
        .await
        .unwrap();
    for n in 0..33 {
        lab.put_comment(first, mara, &format!("Remark {n}. {}", "word ".repeat(150)))
            .await;
        sqlx::query(
            "INSERT INTO requests(workspace_id,kind,requester_id,target_id,state,body,deadline)
             VALUES($1,'ask',$2,$2,'pending',$3,now()+interval '1 hour')",
        )
        .bind(lab.ws)
        .bind(mara)
        .bind(json!({ "type": "ask", "question": format!("Question {n}?") }))
        .execute(&lab.pool)
        .await
        .unwrap();
    }
    let unique = |all: Vec<String>| {
        let count = all.len();
        let set: HashSet<_> = all.into_iter().collect();
        assert_eq!(set.len(), count, "a row twice");
        count
    };
    let rows = async |path: &str, start: &str| lab.walk(path, &cookie, "Show more", start).await;
    let of = |all: Vec<String>, bad: &[&str]| {
        let all = all.into_iter();
        all.filter(|l| !bad.iter().any(|b| l.contains(b)))
            .collect::<Vec<_>>()
    };
    assert_eq!(unique(of(rows("/issues", "/issues/").await, &["/new"])), 44);
    let closed = rows("/issues?show=closed", "/issues/").await;
    assert_eq!(unique(of(closed, &["/new"])), 3);
    assert_eq!(unique(rows("/wiki", "/wiki/").await), 47);
    assert_eq!(unique(rows("/", "/approve/").await), 33);
    // Comments have no address of their own, so their words count.
    let mut at = Some(format!("/issues/{first}"));
    let mut said = String::new();
    while let Some(path) = at {
        let page = lab
            .get(path.split('#').next().unwrap(), &cookie)
            .await
            .is(200);
        check_page("comments", &page);
        said.push_str(&page.body);
        at = link(&page, "Show more");
    }
    for n in 0..33 {
        assert_eq!(said.matches(&format!("Remark {n}.")).count(), 1, "{n}");
    }
}

#[tokio::test]
async fn long_texts_go_on_to_their_end() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let words: Vec<String> = (0..4_000).map(|n| format!("w{n}\"")).collect();
    let text = words
        .chunks(12)
        .map(|c| c.join(" "))
        .collect::<Vec<_>>()
        .join("\n\n");
    let issue = lab.put_issue(mara, 1, "Long", "workspace").await;
    sqlx::query("UPDATE issues SET body=$2 WHERE id=$1")
        .bind(issue)
        .bind(&text)
        .execute(&lab.pool)
        .await
        .unwrap();
    lab.put_comment(issue, mara, &text).await;
    let page = lab.put_page(mara, "long", "Long", "workspace", &text).await;
    lab.put_fact(page, mara, &text[..4_000], &format!("actor:{mara}"))
        .await;
    let read = async |first: String| {
        let (mut at, mut all) = (Some(first), String::new());
        while let Some(path) = at {
            let page = lab.get(&path, &cookie).await.is(200);
            check_page("long text", &page);
            all.push_str(&page.body);
            at = link(&page, "Read on →");
        }
        all
    };
    let open = lab.get(&format!("/issues/{issue}"), &cookie).await.is(200);
    let comment = links(&open, "/comments/").pop().unwrap();
    let comment = comment.split('?').next().unwrap().to_owned();
    for first in [format!("/issues/{issue}"), "/wiki/long".into(), comment] {
        let all = read(first.clone()).await;
        for word in &words {
            assert!(
                all.contains(&word.replace('"', "&quot;")),
                "{word} of {first}"
            );
        }
    }
    let wiki = lab.get("/wiki/long", &cookie).await.is(200);
    let fact = links(&wiki, "/facts/").pop().unwrap();
    let all = read(fact).await;
    assert!(all.contains("w500&quot;"));
}

#[tokio::test]
async fn a_wiki_page_is_edited_part_by_part() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let section = |n: usize| format!("## Part {n}\n{}\n\n", "Some words here. ".repeat(60));
    let text: String = (0..30).map(section).collect::<String>() + "\tThe <end>\u{202E}";
    let id = lab
        .put_page(mara, "ops/edit", "Runbook", "workspace", &text)
        .await;
    lab.exec("INSERT INTO page_versions(workspace_id,page_id,rev,title,slug,markdown,author_id)
        SELECT workspace_id,id,rev,title,slug,markdown,author_id FROM pages WHERE workspace_id=$1 ON CONFLICT DO NOTHING")
        .await;
    let markdown = "SELECT markdown FROM pages WHERE id=$1";
    let read = lab.get("/wiki/ops/edit", &cookie).await.is(200);
    let path = format!("/pages/{id}/edit");
    assert_eq!(link(&read, "Edit"), Some(path.clone()));

    // Saving what nobody touched changes nothing, not even a tab.
    let mut parts = vec![];
    let mut at = Some(path.clone());
    while let Some(part) = at {
        let page = lab.get(&part, &cookie).await.is(200);
        check_page("edit page", &page);
        let fields = filled(&page, &path);
        lab.press(&path, &cookie, &fields).await.is(303);
        at = link(&page, "Read on →");
        parts.push(fields);
    }
    assert!(parts.len() > 3);
    assert_eq!(lab.text(markdown, id).await, text);

    // Two people in two parts. Both forms are from the same version.
    let field = |fields: &[(String, String)]| {
        let text = fields.iter().find(|(n, _)| n == "text").unwrap();
        text.1.clone()
    };
    let one = field(&parts[0]).replace("Part 0", "Part zero");
    lab.press(&path, &cookie, &with(parts[0].clone(), &[("text", &one)]))
        .await
        .is(303);
    let two = field(&parts[1]) + "\r\nAdded later";
    let two = with(parts[1].clone(), &[("text", &two)]);
    lab.press(&path, &cookie, &two).await.is(303);
    lab.press(&path, &cookie, &two).await.is(303);
    let now = lab.text(markdown, id).await;
    assert!(now.contains("## Part zero\n") && now.ends_with("\tThe <end>\u{202E}"));
    assert_eq!(now.matches("Added later\n\n## Part").count(), 1);

    // The same lines on both sides.
    let mine = with(
        parts[0].clone(),
        &[("text", "Only this"), ("title", "Run it")],
    );
    let page = lab.press(&path, &cookie, &mine).await.is(409);
    check_page("edit page, clash", &page);
    assert!(page.body.contains("## Part zero") && page.body.contains(">\nOnly this<"));
    assert_eq!(lab.text(markdown, id).await, now);
    let late = with(
        mine.clone(),
        &[
            ("csrf", ""),
            ("rev", &page.hidden("rev")),
            ("part", &page.hidden("part")),
        ],
    );
    let late = lab.press(&path, &cookie, &late).await.is(403);
    assert!(late.body.contains(">\nOnly this<"));
    let sure = filled(&page, &path);
    lab.press(&path, &cookie, &sure).await.is(303);
    let saved = lab.text(markdown, id).await;
    assert!(saved.starts_with("Only this\n\n## Part") && saved.contains("Added later"));
    let title = "SELECT title FROM pages WHERE id=$1";
    assert_eq!(lab.text(title, id).await, "Run it");
    // A form that makes no sense.
    let odd = with(sure, &[("part", "5-2")]);
    let odd = lab.press(&path, &cookie, &odd).await;
    assert!(matches!(odd.status.as_u16(), 400 | 409), "{}", odd.status);
    assert_eq!(lab.text(markdown, id).await, saved);
}

#[tokio::test]
async fn the_search_finds_what_this_person_may_see() {
    let lab = Lab::new().await;
    let (mara, cookie) = lab.owner().await;
    let (noor, _) = lab.human("noor", "member").await;
    let issue = lab.put_issue(mara, 12, "Refund webhook", "workspace").await;
    lab.put_issue(noor, 13, "Refund NOORSECRET", "private")
        .await;
    lab.put_comment(issue, mara, "The zeppelin < lands & goes")
        .await;
    let page = lab
        .put_page(mara, "refunds", "Refund runbook", "workspace", "Ask first")
        .await;
    lab.put_fact(
        page,
        mara,
        "Payouts close at seventeen",
        &format!("actor:{mara}"),
    )
    .await;
    let empty = lab.get("/search", &cookie).await.is(200);
    check_page("search, empty", &empty);
    let find = async |words: &str| {
        let page = lab
            .get(&format!("/search?q={words}"), &cookie)
            .await
            .is(200);
        check_page("search", &page);
        assert!(!page.body.contains("NOORSECRET"));
        page
    };
    let found = find("refund").await;
    assert_eq!(links(&found, &format!("/issues/{issue}")).len(), 1);
    assert_eq!(links(&found, &format!("/wiki/{page}")).len(), 1);
    let found = find("zeppelin").await;
    assert!(
        found
            .body
            .contains("<mark>zeppelin</mark> &lt; lands &amp; goes"),
        "{}",
        found.body
    );
    let comment = links(&found, "/comments/").pop().unwrap();
    let comment = lab.get(&comment, &cookie).await.is(200);
    check_page("comment", &comment);
    assert_eq!(links(&comment, &format!("/issues/{issue}")).len(), 1);
    let found = find("seventeen").await;
    let fact = links(&found, "/facts/").pop().unwrap();
    let fact = lab.get(&fact, &cookie).await.is(200);
    check_page("fact", &fact);
    assert!(fact.body.contains("Payouts close at seventeen"));
    assert!(
        find("%3Cscript%3E%22xyzzy")
            .await
            .body
            .contains("Nothing found.")
    );
    for name in ["Z-12", "z-12"] {
        let found = lab.get(&format!("/search?q={name}"), &cookie).await.is(303);
        assert_eq!(found.header("location"), format!("/issues/{issue}"));
    }
    // Theirs is not named, not even by its number.
    find("Z-13").await;
    for path in ["/comments", "/facts"] {
        lab.get(&format!("{path}/{}", Id::new_v4()), &cookie)
            .await
            .is(404);
        lab.get(&format!("{path}/x"), &cookie).await.is(404);
    }
}

#[tokio::test]
async fn a_long_change_is_approved_at_its_end() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let app = lab.connect(&cookie, "Zack for Mac", "zack-app").await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let id = Id::new_v4();
    let line = |n: usize| format!("Line {n} {}\n", "of a long page ".repeat(8));
    let text: String = (0..300).map(line).collect();
    let page = |expected: &str, markdown: &str| {
        json!({ "id": id, "expected": expected, "slug": "long", "title": "Long page",
            "markdown": markdown, "purpose": "knowledge", "scope": "workspace",
            "evidence": { "note": "Seen", "source_ref": format!("actor:{owner}") } })
    };
    app.op(&lab, "page.save", page("0", &text), "long-first-000001")
        .await
        .is(200);
    let new: String = (0..300)
        .map(|n| {
            if n % 3 == 0 {
                format!("New {n} \u{202E}{}\n", "x".repeat(90))
            } else {
                line(n)
            }
        })
        .collect();
    let card = agent
        .op(&lab, "page.save", page("1", &new), "long-second-00001")
        .await
        .is(202)
        .json();
    let path = format!("/approve/{}", card["data"]["id"].as_str().unwrap());
    let card = lab.get(&path, &cookie).await.is(200);
    check_page("approve, long change", &card);
    assert!(!card.body.contains("value=\"approve\""));
    // It already shows what changes first, not the whole text twice.
    assert!(card.body.contains("<h2>Text</h2>") && card.body.contains("<ins>New 0 "));
    assert!(!card.body.contains("becomes") && !card.body.contains("Line 60 "));
    let mut at = link(&card, "Read all of it");
    let (mut all, mut last) = (String::new(), None);
    while let Some(part) = at {
        // Nothing to approve before the end.
        assert!(last.is_none_or(|p: Res| !p.body.contains("value=\"approve\"")));
        let page = lab.get(&part, &cookie).await.is(200);
        check_page("approve, all of it", &page);
        all.push_str(&page.body);
        at = link(&page, "Read on →");
        last = Some(page);
    }
    for n in (0..300).step_by(3) {
        assert!(all.contains(&format!("<del>Line {n} ")), "{n}");
        assert!(all.contains(&format!("<ins>New {n} ⟨U+202E⟩")), "{n}");
    }
    let yes = with(filled(&last.unwrap(), &path), &[("action", "approve")]);
    // Without the proof the button of the card does not exist.
    let short: Vec<_> = yes.iter().filter(|(n, _)| n != "whole").cloned().collect();
    lab.press(&path, &cookie, &short).await.is(413);
    let wrong = with(yes.clone(), &[("whole", &card.hidden("csrf"))]);
    lab.press(&path, &cookie, &wrong).await.is(413);
    lab.press(&path, &cookie, &yes).await.is(303);
    let markdown = "SELECT markdown FROM pages WHERE id=$1";
    assert_eq!(lab.text(markdown, id).await, new);
}

#[tokio::test]
async fn one_answer_leads_to_the_next_question() {
    let lab = Lab::new().await;
    let (owner, cookie) = lab.owner().await;
    let agent = lab.connect(&cookie, "Codex", "zack-cli").await;
    let wordy = format!("Which one? {}THE END", "Think about it. ".repeat(200));
    for (n, question) in [wordy.as_str(), "Second?"].iter().enumerate() {
        let ask = json!({ "id": Id::new_v4(), "to": owner, "question": question,
            "options": ["Left", "Right"], "recommended": "Right",
            "deadline": Utc::now() + TimeDelta::minutes(60) });
        agent
            .op(&lab, "request.ask", ask, &format!("ask-next-00000000{n}"))
            .await
            .is(200);
    }
    let home = lab.get("/", &cookie).await.is(200);
    assert!(home.body.contains("Needs you <span class=\"n\">2</span>"));
    // The bar says so on every page.
    for path in ["/", "/issues", "/issues/new", "/wiki", "/search"] {
        let page = lab.get(path, &cookie).await.is(200);
        assert!(
            page.body.contains("Inbox <b>2<i> waiting</i></b>"),
            "{path}"
        );
    }
    let path = links(&home, "/approve/").remove(0);
    let page = lab.get(&path, &cookie).await.is(200);
    check_page("question", &page);
    // The recommended answer comes first and says so, whatever its place in the list.
    let best = page
        .body
        .find("value=\"option:1\">Right<small>Recommended</small>");
    assert!(best.unwrap() < page.body.find("value=\"option:0\">Left<").unwrap());
    let yes = with(filled(&page, &path), &[("action", "option:1")]);
    lab.press(&path, &cookie, &yes).await.is(303);
    let page = lab.get(&path, &cookie).await.is(200);
    check_page("answered", &page);
    assert!(page.body.contains("One still waits for you"));
    let next = link(&page, "Next decision").unwrap();
    assert_ne!(next, path);
    let page = lab.get(&next, &cookie).await.is(200);
    check_page("long question", &page);
    let all = lab
        .get(&link(&page, "Read all of it").unwrap(), &cookie)
        .await;
    check_page("long question, all of it", &all);
    assert!(!page.body.contains("THE END") && all.body.contains("THE END"));
    assert!(!page.body.contains("value=\"option:"));
    let no = with(filled(&all, &next), &[("action", "option:0")]);
    lab.press(&next, &cookie, &no).await.is(303);
    let page = lab.get(&next, &cookie).await.is(200);
    assert!(link(&page, "Next decision").is_none());
    let bar = lab.get("/issues", &cookie).await.is(200);
    assert!(bar.body.contains(">Inbox</a>") && !bar.body.contains(" waiting</i>"));
    // Both are still found, by the question and by the answer.
    for (words, found) in [
        ("second%3F", &path),
        ("LEFT", &next),
        ("about%20think", &next),
    ] {
        let page = lab
            .get(&format!("/search?q={words}"), &cookie)
            .await
            .is(200);
        check_page("search, decisions", &page);
        let hits = links(&page, "/approve/");
        assert_eq!(hits, std::slice::from_ref(found), "{words}");
    }
    let nothing = lab.get("/search?q=left%20second", &cookie).await.is(200);
    assert!(links(&nothing, "/approve/").is_empty());
}

#[tokio::test]
async fn files_are_fetched_once() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let page = lab.get("/issues/new", &cookie).await.is(200);
    let style = links(&page, "/assets/style-").pop().unwrap();
    let script = page.body.split("<script src=\"").nth(1).unwrap();
    let script = script.split('"').next().unwrap().to_owned();
    let sheet = lab.get(&style, "").await.is(200);
    assert!(!sheet.body.contains('@') || !sheet.body.contains("_LIGHT@"));
    let mut files = vec![(style.clone(), "text/css; charset=utf-8")];
    files.push((script, "text/javascript; charset=utf-8"));
    for (at, _) in sheet.body.match_indices("url(/assets/") {
        let path = sheet.body[at + 4..].split(')').next().unwrap();
        files.push((path.into(), "image/svg+xml"));
    }
    assert!(files.len() > 4);
    for (path, kind) in &files {
        let file = lab.get(path, "").await.is(200);
        assert_eq!(file.header("content-type"), *kind);
        let kept = file.header("cache-control");
        assert_eq!(kept, "public, max-age=31536000, immutable", "{path}");
    }
    // A page from before an update still gets a style, which the browser does not keep.
    let old = lab.get("/assets/style-000000000000.css", "").await.is(200);
    assert_eq!(old.header("cache-control"), "no-store");
    lab.get("/assets/nothing.css", "").await.is(404);
    // Signing in needs no script. It is there to clear away drafts of somebody else.
    let door = lab.get("/", "").await.is(200);
    assert!(door.body.contains(">Send sign-in code</button>"));
    check_page("sign in", &door);
}

#[tokio::test]
async fn a_person_never_gets_an_answer_for_programs() {
    let lab = Lab::new().await;
    let (_, cookie) = lab.owner().await;
    let open = async |method: &str, path: &str, cookie: &str, accept: &str| {
        let request = Request::builder().method(method).uri(path);
        let request = request
            .header(header::ACCEPT, accept)
            .header(header::COOKIE, cookie);
        lab.send(request.body(Body::empty()).unwrap()).await
    };
    for (method, path, cookie, status) in [
        ("GET", "/requests/x", cookie.as_str(), 404),
        ("GET", "/approve", &cookie, 404),
        ("GET", "/approve/x", &cookie, 404),
        ("GET", "/approve/x/all", &cookie, 404),
        ("GET", "/issues/x", &cookie, 404),
        ("GET", "/issues/x/edit", &cookie, 404),
        ("GET", "/issues/x/status", &cookie, 404),
        ("GET", "/pages/x/edit", &cookie, 404),
        ("GET", "/wiki/Not%20one", &cookie, 404),
        ("GET", "/wiki/%FF", &cookie, 404),
        ("GET", "/logout", &cookie, 405),
        ("DELETE", "/issues", &cookie, 405),
        ("GET", "/slack", "", 401),
    ] {
        let page = open(method, path, cookie, "text/html,*/*;q=0.8").await;
        let got = page.status.as_u16();
        assert!(
            got == status || got == 400 && status == 404,
            "{path}: {got}"
        );
        check_page(path, &page);
        assert!(page.body.contains("href=\"/\""), "{path}");
    }
    for path in ["/slack", "/nope"] {
        let plain = open("GET", path, "", "application/json").await;
        assert!(plain.json()["error"]["code"].is_string(), "{path}");
    }
}
