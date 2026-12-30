//! From rows to records, a bounded step at a time.
//!
//! The look before a run and the run itself go through [`records`]. The look keeps in the rows what it
//! found out (`is_id`, `does`, `plan`) and writes no record. The run takes the same ids and does the
//! same, so its numbers are the ones that somebody said yes to.
use super::super::{hand, home, notes};
use super::blend::{Here, blend, columns, word};
use super::deals::{self, Ends, Free};
use super::links::{Linked, Links, accounts, link, only, source};
use super::shape::{self, Shaped, To};
use super::{Next, ORDER, Run, finish, setup, values};
use crate::access::{Viewer, db, object, wire};
use crate::contacts::some;
use crate::sync::Frame;
use crate::{
    Tx, company_visible, contact_visible, deal_visible, human_of, issue_visible, note_visible,
};
use serde_json::{Map, Value, json};
use sqlx::Row;
use std::collections::{HashMap, HashSet};
use zack_proto::{ErrorCode::*, same::core as bare, *};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Does {
    New,
    Changed,
    Same,
    LeftOut,
}
impl Does {
    fn word(self) -> &'static str {
        match self {
            Self::New => "new",
            Self::Changed => "changed",
            Self::Same => "same",
            Self::LeftOut => "left_out",
        }
    }
}
/// A row that is next.
pub(super) struct Line {
    pub outside: String,
    place: i64,
    pub data: Map<String, Value>,
    /// What the look before the run said.
    pub is: Option<Id>,
    does: Option<Does>,
    pub plan: Option<Value>,
}
pub(super) struct Done {
    outside: String,
    is: Option<Id>,
    does: Does,
    keys: Vec<String>,
    pub plan: Value,
}
impl Done {
    pub fn out(line: Line) -> Self {
        Self {
            outside: line.outside,
            is: None,
            does: Does::LeftOut,
            keys: vec![],
            plan: json!({}),
        }
    }
    pub fn is(line: Line, id: Id, does: Does) -> Self {
        Self {
            is: Some(id),
            does,
            ..Self::out(line)
        }
    }
}
/// Where the records of a kind are, and what they are called everywhere.
pub(super) fn table(of: ImportKind) -> (&'static str, &'static str) {
    match of {
        ImportKind::Contact => ("contact", "contacts"),
        ImportKind::Company => ("company", "companies"),
        ImportKind::Deal => ("deal", "deals"),
        ImportKind::Note => ("contact_note", "contact_notes"),
        ImportKind::Task => ("issue", "issues"),
        ImportKind::Pipeline => ("crm_pipeline", "crm_pipelines"),
        ImportKind::Field => ("crm_field", "crm_fields"),
    }
}
/// Everybody holds the workspace while a step runs, so none is long.
fn chunk(of: ImportKind) -> i64 {
    match of {
        ImportKind::Note => 500,
        ImportKind::Task => 100,
        _ => 250,
    }
}

pub(super) async fn advance(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
) -> Result<Next, ErrorCode> {
    if run.place.accounts.is_empty() {
        run.place.accounts = accounts(tx, run).await?;
    }
    while let Some(&of) = ORDER.get(run.place.step) {
        let lines = lines(tx, run, of).await?;
        let Some(last) = lines.last().map(|l| l.place) else {
            (run.place.step, run.place.after) = (run.place.step + 1, 0);
            continue;
        };
        let done = match of {
            ImportKind::Field | ImportKind::Pipeline => {
                setup::work(tx, viewer, run, frame, of, lines).await?
            }
            _ => records(tx, viewer, run, frame, of, lines).await?,
        };
        mark(tx, run, of, &done).await?;
        run.place.after = last;
        return Ok(Next::More);
    }
    if run.state == ImportState::Reading {
        run.state = ImportState::Ready;
        return Ok(Next::Rest);
    }
    if !dates(tx, run, frame, run.place.step - ORDER.len()).await? {
        finish(tx, run, ImportState::Done).await?;
        return Ok(Next::Rest);
    }
    Ok(Next::More)
}

