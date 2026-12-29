//! Keep the saved addresses inside the existing wiki route. A nested wiki
//! slug like saved/notes is still a page, as is a UUID without a visible chat.
use super::*;
use axum::extract::Query;
use zack_core::access::wire;
use zack_proto::{List, SavedChat, SavedGetInput, SavedGetOutput, SavedListInput, SavedState};

pub(super) enum Address {
    List,
    Chat(Id),
}
pub(super) fn address(slug: &str) -> Option<Address> {
    if slug == "saved" {
        return Some(Address::List);
    }
    let id = slug.strip_prefix("saved/")?;
    if id.len() != 36 {
        return None;
    }
    id.parse().ok().map(Address::Chat)
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Look {
    q: String,
    state: String,
    cursor: Option<String>,
    all: String,
}

pub(super) async fn show(
    app: &App,
    caller: &Caller,
    address: Address,
    parts: &Parts,
) -> Result<Response, ErrorCode> {
    let Query(look) =
        Query::<Look>::try_from_uri(&parts.uri).map_err(|_| ErrorCode::InvalidInput)?;
    if look.cursor.as_ref().is_some_and(|s| s.len() > 512) {
        return Err(ErrorCode::CursorExpired);
    }
    match address {
        Address::List => index(app, caller, look).await,
        Address::Chat(id) => detail(app, caller, id, look).await,
    }
}

fn state(chat: &SavedChat) -> String {
    let urgent = if chat.urgent { "Urgent · " } else { "" };
    format!("{urgent}{}", home::words(&wire(&chat.state)))
}

async fn index(app: &App, caller: &Caller, look: Look) -> Result<Response, ErrorCode> {
    use SavedState::*;
    let states = [Waiting, Filed, Skipped, Failed];
    let selected = states.into_iter().find(|s| wire(s) == look.state);
    let q: String = look.q.trim().chars().take(200).collect();
    let input = SavedListInput {
        query: Some(q.clone()),
        state: selected,
        limit: Some(10),
        cursor: look.cursor,
    };
    let data = fetch(app, caller, Input::SavedList(Box::new(input))).await?;
    let found: List<SavedChat> =
        serde_json::from_value(data).map_err(|_| ErrorCode::Unavailable)?;
    let q = tagless(&q);
    let mut main = format!(
        r#"<section class="card"><a href="/find?show=wiki">Wiki</a><h1>Saved chats</h1>
        <form action="/wiki/saved" role="search"><input class="t" type="search" name="q" value="{q}" maxlength="200" placeholder="Search chats" aria-label="Search chats">
        <select class="t" name="state" aria-label="Filing state"><option value="">All states</option>"#
    );
    for choice in states {
        let on = if selected == Some(choice) {
            " selected"
        } else {
            ""
        };
        let value = wire(&choice);
        let _ = write!(
            main,
            r#"<option value="{value}"{on}>{}</option>"#,
            home::words(&value)
        );
    }
    main.push_str(
        r#"</select><button class="p">Search</button></form></section><section class="card">"#,
    );
    main.push_str(&home::list(
        &found.items,
        i64::from(found.total_count),
        23_000,
        "No saved chats found.",
        "# more",
        |chat| home::Item {
            href: format!("/wiki/saved/{}", chat.id),
            title: chat.title.clone(),
            detail: format!(
                "{} · Part {} · {}",
                chat.created_at.format("%b %-d, %Y"),
                chat.part,
                chat.app
            ),
            chip: state(chat),
            from_agent: None,
        },
    ));
    if let Some(cursor) = found.cursor {
        let _ = write!(
            main,
            r#"<form action="/wiki/saved"><input type="hidden" name="q" value="{q}">
            <input type="hidden" name="state" value="{}"><input type="hidden" name="cursor" value="{}">
            <button>Older chats</button></form>"#,
            selected.as_ref().map(wire).unwrap_or_default(),
            tagless(&cursor)
        );
    }
    main.push_str("</section>");
    Ok(phone::shell(200, "Saved chats", "", 0, &main))
}

async fn detail(app: &App, caller: &Caller, id: Id, look: Look) -> Result<Response, ErrorCode> {
    let mut tx = app
        .scoped(caller.principal.workspace, caller.principal.actor)
        .await?;
    let visible = zack_core::saved::addresses(&mut tx, caller.principal, &[id]).await?;
    drop(tx);
    let id = *visible.get(&id).ok_or(ErrorCode::NotFound)?;
    let input = SavedGetInput {
        id,
        cursor: look.cursor.clone(),
    };
    let data = fetch(app, caller, Input::SavedGet(Box::new(input))).await?;
    let saved: SavedGetOutput = serde_json::from_value(data).map_err(|_| ErrorCode::Unavailable)?;
    let chat = saved.chat;
    let mut main = format!(
        r#"<article class="card"><a href="/wiki/saved">Saved chats</a><h1>{}</h1>
        <p>{} · {} · Part {} · {}</p>"#,
        tagless(&chat.title),
        state(&chat),
        chat.created_at.format("%b %-d, %Y"),
        chat.part,
        tagless(&chat.app)
    );
    let path = format!("/saved/{id}/delete");
    let _ = write!(
        main,
        r#"<details><summary>Delete chat</summary>
        <p>This permanently deletes all saved parts of this session and blocks future saves from it. Filed wiki pages stay.</p>
        <form method="post" action="{path}"><input type="hidden" name="csrf" value="{}">
        <input type="hidden" name="rev" value="{}"><button name="action" value="delete">Delete all parts permanently</button></form></details>"#,
        csrf(app, &holder(caller), &path),
        chat.rev.get()
    );
    let header = main.len();
    for (heading, note) in [("Note", saved.note), ("Result", saved.result)] {
        if let Some(note) = note.filter(|s| !s.is_empty()) {
            let _ = write!(
                main,
                r#"<h2>{heading}</h2><p class="exact">{}</p>"#,
                esc(&note)
            );
        }
    }
    if !saved.pages.is_empty() {
        main.push_str(r#"<h2>Filed to</h2><ul class="rows">"#);
        for page in saved.pages {
            let _ = write!(
                main,
                r#"<li><a href="/wiki/{}"><b>{}</b></a></li>"#,
                page.page,
                tagless(&page.title)
            );
        }
        main.push_str("</ul>");
    }
    main.push_str(r#"</article><article class="card"><h2>Conversation</h2>"#);
    let full = look.all == "1";
    let mut text = esc(&saved.text);
    if !full && main.len() + text.len() > CARD - 800 {
        let cursor = look
            .cursor
            .map(|s| format!("&amp;cursor={}", tagless(&s)))
            .unwrap_or_default();
        if main.len() > CARD - 2_000 {
            main.truncate(header);
            main.push_str("<p>Open the full part to see the notes and filing links.</p>");
        }
        let end = text.floor_char_boundary((CARD - 1_000 - main.len()).min(text.len()));
        text.truncate(end);
        let _ = write!(
            main,
            r#"<pre class="exact"><span>{text}</span></pre><p class="more"><a href="?all=1{cursor}">Show all of this part</a></p>"#
        );
    } else {
        let _ = write!(main, r#"<pre class="exact"><span>{text}</span></pre>"#);
        if let Some(cursor) = saved.cursor {
            let _ = write!(
                main,
                r#"<p class="more"><a href="?all=1&amp;cursor={}">Continue reading</a></p>"#,
                tagless(&cursor)
            );
        }
    }
    main.push_str("</article>");
    Ok(phone::shell(
        200,
        &chat.title,
        "",
        if full { 2 * WHOLE } else { 0 },
        &main,
    ))
}

pub(super) async fn delete(State(app): AppRef, Path(id): Path<Id>, request: Request) -> Response {
    let run = async {
        let (parts, form) = submitted(&app, request).await?;
        let caller = person(&app, &parts)
            .await?
            .ok_or(ErrorCode::Unauthenticated)?;
        let path = format!("/saved/{id}/delete");
        if form.action != "delete" || !csrf_valid(&app, &holder(&caller), &path, &form.csrf) {
            return Err(ErrorCode::Forbidden);
        }
        let input = Input::SavedDelete(Box::new(zack_proto::SavedDeleteInput {
            id,
            expected: form.rev.ok_or(ErrorCode::InvalidInput)?,
        }));
        match phone::write(&app, &caller, &form, input).await {
            Ok(_) => Ok(redirect("/wiki/saved")),
            Err(ErrorCode::StaleRevision) => Ok(notice(
                409,
                "The chat changed",
                "Reload the chat before deleting it.",
            )),
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(home::unread)
}

/// References in shared prose are labels, never permission to read the chat.
#[derive(Default)]
pub(super) struct Links(std::collections::HashMap<Id, Id>);

fn references(text: &str) -> impl Iterator<Item = (usize, usize, Id)> + '_ {
    text.match_indices(['s', '/']).filter_map(move |(at, _)| {
        let rest = &text[at..];
        let prefix = ["source:", "/wiki/saved/"]
            .into_iter()
            .find(|p| rest.starts_with(p))?;
        let end = at + prefix.len() + 36;
        let id = text.get(at + prefix.len()..end)?.parse().ok()?;
        Some((at, end, id))
    })
}

impl Links {
    pub(super) async fn load(
        tx: &mut Tx<'_>,
        caller: &Caller,
        markdown: &str,
        facts: &[zack_proto::Fact],
    ) -> Result<Self, ErrorCode> {
        let texts = std::iter::once(markdown).chain(
            facts
                .iter()
                .flat_map(|f| [f.text.as_str(), f.source.as_deref().unwrap_or_default()]),
        );
        let ids: Vec<_> = texts.flat_map(references).map(|(_, _, id)| id).collect();
        zack_core::saved::addresses(tx, caller.principal, &ids)
            .await
            .map(Self)
    }

    pub(super) fn path(&self, text: &str) -> Option<String> {
        let (0, end, id) = references(text).next()? else {
            return None;
        };
        (end == text.len() && self.0.contains_key(&id)).then(|| format!("/wiki/saved/{id}"))
    }

    pub(super) fn prose(&self, escaped: String) -> String {
        if self.0.is_empty() {
            return escaped;
        }
        let mut result = String::new();
        let mut last = 0;
        for (at, end, id) in references(&escaped) {
            if self.0.contains_key(&id) {
                result.push_str(&escaped[last..at]);
                let _ = write!(
                    result,
                    r#"<a href="/wiki/saved/{id}">{}</a>"#,
                    &escaped[at..end]
                );
                last = end;
            }
        }
        result.push_str(&escaped[last..]);
        result
    }
}
