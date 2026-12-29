//! Two records of the same customer become one, and two again.
//!
//! The one that stays keeps its id and everything it says, and gets what it does not have. Whatever
//! pointed at the other one points at it. The other one is archived as it was, so taking a merge back
//! is putting the pointers back, except where somebody changed something since.
use super::{companies, deals, links};
use crate::access::{Viewer, accountable, cited, db, json, object, refuse, unjson, visible, wrong};
use crate::sync::{Audience, Frame, bump_epoch, diff};
use crate::{Call, Tx, contacts, human_of, projects::guard};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::collections::BTreeSet;
use zack_proto::{ErrorCode::*, *};

/// A column that points at a customer.
pub struct Pointer {
    pub table: &'static str,
    pub column: &'static str,
    /// What it points at. `None` for whatever `kind` or `of` beside it says.
    pub to: Option<CrmKind>,
    pub moves: Moves,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moves {
    /// One id.
    One,
    /// A list with room for so many.
    Many(i32),
    /// It has code of its own below.
    Own,
    /// It stays where it is, and this is why.
    Stays(&'static str),
}
const fn p(
    table: &'static str,
    column: &'static str,
    to: Option<CrmKind>,
    moves: Moves,
) -> Pointer {
    Pointer {
        table,
        column,
        to,
        moves,
    }
}
use CrmKind::{Company as Firm, Contact as Person, Deal as Sale};

/// Every column that points at a contact, a company or a deal. A test reads the database and fails
/// for one that nobody named here. The ids inside of views and suggestions are in `inside`.
pub const POINTERS: &[Pointer] = &[
    p("contact_notes", "contacts", Some(Person), Moves::Many(50)),
    p("contact_notes", "contact_id", Some(Person), Moves::One),
    p("contact_notes", "companies", Some(Firm), Moves::Many(50)),
    p("contact_notes", "deals", Some(Sale), Moves::Many(50)),
    p("contacts", "companies", Some(Firm), Moves::Many(20)),
    p("deals", "companies", Some(Firm), Moves::Many(50)),
    p("deals", "contacts", Some(Person), Moves::Many(50)),
    p("issues", "about_contacts", Some(Person), Moves::Many(50)),
    p("issues", "about_companies", Some(Firm), Moves::Many(50)),
    p("issues", "about_deals", Some(Sale), Moves::Many(50)),
    p("visits", "contact_id", Some(Person), Moves::One),
    p("import_links", "id", None, Moves::Own),
    p(
        "import_before",
        "id",
        None,
        Moves::Stays("a run takes back only what is still as it wrote it"),
    ),
    p(
        "import_seen",
        "id",
        None,
        Moves::Stays("a run takes back only what is still as it wrote it"),
    ),
    p(
        "import_rows",
        "is_id",
        None,
        Moves::Stays("a run looks for the record again when it writes"),
    ),
    p(
        "crm_merges",
        "keep_id",
        None,
        Moves::Stays("it says what happened"),
    ),
    p(
        "crm_merges",
        "gone_id",
        None,
        Moves::Stays("it says what happened"),
    ),
    p(
        "memory_entities",
        "object_id",
        None,
        Moves::Stays("every record has its own place in the search"),
    ),
    p(
        "search_sources",
        "object_id",
        None,
        Moves::Stays("every record has its own place in the search"),
    ),
    p(
        "link_mentions",
        "object_id",
        None,
        Moves::Stays("it is about the text of the record itself"),
    ),
];

fn table(of: CrmKind) -> Result<(&'static str, &'static str), ErrorCode> {
    match of {
        Person => Ok(("contact", "contacts")),
        Firm => Ok(("company", "companies")),
        Sale => Ok(("deal", "deals")),
        CrmKind::Task => Err(wrong("of")),
    }
}
/// What is filled where it is empty. Those of one line belong together: they come over as a whole or
/// not at all.
fn gaps(of: CrmKind) -> &'static [&'static [&'static str]] {
    match of {
        Person => &[
            &["project_id"],
            &["owner_id"],
            &["email"],
            &["phone"],
            &["mobile"],
            &["role"],
            &["website"],
            &["linkedin"],
            &["address", "zip", "city", "country"],
            &["source"],
        ],
        Firm => &[
            &["owner_id"],
            &["domain"],
            &["phone"],
            &["website"],
            &["address", "zip", "city", "country"],
            &["about"],
            &["source"],
        ],
        _ => &[
            &["owner_id"],
            &["project_id"],
            &["cents", "currency"],
            &["close_on"],
            &["next"],
            &["about"],
            &["reason"],
            &["source"],
        ],
    }
}
/// How the wire calls a column, for the list of what people wrote by hand.
fn called(column: &str) -> &str {
    column.strip_suffix("_id").unwrap_or(column)
}

type Row = Map<String, Value>;
fn blank(row: &Row, column: &str) -> bool {
    row.get(column).is_none_or(Value::is_null)
}
fn list(row: &Row, column: &str) -> Vec<Value> {
    row.get(column)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn low(v: &Value) -> Option<String> {
    v.as_str().map(str::to_lowercase)
}
fn has(all: &[Value], one: &Value) -> bool {
    all.iter().any(|a| low(a) == low(one))
}
/// Both lists, without what is there twice, in any case of letters.
fn both(keep: &Row, gone: &Row, column: &str, extra: &Value, not: &Value) -> Vec<Value> {
    let mut all: Vec<Value> = vec![];
    for one in list(keep, column)
        .into_iter()
        .chain([extra.clone()])
        .chain(list(gone, column))
    {
        if !one.is_null() && low(&one) != low(not) && !has(&all, &one) {
            all.push(one);
        }
    }
    all
}
/// The lists of a record with the most that each of them holds, as the database has it, and what is in
/// them.
fn lists(of: CrmKind) -> &'static [(&'static str, usize, &'static str)] {
    match of {
        Person => &[
            ("emails", 20, "further addresses"),
            ("companies", 20, "companies"),
            ("labels", 50, "labels"),
        ],
        Firm => &[("domains", 20, "further domains"), ("labels", 50, "labels")],
        _ => &[
            ("companies", 50, "companies"),
            ("contacts", 50, "contacts"),
            ("labels", 50, "labels"),
        ],
    }
}
/// The main address of a record and the list with the others.
fn addresses(of: CrmKind) -> Option<(&'static str, &'static str)> {
    match of {
        Person => Some(("email", "emails")),
        Firm => Some(("domain", "domains")),
        _ => None,
    }
}
/// What the record that stays gets. `gone` fills gaps and replaces nothing.
fn filled(of: CrmKind, keep: &Row, gone: &Row) -> Row {
    let mut new = keep.clone();
    let mut hand: BTreeSet<String> = list(keep, "by_hand")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let theirs: BTreeSet<String> = list(gone, "by_hand")
        .iter()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect();
    let mut take = |new: &mut Row, columns: &[&str]| {
        for column in columns {
            let value = gone.get(*column).cloned().unwrap_or_default();
            let name = called(column).to_owned();
            if !value.is_null() && theirs.contains(&name) {
                hand.insert(name);
            }
            new.insert((*column).to_owned(), value);
        }
    };
    for columns in gaps(of) {
        // Every deal has a currency, so what counts there is the amount.
        let empty = match columns {
            ["cents", ..] => blank(keep, "cents"),
            all => all.iter().all(|c| blank(keep, c)),
        };
        if empty
            && columns.iter().any(|c| !blank(gone, c))
            && !(columns[0] == "cents" && blank(gone, "cents"))
        {
            take(&mut new, columns);
        }
    }
    match of {
        Person => {
            let step = ["next_id", "next_step", "next_on"];
            // An issue as the next step belongs to the project of the contact.
            let fits = blank(gone, "next_id") || new.get("project_id") == gone.get("project_id");
            if step.iter().all(|c| blank(keep, c)) && step.iter().any(|c| !blank(gone, c)) && fits {
                take(&mut new, &step);
            }
            let main = new.get("email").cloned().unwrap_or_default();
            let other = gone.get("email").cloned().unwrap_or_default();
            new.insert(
                "emails".into(),
                both(keep, gone, "emails", &other, &main).into(),
            );
            // The name of the company belongs to the first one that is linked.
            if list(keep, "companies").is_empty()
                && !blank(gone, "company")
                && (blank(keep, "company") || !list(gone, "companies").is_empty())
            {
                take(&mut new, &["company"]);
            }
            new.insert(
                "companies".into(),
                both(keep, gone, "companies", &Value::Null, &Value::Null).into(),
            );
            let no = |row: &Row| row.get("no_mail") == Some(&Value::Bool(true));
            new.insert("no_mail".into(), (no(keep) || no(gone)).into());
        }
        Firm => {
            let main = new.get("domain").cloned().unwrap_or_default();
            let other = gone.get("domain").cloned().unwrap_or_default();
            new.insert(
                "domains".into(),
                both(keep, gone, "domains", &other, &main).into(),
            );
        }
        _ => {
            for column in ["companies", "contacts"] {
                new.insert(
                    column.into(),
                    both(keep, gone, column, &Value::Null, &Value::Null).into(),
                );
            }
        }
    }
    new.insert(
        "labels".into(),
        both(keep, gone, "labels", &Value::Null, &Value::Null).into(),
    );
    let own = |row: &Row| {
        row.get("fields")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default()
    };
    let mut fields = own(keep);
    for (key, value) in own(gone) {
        if fields.get(&key).is_none_or(Value::is_null) {
            if theirs.contains(&format!("fields.{key}")) {
                hand.insert(format!("fields.{key}"));
            }
            fields.insert(key, value);
        }
    }
    new.insert("fields".into(), fields.into());
    // Moments of one row are all written the same way, so the later text is the later moment.
    for column in ["last_at", "contacted_at"] {
        let at = |row: &Row| row.get(column).and_then(Value::as_str).map(str::to_owned);
        new.insert(column.into(), json!(at(keep).max(at(gone))));
    }
    new.insert("by_hand".into(), json!(hand));
    new
}

/// A pointer in one record: what the list was, and what it is now.
#[derive(Serialize, Deserialize)]
struct Moved {
    table: String,
    column: String,
    /// `{id, was, now}`. For one id there is only `id`.
    rows: Vec<Value>,
}
#[derive(Serialize, Deserialize)]
struct Before {
    /// The columns of `keep` that changed.
    was: Row,
    now: Row,
    /// The revision of `gone` once it was archived.
    gone: i64,
    moved: Vec<Moved>,
    /// Contacts whose text for the company followed.
    named: Vec<Id>,
    names: (String, String),
    /// The ids of other programs, as `[source, account, outside]`.
    links: Vec<Value>,
}

struct Pair {
    of: CrmKind,
    kind: &'static str,
    table: &'static str,
    keep: Row,
    gone: Row,
    audience: Audience,
}
fn text<'a>(row: &'a Row, column: &str) -> &'a str {
    row.get(column).and_then(Value::as_str).unwrap_or_default()
}
fn id_of(row: &Row, column: &str) -> Result<Id, ErrorCode> {
    text(row, column).parse().map_err(|_| Unavailable)
}
fn rev_of(row: &Row) -> Result<Rev, ErrorCode> {
    Rev::new(row.get("rev").and_then(Value::as_i64).unwrap_or_default())
}
impl Pair {
    /// Both records, if this viewer may change them.
    async fn load(
        tx: &mut Tx<'_>,
        viewer: &Viewer,
        of: CrmKind,
        keep: Id,
        gone: Id,
    ) -> Result<Self, ErrorCode> {
        let (kind, table) = table(of)?;
        let rows: Vec<Value> = sqlx::query_scalar(&format!(
            "SELECT to_jsonb(k) FROM {table} k WHERE workspace_id=$1 AND id=ANY($2) ORDER BY id FOR UPDATE"
        ))
        .bind(viewer.workspace)
        .bind([keep, gone])
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let mut two = vec![];
        for id in [keep, gone] {
            let row = rows
                .iter()
                .filter_map(Value::as_object)
                .find(|r| text(r, "id") == id.to_string());
            // Somebody else's private record looks missing.
            let row = row.ok_or(NotFound)?;
            if !visible(tx, viewer, kind, id).await? {
                return Err(NotFound);
            }
            if !viewer.human && !blank(row, "owner_id") {
                let owner = accountable(tx, viewer.workspace, id_of(row, "owner_id")?).await?;
                if owner != viewer.owner {
                    return Err(refuse(
                        Forbidden,
                        format!(
                            "An agent merges only what belongs to its own person or to nobody. {} belongs to somebody else.",
                            text(row, "name")
                        ),
                        "Ask them to merge the two.",
                    ));
                }
            }
            two.push(row.clone());
        }
        let (gone, keep) = (two.pop().ok_or(Unavailable)?, two.pop().ok_or(Unavailable)?);
        let scope: Scope = unjson(keep["scope"].clone())?;
        let audience =
            links::circle(tx, viewer.workspace, scope, id_of(&keep, "creator_id")?).await?;
        Ok(Self {
            of,
            kind,
            table,
            keep,
            gone,
            audience,
        })
    }
    fn ids(&self) -> Result<(Id, Id), ErrorCode> {
        Ok((id_of(&self.keep, "id")?, id_of(&self.gone, "id")?))
    }
}
/// The record as everybody reads it, for the history.
async fn told(tx: &mut Tx<'_>, workspace: Id, of: CrmKind, id: Id) -> Result<Value, ErrorCode> {
    match of {
        Person => json(&contacts::stored(tx, workspace, &[id]).await?.pop()),
        Firm => json(&companies::stored(tx, workspace, &[id]).await?.pop()),
        _ => json(&deals::stored(tx, workspace, &[id]).await?.pop()),
    }
}
/// Writes these columns of a record, and says the new revision.
async fn write(
    tx: &mut Tx<'_>,
    workspace: Id,
    table: &str,
    id: Id,
    row: &Row,
) -> Result<i64, ErrorCode> {
    let sets: String = row.keys().map(|c| format!("\"{c}\"=n.\"{c}\",")).collect();
    sqlx::query_scalar(&format!(
        "UPDATE {table} k SET {sets}rev=k.rev+1,updated_at=now() FROM jsonb_populate_record(NULL::{table},$3) n
         WHERE k.workspace_id=$1 AND k.id=$2 RETURNING k.rev"
    ))
    .bind(workspace)
    .bind(id)
    .bind(Value::Object(row.clone()))
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}
pub async fn crm_merge(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmMergeInput,
) -> Result<CrmMergeOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let workspace = viewer.workspace;
    let pair = Pair::load(tx, &viewer, input.of, input.keep, input.gone).await?;
    guard(input.expected, Some(rev_of(&pair.keep)?))?;
    guard(input.gone_expected, Some(rev_of(&pair.gone)?))?;
    for row in [&pair.keep, &pair.gone] {
        if !blank(row, "archived_at") {
            return Err(refuse(
                InvalidTransition,
                format!("{} is archived.", text(row, "name")),
                "Bring it back first.",
            ));
        }
    }
    // What only one person knows must not reach everybody by the way of a merge.
    if text(&pair.keep, "scope") != text(&pair.gone, "scope") {
        return Err(refuse(
            InvalidTransition,
            "One of the two is private and the other one is shared.".into(),
            "Share the private one first, or make both private.",
        ));
    }
    let old = (
        told(tx, workspace, pair.of, input.keep).await?,
        told(tx, workspace, pair.of, input.gone).await?,
    );

    let mut new = filled(pair.of, &pair.keep, &pair.gone);
    for (column, most, what) in lists(pair.of) {
        if list(&new, column).len() > *most {
            return Err(refuse(
                InvalidTransition,
                format!(
                    "Together they have more than {most} {what}, and one record has no room for them."
                ),
                "Take away those that nobody needs, then merge the two.",
            ));
        }
    }
    new.retain(|column, value| pair.keep.get(column) != Some(value));
    let mut before = Before {
        was: new
            .keys()
            .map(|c| (c.clone(), pair.keep.get(c).cloned().unwrap_or_default()))
            .collect(),
        now: new,
        gone: 0,
        moved: vec![],
        named: vec![],
        names: (
            text(&pair.gone, "name").into(),
            text(&pair.keep, "name").into(),
        ),
        links: vec![],
    };
    let mut frame = Frame::default();
    write(tx, workspace, pair.table, input.keep, &before.now).await?;
    let mut away = Row::new();
    away.insert("archived_at".into(), json(&crate::access::now(tx).await?)?);
    before.gone = write(tx, workspace, pair.table, input.gone, &away).await?;

    if pair.of == Firm {
        let sql = "UPDATE contacts SET company=$4 WHERE workspace_id=$1 AND companies[1]=$2 AND lower(company)=lower($3) RETURNING id";
        before.named = rename(
            tx,
            workspace,
            sql,
            input.gone,
            &before.names.0,
            &before.names.1,
        )
        .await?;
    }
    for pointer in POINTERS.iter().filter(|p| p.to == Some(pair.of)) {
        let rows = point(tx, workspace, pointer, input.gone, input.keep, &mut frame).await?;
        if !rows.is_empty() {
            before.moved.push(Moved {
                table: pointer.table.into(),
                column: pointer.column.into(),
                rows,
            });
        }
    }
    for (table, column, path) in inside(pair.table) {
        let rows = rename_inside(
            tx,
            workspace,
            (table, column, &path),
            input.gone,
            input.keep,
            &mut frame,
        )
        .await?;
        if !rows.is_empty() {
            before.moved.push(Moved {
                table: table.into(),
                column: format!("{column}.{}", path.join(".")),
                rows,
            });
        }
    }
    before.links = sqlx::query_scalar(
        "UPDATE import_links SET id=$4,updated_at=now() WHERE workspace_id=$1 AND kind=$2 AND id=$3
         RETURNING jsonb_build_array(source,account,outside_id)",
    )
    .bind(workspace)
    .bind(pair.kind)
    .bind(input.gone)
    .bind(input.keep)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;

    let event = tell(tx, &call, &pair, old, frame).await?;
    sqlx::query("INSERT INTO crm_merges(workspace_id,of,keep_id,gone_id,before,actor_id,event_id) VALUES($1,$2,$3,$4,$5,$6,$7)")
        .bind(workspace)
        .bind(pair.kind)
        .bind(input.keep)
        .bind(input.gone)
        .bind(json(&before)?)
        .bind(viewer.actor)
        .bind(event)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let mut out = CrmMergeOutput {
        contact: None,
        company: None,
        deal: None,
    };
    match pair.of {
        Person => out.contact = contacts::contacts(tx, &viewer, &[input.keep]).await?.pop(),
        Firm => {
            out.company = companies::companies(tx, &viewer, &[input.keep])
                .await?
                .pop()
        }
        _ => out.deal = deals::deals(tx, &viewer, &[input.keep]).await?.pop(),
    }
    Ok(out)
}
async fn rename(
    tx: &mut Tx<'_>,
    workspace: Id,
    sql: &str,
    at: Id,
    from: &str,
    to: &str,
) -> Result<Vec<Id>, ErrorCode> {
    let rows = sqlx::query_scalar(sql)
        .bind(workspace)
        .bind(at)
        .bind(from)
        .bind(to);
    rows.fetch_all(&mut **tx).await.map_err(db)
}
/// One line in the history about both, and everything that a commit about them needs.
async fn tell(
    tx: &mut Tx<'_>,
    call: &Call<'_>,
    pair: &Pair,
    old: (Value, Value),
    mut frame: Frame,
) -> Result<Id, ErrorCode> {
    let workspace = call.auth.workspace;
    let (keep, gone) = pair.ids()?;
    let mut changes = vec![];
    for (id, old) in [(keep, old.0), (gone, old.1)] {
        let now = told(tx, workspace, pair.of, id).await?;
        changes.extend(diff(&object(pair.kind, id), Some(&old), Some(&now)));
        frame.upsert(pair.kind, id, unjson(now["rev"].clone())?);
        let kind = match pair.of {
            Person => EntityKind::Contact,
            Firm => EntityKind::Company,
            _ => EntityKind::Deal,
        };
        crate::backlinks::refresh_in_frame(tx, workspace, &mut frame, vec![(kind, id)]).await?;
    }
    // What is saved for a page can name the one that is gone.
    if cited(tx, workspace, pair.kind, gone).await? {
        bump_epoch(tx, workspace).await?;
    }
    let subjects = vec![object(pair.kind, keep), object(pair.kind, gone)];
    let event = frame.event("crm.merge", subjects, changes, true, pair.audience.clone());
    frame.stage(tx, call.auth).await?;
    Ok(event)
}

