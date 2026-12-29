//! Which record there is which one here, as far as earlier imports know it.
//!
//! An id says something only together with the account that gave it. A key knows its account. A file does
//! not say where it is from, so Zack looks whether the ids in it are the customers that it knows by them.
use super::blend::same;
use super::shape::{Shaped, shape};
use super::write::table;
use super::{Run, setup, values};
use crate::Tx;
use crate::access::{db, wire};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, HashMap};
use zack_proto::*;

pub(super) struct Link {
    pub account: String,
    pub id: Id,
    pub seen: Map<String, Value>,
}
/// These ids come from what stands in a line, so they mean the same in every file.
const OWN: &str = "(starts_with(outside_id,'line:') OR starts_with(outside_id,'name:'))";
/// So many lines tell whose ids they are.
const LINES: i64 = 1000;

/// The program, the account and, for what only one person sees, that person.
fn origin(run: &Run) -> (&'static str, &str, &str) {
    let (account, whose) = run.account.split_once('#').unwrap_or((&run.account, ""));
    match run.source {
        ImportSource::Hubspot => ("hubspot", account, whose),
        ImportSource::Csv if run.place.hubspot => ("hubspot", "", whose),
        ImportSource::Csv => ("csv", account, whose),
    }
}
/// Whether a file carries the ids of HubSpot. Then it is the same customers as the ones that a key
/// brings. Those are numbers, and an export of Zack has its own ids under the same heads.
pub(super) fn theirs(column: &super::Column, cell: &str) -> bool {
    let head = column.column.trim().to_lowercase();
    let ids = column.field == "id" && matches!(&*head, "record id" | "datensatz-id")
        || head.starts_with("associated ") && head.contains(" id")
        || head.starts_with("zugeordnete ") && head.contains("-id");
    let number = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
    ids && cell.split([';', ',']).any(|id| number(id.trim()))
}
/// What the records of this run say about where they are from.
pub(super) fn source(run: &Run) -> &'static str {
    origin(run).0
}

/// The accounts whose ids are the ones of this run, the one for new links first.
pub(super) async fn accounts(tx: &mut Tx<'_>, run: &Run) -> Result<Vec<String>, ErrorCode> {
    let (source, name, whose) = origin(run);
    let full = |name: &str| match whose {
        "" => name.to_owned(),
        whose => format!("{name}#{whose}"),
    };
    // Of an account that is known only files can hold the same ids.
    let known = run.source == ImportSource::Hubspot && !name.is_empty();
    let mut votes: BTreeMap<String, (u32, u32)> = BTreeMap::new();
    for of in super::ORDER {
        let rows: Vec<(String, Id, Value)> = sqlx::query_as(&format!(
            "SELECT l.account,l.id,r.data FROM (SELECT outside_id,data FROM import_rows
               WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND NOT {OWN} ORDER BY place LIMIT $6) r
             JOIN import_links l ON l.workspace_id=$1 AND l.source=$4 AND l.kind=$3 AND l.outside_id=r.outside_id
             WHERE split_part(l.account,'#',2)=$5 AND ($7 OR split_part(l.account,'#',1)='' OR starts_with(l.account,'~'))"
        ))
        .bind(run.auth.workspace)
        .bind(run.id)
        .bind(wire(&of))
        .bind(source)
        .bind(whose)
        .bind(LINES)
        .bind(!known)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        if rows.is_empty() || matches!(of, ImportKind::Field | ImportKind::Pipeline) {
            continue;
        }
        let ids: Vec<Id> = rows.iter().map(|(_, id, _)| *id).collect();
        let here: Vec<(Id, Value)> = sqlx::query_as(&format!(
            "SELECT id,to_jsonb(k) FROM {} k WHERE workspace_id=$1 AND id=ANY($2)",
            table(of).1
        ))
        .bind(run.auth.workspace)
        .bind(ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let here: HashMap<Id, Value> = here.into_iter().collect();
        let sense = setup::sense(tx, run, of).await?;
        for (account, id, data) in rows {
            let (Some(row), Value::Object(data)) = (here.get(&id), data) else {
                continue;
            };
            let (alike, all) = votes.entry(account).or_default();
            *all += 1;
            *alike += u32::from(alike_to(row, &shape(&sense, of, &data)));
        }
    }
    let own = full(name);
    let mut ours: Vec<(u32, String)> = votes
        .iter()
        .filter(|(account, (alike, all))| alike * 2 >= *all && !(known && **account == own))
        .map(|(account, (alike, _))| (*alike, account.clone()))
        .collect();
    ours.sort_by(|a, b| b.cmp(a));
    let mut ours: Vec<String> = ours.into_iter().map(|(_, account)| account).collect();
    if known {
        ours.insert(0, own);
    } else if ours.is_empty() {
        // Somebody else's ids are there under this name already.
        let taken = votes.contains_key(&own);
        ours.push(if taken {
            full(&format!("~{}", run.id))
        } else {
            own
        });
    }
    Ok(ours)
}
/// Whether a record here can be the one that a line is about: it has an address, a domain or a name of
/// it, or for what was said the moment or the words.
fn alike_to(row: &Value, there: &Shaped) -> bool {
    let text = |v: &Value| v.as_str().map(values::name_key).filter(|t| !t.is_empty());
    let has = |column: &str| {
        let own = there.cols.get(column).and_then(text);
        own.is_some() && own == text(&row[column])
    };
    let at = there.cols.get("at").is_some_and(|at| same(at, &row["at"]));
    let more = |many: &str| row[many].as_array().cloned().unwrap_or_default();
    let mut mails = more("emails");
    mails.push(row["email"].clone());
    let mut domains = more("domains");
    domains.push(row["domain"].clone());
    let key = |begin: &'static str| {
        move |v: &Value| Some(format!("{begin}{}", v.as_str()?.to_lowercase()))
    };
    let mut keys = mails
        .iter()
        .filter_map(key("m:"))
        .chain(domains.iter().filter_map(key("d:")));
    at || ["name", "title", "text"].into_iter().any(has) || keys.any(|k| there.keys.contains(&k))
}

