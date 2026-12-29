//! From rows to records, a bounded step at a time.
//!
//! The look before a run and the run itself go through [`records`]. The look keeps in the rows what it
//! found out (`is_id`, `does`, `plan`) and writes no record. The run takes the same ids and does the
//! same, so its numbers are the ones that somebody said yes to.
use super::blend::{Here, blend, columns};
use super::shape::{self, Shaped, To};
use super::{Next, ORDER, Run, finish, setup, values};
use crate::access::{Viewer, db, wire};
use crate::sync::Frame;
use crate::{Tx, human_of};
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
    let dry = run.state == ImportState::Reading;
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
        mark(tx, run, of, &done, dry).await?;
        run.place.after = last;
        return Ok(Next::More);
    }
    if dry {
        run.state = ImportState::Ready;
        return Ok(Next::Rest);
    }
    let through = match run.place.step - ORDER.len() {
        0 => parents(tx, viewer, run, frame).await?,
        n @ 1..=3 => {
            let of = [ImportKind::Company, ImportKind::Contact, ImportKind::Deal][n - 1];
            dates(tx, run, frame, of).await?
        }
        _ => {
            finish(tx, run, ImportState::Done).await?;
            return Ok(Next::Rest);
        }
    };
    if through {
        (run.place.step, run.place.after, run.place.last) = (run.place.step + 1, 0, None);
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
    dry: bool,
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
        "UPDATE import_rows r SET is_id=n.i,does=n.d,keys=n.k,plan=n.p,written=NOT $5
         FROM jsonb_to_recordset($4) n(o text,i uuid,d text,k text[],p jsonb)
         WHERE r.workspace_id=$1 AND r.run_id=$2 AND r.of=$3 AND r.outside_id=n.o",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(Value::Array(all.collect()))
    .bind(dry)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    Ok(())
}

// ---- Which record there is which one here ----

pub(super) struct Link {
    account: String,
    pub id: Id,
    seen: Map<String, Value>,
}
/// The program, the account and, for what only one person sees, that person.
fn origin(run: &Run) -> (&'static str, &str, &str) {
    let (account, whose) = run.account.split_once('#').unwrap_or((&run.account, ""));
    // A file that carries the ids of HubSpot is the same customers as the ones that a key brings.
    let ids = |c: &super::Column| {
        let head = c.column.trim().to_lowercase();
        c.field == "id" && matches!(&*head, "record id" | "datensatz-id")
            || head.starts_with("associated ") && head.contains(" id")
    };
    match run.source {
        ImportSource::Hubspot => ("hubspot", account, whose),
        // Which account that was the file does not say.
        ImportSource::Csv if run.columns.iter().any(ids) => ("hubspot", "", whose),
        ImportSource::Csv => ("csv", account, whose),
    }
}
/// The links of these ids there.
pub(super) async fn link(
    tx: &mut Tx<'_>,
    run: &Run,
    kind: &str,
    outside: &[String],
) -> Result<HashMap<String, Link>, ErrorCode> {
    let (source, account, whose) = origin(run);
    let rows = sqlx::query(
        "SELECT DISTINCT ON (outside_id) outside_id,account,id,seen FROM import_links
         WHERE workspace_id=$1 AND source=$2 AND kind=$3 AND outside_id=ANY($4) AND split_part(account,'#',2)=$6
           AND ($5='' OR split_part(account,'#',1) IN ($5,''))
         ORDER BY outside_id,split_part(account,'#',1)=$5 DESC,updated_at DESC",
    )
    .bind(run.auth.workspace)
    .bind(source)
    .bind(kind)
    .bind(outside)
    .bind(account)
    .bind(whose)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |row: sqlx::postgres::PgRow| {
        let seen = match row.get("seen") {
            Value::Object(seen) => seen,
            _ => Map::new(),
        };
        (
            row.get("outside_id"),
            Link {
                account: row.get("account"),
                id: row.get("id"),
                seen,
            },
        )
    };
    Ok(rows.into_iter().map(one).collect())
}
/// Links to keep.
#[derive(Default)]
pub(super) struct Links(Vec<Value>);
impl Links {
    pub fn add(&mut self, kind: &str, outside: String, id: Id, seen: Map<String, Value>) {
        self.0
            .push(json!({"k": kind, "o": outside, "i": id, "s": seen}));
    }
    fn held(&mut self, kind: &str, outside: String, link: &Link, seen: Map<String, Value>) {
        if link.seen != seen {
            self.0
                .push(json!({"k": kind, "o": outside, "i": link.id, "s": seen, "a": link.account}));
        }
    }
    pub async fn save(self, tx: &mut Tx<'_>, run: &Run) -> Result<(), ErrorCode> {
        if self.0.is_empty() {
            return Ok(());
        }
        let (source, account, whose) = origin(run);
        let account = if whose.is_empty() {
            account.to_owned()
        } else {
            format!("{account}#{whose}")
        };
        let all = Value::Array(self.0);
        for sql in [
            "INSERT INTO import_seen(workspace_id,run_id,source,account,kind,outside_id,id,was_run,was)
             SELECT $1,$2,l.source,l.account,l.kind,l.outside_id,l.id,l.run_id,l.seen
             FROM jsonb_to_recordset($5) n(k text,o text,i uuid,s jsonb,a text)
             JOIN import_links l ON l.workspace_id=$1 AND l.source=$3 AND l.account=COALESCE(n.a,$4) AND l.kind=n.k AND l.outside_id=n.o
             WHERE l.run_id<>$2 AND (l.id,l.seen) IS DISTINCT FROM (n.i,n.s) ON CONFLICT DO NOTHING",
            "INSERT INTO import_links AS l(workspace_id,run_id,source,account,kind,outside_id,id,seen)
             SELECT DISTINCT ON (COALESCE(n.a,$4),n.k,n.o) $1,$2,$3,COALESCE(n.a,$4),n.k,n.o,n.i,n.s
             FROM jsonb_to_recordset($5) n(k text,o text,i uuid,s jsonb,a text)
             ON CONFLICT(workspace_id,source,account,kind,outside_id)
             DO UPDATE SET run_id=excluded.run_id,id=excluded.id,seen=excluded.seen,updated_at=now()
             WHERE (l.id,l.seen) IS DISTINCT FROM (excluded.id,excluded.seen)",
        ] {
            sqlx::query(sql)
                .bind(run.auth.workspace)
                .bind(run.id)
                .bind(source)
                .bind(&account)
                .bind(&all)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
        }
        Ok(())
    }
}

