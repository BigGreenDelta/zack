use super::*;
use axum::extract::Query;

#[derive(Deserialize, Default)]
#[serde(default)]
struct Look {
    all: String,
    cursor: Option<String>,
    // A batch can fill the browser page before its last row.
    skip: usize,
}

fn position(cursor: Option<&str>, skip: usize) -> String {
    let mut at = String::new();
    if let Some(cursor) = cursor {
        let _ = write!(at, "&amp;cursor={}", tagless(cursor));
    }
    if skip > 0 {
        let _ = write!(at, "&amp;skip={skip}");
    }
    at
}

type Parents = std::collections::HashMap<String, (Id, Option<String>)>;

/// Only server paths are links. A supplied label or quote is always plain text.
fn citation(
    fact: &Fact,
    links: &saved::Links,
    parents: &Parents,
    fallback: &str,
    full: bool,
) -> String {
    let reference = fact.source_ref.to_string();
    let label = cut(fact.source.as_deref().unwrap_or(fallback), 400);
    let parent = parents.get(&reference);
    let label = match parent {
        Some((_, Some(key))) => format!("{} · {label}", esc(key)),
        _ => label,
    };
    let path = fact
        .source
        .as_deref()
        .and_then(|s| links.path(s.trim()))
        .or_else(|| match &fact.source_ref {
            Ref::Object { kind, id } if kind == "saved" => Some(format!("/wiki/saved/{id}")),
            Ref::Object { kind, id } if kind == "page" => Some(format!("/wiki/{id}")),
            Ref::Object { kind, id } if kind == "issue" => Some(format!("/issues/{id}")),
            Ref::Object { kind, id } if kind == "actor" => Some(format!("/people/{id}")),
            Ref::Object { kind, .. } if kind == "comment" => {
                parent.map(|(id, _)| format!("/issues/{id}#comments"))
            }
            Ref::Object { kind, .. } if kind == "fact" => {
                parent.map(|(id, _)| format!("/wiki/{id}"))
            }
            _ => None,
        });
    let here =
        matches!(&fact.source_ref, Ref::Object { kind, id } if kind == "page" && *id == fact.page);
    let source = match path {
        _ if here && fact.source.as_deref().is_none_or(|s| s == fallback) => String::new(),
        Some(path) => format!(" · <a href=\"{path}\">{label}</a>"),
        None => format!(" · {label}"),
    };
    let quote = fact
        .quote
        .as_ref()
        .map(|q| format!(" · “{}”", cut(q, if full { 4000 } else { 320 })));
    format!("{source}{}", quote.unwrap_or_default())
}

