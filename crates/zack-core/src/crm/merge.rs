//! Two records of the same customer become one, and two again.
//!
//! The one that stays keeps its id and everything it says, and gets what it does not have. Whatever
//! pointed at the other one points at it. The other one is archived as it was, so taking a merge back
//! is putting the pointers back, except where somebody changed something since.
use super::{companies, deals, links};
use crate::access::{Viewer, accountable, cited, db, json, object, refuse, unjson, visible, wrong};
use crate::sync::{Audience, Frame, bump_epoch, diff};
use crate::{Call, Tx, contacts, projects::guard};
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
/// for one that nobody named here.
pub const POINTERS: &[Pointer] = &[
    p("contact_notes", "contacts", Some(Person), Moves::Many(50)),
    p("contact_notes", "contact_id", Some(Person), Moves::One),
    p("contact_notes", "companies", Some(Firm), Moves::Many(50)),
    p("contact_notes", "deals", Some(Sale), Moves::Many(50)),
    p("contacts", "companies", Some(Firm), Moves::Many(20)),
    p("companies", "parent_id", Some(Firm), Moves::One),
    p("deals", "companies", Some(Firm), Moves::Many(50)),
    p("deals", "contacts", Some(Person), Moves::Many(50)),
    p("issues", "about_contacts", Some(Person), Moves::Many(50)),
    p("issues", "about_companies", Some(Firm), Moves::Many(50)),
    p("issues", "about_deals", Some(Sale), Moves::Many(50)),
    p("visits", "contact_id", Some(Person), Moves::One),
    p("import_links", "id", None, Moves::Own),
    p(
        "deal_moves",
        "deal_id",
        Some(Sale),
        Moves::Stays("the way that the other deal took is not the way of this one"),
    ),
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
            &["lifecycle"],
            &["lead"],
            &["source"],
        ],
        Firm => &[
            &["owner_id"],
            &["domain"],
            &["phone"],
            &["website"],
            &["linkedin"],
            &["industry"],
            &["size"],
            &["address", "zip", "city", "country"],
            &["about"],
            &["lifecycle"],
            &["lead"],
            &["source"],
        ],
        _ => &[
            &["owner_id"],
            &["project_id"],
            &["cents", "currency"],
            &["close_on"],
            &["priority"],
            &["kind"],
            &["probability"],
            &["next"],
            &["about"],
            &["reason"],
            &["source"],
        ],
    }
}
/// How the wire calls a column, for the list of what people wrote by hand.
fn called(column: &str) -> &str {
    match column {
        "parent_id" => "parent",
        _ => column.strip_suffix("_id").unwrap_or(column),
    }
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
/// Both lists, without what is there twice, in any case of letters.
fn both(
    keep: &Row,
    gone: &Row,
    column: &str,
    extra: &Value,
    not: &Value,
    most: usize,
) -> Vec<Value> {
    let low = |v: &Value| v.as_str().map(str::to_lowercase);
    let mut all: Vec<Value> = vec![];
    for one in list(keep, column)
        .into_iter()
        .chain([extra.clone()])
        .chain(list(gone, column))
    {
        if !one.is_null() && low(&one) != low(not) && !all.iter().any(|a| low(a) == low(&one)) {
            all.push(one);
        }
    }
    all.truncate(most);
    all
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
                both(keep, gone, "emails", &other, &main, 20).into(),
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
                both(keep, gone, "companies", &Value::Null, &Value::Null, 20).into(),
            );
            let no = |row: &Row| row.get("no_mail") == Some(&Value::Bool(true));
            new.insert("no_mail".into(), (no(keep) || no(gone)).into());
        }
        Firm => {
            let main = new.get("domain").cloned().unwrap_or_default();
            let other = gone.get("domain").cloned().unwrap_or_default();
            new.insert(
                "domains".into(),
                both(keep, gone, "domains", &other, &main, 20).into(),
            );
        }
        _ => {
            for column in ["companies", "contacts"] {
                new.insert(
                    column.into(),
                    both(keep, gone, column, &Value::Null, &Value::Null, 50).into(),
                );
            }
        }
    }
    new.insert(
        "labels".into(),
        both(keep, gone, "labels", &Value::Null, &Value::Null, 50).into(),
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
    /// Views that ask for this record.
    views: Vec<Value>,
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
async fn above(tx: &mut Tx<'_>, workspace: Id, company: Id) -> Result<Vec<Id>, ErrorCode> {
    sqlx::query_scalar(
        "WITH RECURSIVE up(id) AS (SELECT parent_id FROM companies WHERE workspace_id=$1 AND id=$2
           UNION SELECT c.parent_id FROM up JOIN companies c ON c.workspace_id=$1 AND c.id=up.id)
         SELECT id FROM up WHERE id IS NOT NULL",
    )
    .bind(workspace)
    .bind(company)
    .fetch_all(&mut **tx)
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
    if pair.of == Firm {
        let up = above(tx, workspace, input.keep).await?;
        let theirs = pair.gone.get("parent_id").cloned().unwrap_or_default();
        // The other one is somewhere above this one. Then this one takes its place there.
        if up.contains(&input.gone) {
            new.insert("parent_id".into(), theirs);
        } else if blank(&pair.keep, "parent_id")
            && !theirs.is_null()
            && theirs != pair.keep["id"]
            && !above(tx, workspace, input.gone)
                .await?
                .contains(&input.keep)
        {
            new.insert("parent_id".into(), theirs);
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
        views: vec![],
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
    let views: Vec<(Id, i64, Value, bool, Id)> = sqlx::query_as(
        "UPDATE crm_views v SET rules=replace(v.rules::text,$2,$3)::jsonb,rev=v.rev+1,updated_at=now()
         FROM (SELECT id,rules FROM crm_views WHERE workspace_id=$1 AND strpos(rules::text,$2)>0) o WHERE v.workspace_id=$1 AND v.id=o.id
         RETURNING v.id,v.rev,jsonb_build_object('id',v.id,'was',o.rules,'now',v.rules),v.visibility='private',v.owner_id",
    )
    .bind(workspace)
    .bind(input.gone.to_string())
    .bind(input.keep.to_string())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    before.views = follow_views(tx, workspace, views, &mut frame).await?;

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
/// Whoever sees a view hears that it changed.
async fn follow_views(
    tx: &mut Tx<'_>,
    workspace: Id,
    views: Vec<(Id, i64, Value, bool, Id)>,
    frame: &mut Frame,
) -> Result<Vec<Value>, ErrorCode> {
    let mut all = vec![];
    for (id, rev, row, private, owner) in views {
        deals::follow(
            tx,
            workspace,
            "crm_view",
            vec![(id, rev, private, owner)],
            frame,
        )
        .await?;
        all.push(row);
    }
    Ok(all)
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

    // Those that belong together go back together.
    let mut groups: Vec<Vec<&str>> = gaps(pair.of).iter().map(|g| g.to_vec()).collect();
    groups.extend([
        vec!["next_id", "next_step", "next_on"],
        vec!["company", "companies"],
    ]);
    let same = |c: &str| {
        before
            .now
            .get(c)
            .is_none_or(|now| pair.keep.get(c) == Some(now))
    };
    let mut back = before.was.clone();
    back.retain(
        |column, _| match groups.iter().find(|g| g.contains(&&**column)) {
            Some(group) => group.iter().all(|c| same(c)),
            None => same(column),
        },
    );
    if let (Some(was), Some(now)) = (before.was.get("fields"), before.now.get("fields"))
        && !back.contains_key("fields")
    {
        // Somebody wrote another own field since. The ones that came over go all the same.
        let mut fields = pair
            .keep
            .get("fields")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        fields.retain(|key, value| was.get(key).is_some() || now.get(key) != Some(value));
        back.insert("fields".into(), fields.into());
    }
    write(tx, workspace, pair.table, keep, &back).await?;
    let here = Row::from_iter([("archived_at".to_owned(), Value::Null)]);
    write(tx, workspace, pair.table, gone, &here).await?;

    for moved in &before.moved {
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
    let views: Vec<(Id, i64, Value, bool, Id)> = sqlx::query_as(
        "UPDATE crm_views v SET rules=x->'was',rev=v.rev+1,updated_at=now() FROM jsonb_array_elements($2) x
         WHERE v.workspace_id=$1 AND v.id=(x->>'id')::uuid AND v.rules=x->'now' RETURNING v.id,v.rev,'null'::jsonb,v.visibility='private',v.owner_id",
    )
    .bind(workspace)
    .bind(Value::Array(before.views))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    follow_views(tx, workspace, views, &mut frame).await?;
    sqlx::query("UPDATE crm_merges SET undone_at=now() WHERE workspace_id=$1 AND id=$2")
        .bind(workspace)
        .bind(merge)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    tell(tx, &call, &pair, old, frame).await?;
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
