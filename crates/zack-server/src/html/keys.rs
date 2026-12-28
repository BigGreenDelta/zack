//! Where a person stores a key and says who may use, add and approve the keys of a collection.
//! The app opens this page, since the sign-in it saves in a file proves nobody who decides about
//! keys.
use super::*;
use std::collections::{HashMap, HashSet};
use zack_proto::{KeyCollectionInput, KeyName, KeySetInput, KeyUse};

const PATH: &str = "/keys";
const COLLECTIONS: &str = "/keys/collections";
const INTRO: &str = "<h1>Sign in to add a key</h1><p>Keys are stored from the browser only.</p>";
const SIGN_IN: SignIn = SignIn {
    path: PATH,
    intro: INTRO,
    front: false,
};

/// `mail api-key` becomes `MAIL_API_KEY`.
fn key_name(text: &str) -> String {
    let mut out = String::new();
    for c in text.trim().to_uppercase().chars() {
        if c.is_ascii_uppercase() || c.is_ascii_digit() {
            out.push(c);
        } else if !out.ends_with('_') {
            out.push('_');
        }
    }
    out.trim_start_matches(|c: char| c.is_ascii_digit() || c == '_')
        .into()
}

/// How Zack can send a key, as the form offers it. The last two need a name.
const PLACES: [(&str, &str); 4] = [
    ("bearer", "Bearer token"),
    ("basic_user", "User name, without a password"),
    ("basic_password", "Password of a user"),
    ("header", "Its own header"),
];
/// The folded part of the form. Left empty, the key works as every key did before.
fn used(typed: &Form, replace: bool) -> String {
    let mut out = format!(
        "<details{}><summary>Where may it be used</summary><label class=\"f\">Host<input class=\"t\" name=\"host\" value=\"{}\" placeholder=\"api.stripe.com\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"253\"></label><p class=\"fine\">With a host, Zack sends the key there itself and agents never see it. {}</p><label class=\"f\">How it is sent<select class=\"t\" name=\"place\">",
        if typed.host.is_empty() { "" } else { " open" },
        cut(&typed.host, 253),
        if replace {
            "Left empty, a host that is stored stays."
        } else {
            "Left empty, agents receive the value."
        }
    );
    for (place, label) in PLACES {
        let on = if place == typed.place {
            " selected"
        } else {
            ""
        };
        let _ = write!(out, "<option value=\"{place}\"{on}>{label}</option>");
    }
    let _ = write!(
        out,
        "</select></label><label class=\"f\">User or header name, if it needs one<input class=\"t\" name=\"with\" value=\"{}\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"128\"></label></details>",
        cut(&typed.with, 128)
    );
    out
}
/// What the folded part says, or an error when it makes no sense.
fn typed_use(form: &Form) -> Result<Option<KeyUse>, ErrorCode> {
    let host = form.host.trim().to_ascii_lowercase();
    // An address copied from a browser names the host as well.
    let host = host.trim_start_matches("https://").trim_end_matches('/');
    if host.is_empty() {
        return Ok(None);
    }
    let place = match form.place.as_str() {
        "" => "bearer".to_owned(),
        place @ ("bearer" | "basic_user") => place.to_owned(),
        place => format!("{place}:{}", form.with.trim()),
    };
    Ok(Some(KeyUse {
        host: host.parse()?,
        place: place.parse()?,
    }))
}

/// The collections this person may write to.
async fn collections(app: &App, caller: &Caller) -> Result<Vec<String>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query_scalar(
        "SELECT slug FROM key_collections WHERE workspace_id=$1 AND archived_at IS NULL
        AND (owner_id=$2 OR $2=ANY(writers)) ORDER BY slug LIMIT 100",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)
}
async fn version(app: &App, caller: &Caller, key: &KeyName) -> Result<Option<i64>, ErrorCode> {
    let p = caller.principal;
    let (slug, name) = key.parts();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    sqlx::query_scalar(
        "SELECT s.current_version FROM secrets s JOIN key_collections c
        ON c.workspace_id=s.workspace_id AND c.id=s.collection_id
        WHERE s.workspace_id=$1 AND c.slug=$2 AND s.name=$3
        AND s.archived_at IS NULL AND c.archived_at IS NULL",
    )
    .bind(p.workspace)
    .bind(slug)
    .bind(name)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)
}