/// Whatever pointed at `from` points at `to`.
async fn point(
    tx: &mut Tx<'_>,
    workspace: Id,
    pointer: &Pointer,
    from: Id,
    to: Id,
    frame: &mut Frame,
) -> Result<Vec<Value>, ErrorCode> {
    let Pointer {
        table,
        column,
        moves,
        ..
    } = pointer;
    let marks = if *table == "visits" {
        ""
    } else {
        ",rev=k.rev+1,updated_at=now()"
    };
    let sql = match moves {
        Moves::One => format!(
            "UPDATE {table} k SET {column}=$3{marks} WHERE k.workspace_id=$1 AND k.{column}=$2 AND k.id<>$3 RETURNING k.id,jsonb_build_object('id',k.id)"
        ),
        // In its place, unless the other one is there already.
        Moves::Many(_) => format!(
            "UPDATE {table} k SET {column}=CASE WHEN $3=ANY(o.was) THEN
                 (SELECT array_agg(x ORDER BY at) FROM (SELECT CASE WHEN x=$2 THEN $3 ELSE x END AS x,min(at) AS at
                    FROM unnest(o.was) WITH ORDINALITY u(x,at) GROUP BY 1) d)
                 ELSE array_replace(o.was,$2,$3) END{marks}
             FROM (SELECT id,{column} AS was FROM {table} WHERE workspace_id=$1 AND {column} @> ARRAY[$2::uuid]) o
             WHERE k.workspace_id=$1 AND k.id=o.id RETURNING k.id,jsonb_build_object('id',k.id,'was',o.was,'now',k.{column})"
        ),
        Moves::Own | Moves::Stays(_) => return Ok(vec![]),
    };
    let rows: Vec<(Id, Value)> = sqlx::query_as(&sql)
        .bind(workspace)
        .bind(from)
        .bind(to)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    let (ids, rows): (Vec<Id>, Vec<Value>) = rows.into_iter().unzip();
    news(tx, workspace, table, &ids, frame).await?;
    Ok(rows)
}
/// Computers that keep these records get them again.
async fn news(
    tx: &mut Tx<'_>,
    workspace: Id,
    table: &str,
    ids: &[Id],
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let kind = match table {
        "contacts" => "contact",
        "companies" => "company",
        "deals" => "deal",
        "issues" => "issue",
        // They are read page by page. Older programs keep those that somebody typed.
        "contact_notes" => {
            for note in contacts::stored_notes(tx, workspace, ids)
                .await?
                .iter()
                .filter(|n| n.source.is_none())
            {
                let audience = contacts::note_audience(tx, workspace, note).await?;
                frame.follow("contact_note", note.id, note.rev, audience);
            }
            return Ok(());
        }
        _ => return Ok(()),
    };
    let rows = sqlx::query_as(&format!(
        "SELECT id,rev,scope='private',creator_id FROM {table} WHERE workspace_id=$1 AND id=ANY($2)"
    ))
    .bind(workspace)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    deals::follow(tx, workspace, kind, rows, frame).await
}