/// What of the kind `of` the rows point at. None for a record that is there and cannot be pointed at.
type Refs = HashMap<(ImportKind, To), Option<Id>>;
async fn refs(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    wanted: HashSet<(ImportKind, To)>,
) -> Result<Refs, ErrorCode> {
    let mut out = Refs::new();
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
        for (to, id, ways) in &mine {
            // Two with the same name do not say which one is meant.
            let one = |k: &str| {
                by.get(k)
                    .filter(|all| all.len() == 1)
                    .and_then(|all| all.iter().next().copied())
            };
            let found = ways.iter().find_map(|way| one(way));
            if let Some(found) = found.or_else(|| linked.get(id).map(|l| l.id)) {
                out.insert((of, (*to).clone()), Some(found));
            }
        }
        // A shared record never points at a private one, and nothing points at what was removed.
        let named: Vec<Id> = out
            .iter()
            .filter(|((kind, _), _)| *kind == of)
            .filter_map(|(_, id)| *id)
            .collect();
        let hidden: Vec<Id> = sqlx::query_scalar(&format!(
            "SELECT k.id FROM {} k WHERE k.workspace_id=$1 AND k.id=ANY($2)
               AND NOT (k.archived_at IS NULL AND (k.scope='workspace' OR $3 AND {}=$4))",
            table(of).1,
            human_of!("k.workspace_id", "k.creator_id"),
        ))
        .bind(run.auth.workspace)
        .bind(named)
        .bind(run.scope == Scope::Private)
        .bind(viewer.owner)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for ((kind, _), id) in &mut out {
            if *kind == of && id.is_some_and(|id| hidden.contains(&id)) {
                *id = None;
            }
        }
    }
    Ok(out)
}