/// A collection this person decides about: their own, or one without an active person for an
/// owner of the workspace. The vault holds the same rule.
struct Mine {
    id: Id,
    rev: i64,
    slug: String,
    purpose: String,
    sees: Vec<Id>,
    adds: Vec<Id>,
    approves: Vec<Id>,
}
async fn mine(app: &App, caller: &Caller) -> Result<Vec<Mine>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(
        "SELECT id,rev,slug,purpose,visible_to,writers,approvers FROM key_collections c
         WHERE workspace_id=$1 AND archived_at IS NULL AND (owner_id=$2
           OR EXISTS(SELECT FROM actors me WHERE me.workspace_id=$1 AND me.id=$2 AND me.role='owner')
             AND NOT EXISTS(SELECT FROM actors o WHERE o.workspace_id=$1 AND o.id=c.owner_id
               AND o.kind='human' AND o.enabled AND o.archived_at IS NULL))
         ORDER BY slug LIMIT 100",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let row = |r: sqlx::postgres::PgRow| Mine {
        id: r.get("id"),
        rev: r.get("rev"),
        slug: r.get("slug"),
        purpose: r.get("purpose"),
        sees: r.get("visible_to"),
        adds: r.get("writers"),
        approves: r.get("approvers"),
    };
    Ok(rows.into_iter().map(row).collect())
}

/// The form with everything that was typed except the value. `replace` is the version that a
/// second try may replace.
async fn show(
    app: &App,
    caller: &Caller,
    typed: &Form,
    status: u16,
    message: Option<&str>,
    replace: Option<i64>,
) -> Result<Response, ErrorCode> {
    let all = collections(app, caller).await?;
    let mut out = format!(
        "<h1>Add key</h1>{}<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">",
        note(message),
        csrf(app, &holder(caller), PATH)
    );
    if all.is_empty() {
        out.push_str("<p>You have no key collection yet. It holds keys that belong together and says who may use them.</p>");
        let _ = write!(
            out,
            "<a class=\"p\" href=\"{COLLECTIONS}\">New collection</a>"
        );
    } else {
        out.push_str(
            "<label class=\"f\">Collection<select class=\"t\" name=\"collection\" required>",
        );
        for slug in &all {
            let on = if *slug == typed.collection {
                " selected"
            } else {
                ""
            };
            let _ = write!(out, "<option{on}>{}</option>", esc(slug));
        }
        let _ = write!(
            out,
            "</select></label><label class=\"f\">Name<input class=\"t\" name=\"name\" value=\"{}\" placeholder=\"MAIL_API_KEY\" autocomplete=\"off\" autocapitalize=\"characters\" spellcheck=\"false\" required maxlength=\"180\"></label><label class=\"f\">Value<input class=\"t\" type=\"password\" name=\"value\" autocomplete=\"off\" required maxlength=\"8192\"></label>",
            cut(&typed.name, 180)
        );
        if let Some(version) = replace {
            let _ = write!(
                out,
                "<label class=\"c\"><input type=\"checkbox\" name=\"rev\" value=\"{version}\"><span>Replace the stored value. Agents that use it now lose their access.</span></label>"
            );
        }
        out.push_str(&used(typed, replace.is_some()));
        out.push_str("<p class=\"fine\">Nobody can read the value back here. Agents ask you before they use it.</p><button class=\"p\" name=\"action\" value=\"save\">Save key</button>");
    }
    let _ = write!(out, "{}</form>", signed_in_as(caller));
    let mine = mine(app, caller).await?;
    if !mine.is_empty() {
        out.push_str("<h2>Your collections</h2><ul class=\"rows\">");
        for c in &mine {
            let _ = write!(
                out,
                "<li><a href=\"{COLLECTIONS}?change={0}\"><span><b>{0}</b><small>{1}</small></span><span class=\"chip\">Change</span></a></li>",
                esc(&c.slug),
                cut(&c.purpose, 100)
            );
        }
        out.push_str("</ul>");
    }
    if !all.is_empty() || !mine.is_empty() {
        let _ = write!(
            out,
            "<p class=\"more\"><a href=\"{COLLECTIONS}\">New collection</a></p>"
        );
    }
    out.push_str(BACK);
    Ok(page(status, "Add key", &out))
}