async fn lines(tx: &mut Tx<'_>, run: &Run, of: ImportKind) -> Result<Vec<Line>, ErrorCode> {
    let rows = sqlx::query(
        "SELECT outside_id,place,data,is_id,does,plan FROM import_rows
         WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND place>$4 ORDER BY place LIMIT $5",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(run.place.after)
    .bind(chunk(of))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let line = |row: sqlx::postgres::PgRow| Line {
        outside: row.get("outside_id"),
        place: row.get("place"),
        data: match row.get("data") {
            Value::Object(data) => data,
            _ => Map::new(),
        },
        is: row.get("is_id"),
        does: match row.get::<Option<&str>, _>("does") {
            Some("new") => Some(Does::New),
            Some("changed") => Some(Does::Changed),
            Some("same") => Some(Does::Same),
            Some("left_out") => Some(Does::LeftOut),
            _ => None,
        },
        plan: row.get("plan"),
    };
    Ok(rows.into_iter().map(line).collect())
}
async fn mark(
    tx: &mut Tx<'_>,
    run: &mut Run,
    of: ImportKind,
    done: &[Done],
) -> Result<(), ErrorCode> {
    let count = run.count(of);
    for one in done {
        count.done += 1;
        *match one.does {
            Does::New => &mut count.new,
            Does::Changed => &mut count.changed,
            Does::Same => &mut count.same,
            Does::LeftOut => &mut count.left_out,
        } += 1;
    }
    let all = done
        .iter()
        .map(|d| json!({"o": d.outside, "i": d.is, "d": d.does.word(), "k": d.keys, "p": d.plan}));
    sqlx::query(
        "UPDATE import_rows r SET is_id=n.i,does=n.d,keys=n.k,plan=n.p
         FROM jsonb_to_recordset($4) n(o text,i uuid,d text,k text[],p jsonb)
         WHERE r.workspace_id=$1 AND r.run_id=$2 AND r.of=$3 AND r.outside_id=n.o",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(Value::Array(all.collect()))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

// ---- Which record there is which one here ----

/// Of these records the ones that whoever imports sees, archived ones too. True if the run may change
/// it: one for everybody changes what everybody sees, a private one what only this person does.
pub(super) async fn seen(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    of: ImportKind,
    ids: Vec<Id>,
) -> Result<HashMap<Id, bool>, ErrorCode> {
    let (alias, visible) = match of {
        ImportKind::Contact => ("k", contact_visible!()),
        ImportKind::Company => ("c", company_visible!()),
        ImportKind::Deal => ("d", deal_visible!()),
        ImportKind::Task => ("i", issue_visible!()),
        ImportKind::Note => ("n", note_visible!()),
        ImportKind::Field | ImportKind::Pipeline => return Err(Unavailable),
    };
    let private = match of {
        ImportKind::Note => notes::PRIVATE.to_owned(),
        _ => format!("{alias}.scope='private'"),
    };
    let rows: Vec<(Id, bool)> = sqlx::query_as(&format!(
        "SELECT {alias}.id,({private})=$6 FROM {} {alias} WHERE {alias}.workspace_id=$1 AND {alias}.id=ANY($5) AND {visible}",
        table(of).1
    ))
    .bind(run.auth.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ids)
    .bind(run.scope == Scope::Private)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows.into_iter().collect())
}
/// The id of a record here, if somebody wrote one of ours into the table.
fn ours(outside: &str) -> Option<Id> {
    outside.parse().ok()
}

/// What the rows point at.
#[derive(Default)]
struct Refs {
    /// None for a record that is there and cannot be pointed at.
    ids: HashMap<(ImportKind, To), Option<Id>>,
    /// Those of them that everybody sees.
    shared: HashSet<Id>,
}
async fn refs(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    wanted: HashSet<(ImportKind, To)>,
) -> Result<Refs, ErrorCode> {
    let mut out = Refs::default();
    for of in [ImportKind::Company, ImportKind::Contact, ImportKind::Deal] {
        let mine = wanted
            .iter()
            .filter(|(kind, _)| *kind == of)
            .map(|(_, to)| to);
        // How it is called there, and what else says that it is meant, the best first.
        let mine: Vec<(&To, String, Vec<String>)> = mine
            .map(|to| match to {
                To::Id(id) => (to, id.clone(), vec![id.clone(), format!("i:{id}")]),
                To::Name(name) => {
                    let core = bare(name);
                    let id = format!("name:{core}");
                    let ways = vec![format!("n:{name}"), id.clone(), format!("c:{core}")];
                    (to, id, ways)
                }
            })
            .collect();
        if mine.is_empty() {
            continue;
        }
        let ids: Vec<String> = mine.iter().map(|(_, id, _)| id.clone()).collect();
        let keys: Vec<&String> = mine.iter().flat_map(|(.., ways)| ways).collect();
        let staged: Vec<(String, Id)> = sqlx::query_as(
            "SELECT outside_id,is_id FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND outside_id=ANY($4)
               AND is_id IS NOT NULL AND does<>'left_out'
             UNION SELECT key,is_id FROM import_rows CROSS JOIN LATERAL unnest(keys) key
             WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND keys<>'{}' AND keys && $5 AND key=ANY($5)
               AND is_id IS NOT NULL AND does<>'left_out'",
        )
        .bind(run.auth.workspace)
        .bind(run.id)
        .bind(wire(&of))
        .bind(&ids)
        .bind(&keys)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let mut by: HashMap<String, HashSet<Id>> = HashMap::new();
        for (key, id) in staged {
            by.entry(key).or_default().insert(id);
        }
        let linked = link(tx, run, &wire(&of), &ids).await?;
        // One of ours. What this person does not see looks like any other unknown id.
        let named: Vec<Id> = ids.iter().filter_map(|id| ours(id)).collect();
        let named = seen(tx, viewer, run, of, named).await?;
        for (to, id, ways) in &mine {
            // Two with the same name do not say which one is meant.
            let one = |k: &str| {
                by.get(k)
                    .filter(|all| all.len() == 1)
                    .and_then(|all| all.iter().next().copied())
            };
            let found = ways.iter().find_map(|way| one(way));
            let known = || only(&linked, id).map(|l| l.id);
            let named = || ours(id).filter(|id| named.contains_key(id));
            if let Some(found) = found.or_else(known).or_else(named) {
                out.ids.insert((of, (*to).clone()), Some(found));
            }
        }
        // A shared record never points at a private one, and nothing points at what was removed.
        let named: Vec<Id> = out
            .ids
            .iter()
            .filter(|((kind, _), _)| *kind == of)
            .filter_map(|(_, id)| *id)
            .collect();
        let there: Vec<(Id, bool, bool)> = sqlx::query_as(&format!(
            "SELECT k.id,k.scope='workspace',k.archived_at IS NULL AND (k.scope='workspace' OR $3 AND {}=$4)
             FROM {} k WHERE k.workspace_id=$1 AND k.id=ANY($2)",
            human_of!("k.workspace_id", "k.creator_id"),
            table(of).1,
        ))
        .bind(run.auth.workspace)
        .bind(named)
        .bind(run.scope == Scope::Private)
        .bind(viewer.owner)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let hidden: HashSet<Id> = there.iter().filter(|r| !r.2).map(|r| r.0).collect();
        out.shared.extend(there.iter().filter(|r| r.1).map(|r| r.0));
        for id in out.ids.values_mut() {
            *id = id.filter(|id| !hidden.contains(id));
        }
    }
    Ok(out)
}

/// Whose the deals are that the rows point at: the first company of each, or its first person.
async fn of_deals(
    tx: &mut Tx<'_>,
    run: &Run,
    refs: &Refs,
) -> Result<HashMap<Id, (ImportKind, Id)>, ErrorCode> {
    let deals = refs
        .ids
        .iter()
        .filter(|((of, _), _)| *of == ImportKind::Deal);
    let deals: Vec<Id> = deals.filter_map(|(_, id)| *id).collect();
    let mut out = HashMap::new();
    if deals.is_empty() {
        return Ok(out);
    }
    let deals = states(tx, run, ImportKind::Deal, &deals, i64::MAX).await?;
    let ends = |deal: &State, column: &str| -> Vec<Id> {
        let all = deal.flat.get(column).and_then(Value::as_array);
        let all = all.into_iter().flatten().filter_map(Value::as_str);
        all.filter_map(|id| id.parse().ok()).collect()
    };
    for (kind, column) in [
        (ImportKind::Company, "companies"),
        (ImportKind::Contact, "contacts"),
    ] {
        let all: Vec<Id> = deals.values().flat_map(|d| ends(d, column)).collect();
        let gone: Vec<Id> = sqlx::query_scalar(&format!(
            "SELECT id FROM {column} WHERE workspace_id=$1 AND id=ANY($2) AND archived_at IS NOT NULL"
        ))
        .bind(run.auth.workspace)
        .bind(all)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for (id, deal) in &deals {
            let first = ends(deal, column).into_iter().find(|id| !gone.contains(id));
            if let Some(first) = first {
                out.entry(*id).or_insert((kind, first));
            }
        }
    }
    Ok(out)
}

/// Records that share an address, a domain or a name. True if it has a domain of its own.
type Fits = HashMap<String, Vec<(Id, bool)>>;
fn fit(all: &mut Fits, key: String, id: Id, domain: bool) {
    let all = all.entry(key).or_default();
    match all.iter_mut().find(|(held, _)| *held == id) {
        Some(held) => held.1 |= domain,
        None => all.push((id, domain)),
    }
}
/// What the database has, without what this run made itself: of its own rows a run knows the same in the
/// look and when it writes.
async fn fits(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    of: ImportKind,
    keys: &[String],
    first: i64,
) -> Result<Fits, ErrorCode> {
    let mut out = Fits::new();
    if keys.is_empty() {
        return Ok(out);
    }
    let found = match of {
        ImportKind::Contact => "SELECT 'm:'||lower(k.email) AS key,k.id,false AS domain FROM contacts k
               WHERE k.workspace_id=$1 AND lower(k.email)=ANY($4)
             UNION SELECT 'm:'||lower(m),k.id,false FROM contacts k CROSS JOIN LATERAL unnest(k.emails) m
               WHERE k.workspace_id=$1 AND k.emails<>'{}' AND lower(m)=ANY($4)",
        // What a name is without its legal form is not known to the database.
        ImportKind::Company => "SELECT 'n:'||k.name AS key,k.id,k.domain IS NOT NULL AS domain FROM companies k
               WHERE k.workspace_id=$1
             UNION SELECT 'd:'||d,k.id,true FROM companies k CROSS JOIN LATERAL unnest(k.domains||k.domain) d
               WHERE k.workspace_id=$1 AND (k.domain=ANY($4) OR k.domains && $4) AND d=ANY($4)",
        _ => return Ok(out),
    };
    let texts: Vec<&str> = keys.iter().map(|k| &k[2..]).collect();
    let rows: Vec<(String, Id, bool)> = sqlx::query_as(&format!(
        "SELECT f.key,f.id,f.domain FROM ({found}) f JOIN {} k ON k.workspace_id=$1 AND k.id=f.id
         WHERE k.archived_at IS NULL AND k.scope=$2 AND (k.scope='workspace' OR {}=$3)
           AND k.id<>ALL(ARRAY(SELECT is_id FROM import_rows WHERE workspace_id=$1 AND run_id=$5 AND of=$6 AND is_id IS NOT NULL AND does='new'))",
        table(of).1,
        human_of!("k.workspace_id", "k.creator_id"),
    ))
    .bind(run.auth.workspace)
    .bind(wire(&run.scope))
    .bind(viewer.owner)
    .bind(texts)
    .bind(run.id)
    .bind(wire(&of))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let asked: HashSet<&String> = keys.iter().collect();
    for (key, id, domain) in rows {
        let all = match key.strip_prefix("n:") {
            Some(name) => vec![
                format!("n:{}", values::name_key(name)),
                format!("c:{}", bare(name)),
            ],
            None => vec![key],
        };
        for key in all.into_iter().filter(|key| asked.contains(key)) {
            fit(&mut out, key, id, domain);
        }
    }
    // What the rows before are. Among them only the whole name makes two one.
    let keys: Vec<&String> = keys.iter().filter(|k| !k.starts_with("c:")).collect();
    let rows: Vec<(String, Id, bool)> = sqlx::query_as(
        "SELECT DISTINCT key,r.is_id,EXISTS(SELECT FROM unnest(r.keys) d WHERE starts_with(d,'d:'))
         FROM import_rows r CROSS JOIN LATERAL unnest(r.keys) key
         WHERE r.workspace_id=$1 AND r.run_id=$2 AND r.of=$3 AND r.place<$5 AND r.keys<>'{}' AND r.keys && $4 AND key=ANY($4)
           AND r.is_id IS NOT NULL AND r.does<>'left_out'",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(keys)
    .bind(first)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (key, id, domain) in rows {
        fit(&mut out, key, id, domain);
    }
    Ok(out)
}
/// Which record a row is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    One(Id),
    /// None that is here. True if several have its name.
    New(Id, bool),
    Out(ImportWhy),
}
/// By its id, by an address or a domain, and only then by the name.
fn which(line: &Line, shaped: &Shaped, known: &Known, all: &Fits) -> Is {
    let ours = ours(&line.outside).and_then(|id| known.ours.get_key_value(&id));
    if ours.is_some_and(|(_, mine)| !mine) {
        return Is::Out(ImportWhy::OtherScope);
    }
    let ids = |outside: &String| {
        let all = known.linked.get(outside).into_iter().flatten();
        all.map(|l| l.id).collect::<Vec<_>>()
    };
    let mut linked = ours.map_or_else(|| ids(&line.outside), |(id, _)| vec![*id]);
    if linked.is_empty() {
        linked = shaped.merged.iter().flat_map(ids).collect();
        linked.sort_unstable();
        linked.dedup();
    }
    let guess = shaped.weak.contains(&"domain");
    let (strong, names): (Vec<&String>, Vec<&String>) = shaped
        .keys
        .iter()
        .partition(|k| k.starts_with("m:") || k.starts_with("d:") && !guess);
    let own = strong.iter().any(|k| k.starts_with("d:"));
    let has = |key: &String| -> Vec<Id> {
        let found = all.get(key).into_iter().flatten();
        // Two companies with the same name and different domains are two companies.
        let other = |domain: bool| !key.starts_with("d:") && own && domain;
        found
            .filter(|(_, domain)| !other(*domain))
            .map(|(id, _)| *id)
            .collect()
    };
    // Whoever it is has all of them, as far as anybody has them.
    let mut fits: Option<Vec<Id>> = Some(linked).filter(|l| !l.is_empty());
    for all in strong.into_iter().map(has).filter(|all| !all.is_empty()) {
        fits = Some(match fits {
            Some(so_far) => so_far.into_iter().filter(|id| all.contains(id)).collect(),
            None => all,
        });
    }
    if let Some(fits) = fits {
        // Two companies can share a domain. Then the name says which one.
        let named = || {
            let mut named = names.iter().map(|k| all.get(*k).into_iter().flatten());
            named.find_map(|all| {
                let mut all = all.filter(|(id, _)| fits.contains(id));
                all.next().filter(|_| all.next().is_none())
            })
        };
        return match fits[..] {
            [one] => Is::One(one),
            [] => Is::Out(ImportWhy::FitsTwo),
            _ => named().map_or(Is::Out(ImportWhy::FitsTwo), |(id, _)| Is::One(*id)),
        };
    }
    for found in names.into_iter().map(has) {
        match found[..] {
            [] => {}
            [one] => return Is::One(one),
            _ => return Is::New(Id::new_v4(), true),
        }
    }
    Is::New(Id::new_v4(), false)
}
/// What the ids of some rows are here.
struct Known {
    /// As far as the run may change it.
    linked: Linked,
    /// See [`seen`].
    ours: HashMap<Id, bool>,
}

// ---- What is here ----

/// A record as it is after the rows so far.
struct State {
    /// The columns of `blend`, own fields as `fields.key`. With an `id` if there is a record at all.
    flat: Map<String, Value>,
    by_hand: Vec<String>,
    /// In the database, and with which revision.
    rev: Option<i64>,
    gone: bool,
    created: Option<Time>,
    was: Map<String, Value>,
    wrote: Map<String, Value>,
    /// The order of what is new.
    place: i64,
}
fn fresh(of: ImportKind, place: i64) -> State {
    let mut flat = Map::new();
    match of {
        ImportKind::Task => drop(flat.insert("priority".into(), "none".into())),
        ImportKind::Note => drop(flat.insert("text".into(), "".into())),
        _ => {}
    }
    State {
        flat,
        by_hand: vec![],
        rev: None,
        gone: false,
        created: None,
        was: Map::new(),
        wrote: Map::new(),
        place,
    }
}
/// The columns that an import knows, from a whole row.
pub(super) fn flatten(of: ImportKind, mut row: Map<String, Value>) -> Map<String, Value> {
    let mut flat = Map::new();
    if let Some(Value::Object(own)) = row.remove("fields") {
        flat.extend(
            own.into_iter()
                .map(|(key, value)| (format!("fields.{key}"), value)),
        );
    }
    let known = |c: &str| columns(of).contains(&c) || c == "id";
    flat.extend(row.into_iter().filter(|(c, v)| known(c) && !v.is_null()));
    flat
}
async fn states(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    ids: &[Id],
    first: i64,
) -> Result<HashMap<Id, State>, ErrorCode> {
    let rows: Vec<(Id, Value)> = sqlx::query_as(&format!(
        "SELECT k.id,to_jsonb(k) FROM {} k WHERE k.workspace_id=$1 AND k.id=ANY($2)",
        table(of).1
    ))
    .bind(run.auth.workspace)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut out = HashMap::new();
    for (id, row) in rows {
        let Value::Object(row) = row else {
            continue;
        };
        let mut state = fresh(of, 0);
        state.rev = row.get("rev").and_then(Value::as_i64);
        state.gone = row.get("archived_at").is_some_and(|v| !v.is_null());
        state.by_hand = row
            .get("by_hand")
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default();
        state.flat = flatten(of, row);
        out.insert(id, state);
    }
    if run.state == ImportState::Reading {
        // Nothing is written yet, so what earlier rows do to a record is only known from them.
        let rows: Vec<(Id, i64, Value)> = sqlx::query_as(
            "SELECT DISTINCT ON (is_id) is_id,place,plan->'now' FROM import_rows
             WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND is_id=ANY($4) AND place<$5 AND does<>'left_out'
             ORDER BY is_id,place DESC",
        )
        .bind(run.auth.workspace)
        .bind(run.id)
        .bind(wire(&of))
        .bind(ids)
        .bind(first)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for (id, place, now) in rows {
            let state = out.entry(id).or_insert_with(|| fresh(of, place));
            if let Value::Object(now) = now {
                state.flat.extend(now.clone());
                state.wrote = now;
            }
            state.flat.insert("id".into(), json!(id));
        }
    }
    Ok(out)
}

/// What a run does with a row that the look found out something else about. It makes no second one of
/// what somebody made meanwhile, and changes nothing that nobody said yes to.
fn still(id: Id, said: Option<Does>, now: Is, moved: &mut HashMap<Id, Id>) -> Is {
    match (said, now) {
        (Some(Does::New), Is::New(_, several)) => Is::New(id, several),
        (Some(Does::New), Is::One(other)) => {
            moved.insert(id, other);
            now
        }
        (_, Is::One(other)) if other == id => now,
        (_, Is::Out(_)) => now,
        _ => Is::Out(ImportWhy::ChangedSince),
    }
}
/// A line with the id of a record of ours comes from a table that began with it. So everything that no
/// person wrote follows the table.
async fn begun(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    id: Id,
    state: &State,
) -> Result<Map<String, Value>, ErrorCode> {
    if super::settle::owns(of).is_none() {
        return Ok(Map::new());
    }
    let mut seen = state.flat.clone();
    seen.retain(|c, _| !state.by_hand.iter().any(|f| f == word(c)));
    if of == ImportKind::Contact {
        let names: Vec<String> = seen.keys().map(|c| word(c).to_owned()).collect();
        let record = object("contact", id);
        let theirs = hand::spoken(tx, run.auth.workspace, &record, &names).await?;
        seen.retain(|c, _| !theirs.iter().any(|f| f == word(c)));
    }
    Ok(seen)
}

/// Rows of customers, notes and tasks: what each of them is here, and what it changes.
async fn records(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
    of: ImportKind,
    lines: Vec<Line>,
) -> Result<Vec<Done>, ErrorCode> {
    let dry = run.state == ImportState::Reading;
    let kind = wire(&of);
    let sense = setup::sense(tx, run, of).await?;
    let first = lines.first().map_or(0, |l| l.place);
    let all: Vec<(Line, Shaped)> = lines
        .into_iter()
        .map(|line| {
            let shaped = shape::shape(&sense, of, &line.data);
            (line, shaped)
        })
        .collect();
    let wanted = all.iter().flat_map(|(_, s)| &s.refs);
    let wanted = wanted
        .flat_map(|(_, kind, to)| to.iter().map(|to| (*kind, to.clone())))
        .collect();
    let refs = refs(tx, viewer, run, wanted).await?;
    let mut outside: Vec<String> = all.iter().map(|(l, _)| l.outside.clone()).collect();
    outside.extend(all.iter().flat_map(|(_, s)| s.merged.iter().cloned()));
    let mut linked = link(tx, run, &kind, &outside).await?;
    let mut ids: Vec<Id> = linked.values().flatten().map(|l| l.id).collect();
    ids.extend(all.iter().filter_map(|(l, _)| ours(&l.outside)));
    // Somebody may have shared it since, or taken it back for themselves.
    let there = seen(tx, viewer, run, of, ids).await?;
    linked.retain(|_, all| {
        all.retain(|l| there.get(&l.id) == Some(&true));
        !all.is_empty()
    });
    let known = Known {
        linked,
        ours: there,
    };
    let mut keys: Vec<String> = all
        .iter()
        .flat_map(|(_, s)| s.keys.iter().cloned())
        .collect();
    keys.sort();
    keys.dedup();
    let mut fits = fits(tx, viewer, run, of, &keys, first).await?;

    let ends = |shaped: &Shaped, column: &str| -> Vec<Id> {
        let mine = shaped.refs.iter().filter(|(c, ..)| *c == column);
        let mine = mine.flat_map(|(_, kind, to)| to.iter().map(|to| (*kind, to.clone())));
        mine.filter_map(|to| *refs.ids.get(&to)?).collect()
    };
    let ends: Vec<Ends> = all
        .iter()
        .map(|(_, s)| Ends {
            companies: ends(s, "companies"),
            contacts: ends(s, "contacts"),
        })
        .collect();
    let mut free = match of {
        ImportKind::Deal => deals::free(tx, viewer, run, &ends, first).await?,
        _ => vec![],
    };
    let mut taken: HashMap<Id, Free> = HashMap::new();

    // Which record each row is. Later rows can be a record that an earlier one makes.
    let mut targets: Vec<Is> = vec![];
    let mut moved: HashMap<Id, Id> = HashMap::new();
    for ((line, shaped), ends) in all.iter().zip(&ends) {
        let mut now = match shaped.out {
            Some(why) => Is::Out(why),
            None => which(line, shaped, &known, &fits),
        };
        if let Is::New(..) = now
            && let Some(name) = shaped.cols.get("name").and_then(Value::as_str)
            && let Some(deal) = deals::take(&mut free, &line.outside, name, ends)
        {
            now = Is::One(deal.id);
            taken.insert(deal.id, deal);
        }
        let is = match line.is.map(|id| moved.get(&id).copied().unwrap_or(id)) {
            Some(id) if !dry => still(id, line.does, now, &mut moved),
            _ => now,
        };
        if let Is::One(id) | Is::New(id, _) = is {
            let domain = shaped.keys.iter().any(|k| k.starts_with("d:"));
            for key in shaped.keys.iter().filter(|k| !k.starts_with("c:")) {
                fit(&mut fits, key.clone(), id, domain);
            }
        }
        targets.push(is);
    }
    for (from, to) in &moved {
        sqlx::query(
            "UPDATE import_rows SET is_id=$4 WHERE workspace_id=$1 AND run_id=$2 AND is_id=$3",
        )
        .bind(run.auth.workspace)
        .bind(run.id)
        .bind(from)
        .bind(to)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    let ids = targets.iter().filter_map(|is| match is {
        Is::One(id) | Is::New(id, _) => Some(*id),
        Is::Out(_) => None,
    });
    let ids: Vec<Id> = ids.collect();
    let mut states = states(tx, run, of, &ids, first).await?;

    let of_deals = match of {
        ImportKind::Note | ImportKind::Task => of_deals(tx, run, &refs).await?,
        _ => HashMap::new(),
    };

    let mut links = Links::default();
    let mut done = vec![];
    for ((line, shaped), target) in all.into_iter().zip(targets) {
        let who = (Some(line.outside.clone()), shape::called(&shaped));
        for (why, with) in &shaped.problems {
            run.problem(of, who.clone(), *why, with.clone());
        }
        let twice = line.data.get("=twice").and_then(Value::as_str);
        let twice = twice.map(str::to_owned);
        let out = |run: &mut Run, why| {
            run.problem(of, who.clone(), why, twice.clone());
        };
        let (id, several) = match target {
            Is::One(id) => (id, false),
            Is::New(id, several) => (id, several),
            Is::Out(why) => {
                out(run, why);
                done.push(Done::out(line));
                continue;
            }
        };
        let mut to: Vec<(&'static str, Vec<Id>)> = vec![];
        for (column, kind, all) in &shaped.refs {
            let mut ids = vec![];
            for one in all {
                match refs.ids.get(&(*kind, one.clone())) {
                    Some(Some(id)) if !ids.contains(id) => ids.push(*id),
                    Some(_) => {}
                    // A kind that does not come over at all is said once, by whoever reads it.
                    None if run.counts.contains_key(kind) => {
                        let (To::Id(name) | To::Name(name)) = one;
                        let with = Some(format!("{} {name}", wire(kind)));
                        run.problem(of, who.clone(), ImportWhy::Missing, with);
                    }
                    None => {}
                }
            }
            to.push((column, ids));
        }
        // People look for it with the company and its people, and never only with the deal.
        if let [(_, contacts), (_, companies), (_, deals)] = &mut to[..]
            && contacts.is_empty()
            && companies.is_empty()
            && ours(&line.outside) != Some(id)
            && let Some((kind, whose)) = deals.iter().find_map(|deal| of_deals.get(deal))
        {
            match kind {
                ImportKind::Company => companies.push(*whose),
                _ => contacts.push(*whose),
            }
        }
        let held = states.get(&id).is_some_and(|s| s.flat.contains_key("id"));
        let nobody = matches!(of, ImportKind::Note | ImportKind::Task)
            && to.iter().all(|(_, ids)| ids.is_empty());
        if nobody && !held {
            out(run, ImportWhy::AboutNobody);
            done.push(Done::out(line));
            continue;
        }
        // Everybody reads a note that is about nobody private.
        let mut about = to.iter().flat_map(|(_, ids)| ids);
        if of == ImportKind::Note
            && run.scope == Scope::Private
            && !nobody
            && about.all(|id| refs.shared.contains(id))
        {
            out(run, ImportWhy::OtherScope);
            done.push(Done::out(line));
            continue;
        }
        let state = states.entry(id).or_insert_with(|| fresh(of, line.place));
        if state.gone {
            out(run, ImportWhy::Removed);
            done.push(Done::out(line));
            continue;
        }
        if !dry && line.does == Some(Does::LeftOut) {
            // Nobody said yes to this one.
            out(run, ImportWhy::ChangedSince);
            done.push(Done::out(line));
            continue;
        }
        let mut link = known.linked.get(&line.outside).into_iter().flatten();
        let link = link.find(|l| l.id == id);
        let taken = taken.get(&id);
        let link = link.or(taken.and_then(|t| t.link.as_ref()));
        let converted = taken.is_some_and(|t| t.converted);
        if converted {
            // What people said about the customer in 1.0 says less than the deal itself.
            state.by_hand.clear();
        }
        let named = link.is_none() && (converted || ours(&line.outside) == Some(id));
        let started = match named {
            true => begun(tx, run, of, id, state).await?,
            false => Map::new(),
        };
        let here = Here {
            now: &state.flat,
            by_hand: &state.by_hand,
            seen: link.map_or(&started, |l| &l.seen),
            began: named,
        };
        let mut blend = blend(of, &here, &shaped, &to);
        if let Some(Value::Array(hand)) = state.flat.get("by_hand").filter(|_| converted) {
            let told = |f: &&Value| !blend.change.keys().any(|c| *f == word(c));
            let left: Vec<Value> = hand.iter().filter(told).cloned().collect();
            if left != *hand {
                blend.change.insert("by_hand".into(), left.into());
            }
        }
        if !blend.kept.is_empty() {
            run.problem(
                of,
                who.clone(),
                ImportWhy::KeptHere,
                Some(blend.kept.join(", ")),
            );
        }
        if several {
            run.problem(of, who.clone(), ImportWhy::SeveralFit, None);
        }
        let does = match (held, blend.change.is_empty()) {
            (false, _) => Does::New,
            (true, false) => Does::Changed,
            (true, true) => Does::Same,
        };
        if !held {
            state.created = shaped.created;
            state.flat.insert("id".into(), json!(id));
        }
        for (column, value) in blend.change {
            let old = state
                .flat
                .insert(column.clone(), value.clone())
                .unwrap_or(Value::Null);
            state.was.entry(column.clone()).or_insert(old);
            state.wrote.insert(column, value);
        }
        if !dry {
            match link {
                Some(link) => links.held(&kind, line.outside.clone(), link, blend.seen),
                None => links.add(&kind, line.outside.clone(), id, blend.seen),
            }
            for old in shaped
                .merged
                .iter()
                .filter(|m| !known.linked.contains_key(*m) && **m != line.outside)
            {
                links.add(&kind, old.clone(), id, Map::new());
            }
        }
        let mut one = Done::is(line, id, does);
        one.keys = shaped.keys;
        one.keys
            .extend(shaped.merged.iter().map(|m| format!("i:{m}")));
        one.plan = if dry {
            json!({"now": state.wrote, "several": several})
        } else {
            json!({})
        };
        done.push(one);
    }
    if !dry {
        save(tx, viewer, run, frame, of, states).await?;
        links.save(tx, run).await?;
    }
    Ok(done)
}

/// The row that the database takes.
fn unflatten(of: ImportKind, id: Id, flat: &Map<String, Value>) -> Map<String, Value> {
    let mut row = Map::new();
    let mut own = Map::new();
    for (column, value) in flat {
        match column.strip_prefix("fields.") {
            Some(key) if !value.is_null() => drop(own.insert(key.to_owned(), value.clone())),
            Some(_) => {}
            None => drop(row.insert(column.clone(), value.clone())),
        }
    }
    let lists = [
        "emails",
        "domains",
        "companies",
        "contacts",
        "deals",
        "receivers",
        "attendees",
        "about_contacts",
        "about_companies",
        "about_deals",
        "by_hand",
    ];
    for column in columns(of).iter().filter(|c| lists.contains(c)) {
        row.entry(*column).or_insert(json!([]));
    }
    match of {
        ImportKind::Contact => drop(row.entry("no_mail").or_insert(false.into())),
        // Programs that know nothing else read the first one.
        ImportKind::Note => {
            let first = row.get("contacts").and_then(|c| c.get(0)).cloned();
            row.insert("contact_id".into(), first.unwrap_or(Value::Null));
        }
        _ => {}
    }
    row.insert("fields".into(), own.into());
    row.insert("id".into(), json!(id));
    row
}
/// The customers that a task names.
fn about(flat: &Map<String, Value>) -> About {
    let ids = |column: &str| {
        let ids = flat.get(column).cloned().unwrap_or_default();
        serde_json::from_value(ids).ok()
    };
    About {
        contacts: ids("about_contacts"),
        companies: ids("about_companies"),
        deals: ids("about_deals"),
    }
}
/// The columns that a save writes.
fn written(of: ImportKind) -> Vec<&'static str> {
    let mut all = columns(of).to_vec();
    match of {
        ImportKind::Note => all.push("contact_id"),
        ImportKind::Task => {}
        _ => all.push("fields"),
    }
    all
}
/// Puts records with these columns there again. The new revisions.
pub(super) async fn update(
    tx: &mut Tx<'_>,
    workspace: Id,
    of: ImportKind,
    all: Vec<(Id, Map<String, Value>)>,
) -> Result<Vec<(Id, i64)>, ErrorCode> {
    if all.is_empty() {
        return Ok(vec![]);
    }
    let names = written(of);
    let sets: Vec<String> = names.iter().map(|c| format!("\"{c}\"=n.\"{c}\"")).collect();
    let rows = all
        .iter()
        .map(|(id, flat)| Value::Object(unflatten(of, *id, flat)))
        .collect();
    let table = table(of).1;
    sqlx::query_as(&format!(
        "UPDATE {table} k SET {},rev=k.rev+1,updated_at=clock_timestamp()
         FROM jsonb_populate_recordset(NULL::{table},$2) n WHERE k.workspace_id=$1 AND k.id=n.id RETURNING k.id,k.rev",
        sets.join(",")
    ))
    .bind(workspace)
    .bind(Value::Array(rows))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

async fn save(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    frame: &mut Frame,
    of: ImportKind,
    states: HashMap<Id, State>,
) -> Result<(), ErrorCode> {
    let workspace = run.auth.workspace;
    let mut all: Vec<(Id, State)> = states
        .into_iter()
        .filter(|(_, s)| s.rev.is_none() && s.flat.contains_key("id") || !s.wrote.is_empty())
        .collect();
    all.sort_by_key(|(id, s)| (s.place, *id));
    let (old, new): (Vec<_>, Vec<_>) = all.into_iter().partition(|(_, s)| s.rev.is_some());
    let mut did: Vec<Did> = vec![];
    if !new.is_empty() {
        let mut number = 0;
        if of == ImportKind::Task {
            let count = i64::try_from(new.len()).map_err(|_| TooLarge)?;
            number = sqlx::query_scalar(
                "UPDATE workspaces SET next_issue_number=next_issue_number+$2 WHERE id=$1 RETURNING next_issue_number-$2",
            )
            .bind(workspace)
            .bind(count)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
        }
        let source = source(run);
        let now = chrono::Utc::now();
        let mut names = written(of);
        names.extend(["workspace_id", "id", "created_at", "updated_at", "rev"]);
        names.extend(match of {
            ImportKind::Note => &["source"][..],
            ImportKind::Task => &["creator_id", "scope", "number", "project_id"],
            _ => &["creator_id", "scope", "source"],
        });
        let abouts: Vec<(Id, About)> = match of {
            ImportKind::Task => new.iter().map(|(id, s)| (*id, about(&s.flat))).collect(),
            _ => vec![],
        };
        let shared = run.scope == Scope::Workspace;
        let abouts = abouts.iter().map(|(id, about)| home::New {
            id: *id,
            about,
            shared,
        });
        let abouts: Vec<_> = abouts.collect();
        let projects = home::projects(tx, workspace, viewer.owner, &abouts).await?;
        let mut rows = vec![];
        for (n, (id, state)) in new.iter().enumerate() {
            let mut row = unflatten(of, *id, &state.flat);
            row.insert("project_id".into(), json!(projects.get(id)));
            row.entry("author_id").or_insert(json!(viewer.actor));
            let book = json!({"workspace_id": workspace, "created_at": state.created.unwrap_or(now).min(now), "updated_at": now, "rev": 1,
                "creator_id": viewer.actor, "scope": run.scope, "source": source, "number": number + n as i64});
            row.extend(book.as_object().cloned().unwrap_or_default());
            rows.push(Value::Object(row));
        }
        let names: Vec<String> = names.iter().map(|c| format!("\"{c}\"")).collect();
        let (names, table) = (names.join(","), table(of).1);
        sqlx::query(&format!("INSERT INTO {table}({names}) SELECT {names} FROM jsonb_populate_recordset(NULL::{table},$1)"))
            .bind(Value::Array(rows))
            .execute(&mut **tx)
            .await
            .map_err(db)?;
        did.extend(new.into_iter().map(|(id, state)| Did {
            id,
            was: None,
            wrote: state.wrote,
            rev: 1,
        }));
    }
    let rows = old.iter().map(|(id, s)| (*id, s.flat.clone())).collect();
    let revs: HashMap<Id, i64> = update(tx, workspace, of, rows).await?.into_iter().collect();
    for (id, state) in old {
        let rev = *revs.get(&id).ok_or(Unavailable)?;
        did.push(Did {
            id,
            was: Some(state.was),
            wrote: state.wrote,
            rev,
        });
    }
    for one in &did {
        touch(tx, workspace, frame, of, one.id, one.rev).await?;
    }
    remember(tx, run, of, did).await
}
/// Every computer learns of a record that changed, and the search does. What was said is read page by
/// page instead, see `dates` for its search.
pub(super) async fn touch(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    of: ImportKind,
    id: Id,
    rev: i64,
) -> Result<(), ErrorCode> {
    if of != ImportKind::Note {
        frame.upsert(table(of).0, id, Rev::new(rev)?);
    }
    let kind = match of {
        ImportKind::Contact => EntityKind::Contact,
        ImportKind::Company => EntityKind::Company,
        ImportKind::Deal => EntityKind::Deal,
        ImportKind::Task => EntityKind::Issue,
        // The database does it for what was said.
        _ => return Ok(()),
    };
    zack_memory::index::refresh(tx, workspace, kind, id).await?;
    Ok(())
}

/// What a run did to one record.
struct Did {
    id: Id,
    /// None if the run made it.
    was: Option<Map<String, Value>>,
    wrote: Map<String, Value>,
    rev: i64,
}
async fn remember(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    did: Vec<Did>,
) -> Result<(), ErrorCode> {
    let all = did
        .into_iter()
        .map(|d| json!({"i": d.id, "w": d.was, "n": d.wrote, "r": d.rev}))
        .collect();
    sqlx::query(
        "INSERT INTO import_before AS b(workspace_id,run_id,kind,id,was,wrote,from_rev,rev)
         SELECT $1,$2,$3,n.i,CASE WHEN jsonb_typeof(n.w)='object' THEN n.w END,n.n,n.r-1,n.r
         FROM jsonb_to_recordset($4) n(i uuid,w jsonb,n jsonb,r bigint)
         ON CONFLICT(workspace_id,run_id,kind,id) DO UPDATE SET wrote=b.wrote||excluded.wrote,
           -- Somebody who wrote in it while the run went on is still seen by the revision.
           rev=CASE WHEN b.rev=excluded.rev-1 THEN excluded.rev ELSE b.rev END,
           was=CASE WHEN b.was IS NOT NULL THEN COALESCE(excluded.was,'{}')||b.was END",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(Value::Array(all))
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}
pub(super) async fn before(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    id: Id,
    was: Option<&Map<String, Value>>,
    wrote: &Map<String, Value>,
    rev: i64,
) -> Result<(), ErrorCode> {
    remember(
        tx,
        run,
        of,
        vec![Did {
            id,
            was: was.cloned(),
            wrote: wrote.clone(),
            rev,
        }],
    )
    .await
}

// ---- What needs all records to be there ----

/// When something last happened with what the notes of the run are about, or were before it. Kind by
/// kind, a bounded part at a time. False when all are through.
pub(super) async fn dates(
    tx: &mut Tx<'_>,
    run: &mut Run,
    frame: &mut Frame,
    step: usize,
) -> Result<bool, ErrorCode> {
    let kinds = [ImportKind::Company, ImportKind::Contact, ImportKind::Deal];
    let Some(&of) = kinds.get(step) else {
        return Ok(false);
    };
    // The column of a note is called like the table.
    let (_, table) = table(of);
    let ids: Vec<Id> = sqlx::query_scalar(&format!(
        "SELECT DISTINCT x FROM import_before b JOIN contact_notes n ON n.workspace_id=$1 AND n.id=b.id CROSS JOIN LATERAL (
             SELECT unnest(n.{table}) UNION ALL SELECT (jsonb_path_query(jsonb_build_array(b.was,b.wrote),'$[*].{table}[*]')#>>'{{}}')::uuid) u(x)
         WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind='note' AND x IS NOT NULL AND ($3::uuid IS NULL OR x>$3) ORDER BY x LIMIT 100"
    ))
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(run.place.last)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    run.place.last = ids.last().copied();
    if ids.is_empty() {
        run.place.step += 1;
        return Ok(true);
    }
    let mut about = About::default();
    if of == ImportKind::Contact {
        // What was said is part of what a contact is found by.
        for id in &ids {
            zack_memory::index::refresh(tx, run.auth.workspace, EntityKind::Contact, *id).await?;
        }
    }
    *match of {
        ImportKind::Company => &mut about.companies,
        ImportKind::Contact => &mut about.contacts,
        _ => &mut about.deals,
    } = some(ids);
    notes::recount(tx, run.auth.workspace, frame, &about, None).await?;
    Ok(true)
}