/// What these ids there are here. Several only if two accounts of a file have an id for two records:
/// then it says nothing by itself.
pub(super) type Linked = HashMap<String, Vec<Link>>;
/// The one record of an id.
pub(super) fn only<'a>(linked: &'a Linked, outside: &str) -> Option<&'a Link> {
    match linked.get(outside).map(Vec::as_slice) {
        Some([one]) => Some(one),
        _ => None,
    }
}
/// The links of these ids there.
pub(super) async fn link(
    tx: &mut Tx<'_>,
    run: &Run,
    kind: &str,
    outside: &[String],
) -> Result<Linked, ErrorCode> {
    let (source, _, whose) = origin(run);
    let rows: Vec<(String, String, Id, Value)> = sqlx::query_as(&format!(
        "SELECT outside_id,account,id,seen FROM import_links
         WHERE workspace_id=$1 AND source=$2 AND kind=$3 AND outside_id=ANY($4)
           AND (account=ANY($5) OR {OWN} AND split_part(account,'#',2)=$6)
         ORDER BY outside_id,array_position($5,account),updated_at DESC"
    ))
    .bind(run.auth.workspace)
    .bind(source)
    .bind(kind)
    .bind(outside)
    .bind(&run.place.accounts)
    .bind(whose)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    // A key knows its account, and that one counts first.
    let own = run.place.accounts.first();
    let own = own.filter(|_| run.source == ImportSource::Hubspot);
    let mut out = Linked::new();
    for (outside, account, id, seen) in rows {
        let held = out.entry(outside).or_default();
        if held.iter().any(|l| l.id == id || Some(&l.account) == own) {
            continue;
        }
        let seen = match seen {
            Value::Object(seen) => seen,
            _ => Map::new(),
        };
        held.push(Link { account, id, seen });
    }
    Ok(out)
}
/// Links to keep.
#[derive(Default)]
pub(super) struct Links(Vec<Value>);
impl Links {
    pub fn add(&mut self, kind: &str, outside: String, id: Id, seen: Map<String, Value>) {
        self.0
            .push(json!({"k": kind, "o": outside, "i": id, "s": seen}));
    }
    pub fn held(&mut self, kind: &str, outside: String, link: &Link, seen: Map<String, Value>) {
        if link.seen != seen {
            self.0
                .push(json!({"k": kind, "o": outside, "i": link.id, "s": seen, "a": link.account}));
        }
    }
    pub async fn save(self, tx: &mut Tx<'_>, run: &Run) -> Result<(), ErrorCode> {
        if self.0.is_empty() {
            return Ok(());
        }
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
                .bind(source(run))
                .bind(run.place.accounts.first())
                .bind(&all)
                .execute(&mut **tx)
                .await
                .map_err(db)?;
        }
        Ok(())
    }
}