pub(super) async fn get(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(SIGN_IN.show(&app, &parts, 200, None)),
            Some(caller) => {
                let saved = query(&parts, "saved").and_then(|key| key.parse::<KeyName>().ok());
                if let Some(key) = saved
                    && collections(&app, &caller)
                        .await?
                        .iter()
                        .any(|slug| slug == key.parts().0)
                    && version(&app, &caller, &key).await?.is_some()
                {
                    let body = format!(
                        "<h1>Key saved</h1><p><code>{key}</code> is in the vault. Agents ask before they use it.</p><p><a href=\"{PATH}?collection={}\">Add another key</a></p>{BACK}",
                        key.parts().0
                    );
                    return Ok(page(200, "Key saved", &body));
                }
                let typed = Form {
                    collection: query(&parts, "collection").unwrap_or_default().into(),
                    ..Form::default()
                };
                show(&app, &caller, &typed, 200, None, None).await
            }
        }
    };
    run.await.unwrap_or_else(failed)
}
/// A value that needs no unescaping, or nothing.
fn query<'a>(parts: &'a Parts, name: &str) -> Option<&'a str> {
    let pairs = parts.uri.query()?.split('&');
    pairs
        .filter_map(|pair| pair.split_once('='))
        .find_map(|(key, value)| (key == name).then_some(value))
}

// Collections

struct Member {
    id: Id,
    name: String,
    handle: String,
    human: bool,
    /// The person an agent works for.
    of: Option<String>,
    own: bool,
}
/// More people and agents than this do not fit on one page. The nearest come first.
const MEMBERS: i64 = 60;