/// Both are there again, each with what was its own. What somebody changed since stays as it is now.
pub(crate) async fn undo(tx: &mut Tx<'_>, call: Call<'_>, event: &Event) -> Result<(), ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let workspace = viewer.workspace;
    let row: Option<(Id, String, Id, Id, Value)> = sqlx::query_as(
        "SELECT id,of,keep_id,gone_id,before FROM crm_merges WHERE workspace_id=$1 AND event_id=$2 AND undone_at IS NULL FOR UPDATE",
    )
    .bind(workspace)
    .bind(event.id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let (merge, of, keep, gone, before) = row.ok_or(InvalidTransition)?;
    let before: Before = unjson(before)?;
    let pair = Pair::load(tx, &viewer, unjson(of.into())?, keep, gone).await?;
    if !blank(&pair.keep, "archived_at") {
        return Err(refuse(
            InvalidTransition,
            format!("{} is archived since.", text(&pair.keep, "name")),
            "Bring it back first. If it was merged again, take that back first.",
        ));
    }
    if rev_of(&pair.gone)? != Rev::new(before.gone)? {
        return Err(StaleRevision);
    }
    let old = (
        told(tx, workspace, pair.of, keep).await?,
        told(tx, workspace, pair.of, gone).await?,
    );
    let mut frame = Frame::default();

    if let Some((main, more)) = addresses(pair.of) {
        let mut theirs = list(&pair.gone, more);
        theirs.push(pair.gone.get(main).cloned().unwrap_or_default());
        let theirs: Vec<String> = theirs.iter().filter_map(low).collect();
        let other: Option<String> = sqlx::query_scalar(&format!(
            "SELECT name FROM {} k WHERE workspace_id=$1 AND id<>$2 AND id<>$3 AND archived_at IS NULL AND scope=$4
               AND (scope='workspace' OR {}=$6) AND (lower({main})=ANY($5) OR EXISTS(SELECT FROM unnest({more}) m WHERE lower(m)=ANY($5))) LIMIT 1",
            pair.table,
            human_of!("k.workspace_id", "k.creator_id"),
        ))
        .bind(workspace)
        .bind(keep)
        .bind(gone)
        .bind(text(&pair.gone, "scope"))
        .bind(theirs)
        .bind(viewer.owner)
        .fetch_optional(&mut **tx)
        .await
        .map_err(db)?;
        if let Some(other) = other {
            return Err(refuse(
                InvalidTransition,
                format!("{other} has one of its addresses since."),
                "Take the address away there first.",
            ));
        }
    }
    let back = apart(pair.of, &before, &pair.keep, &pair.gone);
    write(tx, workspace, pair.table, keep, &back).await?;
    let here = Row::from_iter([("archived_at".to_owned(), Value::Null)]);
    write(tx, workspace, pair.table, gone, &here).await?;

    for moved in &before.moved {
        if let Some((column, path)) = moved.column.split_once('.') {
            let path: Vec<&str> = path.split('.').collect();
            let place = (&*moved.table, column, &*path);
            put_back_inside(tx, workspace, place, &moved.rows, (gone, keep), &mut frame).await?;
            continue;
        }
        let Some(pointer) = POINTERS
            .iter()
            .find(|p| p.table == moved.table && p.column == moved.column)
        else {
            continue;
        };
        unpoint(
            tx,
            workspace,
            pointer,
            &moved.rows,
            (gone, keep),
            &mut frame,
        )
        .await?;
    }
    if !before.named.is_empty() {
        sqlx::query("UPDATE contacts SET company=$4 WHERE workspace_id=$1 AND id=ANY($2) AND company=$3 AND companies[1]=$5")
            .bind(workspace)
            .bind(&before.named)
            .bind(&before.names.1)
            .bind(&before.names.0)
            .bind(gone)
            .execute(&mut **tx)
            .await
            .map_err(db)?;
    }
    sqlx::query(
        "UPDATE import_links l SET id=$4,updated_at=now() FROM jsonb_array_elements($5) x WHERE l.workspace_id=$1 AND l.kind=$2 AND l.id=$3
           AND l.source=x->>0 AND l.account=x->>1 AND l.outside_id=x->>2",
    )
    .bind(workspace)
    .bind(pair.kind)
    .bind(keep)
    .bind(gone)
    .bind(Value::Array(before.links))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    sqlx::query("UPDATE crm_merges SET undone_at=now() WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(merge)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    tell(tx, &call, &pair, old, frame).await?;
    Ok(())
}
/// The columns of the record that stayed, without what came to it from the other one. What somebody
/// changed since stays as it is now, but no address stays with both.
fn apart(of: CrmKind, before: &Before, keep: &Row, gone: &Row) -> Row {
    let now_is = |c: &str| {
        let now = before.now.get(c);
        now.is_none_or(|now| keep.get(c) == Some(now))
    };
    // Those that belong together go back together.
    let mut groups: Vec<Vec<&str>> = gaps(of).iter().map(|g| g.to_vec()).collect();
    groups.extend([
        vec!["next_id", "next_step", "next_on"],
        vec!["company", "companies"],
    ]);
    let mut back = before.was.clone();
    back.retain(
        |column, _| match groups.iter().find(|g| g.contains(&&**column)) {
            Some(group) => group.iter().all(|c| now_is(c)),
            None => now_is(column),
        },
    );
    let came = |column: &str| -> Vec<Value> {
        let Some(was) = before.was.get(column) else {
            return vec![];
        };
        let was = was.as_array().cloned().unwrap_or_default();
        let mut all = list(&before.now, column);
        all.retain(|one| !has(&was, one));
        all
    };
    // Somebody changed a list since. What came into it goes all the same.
    for (column, ..) in lists(of) {
        let came = came(column);
        if !back.contains_key(*column) && !came.is_empty() {
            let mut all = list(keep, column);
            all.retain(|one| !has(&came, one));
            back.insert((*column).into(), all.into());
        }
    }
    if let Some((main, more)) = addresses(of).filter(|(main, more)| !now_is(main) || !now_is(more))
    {
        let mut came = came(more);
        came.extend(before.now.get(main).cloned());
        let own = before.was.get(main).cloned().unwrap_or_default();
        came.retain(|one| !one.is_null() && low(one) != low(&own));
        let mut theirs = list(gone, more);
        theirs.extend(gone.get(main).cloned());
        came.retain(|one| has(&theirs, one));
        let mut all = vec![];
        for one in keep.get(main).cloned().into_iter().chain(list(keep, more)) {
            if !one.is_null() && !has(&came, &one) && !has(&all, &one) {
                all.push(one);
            }
        }
        let first = if all.is_empty() {
            Value::Null
        } else {
            all.remove(0)
        };
        back.insert(main.into(), first);
        back.insert(more.into(), all.into());
    }
    if let (Some(was), Some(now)) = (before.was.get("fields"), before.now.get("fields"))
        && !back.contains_key("fields")
    {
        // Somebody wrote another own field since. The ones that came over go all the same.
        let own = keep.get("fields").and_then(Value::as_object);
        let mut fields = own.cloned().unwrap_or_default();
        fields.retain(|key, value| was.get(key).is_some() || now.get(key) != Some(value));
        back.insert("fields".into(), fields.into());
    }
    back
}
/// What became of a record of an import that somebody merged into another one, see [`unmix`].
pub(super) enum Unmixed {
    /// Nobody merged it.
    Never,
    /// Somebody wrote in it before, so it stays part of the other one.
    Stays,
    /// It is gone for good. The other record, if it changed by that, and its revision.
    Gone(Option<(Id, i64)>),
}
/// An import made `id` and left it at `rev`, somebody merged it into another record, and now the import
/// is taken back. The other one stays, without what came to it from there.
pub(super) async fn unmix(
    tx: &mut Tx<'_>,
    workspace: Id,
    of: CrmKind,
    (id, rev): (Id, i64),
) -> Result<Unmixed, ErrorCode> {
    let (_, table) = table(of)?;
    let found: Option<(Id, Id, Value, Value, Value)> = sqlx::query_as(&format!(
        "SELECT m.id,m.keep_id,m.before,to_jsonb(k),to_jsonb(g) FROM crm_merges m JOIN {table} k ON k.workspace_id=$1 AND k.id=m.keep_id
         JOIN {table} g ON g.workspace_id=$1 AND g.id=m.gone_id
         WHERE m.workspace_id=$1 AND m.gone_id=$2 AND m.undone_at IS NULL"
    ))
    .bind(workspace)
    .bind(id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(db)?;
    let Some((merge, keep, before, now, gone)) = found else {
        return Ok(Unmixed::Never);
    };
    let (before, now, gone): (Before, Row, Row) = (unjson(before)?, unjson(now)?, unjson(gone)?);
    // The merge itself was the only change since.
    if before.gone != rev + 1 {
        return Ok(Unmixed::Stays);
    }
    // Nobody can take the merge back any more, or the record would be there again.
    sqlx::query("UPDATE crm_merges SET undone_at=now() WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(merge)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    let mut back = apart(of, &before, &now, &gone);
    back.retain(|column, value| now.get(column) != Some(value));
    if back.is_empty() || !blank(&now, "archived_at") {
        return Ok(Unmixed::Gone(None));
    }
    let rev = write(tx, workspace, table, keep, &back).await?;
    Ok(Unmixed::Gone(Some((keep, rev))))
}

// ---- Ids inside of documents ----

/// Where a document lists customers of a kind by their ids: views of issues, and what somebody
/// suggested and nobody decided about yet.
fn inside(table: &'static str) -> [(&'static str, &'static str, Vec<&'static str>); 3] {
    [
        ("saved_views", "filter", vec!["customers"]),
        ("proposals", "frozen_input", vec!["fields", "about", table]),
        ("proposals", "frozen_input", vec!["patch", "about", table]),
    ]
}
type Inside<'a> = (&'a str, &'a str, &'a [&'a str]);
async fn rename_inside(
    tx: &mut Tx<'_>,
    workspace: Id,
    place: Inside<'_>,
    from: Id,
    to: Id,
    frame: &mut Frame,
) -> Result<Vec<Value>, ErrorCode> {
    let (table, column, path) = place;
    let open = if table == "proposals" {
        "AND state='pending'"
    } else {
        ""
    };
    let rows: Vec<(Id, Vec<Id>)> = sqlx::query_as(&format!(
        "SELECT id,ARRAY(SELECT x::uuid FROM jsonb_array_elements_text({column}#>$2) x) FROM {table}
         WHERE workspace_id=$1 AND {column}#>$2 @> to_jsonb($3::text) {open} ORDER BY id FOR UPDATE"
    ))
    .bind(workspace)
    .bind(path)
    .bind(from.to_string())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut moved = vec![];
    for (id, was) in rows {
        let mut now: Vec<Id> = vec![];
        for one in &was {
            let one = if *one == from { to } else { *one };
            if !now.contains(&one) {
                now.push(one);
            }
        }
        moved.push(json!({"id": id, "was": was, "now": now}));
    }
    let new = moved.iter().map(|m| (&m["id"], &m["now"]));
    store_inside(tx, workspace, place, new.collect(), frame).await?;
    Ok(moved)
}
async fn put_back_inside(
    tx: &mut Tx<'_>,
    workspace: Id,
    place: Inside<'_>,
    moved: &[Value],
    (gone, keep): (Id, Id),
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let (table, column, path) = place;
    let rows: Vec<(Id, Option<Value>)> = sqlx::query_as(&format!(
        "SELECT id,{column}#>$2 FROM {table} WHERE workspace_id=$1 AND id=ANY(ARRAY(SELECT (x->>'id')::uuid FROM jsonb_array_elements($3) x)) FOR UPDATE"
    ))
    .bind(workspace)
    .bind(path)
    .bind(json!(moved))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let (gone, keep) = (json!(gone), json!(keep));
    let mut back = vec![];
    for (id, now) in rows {
        let old = moved.iter().find(|m| m["id"] == json!(id));
        let (Some(old), Some(Value::Array(mut now))) = (old, now) else {
            continue;
        };
        if old["now"] == json!(now) {
            back.push((json!(id), old["was"].clone()));
        } else if let Some(at) = now.iter().position(|one| *one == keep)
            && !now.contains(&gone)
        {
            // Somebody changed it since. Both are named there, if both were.
            let both = old["was"].as_array().is_some_and(|was| was.contains(&keep));
            now.splice(
                at..=at,
                if both {
                    vec![keep.clone(), gone.clone()]
                } else {
                    vec![gone.clone()]
                },
            );
            back.push((json!(id), json!(now)));
        }
    }
    let back = back.iter().map(|(id, list)| (id, list));
    store_inside(tx, workspace, place, back.collect(), frame).await
}
async fn store_inside(
    tx: &mut Tx<'_>,
    workspace: Id,
    (table, column, path): Inside<'_>,
    all: Vec<(&Value, &Value)>,
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    if all.is_empty() {
        return Ok(());
    }
    // A view is its owner's, and a suggestion is between its author and whoever decides about it.
    let (private, whose) = match table {
        "saved_views" => ("k.visibility='private'", "ARRAY[k.owner_id]"),
        _ => ("true", "ARRAY[k.author_id,k.reviewer_id]"),
    };
    let rows: Vec<(Id, i64, bool, Vec<Id>)> = sqlx::query_as(&format!(
        "UPDATE {table} k SET {column}=jsonb_set(k.{column},$2,x->'l'),rev=k.rev+1,updated_at=now() FROM jsonb_array_elements($3) x
         WHERE k.workspace_id=$1 AND k.id=(x->>'i')::uuid RETURNING k.id,k.rev,{private},{whose}"
    ))
    .bind(workspace)
    .bind(path)
    .bind(all.iter().map(|(id, list)| json!({"i": id, "l": list})).collect::<Value>())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (id, rev, private, actors) in rows {
        let audience = if private {
            let mut owners = vec![];
            for actor in &actors {
                owners.push(accountable(tx, workspace, *actor).await?);
            }
            Audience {
                workspace: false,
                owners,
                actors,
            }
        } else {
            Audience::workspace()
        };
        let kind = if table == "proposals" {
            "proposal"
        } else {
            "saved_view"
        };
        frame.follow(kind, id, Rev::new(rev)?, audience);
    }
    Ok(())
}

/// Points back, where it still points at the one that stayed.
async fn unpoint(
    tx: &mut Tx<'_>,
    workspace: Id,
    pointer: &Pointer,
    rows: &[Value],
    (gone, keep): (Id, Id),
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let Pointer {
        table,
        column,
        moves,
        ..
    } = pointer;
    let marks = if *table == "visits" {
        ""
    } else {
        ",rev=k.rev+1,updated_at=now()"
    };
    let sql = match moves {
        Moves::One => format!(
            "UPDATE {table} k SET {column}=$3{marks} FROM jsonb_array_elements($4) x WHERE k.workspace_id=$1 AND k.id=(x->>'id')::uuid AND k.{column}=$2 RETURNING k.id"
        ),
        Moves::Many(most) => format!(
            "UPDATE {table} k SET {column}=CASE WHEN k.{column}=o.now THEN o.was WHEN NOT $2=ANY(o.was) THEN array_replace(k.{column},$2,$3)
                 WHEN cardinality(k.{column})<{most} THEN k.{column}||$3::uuid ELSE k.{column} END{marks}
             FROM (SELECT (x->>'id')::uuid AS id,ARRAY(SELECT e::uuid FROM jsonb_array_elements_text(x->'was') e) AS was,
                 ARRAY(SELECT e::uuid FROM jsonb_array_elements_text(x->'now') e) AS now FROM jsonb_array_elements($4) x) o
             WHERE k.workspace_id=$1 AND k.id=o.id AND $2=ANY(k.{column}) AND NOT $3=ANY(k.{column}) RETURNING k.id"
        ),
        Moves::Own | Moves::Stays(_) => return Ok(()),
    };
    let rows = Value::Array(rows.to_vec());
    let ids: Vec<Id> = sqlx::query_scalar(&sql)
        .bind(workspace)
        .bind(keep)
        .bind(gone)
        .bind(rows)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
    news(tx, workspace, table, &ids, frame).await
}
