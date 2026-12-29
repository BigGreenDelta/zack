//! Where a person stores a key and says who may use, add and approve the keys of a collection.
//! The app opens this page, since the sign-in it saves in a file proves nobody who decides about
//! keys.
use super::*;
use std::collections::{HashMap, HashSet};
use zack_proto::{
    KeyCollectionInput, KeyExtendInput, KeyName, KeyRevokeInput, KeySetInput, KeyUse,
};
use zack_vault::store::{MAY_CHANGE, OPENS};

const PATH: &str = "/keys";
const COLLECTIONS: &str = "/keys/collections";
const USE: &str = "/keys/use";
const INTRO: Words = Words(|| {
    intro(
        t!("keys.sign_in_to_add_a"),
        t!("keys.keys_are_stored_from_the"),
    )
});
const SIGN_IN: SignIn = SignIn {
    path: PATH,
    intro: INTRO,
    front: false,
    kept: String::new(),
};

/// Says that the key is on its way. The page works without it.
const SAVING: &str = r#"const w=document.currentScript.dataset;addEventListener("submit",e=>{const b=e.submitter;if(b?.value==="save"){b.textContent=w.saving;b.ariaBusy="true"}});addEventListener("pageshow",()=>{const b=document.querySelector("[aria-busy]");if(b){b.textContent=w.save;b.ariaBusy=null}})"#;
static WITH_SAVING: LazyLock<HeaderValue> = LazyLock::new(|| policy_with(SAVING));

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
const WAYS: [(&str, &str); 4] = [
    ("bearer", "Bearer token"),
    ("basic_user", "User name, without a password"),
    ("basic_password", "Password of a user"),
    ("header", "Its own header"),
];
/// The folded part of the form. Left empty, the key works as every key did before.
fn used(typed: &Form, replace: bool) -> String {
    let mut out = format!(
        "<details{}><summary>{w0}</summary><label class=\"f\">{w1}<input class=\"t\" name=\"host\" value=\"{}\" placeholder=\"api.stripe.com\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"253\"></label><p class=\"fine\">{w2}</p><label class=\"f\">{w3}<select class=\"t\" name=\"place\">",
        if anywhere(typed) { "" } else { " open" },
        cut(&typed.host, 253),
        w0 = t!("keys.where_may_it_be_used"),
        w1 = t!("keys.host"),
        w2 = t!(
            "keys.with_a_host_zack_sends",
            t = if replace {
                t!("keys.left_empty_a_host_that")
            } else {
                t!("keys.left_empty_agents_receive_the")
            }
        ),
        w3 = t!("keys.how_it_is_sent")
    );
    for (place, label) in WAYS {
        let label = worded(label);
        let on = if place == typed.place {
            " selected"
        } else {
            ""
        };
        let _ = write!(out, "<option value=\"{place}\"{on}>{label}</option>");
    }
    let _ = write!(
        out,
        "</select></label><label class=\"f\">{w0}<input class=\"t\" name=\"with\" value=\"{}\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" maxlength=\"128\"></label></details>",
        cut(&typed.with, 128),
        w0 = t!("keys.user_or_header_name_if")
    );
    out
}
/// Nobody touched the folded part.
fn anywhere(form: &Form) -> bool {
    let empty = form.host.trim().is_empty() && form.with.trim().is_empty();
    empty && matches!(form.place.as_str(), "" | "bearer")
}
/// What the folded part says, or an error when it makes no sense.
fn typed_use(form: &Form) -> Result<Option<KeyUse>, ErrorCode> {
    if anywhere(form) {
        return Ok(None);
    }
    let host = form.host.trim().to_ascii_lowercase();
    // An address copied from a browser names the host as well.
    let host = host.trim_start_matches("https://").trim_end_matches('/');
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

/// Somebody who has rights in a collection.
#[derive(serde::Deserialize)]
struct Also {
    name: String,
    handle: String,
    human: bool,
    /// The person an agent works for.
    of: Option<String>,
    own: bool,
    you: bool,
    adds: bool,
    approves: bool,
}
impl Also {
    fn label(&self) -> String {
        if self.you {
            return "you".into();
        }
        let whose = match &self.of {
            _ if self.own => t!("html.your_agent").into(),
            Some(of) => t!("html.s_agent", of = cut(of, 30)),
            None => String::new(),
        };
        format!(
            "{} (@{}{whose})",
            cut(&self.name, 40),
            cut(&self.handle, 40)
        )
    }
}
/// A collection this person may write to, and everybody who has rights in it.
struct Place {
    slug: String,
    who: Vec<Also>,
    /// Nobody is left who could approve its keys.
    closed: bool,
    two: bool,
}
impl Place {
    /// What others can do with the keys in it, escaped. No agent replaces a key.
    fn others(&self) -> String {
        if self.closed {
            return format!(
                "<small>{w0}</small>",
                w0 = t!("keys.closed_because_nobody_is_left")
            );
        }
        let mut lines = vec![];
        let mut line = |label: &str, who: Vec<&Also>| {
            // One collection never takes the room of the whole page.
            const NAMES: usize = 6;
            if who.is_empty() {
                return;
            }
            let mut names: Vec<_> = who.iter().take(NAMES).map(|a| a.label()).collect();
            if who.len() > NAMES {
                names.push(t!("keys.and_more", who = who.len() - NAMES));
            }
            lines.push(format!("<small>{label}: {}</small>", names.join(", ")));
        };
        let others = || self.who.iter().filter(|a| !a.you);
        line(
            t!("keys.can_replace_keys"),
            others().filter(|a| a.adds && a.human).collect(),
        );
        line(t!("keys.can_ask_for_keys"), others().collect());
        let approvers: Vec<_> = self.who.iter().filter(|a| a.approves).collect();
        if approvers.iter().any(|a| !a.you) {
            line(t!("keys.approves"), approvers);
        }
        if self.two {
            lines.push(format!(
                "<small>{}</small>",
                t!("trust.two_people_must_say")
            ));
        }
        if lines.is_empty() {
            return format!(
                "<small>{w0}</small>",
                w0 = t!("keys.nobody_else_can_replace_its")
            );
        }
        lines.concat()
    }
}
/// The collections this person may write to, `first` before the others, and how many there are.
async fn collections(
    app: &App,
    caller: &Caller,
    first: &str,
) -> Result<(Vec<Place>, i64), ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(&format!(
        "SELECT c.slug,c.two_yeses,count(*) OVER () AS total,who.list,
           NOT EXISTS(SELECT FROM actors h WHERE {OPENS}) AS closed FROM key_collections c
         CROSS JOIN LATERAL (SELECT coalesce(jsonb_agg(jsonb_build_object('name',a.name,'handle',a.handle,
             'human',a.kind='human','of',o.name,'own',coalesce(a.owner_id=$2,false),'you',a.id=$2,
             'adds',a.id=c.owner_id OR a.id=ANY(c.writers),'approves',a.id=ANY(c.approvers))
             ORDER BY a.id<>$2,a.kind<>'human',a.handle),'[]') AS list
           FROM actors a LEFT JOIN actors o ON o.workspace_id=a.workspace_id AND o.id=a.owner_id
           WHERE a.workspace_id=$1 AND a.id=ANY(c.owner_id||c.visible_to||c.writers||c.approvers)
             AND a.enabled AND a.archived_at IS NULL
             AND (o.id IS NULL OR (o.enabled AND o.archived_at IS NULL))) who
         WHERE c.workspace_id=$1 AND c.archived_at IS NULL AND (c.owner_id=$2 OR $2=ANY(c.writers))
         ORDER BY c.slug<>$3,c.slug LIMIT 100"
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .bind(first)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let total = rows.first().map_or(0, |r| r.get("total"));
    let place = |r: sqlx::postgres::PgRow| {
        Ok(Place {
            slug: r.get("slug"),
            closed: r.get("closed"),
            two: r.get("two_yeses"),
            who: serde_json::from_value(r.get("list")).map_err(|_| ErrorCode::Unavailable)?,
        })
    };
    let all = rows
        .into_iter()
        .map(place)
        .collect::<Result<_, ErrorCode>>()?;
    Ok((all, total))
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

/// A collection this person decides about, by the rule of the vault: their own, or one they may
/// take over.
struct Mine {
    id: Id,
    rev: i64,
    slug: String,
    purpose: String,
    sees: Vec<Id>,
    adds: Vec<Id>,
    approves: Vec<Id>,
    two: bool,
}
async fn mine(app: &App, caller: &Caller, first: &str) -> Result<Vec<Mine>, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(&format!(
        "SELECT id,rev,slug,purpose,visible_to,writers,approvers,two_yeses FROM key_collections c
         WHERE workspace_id=$1 AND archived_at IS NULL AND {MAY_CHANGE}
         ORDER BY slug<>$3,slug LIMIT 100"
    ))
    .bind(p.workspace)
    .bind(p.actor)
    .bind(first)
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
        two: r.get("two_yeses"),
    };
    Ok(rows.into_iter().map(row).collect())
}

/// The room for the collections to choose from and for the own ones, in bytes.
const PLACES: usize = 14_000;
const OWN: usize = 8_000;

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
    let (all, mut unlisted) = collections(app, caller, &typed.collection).await?;
    let mut out = format!(
        "<h1>{w0}</h1>{}<form method=\"post\" action=\"{PATH}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\">",
        note(message),
        csrf(app, &holder(caller), PATH),
        w0 = t!("keys.add_key")
    );
    if all.is_empty() {
        out.push_str(&format!(
            "<p>{w0}</p>",
            w0 = t!("keys.you_have_no_key_collection")
        ));
        let _ = write!(
            out,
            "<a class=\"p\" href=\"{COLLECTIONS}\">{w0}</a>",
            w0 = t!("keys.new_collection")
        );
    } else {
        out.push_str(&format!(
            "<fieldset class=\"pick\"><legend>{w0}</legend>",
            w0 = t!("keys.collection")
        ));
        if !typed.collection.is_empty() && all[0].slug != typed.collection {
            let _ = write!(
                out,
                "<p class=\"fine\">{w0}</p>",
                w0 = t!(
                    "keys.you_cannot_store_keys_in",
                    collection = cut(&typed.collection, 60)
                )
            );
        }
        let mut rows = Bounded::new(PLACES);
        for (n, place) in all.iter().enumerate() {
            // A name that is not there chooses nothing, so no key ends up somewhere else.
            let on = n == 0 && (typed.collection.is_empty() || place.slug == typed.collection);
            let row = format!(
                "<label class=\"c\"><input type=\"radio\" name=\"collection\" value=\"{0}\" required{1}><span><b>{0}</b>{2}</span></label>",
                esc(&place.slug),
                match place.closed {
                    true => " disabled",
                    false if on => " checked",
                    false => "",
                },
                place.others()
            );
            if !rows.push(&row) {
                break;
            }
            unlisted -= 1;
        }
        out.push_str(&rows.html);
        let _ = write!(
            out,
            "</fieldset><label class=\"f\">{w0}<input class=\"t\" name=\"name\" value=\"{}\" placeholder=\"MAIL_API_KEY\" autocomplete=\"off\" autocapitalize=\"characters\" spellcheck=\"false\" required maxlength=\"180\"></label><label class=\"f\">{w1}<input class=\"t\" type=\"password\" name=\"value\" autocomplete=\"off\" required maxlength=\"8192\"></label>",
            cut(&typed.name, 180),
            w0 = t!("contacts.name_2"),
            w1 = t!("keys.value")
        );
        if let Some(version) = replace {
            let _ = write!(
                out,
                "<label class=\"c\"><input type=\"checkbox\" name=\"rev\" value=\"{version}\"><span>{w0}</span></label>",
                w0 = t!("keys.replace_the_stored_value_agents")
            );
        }
        out.push_str(&used(typed, replace.is_some()));
        out.push_str(&format!("<p class=\"fine\">{w0}</p><button class=\"p\" name=\"action\" value=\"save\">{w1}</button>", w0 = t!("keys.nobody_can_read_the_value"), w1 = t!("keys.save_key")));
    }
    let _ = write!(out, "{}</form>", signed_in_as(caller));
    out.push_str(&ending(app, caller).await?);
    let mine = mine(app, caller, &typed.collection).await?;
    if !mine.is_empty() {
        out.push_str(&format!(
            "<h2>{w0}</h2><ul class=\"rows\">",
            w0 = t!("keys.your_collections")
        ));
        let mut rows = Bounded::new(OWN);
        for c in &mine {
            let row = format!(
                "<li><a href=\"{COLLECTIONS}?change={0}\"><span><b>{0}</b><small>{1}</small></span><span class=\"chip\">{w0}</span></a></li>",
                esc(&c.slug),
                cut(&c.purpose, 100),
                w0 = t!("keys.change")
            );
            if !rows.push(&row) {
                unlisted = unlisted.max(1);
                break;
            }
        }
        out.push_str(&rows.html);
        out.push_str("</ul>");
    }
    if unlisted > 0 {
        let _ = write!(
            out,
            "<form action=\"{PATH}\"><label class=\"f\">{w0}<input class=\"t\" name=\"collection\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required maxlength=\"180\"></label><button>{w1}</button></form>",
            w0 = t!("keys.some_collections_are_not_listed"),
            w1 = t!("keys.show")
        );
    }
    if !all.is_empty() || !mine.is_empty() {
        let _ = write!(
            out,
            "<p class=\"more\"><a href=\"{COLLECTIONS}\">{w0}</a></p>",
            w0 = t!("keys.new_collection")
        );
    }
    let _ = write!(
        out,
        "<p class=\"more\"><a href=\"{USE}\">{w2}</a></p>{BACK}<script data-saving=\"{w0}\" data-save=\"{w1}\">{SAVING}</script>",
        w0 = t!("keys.saving"),
        w1 = t!("keys.save_key"),
        w2 = t!("trust.keys_in_use")
    );
    let mut page = page(status, t!("keys.add_key"), &out);
    let policy = WITH_SAVING.clone();
    page.headers_mut()
        .insert(header::CONTENT_SECURITY_POLICY, policy);
    Ok(page)
}