/// Who a collection can be shared with: whoever is in it, then this person and their agents, then
/// people, then the agents of others. The number is how many are not listed.
async fn members(
    app: &App,
    caller: &Caller,
    now: Option<&Mine>,
) -> Result<(Vec<Member>, usize), ErrorCode> {
    let p = caller.principal;
    let inside: Vec<Id> = now
        .into_iter()
        .flat_map(|c| [&c.sees, &c.adds, &c.approves])
        .flatten()
        .copied()
        .collect();
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(
        "SELECT a.id,a.name,a.handle,a.kind='human' AS human,o.name AS of,
                coalesce(a.owner_id=$2,false) AS own,count(*) OVER () AS total
         FROM actors a LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id
         WHERE a.workspace_id=$1 AND a.enabled AND a.archived_at IS NULL
           AND (o.id IS NULL OR (o.enabled AND o.archived_at IS NULL))
         ORDER BY a.id<>$2,NOT a.id=ANY($3),a.owner_id IS DISTINCT FROM $2,a.kind<>'human',a.handle
         LIMIT $4",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(inside)
    .bind(MEMBERS)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let total: i64 = rows.first().map_or(0, |r| r.get("total"));
    let list: Vec<_> = rows
        .iter()
        .map(|r| Member {
            id: r.get("id"),
            name: r.get("name"),
            handle: r.get("handle"),
            human: r.get("human"),
            of: r.get("of"),
            own: r.get("own"),
        })
        .collect();
    let left = usize::try_from(total).unwrap_or_default() - list.len();
    Ok((list, left))
}

/// What the form of a collection sends. The rest are its boxes, `see:`, `add:` and `ok:` with an
/// id.
type Typed = HashMap<String, String>;
/// A box for each right. Only people approve.
const RIGHTS: [(&str, &str); 3] = [
    ("see", "May ask for keys"),
    ("add", "May add keys"),
    ("ok", "Approves"),
];
/// A purpose that takes more than this stays out of the form, and stays as it is.
const PURPOSE: usize = 4_000;
/// The room for people and agents, in bytes.
const ROOM: usize = 24_000;

/// `now` is the collection that is changed. `typed` is what a refused form had in it.
async fn edit(
    app: &App,
    caller: &Caller,
    now: Option<&Mine>,
    typed: Option<&Typed>,
    status: u16,
    message: Option<&str>,
) -> Result<Response, ErrorCode> {
    let (members, mut left) = members(app, caller, now).await?;
    let me = caller.principal.actor;
    let was = |name: &str| typed.and_then(|t| t.get(name)).map(String::as_str);
    let title = if now.is_some() {
        "Change collection"
    } else {
        "New collection"
    };
    let (mut rows, mut shown) = (String::new(), vec![]);
    for m in &members {
        let mut row = String::new();
        let who = match &m.of {
            _ if m.id == me => "you".to_owned(),
            _ if m.own => "your agent".to_owned(),
            Some(of) => format!("{}'s agent", cut(of, 60)),
            None => "person".to_owned(),
        };
        let _ = write!(
            row,
            "<fieldset class=\"who\"><legend><b>{}</b> @{}, {who}</legend>",
            cut(&m.name, 60),
            cut(&m.handle, 60)
        );
        for (right, label) in RIGHTS {
            // The owner sees and adds anyway, and no agent approves.
            if right != "ok" && m.id == me || right == "ok" && !m.human {
                continue;
            }
            let on = match (typed, now) {
                (Some(typed), _) => typed.contains_key(&format!("{right}:{}", m.id)),
                (None, Some(c)) => match right {
                    "see" => &c.sees,
                    "add" => &c.adds,
                    _ => &c.approves,
                }
                .contains(&m.id),
                (None, None) => right == "ok" && m.id == me,
            };
            let _ = write!(
                row,
                "<label class=\"c\"><input type=\"checkbox\" name=\"{right}:{}\" value=\"1\"{}><span>{label}</span></label>",
                m.id,
                if on { " checked" } else { "" }
            );
        }
        row.push_str("</fieldset>");
        if rows.len() + row.len() > ROOM {
            left += members.len() - shown.len();
            break;
        }
        rows.push_str(&row);
        shown.push(m.id.to_string());
    }
    let mut out = format!(
        "<h1>{title}</h1>{}<form method=\"post\" action=\"{COLLECTIONS}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><input type=\"hidden\" name=\"shown\" value=\"{}\">",
        note(message),
        csrf(app, &holder(caller), COLLECTIONS),
        now.map_or_else(Id::new_v4, |c| c.id),
        now.map_or(0, |c| c.rev),
        shown.join(",")
    );
    match now {
        Some(c) => {
            let _ = write!(
                out,
                "<p><code>{}</code></p><input type=\"hidden\" name=\"name\" value=\"{0}\">",
                esc(&c.slug)
            );
        }
        None => {
            let _ = write!(
                out,
                "<label class=\"f\">Name<input class=\"t\" name=\"name\" value=\"{}\" placeholder=\"payments\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required maxlength=\"60\"></label>",
                cut(was("name").unwrap_or_default(), 60)
            );
        }
    }
    let purpose = was("purpose").unwrap_or(now.map_or("", |c| &c.purpose));
    let purpose = esc(purpose);
    if purpose.len() <= PURPOSE {
        let _ = write!(
            out,
            "<label class=\"f\">What the keys are for<textarea class=\"t\" name=\"purpose\" rows=\"1\" maxlength=\"4000\">{purpose}</textarea></label>"
        );
    }
    out.push_str("<p class=\"fine\">Whoever may ask still needs a yes for every key, from somebody who approves here.</p>");
    out.push_str(&rows);
    if left > 0 {
        let _ = write!(
            out,
            "<p class=\"fine\">{left} more are not listed here. What they may do stays as it is.</p>"
        );
    }
    let button = if now.is_some() {
        "Save changes"
    } else {
        "Make collection"
    };
    let _ = write!(
        out,
        "<button class=\"p\" name=\"action\" value=\"save\">{button}</button></form><p class=\"back\"><a href=\"{PATH}\">← Back to keys</a></p>"
    );
    Ok(page(status, title, &out))
}

pub(super) async fn collection(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(PATH));
        };
        let Some(slug) = query(&parts, "change") else {
            return edit(&app, &caller, None, None, 200, None).await;
        };
        let mine = mine(&app, &caller).await?;
        let now = mine
            .iter()
            .find(|c| c.slug == slug)
            .ok_or(ErrorCode::NotFound)?;
        edit(&app, &caller, Some(now), None, 200, None).await
    };
    run.await.unwrap_or_else(failed)
}

