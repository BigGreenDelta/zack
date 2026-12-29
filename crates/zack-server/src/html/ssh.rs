//! The SSH key of a person: they enter it themself, and an admin who is somebody else confirms its
//! fingerprint. `zack_vault::ssh` holds both rules, this is their page.
use super::*;
use zack_proto::KeySshInput;

const PATH: &str = "/ssh-key";

// Every sentence of this page.
const TITLE: &str = "Your SSH key";
const WHAT: &str =
    "The public key others use to let you in on a computer. It opens nothing by itself.";
const CONFIRMED: &str = "Confirmed";
const OPEN: &str =
    "Not confirmed yet. An admin compares the fingerprint with you and confirms it here.";
const NONE: &str = "You have not added one.";
const WRONG: &str =
    "This is no public Ed25519 key. It starts with ssh-ed25519 and is one line. Nothing was saved.";
const TAKEN: &str =
    "This changed while the page was open. Here is the current version, nothing was saved.";
const OLD: &str = "This page was open too long. Check it and try again.";
const NOT_YOU: &str = "Somebody else has to confirm this key. Nothing was changed.";
const PRIVATE: &str =
    "That was a private key. Zack did not keep it. Paste the line from the file that ends in .pub.";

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
        "<div class=\"bar\"><p><a href=\"/\">← Back to home</a></p></div><section class=\"card\">{}<h1>{TITLE}</h1><p>{WHAT}</p>",
        note(message)
    );
    match mine {
        Some(key) => {
            let state = match &key.by {
                Some(by) => format!("{CONFIRMED}, {}", cut(by, 80)),
                None => OPEN.into(),
            };
            let _ = write!(
                main,
                "<dl><dt>Fingerprint</dt><dd><code>{}</code></dd><dt>State</dt><dd>{state}</dd></dl>",
                esc(&key.fingerprint)
            );
        }
        None => {
            let _ = write!(main, "<p>{NONE}</p>");
        }
    }
    let _ = write!(
        main,
        "<form method=\"post\"><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><label class=\"f\">Public key<textarea class=\"t\" name=\"key\" rows=\"3\" maxlength=\"4000\" placeholder=\"ssh-ed25519 …\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required>{}</textarea></label><button class=\"p\" name=\"action\" value=\"save\">Save key</button></form></section>",
        mine.map_or_else(Id::new_v4, |key| key.id),
        mine.map_or(0, |key| key.rev),
        mine.map_or(String::new(), |key| esc(&key.public_key))
    );
    let mut rows = Bounded::new(20_000);
    for key in keys
        .iter()
        .filter(|key| key.actor != me && key.by.is_none())
    {
        let piece = format!(
            "<li><form class=\"bar\" method=\"post\"><p><b>{}</b><small><code>{}</code></small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><button name=\"action\" value=\"confirm\">Confirm</button></form></li>",
            cut(&key.name, 80),
            esc(&key.fingerprint),
            key.id,
            key.rev
        );
        if !rows.push(&piece) {
            break;
        }
    }
    if !rows.html.is_empty() {
        let _ = write!(
            main,
            "<section class=\"card\"><h2>Keys to confirm</h2><p>Ask each person for their fingerprint, by phone or face to face. Confirm only if it is the same.</p><ul class=\"rows\">{}</ul></section>",
            rows.html
        );
    }
    Ok(layout(status, TITLE, " class=\"wide\"", &main))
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
            return page_for(&app, &caller, 403, Some(OLD)).await;
        }
        if sent.key.contains("PRIVATE KEY") {
            return page_for(&app, &caller, 400, Some(PRIVATE)).await;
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
                return page_for(&app, &caller, 409, Some(TAKEN)).await;
            };
            (key.actor, key.public_key)
        } else {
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
            Err(ErrorCode::InvalidInput) => page_for(&app, &caller, 400, Some(WRONG)).await,
            Err(ErrorCode::StaleRevision | ErrorCode::InvalidTransition) => {
                page_for(&app, &caller, 409, Some(TAKEN)).await
            }
            Err(ErrorCode::Forbidden) => page_for(&app, &caller, 403, Some(NOT_YOU)).await,
            Err(code) => Err(code),
        }
    };
    run.await.unwrap_or_else(failed)
}