pub(super) async fn get(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        match person(&app, &parts).await? {
            None => Ok(SIGN_IN.show(&app, &parts, 200, None)),
            Some(caller) => {
                let saved = query(&parts, "saved").and_then(|key| key.parse::<KeyName>().ok());
                if let Some(key) = saved
                    && let (places, _) = collections(&app, &caller, key.parts().0).await?
                    && places.first().is_some_and(|p| p.slug == key.parts().0)
                    && version(&app, &caller, &key).await?.is_some()
                {
                    let body = format!(
                        "<h1>{w0}</h1><p><code>{}{key}</code> {w1}</p><p><a href=\"{PATH}?collection={}\">{w2}</a></p>{BACK}",
                        super::mark::known(key.parts().1),
                        key.parts().0,
                        w0 = t!("keys.key_saved"),
                        w1 = t!("keys.is_in_the_vault_agents"),
                        w2 = t!("keys.add_another_key")
                    );
                    return Ok(page(200, t!("keys.key_saved"), &body));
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
        t!("keys.change_collection")
    } else {
        t!("keys.new_collection")
    };
    let (mut rows, mut shown) = (String::new(), vec![]);
    for m in &members {
        let mut row = String::new();
        let who = match &m.of {
            _ if m.id == me => t!("keys.you").to_owned(),
            _ if m.own => t!("keys.your_agent").to_owned(),
            Some(of) => t!("keys.s_agent", of = cut(of, 60)),
            None => t!("keys.person").to_owned(),
        };
        let _ = write!(
            row,
            "<fieldset class=\"who\"><legend><b>{}</b> @{}, {who}</legend>",
            cut(&m.name, 60),
            cut(&m.handle, 60)
        );
        for (right, label) in RIGHTS {
            let label = worded(label);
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
                "<label class=\"f\">{w0}<input class=\"t\" name=\"name\" value=\"{}\" placeholder=\"{w1}\" autocomplete=\"off\" autocapitalize=\"none\" spellcheck=\"false\" required maxlength=\"60\"></label>",
                cut(was("name").unwrap_or_default(), 60),
                w0 = t!("contacts.name_2"),
                w1 = t!("keys.payments")
            );
        }
    }
    let purpose = was("purpose").unwrap_or(now.map_or("", |c| &c.purpose));
    let purpose = esc(purpose);
    if purpose.len() <= PURPOSE {
        let _ = write!(
            out,
            "<label class=\"f\">{w0}<textarea class=\"t\" name=\"purpose\" rows=\"1\" maxlength=\"4000\">{purpose}</textarea></label>",
            w0 = t!("keys.what_the_keys_are_for")
        );
    }
    out.push_str(&format!(
        "<p class=\"fine\">{w0}</p>",
        w0 = t!("keys.whoever_may_ask_still_needs")
    ));
    let on = match (typed, now) {
        (Some(typed), _) => typed.contains_key("two"),
        (None, now) => now.is_some_and(|c| c.two),
    };
    let _ = write!(
        out,
        "<div class=\"pick\"><label class=\"c\"><input type=\"checkbox\" name=\"two\" value=\"1\"{}><span><b>{}</b><small>{}</small></span></label></div>",
        if on { " checked" } else { "" },
        t!("trust.two_people_must_say"),
        t!("trust.each_request_then_needs")
    );
    out.push_str(&rows);
    if left > 0 {
        let _ = write!(
            out,
            "<p class=\"fine\">{w0}</p>",
            w0 = t!("keys.more_are_not_listed_here", left = left)
        );
    }
    let button = if now.is_some() {
        t!("keys.save_changes")
    } else {
        t!("keys.make_collection")
    };
    let _ = write!(
        out,
        "<button class=\"p\" name=\"action\" value=\"save\">{button}</button></form><p class=\"back\"><a href=\"{PATH}\">{w0}</a></p>",
        w0 = t!("keys.back_to_keys")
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
        let mine = mine(&app, &caller, slug).await?;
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
        if field("action") == "end" {
            return agree(&app, &caller, id, field("rev"), field("csrf")).await;
        }
        let rev: i64 = field("rev").parse().map_err(|_| ErrorCode::InvalidInput)?;
        let mine = mine(&app, &caller, field("name")).await?;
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
            let text = t!("keys.this_page_was_open_too_2");
            return again(403, text, Some(&typed)).await;
        }
        let slug = match now {
            Some(c) => c.slug.clone(),
            None if field("name").chars().any(|c| c.is_ascii_alphanumeric()) => {
                auth::handle(field("name"))
            }
            None => {
                let text = t!("keys.enter_a_name_with_letters_2");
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
            two_yeses: Some(typed.contains_key("two")),
        };
        if input.two_yeses == Some(true) && input.approvers.len() < 2 {
            return again(400, t!("trust.at_least_two_people"), Some(&typed)).await;
        }
        if !only_people(&app, &caller, &input.approvers).await? {
            let text = t!("keys.at_least_one_person_has");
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
                let text = t!("keys.there_is_a_collection_with");
                again(409, text, Some(&typed)).await
            }
            // What was typed belongs to an older version, so the page shows the current one.
            Err(ErrorCode::StaleRevision) => {
                let text = t!("keys.this_collection_changed_while_the");
                again(409, text, None).await
            }
            Err(code @ ErrorCode::Unavailable) => Err(code),
            Err(ErrorCode::IdempotencyConflict) => {
                let text = t!("keys.this_form_was_sent_already_2");
                again(409, text, Some(&typed)).await
            }
            Err(ErrorCode::InvalidInput) if typed.contains_key("two") => {
                again(400, t!("trust.at_least_two_people"), Some(&typed)).await
            }
            Err(code) => {
                let text = t!("keys.zack_could_not_save_this");
                again(code.http_status(), text, Some(&typed)).await
            }
        }
    };
    run.await.unwrap_or_else(failed)
}
/// The collections whose rule of two yeses somebody wants to end, for the people who can agree and
/// for the one who asked.
async fn ending(app: &App, caller: &Caller) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(
        "SELECT c.id,c.rev,c.slug,c.end_asked_by=$2 AS mine,a.name FROM key_collections c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.end_asked_by
         WHERE c.workspace_id=$1 AND c.archived_at IS NULL AND c.two_yeses
           AND c.end_asked_at>now()-interval '1 hour' AND (c.end_asked_by=$2 OR $2=ANY(c.approvers))
         ORDER BY c.slug LIMIT 20",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let mut out = String::new();
    for row in &rows {
        let slug = cut(row.get("slug"), 60);
        if row.get("mine") {
            let _ = write!(
                out,
                "<p role=\"status\">{}</p>",
                t!("trust.you_want_one_yes", slug = format!("<b>{slug}</b>"))
            );
            continue;
        }
        let _ = write!(
            out,
            "<form method=\"post\" action=\"{COLLECTIONS}\"><input type=\"hidden\" name=\"csrf\" value=\"{}\"><input type=\"hidden\" name=\"id\" value=\"{}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><p>{}</p><button name=\"action\" value=\"end\">{}</button></form>",
            csrf(app, &holder(caller), COLLECTIONS),
            row.get::<Id, _>("id"),
            row.get::<i64, _>("rev"),
            t!(
                "trust.wants_one_yes",
                name = cut(row.get("name"), 80),
                slug = format!("<b>{slug}</b>")
            ),
            t!("trust.agree")
        );
    }
    Ok(out)
}
/// The second person agrees that one yes is enough from now on.
async fn agree(
    app: &Arc<App>,
    caller: &Caller,
    id: Id,
    rev: &str,
    token: &str,
) -> Result<Response, ErrorCode> {
    if !csrf_valid(app, &holder(caller), COLLECTIONS, token) {
        return Err(ErrorCode::Forbidden);
    }
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let row = sqlx::query(
        "SELECT slug,purpose,visible_to,writers,approvers FROM key_collections
         WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL AND $3=ANY(approvers)",
    )
    .bind(p.workspace)
    .bind(id)
    .bind(p.actor)
    .fetch_optional(&mut *tx)
    .await
    .map_err(db)?
    .ok_or(ErrorCode::NotFound)?;
    drop(tx);
    let input = Input::KeyCollection(Box::new(KeyCollectionInput {
        id,
        expected: Rev::new(rev.parse().map_err(|_| ErrorCode::InvalidInput)?)?,
        slug: row.get("slug"),
        purpose: row.get("purpose"),
        visible_to: row.get("visible_to"),
        writers: row.get("writers"),
        approvers: row.get("approvers"),
        two_yeses: Some(false),
    }));
    let once = format!("page:{}", hex::encode(sha256(token.as_bytes())));
    match send(app, caller, input, once).await {
        Ok(()) => Ok(redirect(PATH)),
        Err(ErrorCode::StaleRevision | ErrorCode::Forbidden) => Ok(super::notice(
            409,
            t!("trust.nothing_was_changed"),
            t!("trust.this_was_taken_back"),
        )),
        Err(code) => Err(code),
    }
}
/// One operation of the signed-in person.
async fn send(
    app: &Arc<App>,
    caller: &Caller,
    input: Input,
    once: String,
) -> Result<(), ErrorCode> {
    let op = operation(input.name()).ok_or(ErrorCode::Unavailable)?;
    let deadline = Deadline::now() + DEADLINE;
    let source = api::Source::Rest(None);
    api::run(app, caller, op, input, Some(once), deadline, source)
        .await
        .map(|_| ())
}