pub(super) async fn collection_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, typed) = submitted_as::<Typed>(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(PATH));
        };
        let field = |name: &str| typed.get(name).map_or("", String::as_str);
        let id: Id = field("id").parse().map_err(|_| ErrorCode::InvalidInput)?;
        let rev: i64 = field("rev").parse().map_err(|_| ErrorCode::InvalidInput)?;
        let mine = mine(&app, &caller).await?;
        let now = match rev {
            0 => None,
            _ => Some(
                mine.iter()
                    .find(|c| c.id == id)
                    .ok_or(ErrorCode::NotFound)?,
            ),
        };
        let again = async |status, message, typed| {
            edit(&app, &caller, now, typed, status, Some(message)).await
        };
        if !csrf_valid(&app, &holder(&caller), COLLECTIONS, field("csrf")) {
            let text = "This page was open too long. Check it and save again.";
            return again(403, text, Some(&typed)).await;
        }
        let slug = match now {
            Some(c) => c.slug.clone(),
            None if field("name").chars().any(|c| c.is_ascii_alphanumeric()) => {
                auth::handle(field("name"))
            }
            None => {
                let text = "Enter a name with letters or digits.";
                return again(400, text, Some(&typed)).await;
            }
        };
        let shown: HashSet<Id> = field("shown")
            .split(',')
            .filter_map(|id| id.parse().ok())
            .collect();
        // Whoever the page did not list keeps what they have.
        let pick = |right: &str, before: Option<&Vec<Id>>| -> Vec<Id> {
            let kept = before.into_iter().flatten().copied();
            let mut ids: Vec<Id> = kept.filter(|id| !shown.contains(id)).collect();
            let ticked = typed
                .keys()
                .filter_map(|k| k.strip_prefix(right)?.parse::<Id>().ok());
            ids.extend(ticked);
            ids.sort_unstable();
            ids.dedup();
            ids
        };
        let input = KeyCollectionInput {
            id,
            expected: Rev::new(rev)?,
            slug: slug.clone(),
            purpose: match (typed.get("purpose"), now) {
                (Some(text), _) => text
                    .replace("\r\n", "\n")
                    .trim()
                    .chars()
                    .take(4000)
                    .collect(),
                (None, Some(c)) => c.purpose.clone(),
                (None, None) => String::new(),
            },
            visible_to: pick("see:", now.map(|c| &c.sees)),
            writers: pick("add:", now.map(|c| &c.adds)),
            approvers: pick("ok:", now.map(|c| &c.approves)),
        };
        if !only_people(&app, &caller, &input.approvers).await? {
            let text = "At least one person has to approve, and only people can.";
            return again(400, text, Some(&typed)).await;
        }
        let input = Input::KeyCollection(Box::new(input));
        let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
        // The same form sent twice makes one collection.
        let once = format!("page:{}", hex::encode(sha256(field("csrf").as_bytes())));
        let deadline = Deadline::now() + DEADLINE;
        let source = api::Source::Rest(None);
        match api::run(&app, &caller, op, input, Some(once), deadline, source).await {
            Ok(_) => Ok(redirect(&format!("{PATH}?collection={slug}"))),
            Err(ErrorCode::StaleRevision) if now.is_none() => {
                let text = "There is a collection with this name already. Choose another one.";
                again(409, text, Some(&typed)).await
            }
            // What was typed belongs to an older version, so the page shows the current one.
            Err(ErrorCode::StaleRevision) => {
                let text = "This collection changed while the page was open. Here is the current version, nothing was saved.";
                again(409, text, None).await
            }
            Err(code @ ErrorCode::Unavailable) => Err(code),
            Err(ErrorCode::IdempotencyConflict) => {
                let text = "This form was sent already. Check it and save again.";
                again(409, text, Some(&typed)).await
            }
            Err(code) => {
                let text = "Zack could not save this. Nothing was changed.";
                again(code.http_status(), text, Some(&typed)).await
            }
        }
    };
    run.await.unwrap_or_else(failed)
}
/// Somebody has to be able to say yes. An agent never is.
async fn only_people(app: &App, caller: &Caller, ids: &[Id]) -> Result<bool, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let (people, others): (i64, i64) = sqlx::query_as(
        "SELECT count(*) FILTER (WHERE kind='human' AND enabled AND archived_at IS NULL),
                count(*) FILTER (WHERE kind<>'human')
         FROM actors WHERE workspace_id=$1 AND id=ANY($2)",
    )
    .bind(p.workspace)
    .bind(ids)
    .fetch_one(&mut *tx)
    .await
    .map_err(db)?;
    Ok(people > 0 && others == 0)
}

