//! The SSH key of a person: they enter it themself, and an admin who is somebody else confirms its
//! fingerprint. `zack_vault::ssh` holds both rules, this is their page.
use super::*;
use zack_proto::KeySshInput;

const PATH: &str = "/ssh-key";

struct Key {
    id: Id,
    rev: i64,
    actor: Id,
    name: String,
    public_key: String,
    fingerprint: String,
    by: Option<String>,
}
async fn stored(app: &App, caller: &Caller) -> Result<Vec<Key>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(
        "SELECT k.id,k.rev,k.actor_id,a.name,k.public_key,k.fingerprint,v.name AS by FROM actor_public_keys k
         JOIN actors a ON a.workspace_id=k.workspace_id AND a.id=k.actor_id
         LEFT JOIN actors v ON v.workspace_id=k.workspace_id AND v.id=k.verified_by
         WHERE k.workspace_id=$1 AND k.archived_at IS NULL AND a.kind='human' AND a.enabled
           AND a.archived_at IS NULL AND (k.actor_id=$2 OR $3 AND k.verified_by IS NULL)
         ORDER BY k.actor_id<>$2,a.name,k.updated_at DESC,k.id LIMIT 100",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(caller.admin)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let key = |r: sqlx::postgres::PgRow| Key {
        id: r.get("id"),
        rev: r.get("rev"),
        actor: r.get("actor_id"),
        name: r.get("name"),
        public_key: r.get("public_key"),
        fingerprint: r.get("fingerprint"),
        by: r.get("by"),
    };
    Ok(rows.into_iter().map(key).collect())
}
async fn page_for(
    app: &App,
    caller: &Caller,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let keys = stored(app, caller).await?;
    let me = caller.principal.actor;
    let token = csrf(app, &holder(caller), PATH);
    let mine = keys.iter().find(|key| key.actor == me);
    let mut main = format!(
        "<div class=\"bar\"><p><a href=\"/\">{}</a></p></div><section class=\"card\">{}<h1>{}</h1><p>{}</p>",
        t!("agents.back_to_home"),
        note(message),
        t!("trust.your_ssh_key"),
        t!("trust.the_public_key_others_use")
    );
    match mine {
        Some(key) => {
            let state = match &key.by {
                Some(by) => t!("trust.confirmed_by", by = cut(by, 80)),
                None => t!("trust.not_confirmed_yet").into(),
            };
            let _ = write!(
                main,
                "<dl><dt>{}</dt><dd><code>{}</code></dd><dt>{}</dt><dd>{state}</dd></dl>",
                t!("trust.fingerprint"),
                esc(&key.fingerprint),
                t!("agents.state")
            );
        }
        None => {
            let _ = write!(main, "<p>{}</p>", t!("trust.you_have_not_added_one"));
        }
    }
    let _ = write!(
        main,
        "<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><label class=\"f\">{w0}<textarea class=\"t\" name=\"key\" rows=\"3\" maxlength=\"4000\" placeholder=\"ssh-ed25519 …\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required>{}</textarea></label><button class=\"p\" name=\"action\" value=\"save\">{w1}</button></form></section>",
        mine.map_or_else(Id::new_v4, |key| key.id),
        mine.map_or(0, |key| key.rev),
        mine.map_or(String::new(), |key| esc(&key.public_key)),
        w0 = t!("trust.public_key"),
        w1 = t!("keys.save_key")
    );
    let mut rows = Bounded::new(20_000);
    for key in keys
        .iter()
        .filter(|key| key.actor != me && key.by.is_none())
    {
        let piece = format!(
            "<li><form class=\"bar\" method=\"post\"><p><b>{}</b><small><code>{}</code></small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><button name=\"action\" value=\"confirm\">{}</button></form></li>",
            cut(&key.name, 80),
            esc(&key.fingerprint),
            key.id,
            key.rev,
            t!("trust.confirm")
        );
        if !rows.push(&piece) {
            break;
        }
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>{}</h2><p>{}</p><ul class=\"rows\">{}</ul></section>",
            t!("trust.keys_to_confirm"),
            t!("trust.ask_each_person"),
            rows.html
        );
    }
    Ok(layout(
        status,
        t!("trust.your_ssh_key"),
        " class=\"wide\"",
        &main,
    ))
}
pub(super) async fn show(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            Some(caller) => page_for(&app, &caller, 200, None).await,
            None => Ok(home::front(PATH).show(&app, &parts, 200, None)),
        }
    };
    run.await.unwrap_or_else(failed)
}

#[derive(serde::Deserialize)]
struct Sent {
    csrf: String,
    action: String,
    id: Id,
    rev: i64,
    #[serde(default)]
    key: String,
}
pub(super) async fn save(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, sent) = submitted_as::<Sent>(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(PATH));
        };
        if !csrf_valid(&app, &holder(&caller), PATH, &sent.csrf) {
            return page_for(&app, &caller, 403, Some(t!("trust.this_page_was_open"))).await;
        }
        if sent.key.contains("PRIVATE KEY") {
            return page_for(&app, &caller, 400, Some(t!("trust.that_was_a_private_key"))).await;
        }
        let verified = match sent.action.as_str() {
            "save" => false,
            "confirm" => true,
            _ => return Err(ErrorCode::InvalidInput),
        };
        let (actor, public_key) = if verified {
            // What is confirmed is what the page showed, which `rev` vouches for.
            let keys = stored(&app, &caller).await?;
            let Some(key) = keys.into_iter().find(|key| key.id == sent.id) else {
                return page_for(&app, &caller, 409, Some(t!("trust.this_changed_while"))).await;
            };
            (key.actor, key.public_key)
        } else {
            // Saving what is there already must not take its confirmation away. The name behind a key
            // is not part of it.
            let same = |key: &Key| {
                key.id == sent.id
                    && key
                        .public_key
                        .split(' ')
                        .take(2)
                        .eq(sent.key.split_whitespace().take(2))
            };
            let keys = stored(&app, &caller).await?;
            if keys.iter().any(|key| key.by.is_some() && same(key)) {
                return Ok(redirect(PATH));
            }
            (caller.principal.actor, sent.key.trim().to_owned())
        };
        let input = Input::KeySsh(Box::new(KeySshInput {
            id: sent.id,
            expected: Rev::new(sent.rev)?,
            actor,
            public_key,
            verified,
        }));
        let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
        let once = format!("page:{}", Id::new_v4());
        let deadline = Deadline::now() + DEADLINE;
        let source = api::Source::Rest(None);
        match api::run(&app, &caller, op, input, Some(once), deadline, source).await {
            Ok(_) => Ok(redirect(PATH)),
            Err(ErrorCode::InvalidInput) => {
                page_for(&app, &caller, 400, Some(t!("trust.no_public_key"))).await
            }
            Err(ErrorCode::StaleRevision | ErrorCode::InvalidTransition) => {
                page_for(&app, &caller, 409, Some(t!("trust.this_changed_while"))).await
            }
            Err(ErrorCode::Forbidden) => {
                page_for(&app, &caller, 403, Some(t!("trust.somebody_else_has_to"))).await
            }
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