// Keys in use

/// The keys that run on this person's computers now, each with where else they could take it. `only`
/// is one request, for its card.
pub(super) async fn in_use(
    app: &App,
    caller: &Caller,
    only: Option<Id>,
) -> Result<String, ErrorCode> {
    let p = caller.principal;
    let mut tx = app.scoped(p.workspace, p.actor).await?;
    let rows = sqlx::query(
        "SELECT l.id,l.rev,l.refs,l.expires_at,l.target_connection_id AS at,a.name,coalesce(c.host,c.device_label) AS place,
                b.two_yeses OR rights.two AS two,rights.approves,rights.ends,
                (SELECT coalesce(jsonb_agg(jsonb_build_array(ka.name,coalesce(kc.host,kc.device_label)) ORDER BY k.id),'[]')
                 FROM key_leases k JOIN connections kc ON kc.workspace_id=k.workspace_id AND kc.id=k.target_connection_id
                 JOIN actors ka ON ka.workspace_id=k.workspace_id AND ka.id=k.target_actor_id
                 WHERE k.workspace_id=$1 AND k.root_id=l.id AND k.id<>l.id AND k.state='active'
                   AND k.revoked_at IS NULL AND k.expires_at>now()) AS also
         FROM key_leases l
         JOIN actors a ON a.workspace_id=l.workspace_id AND a.id=l.target_actor_id
         JOIN connections c ON c.workspace_id=l.workspace_id AND c.id=l.target_connection_id
         JOIN key_batches b ON b.workspace_id=l.workspace_id AND b.id=l.batch_id
         CROSS JOIN LATERAL (SELECT coalesce(bool_or(kc.two_yeses),false) AS two,
             coalesce(bool_and(coalesce($2=ANY(kc.approvers),false)),false) AS approves,
             coalesce(bool_or(kc.owner_id=$2 OR $2=ANY(kc.approvers)),false) AS ends
           FROM jsonb_array_elements(l.refs) r LEFT JOIN key_collections kc ON kc.workspace_id=$1
             AND kc.slug=split_part(r->>'ref','/',1) AND kc.archived_at IS NULL) rights
         WHERE l.workspace_id=$1 AND l.id=l.root_id AND l.state='active' AND l.revoked_at IS NULL
           AND l.archived_at IS NULL AND l.expires_at>now() AND $2 IN (a.id,a.owner_id)
           AND ($3::uuid IS NULL OR l.batch_id=$3)
         ORDER BY l.expires_at,l.id LIMIT 20",
    )
    .bind(p.workspace)
    .bind(p.actor)
    .bind(only)
    .fetch_all(&mut *tx)
    .await
    .map_err(db)?;
    let token = csrf(app, &holder(caller), USE);
    let mut out = Bounded::new(12_000);
    for row in &rows {
        let lease: Id = row.get("id");
        let refs: Vec<KeyRef> =
            serde_json::from_value(row.get("refs")).map_err(|_| ErrorCode::Unavailable)?;
        let names: Vec<_> = refs.iter().map(|key| key.r#ref.to_string()).collect();
        let ends: Time = row.get("expires_at");
        let day = ends.format("%b %-d").to_string();
        let until = t!(
            "trust.until",
            time = format!("{}{}", worded(&day), ends.format(", %H:%M UTC"))
        );
        let mut places: Vec<(String, String)> =
            serde_json::from_value(row.get("also")).map_err(|_| ErrorCode::Unavailable)?;
        places.insert(0, (row.get("name"), row.get("place")));
        let places: Vec<_> = places
            .iter()
            .map(|(name, place)| t!("trust.on", name = name, place = place))
            .collect();
        let mut buttons = String::new();
        // Two people agreed to one computer, so another one is a new question for both.
        if row.get("approves") && !row.get::<bool, _>("two") {
            for there in elsewhere(&mut tx, caller, lease).await? {
                let _ = write!(
                    buttons,
                    "<button name=\"to\" value=\"{}\">{}</button>",
                    there.get::<Id, _>("id"),
                    t!(
                        "trust.also_on",
                        name = cut(there.get("name"), 60),
                        place = cut(there.get("place"), 60)
                    )
                );
            }
        }
        if row.get("ends") {
            let _ = write!(
                buttons,
                "<button name=\"to\" value=\"stop\">{}</button>",
                t!("trust.stop")
            );
        }
        let piece = format!(
            "<li><form class=\"bar\" method=\"post\" action=\"{USE}\"><p><b>{}</b><small>{} · {until}</small></p><input type=\"hidden\" name=\"csrf\" value=\"{token}\"><input type=\"hidden\" name=\"lease\" value=\"{lease}\"><input type=\"hidden\" name=\"rev\" value=\"{}\"><input type=\"hidden\" name=\"card\" value=\"{}\">{buttons}</form></li>",
            cut(&names.join(", "), 200),
            cut(&places.join(", "), 300),
            row.get::<i64, _>("rev"),
            only.map(|id| id.to_string()).unwrap_or_default()
        );
        if !out.push(&piece) {
            break;
        }
    }
    Ok(match out.html.is_empty() {
        true => String::new(),
        false => format!("<ul class=\"rows\">{}</ul>", out.html),
    })
}
/// This person's other computers that could use the keys of a lease: signed in now, with a key of
/// their own as proof, for somebody who may ask for these keys anyway.
async fn elsewhere(
    tx: &mut Tx<'_>,
    caller: &Caller,
    lease: Id,
) -> Result<Vec<sqlx::postgres::PgRow>, ErrorCode> {
    sqlx::query(
        "SELECT c.id,a.id AS actor,a.name,coalesce(c.host,c.device_label) AS place FROM connections c
         JOIN actors a ON a.workspace_id=c.workspace_id AND a.id=c.actor_id
         JOIN token_families f ON f.workspace_id=c.workspace_id AND f.connection_id=c.id
         JOIN key_leases l ON l.workspace_id=c.workspace_id AND l.id=$3
         JOIN connections here ON here.workspace_id=l.workspace_id AND here.id=l.target_connection_id
         WHERE c.workspace_id=$1 AND $2 IN (a.id,a.owner_id) AND a.enabled AND a.archived_at IS NULL
           AND c.revoked_at IS NULL AND c.archived_at IS NULL AND octet_length(c.proof_public_key)>0
           AND c.client_id<>'zack-app' AND f.revoked_at IS NULL AND f.expires_at>now()
           AND coalesce(c.host,c.device_label)<>coalesce(here.host,here.device_label)
           AND NOT EXISTS(SELECT FROM key_leases k WHERE k.workspace_id=$1 AND k.root_id=l.id
             AND k.target_connection_id=c.id AND k.state='active' AND k.revoked_at IS NULL AND k.expires_at>now())
           AND NOT EXISTS(SELECT FROM jsonb_array_elements(l.refs) r WHERE NOT EXISTS(
             SELECT FROM key_collections kc WHERE kc.workspace_id=$1 AND kc.archived_at IS NULL
               AND kc.slug=split_part(r->>'ref','/',1)
               AND a.id=ANY(kc.owner_id||kc.visible_to||kc.writers||kc.approvers)))
         ORDER BY coalesce(c.last_used_at,c.created_at) DESC,c.id LIMIT 5",
    )
    .bind(caller.principal.workspace)
    .bind(caller.principal.actor)
    .bind(lease)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}
pub(super) async fn using(State(app): AppRef, request: Request) -> Response {
    let (parts, _) = request.into_parts();
    let run = async {
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(home::front(USE).show(&app, &parts, 200, None));
        };
        let list = in_use(&app, &caller, None).await?;
        let list = match list.is_empty() {
            true => format!("<p>{}</p>", t!("trust.no_key_is_in_use")),
            false => list,
        };
        let main = format!(
            "<div class=\"bar\"><p><a href=\"{PATH}\">{}</a></p></div><section class=\"card\"><h1>{}</h1><p>{}</p>{list}</section>",
            t!("keys.back_to_keys"),
            t!("trust.keys_in_use"),
            t!("trust.a_key_can_come_along")
        );
        Ok(layout(
            200,
            t!("trust.keys_in_use"),
            " class=\"wide\"",
            &main,
        ))
    };
    run.await.unwrap_or_else(failed)
}
pub(super) async fn using_post(State(app): AppRef, request: Request) -> Response {
    let run = async {
        let (parts, typed) = submitted_as::<Typed>(&app, request).await?;
        let Some(caller) = person(&app, &parts).await? else {
            return Ok(redirect(USE));
        };
        let field = |name: &str| typed.get(name).map_or("", String::as_str);
        if !csrf_valid(&app, &holder(&caller), USE, field("csrf")) {
            return Err(ErrorCode::Forbidden);
        }
        let wrong = |_| ErrorCode::InvalidInput;
        let id: Id = field("lease").parse().map_err(wrong)?;
        let expected = Rev::new(field("rev").parse().map_err(|_| ErrorCode::InvalidInput)?)?;
        let to = field("to");
        let input = if to == "stop" {
            Input::KeyRevoke(Box::new(KeyRevokeInput { id, expected }))
        } else {
            let connection: Id = to.parse().map_err(wrong)?;
            let p = caller.principal;
            let mut tx = app.scoped(p.workspace, p.actor).await?;
            let there = elsewhere(&mut tx, &caller, id).await?;
            let there = there
                .iter()
                .find(|row| row.get::<Id, _>("id") == connection);
            let actor = there.ok_or(ErrorCode::NotFound)?.get("actor");
            Input::KeyExtend(Box::new(KeyExtendInput {
                id,
                expected,
                target: Target { actor, connection },
                minutes: None,
            }))
        };
        let once = format!("page:{id}:{to}:{}", Id::new_v4());
        match send(&app, &caller, input, once).await {
            Ok(()) => Ok(match field("card").parse::<Id>() {
                Ok(card) => redirect(&format!("/approve/{card}")),
                Err(_) => redirect(USE),
            }),
            Err(ErrorCode::Unavailable) => Err(ErrorCode::Unavailable),
            Err(_) => Ok(super::notice(
                409,
                t!("trust.nothing_was_changed"),
                t!("trust.this_key_ended"),
            )),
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
            let text = t!("keys.this_page_was_open_too");
            return show(&app, &caller, &form, 403, Some(text), None).await;
        }
        if form.action == "signout" {
            return Ok(sign_out(&app, &caller, PATH).await);
        }
        let name = format!("{}/{}", form.collection, key_name(&form.name));
        let (Ok(key), Some(value)) = (name.parse::<KeyName>(), value) else {
            let text = t!("keys.enter_a_name_with_letters");
            return show(&app, &caller, &form, 400, Some(text), None).await;
        };
        if value.expose().is_empty() {
            let text = t!("keys.enter_a_value_nothing_was");
            return show(&app, &caller, &form, 400, Some(text), None).await;
        }
        let Ok(r#use) = typed_use(&form) else {
            let text = t!("keys.enter_a_host_such_as");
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
                    Some(_) => t!("keys.exists_already_nothing_was_changed", key = key),
                    None => t!("keys.changed_nothing_was_saved_try", key = key),
                };
                return show(&app, &caller, &form, 409, Some(&text), version).await;
            }
            Err(ErrorCode::Forbidden) => (403, t!("keys.you_may_not_add_keys")),
            Err(ErrorCode::InvalidInput) => (400, t!("keys.zack_cannot_send_this_value")),
            Err(ErrorCode::IdempotencyConflict) => (409, t!("keys.this_form_was_sent_already")),
            Err(code) => (code.http_status(), t!("keys.zack_could_not_save_the")),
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