pub(super) async fn post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, mut form) = submitted(&app, request).await?;
        let Some(mut caller) = person(&app, &parts).await? else {
            return Ok(SIGN_IN.post(&app, &parts, &form).await);
        };
        let value = form.value.take();
        if !csrf_valid(&app, &holder(&caller), PATH, &form.csrf) {
            let text = "This page was open too long. Enter the value again.";
            return show(&app, &caller, &form, 403, Some(text), None).await;
        }
        if form.action == "signout" {
            return Ok(sign_out(&app, &caller, PATH).await);
        }
        let name = format!("{}/{}", form.collection, key_name(&form.name));
        let (Ok(key), Some(value)) = (name.parse::<KeyName>(), value) else {
            let text = "Enter a name with letters, digits and _, and a value.";
            return show(&app, &caller, &form, 400, Some(text), None).await;
        };
        if value.expose().is_empty() {
            let text = "Enter a value. Nothing was saved.";
            return show(&app, &caller, &form, 400, Some(text), None).await;
        }
        let Ok(r#use) = typed_use(&form) else {
            let text = "Enter a host such as api.stripe.com, and the user or header name where it needs one. Nothing was saved.";
            return show(&app, &caller, &form, 400, Some(text), None).await;
        };
        let input = Input::KeySet(Box::new(KeySetInput {
            r#ref: key.clone(),
            expected: form.rev.unwrap_or(Rev::ZERO),
            value,
            r#use,
        }));
        // This page is the private channel of the browser. The session was checked above, the
        // value goes straight to the vault, and no answer has it.
        caller.principal.private = true;
        let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
        // The same form sent twice stores one version.
        let once = format!("page:{}", hex::encode(sha256(form.csrf.as_bytes())));
        let deadline = Deadline::now() + DEADLINE;
        let (status, text) = match api::run(
            &app,
            &caller,
            op,
            input,
            Some(once),
            deadline,
            api::Source::Rest(None),
        )
        .await
        {
            // Reloading the page that follows sends nothing again.
            Ok(_) => return Ok(redirect(&format!("{PATH}?saved={key}"))),
            Err(ErrorCode::StaleRevision) => {
                let version = version(&app, &caller, &key).await?;
                let text = match version {
                    Some(_) => format!(
                        "{key} exists already. Nothing was changed. To replace it, tick the box and enter the value again."
                    ),
                    None => format!("{key} changed. Nothing was saved, try again."),
                };
                return show(&app, &caller, &form, 409, Some(&text), version).await;
            }
            Err(ErrorCode::Forbidden) => (403, "You may not add keys to this collection."),
            Err(ErrorCode::InvalidInput) => (
                400,
                "Zack cannot send this value to a host. It needs 8 to 4096 characters on one line, without spaces at its ends.",
            ),
            Err(ErrorCode::IdempotencyConflict) => {
                (409, "This form was sent already. Enter the value again.")
            }
            Err(code) => (
                code.http_status(),
                "Zack could not save the key. Enter the value and try again.",
            ),
        };
        show(&app, &caller, &form, status, Some(text), None).await
    };
    run.await.unwrap_or_else(failed)
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_typed_name_becomes_a_key_name() {
        for (typed, name) in [
            ("mail api-key", "MAIL_API_KEY"),
            (" 2nd  key ", "ND_KEY"),
            ("STRIPE_KEY", "STRIPE_KEY"),
            ("--", ""),
        ] {
            assert_eq!(super::key_name(typed), name);
        }
    }
}