/// Records that share an address, a domain or a name. True if it has a domain of its own.
type Fits = HashMap<String, Vec<(Id, bool)>>;
fn fit(all: &mut Fits, key: String, id: Id, domain: bool) {
    let all = all.entry(key).or_default();
    if !all.iter().any(|(held, _)| *held == id) {
        all.push((id, domain));
    }
}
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
    let dry = run.state == ImportState::Reading;
    let found = match of {
        ImportKind::Contact => "SELECT 'm:'||lower(k.email) AS key,k.id,false AS domain FROM contacts k
               WHERE k.workspace_id=$1 AND lower(k.email)=ANY($2)
             UNION SELECT 'm:'||lower(m),k.id,false FROM contacts k CROSS JOIN LATERAL unnest(k.emails) m
               WHERE k.workspace_id=$1 AND k.emails<>'{}' AND lower(m)=ANY($2)",
        // What a name is without its legal form is not known to the database.
        ImportKind::Company => "SELECT 'n:'||k.name AS key,k.id,k.domain IS NOT NULL AS domain FROM companies k
               WHERE k.workspace_id=$1
             UNION SELECT 'd:'||d,k.id,true FROM companies k CROSS JOIN LATERAL unnest(k.domains||k.domain) d
               WHERE k.workspace_id=$1 AND (k.domain=ANY($2) OR k.domains && $2) AND d=ANY($2)",
        _ => return Ok(out),
    };
    let texts: Vec<&str> = keys.iter().map(|k| &k[2..]).collect();
    let rows: Vec<(String, Id, bool)> = sqlx::query_as(&format!(
        "SELECT f.key,f.id,f.domain FROM ({found}) f JOIN {} k ON k.workspace_id=$1 AND k.id=f.id
         WHERE k.archived_at IS NULL AND k.scope=$3 AND (k.scope='workspace' OR {}=$4)
           AND ($5 OR NOT EXISTS(SELECT FROM import_rows r WHERE r.workspace_id=$1 AND r.run_id=$6 AND r.is_id=k.id))",
        table(of).1,
        human_of!("k.workspace_id", "k.creator_id"),
    ))
    .bind(run.auth.workspace)
    .bind(texts)
    .bind(wire(&run.scope))
    .bind(viewer.owner)
    .bind(dry)
    .bind(run.id)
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
    if dry {
        // What the rows before are going to be. Among them only the whole name makes two one.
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
    }
    Ok(out)
}
enum Fit {
    None,
    One(Id),
    Several,
}
/// By an address or a domain, and only then by the name. The first one that says something counts.
fn pick(shaped: &Shaped, all: &Fits) -> Fit {
    let own = shaped.keys.iter().any(|k| k.starts_with("d:")) && !shaped.weak.contains(&"domain");
    for key in &shaped.keys {
        // Two companies with the same name and different domains are two companies.
        let other = |domain: bool| !key.starts_with("d:") && own && domain;
        let mut found = all
            .get(key)
            .into_iter()
            .flatten()
            .filter(|(_, domain)| !other(*domain));
        match (found.next(), found.next()) {
            (None, _) => {}
            (Some((id, _)), None) => return Fit::One(*id),
            _ => return Fit::Several,
        }
    }
    Fit::None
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
    let known = |c: &str| {
        columns(of).contains(&c) || ["id", "parent_id", "last_at", "contacted_at"].contains(&c)
    };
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
        let Value::Object(mut row) = row else {
            continue;
        };
        let mut state = fresh(of, 0);
        state.rev = row.get("rev").and_then(Value::as_i64);
        state.gone = row.get("archived_at").is_some_and(|v| !v.is_null());
        state.by_hand = row
            .remove("by_hand")
            .and_then(|v| serde_json::from_value(v).ok())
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
    let linked = link(tx, run, &kind, &outside).await?;
    let mut keys: Vec<String> = all
        .iter()
        .flat_map(|(_, s)| s.keys.iter().cloned())
        .collect();
    keys.sort();
    keys.dedup();
    let mut fits = fits(tx, viewer, run, of, &keys, first).await?;

    // Which record each row is. Later rows can be a record that an earlier one makes.
    let mut targets: Vec<Option<(Id, bool)>> = vec![];
    let mut moved: HashMap<Id, Id> = HashMap::new();
    for (line, shaped) in &all {
        if shaped.out.is_some() {
            targets.push(None);
            continue;
        }
        let link = linked
            .get(&line.outside)
            .or_else(|| shaped.merged.iter().find_map(|m| linked.get(m)));
        let several = line.plan.as_ref().is_some_and(|p| p["several"] == true);
        let target = match (line.is, line.does) {
            // The look said a new one. Somebody may have made it here in the meantime.
            (Some(id), Some(Does::New)) if !dry => match pick(shaped, &fits) {
                Fit::One(other) if !several => {
                    moved.insert(id, other);
                    (other, false)
                }
                _ => (id, several),
            },
            (Some(id), Some(Does::Changed | Does::Same)) if !dry => {
                (moved.get(&id).copied().unwrap_or(id), several)
            }
            _ => match (link, pick(shaped, &fits)) {
                (Some(link), _) => (link.id, false),
                (None, Fit::One(id)) => (id, false),
                (None, Fit::None) => (Id::new_v4(), false),
                (None, Fit::Several) => (Id::new_v4(), true),
            },
        };
        if dry {
            let domain = shaped.keys.iter().any(|k| k.starts_with("d:"));
            for key in shaped.keys.iter().filter(|k| !k.starts_with("c:")) {
                fit(&mut fits, key.clone(), target.0, domain);
            }
        }
        targets.push(Some(target));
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
    let ids: Vec<Id> = targets.iter().flatten().map(|(id, _)| *id).collect();
    let mut states = states(tx, run, of, &ids, first).await?;

    let mut links = Links::default();
    let mut done = vec![];
    for ((line, shaped), target) in all.into_iter().zip(targets) {
        let who = (Some(line.outside.clone()), shape::called(&shaped));
        for (why, with) in &shaped.problems {
            run.problem(of, who.clone(), *why, with.clone());
        }
        let out = |run: &mut Run, why| {
            run.problem(of, who.clone(), why, None);
        };
        let Some((id, several)) = target else {
            out(run, shaped.out.unwrap_or(ImportWhy::NoName));
            done.push(Done::out(line));
            continue;
        };
        let mut to: Vec<(&'static str, Vec<Id>)> = vec![];
        for (column, kind, all) in &shaped.refs {
            let mut ids = vec![];
            for one in all {
                match refs.get(&(*kind, one.clone())) {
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
        let held = states.get(&id).is_some_and(|s| s.flat.contains_key("id"));
        let nobody = matches!(of, ImportKind::Note | ImportKind::Task)
            && to.iter().all(|(_, ids)| ids.is_empty());
        if nobody && !held {
            out(run, ImportWhy::AboutNobody);
            done.push(Done::out(line));
            continue;
        }
        let state = states.entry(id).or_insert_with(|| fresh(of, line.place));
        if state.gone {
            out(run, ImportWhy::Removed);
            done.push(Done::out(line));
            continue;
        }
        let none = Map::new();
        let link = linked.get(&line.outside).filter(|l| l.id == id);
        let here = Here {
            now: &state.flat,
            by_hand: &state.by_hand,
            seen: link.map_or(&none, |l| &l.seen),
        };
        let blend = blend(of, &here, &shaped, &to);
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
                .filter(|m| !linked.contains_key(*m) && **m != line.outside)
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
    extra: &[&str],
    all: Vec<(Id, Map<String, Value>)>,
) -> Result<Vec<(Id, i64)>, ErrorCode> {
    if all.is_empty() {
        return Ok(vec![]);
    }
    let mut names = written(of);
    names.extend(extra);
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
    let mut lines = vec![];
    if of == ImportKind::Deal {
        // Every way through a pipeline has its line. What a stage does by itself does not happen here.
        for (id, state) in old
            .iter()
            .chain(&new)
            .filter(|(_, s)| s.wrote.contains_key("stage_id"))
        {
            let was = |c: &str| state.was.get(c).cloned().unwrap_or(Value::Null);
            lines.push(json!({"deal_id": id, "from_pipeline": was("pipeline_id"), "from_stage": was("stage_id"),
                "pipeline_id": state.flat["pipeline_id"], "stage_id": state.flat["stage_id"],
                "state": state.flat["state"], "at": state.flat["stage_since"]}));
        }
    }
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
        let (source, ..) = origin(run);
        let now = chrono::Utc::now();
        let mut names = written(of);
        names.extend(["workspace_id", "id", "created_at", "updated_at", "rev"]);
        names.extend(match of {
            ImportKind::Note => &["source"][..],
            ImportKind::Task => &["creator_id", "scope", "number"],
            ImportKind::Deal => &["creator_id", "scope", "source", "position"],
            _ => &["creator_id", "scope", "source"],
        });
        let mut rows = vec![];
        for (n, (id, state)) in new.iter().enumerate() {
            let mut row = unflatten(of, *id, &state.flat);
            row.entry("author_id").or_insert(json!(viewer.actor));
            let book = json!({"workspace_id": workspace, "created_at": state.created.unwrap_or(now).min(now), "updated_at": now, "rev": 1,
                "creator_id": viewer.actor, "scope": run.scope, "source": source, "number": number + n as i64, "position": state.place});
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
    let revs: HashMap<Id, i64> = update(tx, workspace, of, &[], rows)
        .await?
        .into_iter()
        .collect();
    for (id, state) in old {
        let rev = *revs.get(&id).ok_or(Unavailable)?;
        did.push(Did {
            id,
            was: Some(state.was),
            wrote: state.wrote,
            rev,
        });
    }
    if !lines.is_empty() {
        sqlx::query(
            "INSERT INTO deal_moves(workspace_id,deal_id,from_pipeline,from_stage,pipeline_id,stage_id,state,at,actor_id)
             SELECT $1,deal_id,from_pipeline,from_stage,pipeline_id,stage_id,state,at,$3
             FROM jsonb_populate_recordset(NULL::deal_moves,$2)",
        )
        .bind(workspace)
        .bind(Value::Array(lines))
        .bind(viewer.actor)
        .execute(&mut **tx)
        .await
        .map_err(db)?;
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
        "INSERT INTO import_before AS b(workspace_id,run_id,kind,id,was,wrote,rev)
         SELECT $1,$2,$3,n.i,CASE WHEN jsonb_typeof(n.w)='object' THEN n.w END,n.n,n.r
         FROM jsonb_to_recordset($4) n(i uuid,w jsonb,n jsonb,r bigint)
         ON CONFLICT(workspace_id,run_id,kind,id) DO UPDATE SET rev=excluded.rev,wrote=b.wrote||excluded.wrote,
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

/// Which company belongs to which one. True when all are through.
async fn parents(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
) -> Result<bool, ErrorCode> {
    let of = ImportKind::Company;
    let sense = setup::sense(tx, run, of).await?;
    let lines = lines(tx, run, of).await?;
    let Some(last) = lines.last().map(|l| l.place) else {
        return Ok(true);
    };
    run.place.after = last;
    let wants = |l: &Line| Some((l.is?, l.outside.clone(), shape::parent(&sense, &l.data)?));
    let wants: Vec<(Id, String, To)> = lines
        .iter()
        .filter(|l| l.does != Some(Does::LeftOut))
        .filter_map(wants)
        .collect();
    if wants.is_empty() {
        return Ok(false);
    }
    let refs = refs(
        tx,
        viewer,
        run,
        wants.iter().map(|(.., to)| (of, to.clone())).collect(),
    )
    .await?;
    let outside: Vec<String> = wants.iter().map(|(_, o, _)| o.clone()).collect();
    let linked = link(tx, run, "company", &outside).await?;
    let mut links = Links::default();
    for (id, outside, to) in wants {
        let Some(parent) = refs.get(&(of, to)).copied().flatten().filter(|p| *p != id) else {
            continue;
        };
        let Some(link) = linked.get(&outside) else {
            continue;
        };
        let there = json!(parent);
        if link.seen.get("parent_id") == Some(&there) {
            continue;
        }
        let row: Option<(Option<Id>, Vec<String>)> =
            sqlx::query_as("SELECT parent_id,by_hand FROM companies WHERE workspace_id=$1 AND id=$2 AND archived_at IS NULL")
                .bind(run.auth.workspace)
                .bind(id)
                .fetch_optional(&mut **tx)
                .await
                .map_err(db)?;
        let Some((was, by_hand)) = row else {
            continue;
        };
        let theirs = by_hand.iter().any(|f| f == "parent");
        let free = match was {
            None => !theirs,
            Some(was) => !theirs && link.seen.get("parent_id") == Some(&json!(was)),
        };
        let mut seen = link.seen.clone();
        seen.insert("parent_id".into(), there.clone());
        links.held("company", outside, link, seen);
        if !free || was == Some(parent) {
            continue;
        }
        // Nobody is above themselves, over however many steps.
        let circle: bool = sqlx::query_scalar(
            "WITH RECURSIVE up(id) AS (SELECT $2::uuid UNION SELECT c.parent_id FROM up JOIN companies c ON c.workspace_id=$1 AND c.id=up.id
               WHERE c.parent_id IS NOT NULL) SELECT EXISTS(SELECT FROM up WHERE id=$3)",
        )
        .bind(run.auth.workspace)
        .bind(parent)
        .bind(id)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        if circle {
            continue;
        }
        let rev: i64 = sqlx::query_scalar(
            "UPDATE companies SET parent_id=$3,rev=rev+1,updated_at=clock_timestamp() WHERE workspace_id=$1 AND id=$2 RETURNING rev",
        )
        .bind(run.auth.workspace)
        .bind(id)
        .bind(parent)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        let (was, wrote) = (json!({"parent_id": was}), json!({"parent_id": parent}));
        before(
            tx,
            run,
            of,
            id,
            was.as_object(),
            wrote.as_object().ok_or(Unavailable)?,
            rev,
        )
        .await?;
        touch(tx, run.auth.workspace, frame, of, id, rev).await?;
    }
    links.save(tx, run).await?;
    Ok(false)
}
/// When something happened last, from everything that came over. True when all are through.
async fn dates(
    tx: &mut Tx<'_>,
    run: &mut Run,
    frame: &mut Frame,
    of: ImportKind,
) -> Result<bool, ErrorCode> {
    let (_, table) = table(of);
    // The column of a note is called like the table.
    let ids: Vec<Id> = sqlx::query_scalar(&format!(
        "SELECT DISTINCT x FROM import_before b JOIN contact_notes n ON n.workspace_id=$1 AND n.id=b.id CROSS JOIN LATERAL unnest(n.{table}) x
         WHERE b.workspace_id=$1 AND b.run_id=$2 AND b.kind='note' AND ($3::uuid IS NULL OR x>$3) ORDER BY x LIMIT 100"
    ))
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(run.place.last)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let Some(last) = ids.last() else {
        return Ok(true);
    };
    run.place.last = Some(*last);
    type Dates = (
        Id,
        i64,
        Option<Time>,
        Option<Time>,
        Option<Time>,
        Option<Time>,
    );
    let rows: Vec<Dates> = sqlx::query_as(&format!(
        "WITH said AS (SELECT k.id,k.last_at,k.contacted_at,
             GREATEST(k.last_at,(SELECT max(n.at) FROM contact_notes n WHERE n.workspace_id=$1 AND n.{table} @> ARRAY[k.id]
               AND n.archived_at IS NULL AND n.at<=now())) AS last,
             GREATEST(k.contacted_at,(SELECT max(n.at) FROM contact_notes n WHERE n.workspace_id=$1 AND n.{table} @> ARRAY[k.id]
               AND n.archived_at IS NULL AND n.at<=now() AND n.kind<>'note')) AS contacted
           FROM {table} k WHERE k.workspace_id=$1 AND k.id=ANY($2))
         UPDATE {table} k SET last_at=s.last,contacted_at=s.contacted,rev=k.rev+1 FROM said s
         WHERE k.workspace_id=$1 AND k.id=s.id AND (s.last,s.contacted) IS DISTINCT FROM (s.last_at,s.contacted_at)
         RETURNING k.id,k.rev,s.last_at,s.contacted_at,k.last_at,k.contacted_at"
    ))
    .bind(run.auth.workspace)
    .bind(&ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let mut did = vec![];
    for (id, rev, last, contacted, new_last, new_contacted) in rows {
        frame.upsert(super::write::table(of).0, id, Rev::new(rev)?);
        let of = |last: Option<Time>, contacted: Option<Time>| {
            let mut all = Map::new();
            all.insert("last_at".into(), json!(last));
            all.insert("contacted_at".into(), json!(contacted));
            all
        };
        did.push(Did {
            id,
            was: Some(of(last, contacted)),
            wrote: of(new_last, new_contacted),
            rev,
        });
    }
    remember(tx, run, of, did).await?;
    if of == ImportKind::Contact {
        // What was said is part of what a contact is found by.
        for id in ids {
            zack_memory::index::refresh(tx, run.auth.workspace, EntityKind::Contact, id).await?;
        }
    }
    Ok(false)
}