/// Comments open on their issue and facts on their page. Check each source again
/// in this transaction before exposing the id of its parent.
async fn parents(app: &App, caller: &Caller, facts: &[Fact]) -> Result<Parents, ErrorCode> {
    let refs: Vec<_> = facts
        .iter()
        .filter_map(|f| match &f.source_ref {
            Ref::Object { kind, .. } if matches!(kind.as_str(), "issue" | "comment" | "fact") => {
                Some(f.source_ref.to_string())
            }
            _ => None,
        })
        .collect();
    if refs.is_empty() {
        return Ok(Default::default());
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let viewer = Viewer::load(&mut tx, p).await?;
    let rows: Vec<(String, Id, Option<String>)> = sqlx::query_as(&format!(
        "SELECT r.ref,coalesce(i.id,f.page_id),zack_issue_key(i) FROM
         (SELECT ref,split_part(ref,':',1) AS kind,split_part(ref,':',2)::uuid AS id FROM unnest($5::text[]) ref) r
         LEFT JOIN comments c ON r.kind='comment' AND c.workspace_id=$1 AND c.id=r.id
         LEFT JOIN issues i ON i.workspace_id=$1 AND i.id=CASE WHEN r.kind='issue' THEN r.id ELSE c.issue_id END
         LEFT JOIN memory_facts f ON r.kind='fact' AND f.workspace_id=$1 AND f.id=r.id
         WHERE {}", open_sql("r.kind", "r.id")))
        .bind(viewer.workspace).bind(viewer.actor).bind(viewer.owner).bind(viewer.delegated)
        .bind(refs).fetch_all(&mut *tx).await.map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(reference, id, key)| (reference, (id, key)))
        .collect())
}

/// Core reads the page and its facts. A fact also needs access to all it was taken from.
pub(super) async fn wiki_page(
    app: &App,
    caller: &Caller,
    slug: String,
    parts: &Parts,
) -> Result<Response, ErrorCode> {
    let Query(look) =
        Query::<Look>::try_from_uri(&parts.uri).map_err(|_| ErrorCode::InvalidInput)?;
    if look.skip >= 50 || look.cursor.as_ref().is_some_and(|s| s.len() > 512) {
        return Err(ErrorCode::InvalidInput);
    }
    let full = look.all == "1";
    let at = position(look.cursor.as_deref(), look.skip);
    let room = |short| if full { WHOLE } else { short };
    let input = PageGetInput {
        r#ref: Ref::Wiki(slug),
        version: None,
    };
    let page = fetch(app, caller, Input::PageGet(Box::new(input))).await?;
    let page: Page = serde_json::from_value(page).map_err(|_| ErrorCode::Unavailable)?;
    let input = FactListInput {
        page: page.id,
        as_of: None,
        history: None,
        limit: Some(50),
        cursor: look.cursor.clone(),
    };
    let known = fetch(app, caller, Input::FactList(Box::new(input))).await?;
    let known: List<Fact> = serde_json::from_value(known).map_err(|_| ErrorCode::Unavailable)?;

    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let (name, tool) = actor(&mut tx, p.workspace, page.author).await?;
    let links = saved::Links::load(&mut tx, caller, &page.markdown, &known.items).await?;
    drop(tx);
    let who = match tool {
        Some(tool) => format!(
            "{}{}",
            logo(Some(&tool)),
            t!("widgets.agent", name = cut(&name, 80))
        ),
        None => cut(&name, 80),
    };
    let mut text = Bounded::new(room(18_000));
    linked_markdown(&page.markdown, &mut text, &links);
    let mut main = format!(
        "<article class=\"card\"><div class=\"top\"><code>{}</code><span>{w0}</span></div><h1>{}</h1>{}{}</article>",
        cut(&page.slug, 120),
        cut(&page.title, 180),
        text.html,
        if text.full {
            part(full, &at)
        } else {
            String::new()
        },
        w0 = t!("wiki.updated_by", day = day(page.updated_at), who = who)
    );
    let review = page.review.as_ref();
    let mut ids: BTreeSet<_> = known
        .items
        .iter()
        .filter(|f| f.source.is_none())
        .map(|f| f.author.to_string())
        .collect();
    if let Some(id) = review.and_then(|r| r.checked_by) {
        ids.insert(id.to_string());
    }
    let authors = names(app, caller, ids).await?;
    let author = |id: Id| {
        authors
            .iter()
            .find(|a| a.kind == "actor" && a.id == id.to_string())
            .map(|a| a.name.as_str())
    };
    let mut status = match review.and_then(|r| r.checked_at.zip(r.checked_by)) {
        Some((at, id)) => t!(
            "wiki.checked_by",
            day = day(at),
            who = cut(author(id).unwrap_or(t!("wiki.someone")), 80)
        ),
        None => t!("wiki.unchecked").into(),
    };
    let button = |action: &str, label: &str| {
        format!("<button name=\"action\" value=\"{action}\">{label}</button>")
    };
    let mut buttons = button("check", t!("wiki.check"));
    if review.is_some_and(|r| r.due) {
        status += " · ";
        status += t!("wiki.due");
    } else {
        buttons += &button("due", t!("wiki.request_review"));
    }
    if review.is_some_and(|r| r.fixed) {
        status += " · ";
        status += t!("wiki.fixed");
        buttons += &button("unfix", t!("wiki.unfix"));
    } else {
        buttons += &button("fix", t!("wiki.fix"));
    }
    if matches!(zack_proto::House::of(&page.slug), Some(zack_proto::House::Own(id)) if id != p.actor)
    {
        buttons.clear();
    }
    let open = phone::opening(app, caller, &format!("/wiki/{}", page.id));
    let _ = write!(
        main,
        "<section class=\"card\"><p>{status}</p>{open}<input type=\"hidden\" name=\"rev\" value=\"{}\"><div class=\"moves\">{buttons}</div></form></section>",
        page.rev
    );
    let mut facts = Bounded::new(room(10_000));
    let parents = parents(app, caller, &known.items).await?;
    let mut shortened = false;
    let mut next = look.skip;
    for fact in known.items.iter().skip(look.skip) {
        let fallback = match &fact.source_ref {
            Ref::Object { kind, id } if kind == "page" && *id == page.id => page.title.as_str(),
            _ => author(fact.author).unwrap_or(t!("inspector.source")),
        };
        let long = !full
            && (fact.quote.as_ref().is_some_and(|q| q.chars().count() > 320)
                || fact.text.chars().count() > 800);
        let kind = serde_json::to_value(fact.kind).map_err(|_| ErrorCode::Unavailable)?;
        let row = format!(
            "<li><div><span>{}<small>{w0}{}</small></span><span class=\"chip\">{}</span></div></li>",
            inline(
                &short(&crate::spelled(&fact.text), if full { 4000 } else { 800 }),
                &links
            ),
            citation(fact, &links, &parents, fallback, full),
            words(kind.as_str().unwrap_or_default()),
            w0 = t!("home.since", valid_from = day(fact.valid_from))
        );
        if !facts.push(&row) {
            break;
        }
        shortened |= long;
        next += 1;
    }
    if !known.items.is_empty() {
        let mut more = if shortened || next == look.skip {
            part(full, &at)
        } else {
            String::new()
        };
        let older = if facts.full {
            (next > look.skip).then(|| position(look.cursor.as_deref(), next))
        } else {
            known
                .cursor
                .as_deref()
                .map(|cursor| position(Some(cursor), 0))
        };
        if let Some(older) = older {
            let _ = write!(
                more,
                r#"<p class="more"><a href="?all={}{older}#facts">{}</a></p>"#,
                u8::from(full),
                t!("home.older_facts")
            );
        }
        let _ = write!(
            main,
            "<section class=\"card\" id=\"facts\"><h2>{w0} ({})</h2><ul class=\"rows\">{}</ul>{more}</section>",
            known.total_count,
            facts.html,
            w0 = t!("home.known_facts")
        );
    }
    let extra = if full { 2 * WHOLE } else { 0 };
    Ok(phone::shell(200, &page.title, "", extra, &main))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citations_link_only_to_the_record() {
        let id = Id::new_v4();
        let mut fact: Fact = serde_json::from_value(serde_json::json!({
            "id":id,"rev":"1","page":id,"kind":"decision","text":"Open",
            "source_ref":format!("page:{id}"),"source":"<b>Notes</b>","quote":"A & B",
            "author":id,"valid_from":"2026-01-01T00:00:00Z"
        }))
        .unwrap();
        let html = citation(
            &fact,
            &Default::default(),
            &Default::default(),
            "Guide",
            false,
        );
        assert!(html.contains(&format!("href=\"/wiki/{id}\"")));
        assert!(html.contains("&lt;b&gt;Notes&lt;/b&gt;"));
        assert!(html.contains("A &amp; B"));
        fact.source = None;
        assert_eq!(
            citation(
                &fact,
                &Default::default(),
                &Default::default(),
                "Guide",
                false
            ),
            " · “A &amp; B”"
        );
    }
}
