//! What the columns, the people and the names of a run mean, once all of its rows are there.
use super::links;
use super::values::{self, Signs, Way};
use super::{Column, Outside, Run, keep};
use crate::Tx;
use crate::access::{db, wire};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use zack_proto::crm_columns::{self, Goes, KNOWN};
use zack_proto::same::{core as bare, mail_domain};
use zack_proto::*;

/// The field as it is kept, if there is one. `-` is nowhere.
pub(super) fn field(of: ImportKind, name: &str) -> Option<String> {
    let known = name == "-" || KNOWN.iter().any(|k| k.of == of && k.field == name);
    let own = name.strip_prefix("fields.").is_some_and(is_field_key) && owns(of).is_some();
    (known || own).then(|| name.to_owned())
}
/// The records that have own fields.
pub(super) fn owns(of: ImportKind) -> Option<CrmKind> {
    match of {
        ImportKind::Contact => Some(CrmKind::Contact),
        ImportKind::Company => Some(CrmKind::Company),
        ImportKind::Deal => Some(CrmKind::Deal),
        _ => None,
    }
}
/// The head of `name` without the number that parts it from another one with the same head.
pub(super) fn twin<'a>(name: &'a str, all: &[String]) -> Option<&'a str> {
    let (head, n) = name.strip_suffix(')')?.rsplit_once(" (")?;
    (n.parse::<u32>().is_ok() && all.iter().any(|a| a == head)).then_some(head)
}
pub(super) fn guess(of: ImportKind, name: &str) -> String {
    match crm_columns::goes(of, name) {
        Goes::To(field) => field.to_owned(),
        Goes::Own(key) if owns(of).is_some() => format!("fields.{key}"),
        _ => "-".into(),
    }
}
/// The name of a line that has no id of its own. The same line has the same one again.
pub(super) fn print(data: &Map<String, Value>) -> String {
    let sorted: BTreeMap<&String, &Value> = data.iter().collect();
    let digest = Sha256::digest(serde_json::to_vec(&sorted).unwrap_or_default());
    format!("line:{}", hex::encode(&digest[..16]))
}

pub(super) async fn settle(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    // An earlier look planned something else.
    sqlx::query(
        "UPDATE import_rows SET is_id=NULL,does=NULL,plan=NULL,keys='{}'
         WHERE workspace_id=$1 AND run_id=$2 AND (does IS NOT NULL OR keys<>'{}')",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    look(tx, run).await?;
    people(tx, run).await?;
    fields(tx, run).await?;
    if run.source == ImportSource::Csv {
        companies(tx, run).await?;
        pipelines(tx, run).await?;
    }
    Ok(())
}

/// So many lines are read at once.
const LINES: i64 = 1000;

/// What is in the columns, in every line of them. One that is empty everywhere is none.
async fn look(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    let mut all: HashMap<(ImportKind, String), (Signs, Vec<String>)> = HashMap::new();
    let mut hubspot = false;
    let of_lines = |of: &ImportKind| !matches!(of, ImportKind::Field | ImportKind::Pipeline);
    for of in super::ORDER.into_iter().filter(of_lines) {
        let mut after = 0;
        loop {
            let rows: Vec<(i64, Value)> = sqlx::query_as(
                "SELECT place,data FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND place>$4 ORDER BY place LIMIT $5",
            )
            .bind(run.auth.workspace)
            .bind(run.id)
            .bind(wire(&of))
            .bind(after)
            .bind(LINES)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
            let Some((last, _)) = rows.last() else {
                break;
            };
            after = *last;
            for (_, data) in rows {
                let Value::Object(data) = data else {
                    continue;
                };
                for (column, cell) in data {
                    let Some(cell) = cell.as_str().filter(|_| !column.starts_with('=')) else {
                        continue;
                    };
                    let mut heads = run.columns.iter();
                    hubspot = hubspot
                        || heads
                            .find(|c| c.of == of && c.column == column)
                            .is_some_and(|c| links::theirs(c, cell));
                    let (signs, samples) = all.entry((of, column)).or_default();
                    signs.see(cell);
                    let sample = values::cut(cell, 80).0;
                    if samples.len() < 3 && !samples.contains(&sample) {
                        samples.push(sample);
                    }
                }
            }
        }
    }
    run.place.hubspot = hubspot;
    let america = run.zone.starts_with("America/") || run.zone.starts_with("US/");
    let file = run.source == ImportSource::Csv;
    run.columns.retain_mut(|c| {
        let Some((signs, samples)) = all.remove(&(c.of, c.column.clone())) else {
            return false;
        };
        c.way = if file {
            signs.way(america)
        } else {
            Way::default()
        };
        c.samples = samples;
        if c.r#type.is_none() && c.field.starts_with("fields.") {
            c.r#type = Some(signs.fits(c.way));
        }
        true
    });
    Ok(())
}

/// The columns that go somewhere. Of several for one field the first one counts: what somebody said,
/// then the better name for it, then as they stand.
pub(super) fn columns(run: &Run, of: ImportKind) -> Vec<&Column> {
    let mine = run.columns.iter().filter(|c| c.of == of && c.field != "-");
    let mut mine: Vec<_> = mine.collect();
    mine.sort_by_key(|c| (c.guessed, crm_columns::rank(of, &c.field, &c.column)));
    mine
}
/// The heads in the data that hold this field, the ones without a column too.
pub(super) fn heads(run: &Run, of: ImportKind, field: &str) -> Vec<String> {
    let columns = columns(run, of).into_iter().filter(|c| c.field == field);
    let columns = columns.map(|c| c.column.clone());
    columns.chain([format!("={field}")]).collect()
}

/// Who the people of the other program are here: by their address, in a file by their name.
async fn people(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    let mut records: BTreeMap<String, u32> = BTreeMap::new();
    for of in super::ORDER {
        for field in ["owner", "author"] {
            let heads = heads(run, of, field);
            let found: Vec<(String, i64)> = sqlx::query_as(
                "SELECT c.value,count(*) FROM import_rows r CROSS JOIN LATERAL jsonb_each_text(r.data) c
                 WHERE r.workspace_id=$1 AND r.run_id=$2 AND r.of=$3 AND r.data ?| $4 AND c.key=ANY($4) GROUP BY c.value",
            )
            .bind(run.auth.workspace)
            .bind(run.id)
            .bind(wire(&of))
            .bind(heads)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
            for (who, n) in found {
                *records.entry(who).or_default() += u32::try_from(n).unwrap_or(u32::MAX);
            }
        }
    }
    for (who, _) in records.iter().take(1000) {
        if !run.people.iter().any(|p| p.outside == *who) {
            run.people.push(ImportPerson {
                outside: who.clone(),
                name: values::cut(who, 180).0,
                email: values::mail(who),
                is: None,
                records: 0,
            });
        }
    }
    let here: Vec<(Id, String, Option<String>)> = sqlx::query_as(
        "SELECT id,lower(name),lower(verified_email) FROM actors
         WHERE workspace_id=$1 AND kind='human' AND enabled AND archived_at IS NULL",
    )
    .bind(run.auth.workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for person in &mut run.people {
        person.records = records.get(&person.outside).copied().unwrap_or(0);
        if run.place.named.contains(&person.outside) {
            continue;
        }
        let mail = person.email.as_ref().map(|m| m.to_lowercase());
        let name = person.name.trim().to_lowercase();
        let by_mail = here.iter().find(|(.., at)| mail.is_some() && *at == mail);
        let mut by_name = here.iter().filter(|(_, n, _)| mail.is_none() && *n == name);
        // Two people with the same name are nobody.
        let by_name = by_name.next().filter(|_| by_name.next().is_none());
        let is = by_mail.or(by_name).map(|(id, ..)| *id);
        // What only one person sees belongs to nobody else.
        person.is = is.filter(|id| run.scope == Scope::Workspace || *id == run.owner);
    }
    // Who looks after nothing that comes over is nobody's question.
    run.people.retain(|p| p.records > 0);
    run.people
        .sort_by(|a, b| b.records.cmp(&a.records).then_with(|| a.name.cmp(&b.name)));
    Ok(())
}

/// The own fields that the columns go into, as rows of their own.
async fn fields(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    drop_derived(tx, run, ImportKind::Field, "").await?;
    let mut all: BTreeMap<String, Map<String, Value>> = BTreeMap::new();
    for c in &run.columns {
        let Some((of, key)) = owns(c.of).zip(c.field.strip_prefix("fields.")) else {
            continue;
        };
        let kind = c.r#type.unwrap_or(FieldType::Text);
        // A list this long is no choice any more.
        let list = matches!(kind, FieldType::Choice | FieldType::Choices);
        let kind = if list && !(1..=200).contains(&c.options.len()) {
            FieldType::Text
        } else {
            kind
        };
        let data = json!({"of": of, "key": key, "name": c.name.as_ref().unwrap_or(&c.column), "type": kind, "options": c.options});
        let Value::Object(data) = data else {
            continue;
        };
        match all.entry(format!("{}:{key}", wire(&of))) {
            Entry::Vacant(free) => drop(free.insert(data)),
            // Two columns for one field. It has to hold what is in both.
            Entry::Occupied(mut held) if held.get()["type"] != data["type"] => {
                held.get_mut().insert("type".into(), json!(FieldType::Text));
            }
            Entry::Occupied(_) => {}
        }
    }
    let all = all.into_iter().map(|(id, data)| Outside {
        of: ImportKind::Field,
        id,
        data,
    });
    let all = all.collect();
    keep(tx, run, all).await
}
/// Rows that an earlier look made up. What goes where may have changed since.
async fn drop_derived(
    tx: &mut Tx<'_>,
    run: &mut Run,
    of: ImportKind,
    begins: &str,
) -> Result<(), ErrorCode> {
    let gone = sqlx::query(
        "DELETE FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND starts_with(outside_id,$4)",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(begins)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    if let Some(count) = run.counts.get_mut(&of) {
        count.all = count
            .all
            .saturating_sub(u32::try_from(gone.rows_affected()).unwrap_or(0));
        if count.all == 0 {
            run.counts.remove(&of);
        }
    }
    Ok(())
}

/// The values of these fields in all rows of a kind, side by side.
async fn cells<const N: usize>(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
    fields: [&str; N],
) -> Result<Vec<[Option<String>; N]>, ErrorCode> {
    let heads = fields.map(|f| json!(heads(run, of, f)));
    let rows: Vec<Vec<Option<String>>> = sqlx::query_scalar(
        "SELECT DISTINCT ARRAY(SELECT (SELECT r.data->>h.name FROM jsonb_array_elements_text(f.heads) WITH ORDINALITY h(name,n)
             WHERE r.data ? h.name ORDER BY h.n LIMIT 1) FROM unnest($4::jsonb[]) WITH ORDINALITY f(heads,n) ORDER BY f.n)
         FROM import_rows r WHERE r.workspace_id=$1 AND r.run_id=$2 AND r.of=$3 AND NOT r.data ? '=twice'",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .bind(heads.to_vec())
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(rows
        .into_iter()
        .filter_map(|row| row.try_into().ok())
        .collect())
}

/// A file of people names their companies. Each of them is a company, once.
async fn companies(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    drop_derived(tx, run, ImportKind::Company, "name:").await?;
    let there = cells(tx, run, ImportKind::Company, ["name"]).await?;
    let there: HashSet<String> = there
        .into_iter()
        .filter_map(|[name]| Some(values::name_key(&name?)))
        .collect();
    let mut cores: HashMap<String, u32> = HashMap::new();
    for name in &there {
        *cores.entry(bare(name)).or_default() += 1;
    }
    let mut named: BTreeMap<String, (BTreeMap<String, u32>, BTreeSet<String>)> = BTreeMap::new();
    let mut found = cells(
        tx,
        run,
        ImportKind::Contact,
        ["company", "email", "companies", "main_company"],
    )
    .await?;
    found.extend(
        cells(
            tx,
            run,
            ImportKind::Deal,
            ["company", "", "companies", "main_company"],
        )
        .await?,
    );
    for [name, mail, ids, main] in found {
        let Some(name) = name.filter(|_| ids.is_none() && main.is_none()) else {
            continue;
        };
        // `Acme` is the `Acme GmbH` of the other file, unless there is an `Acme AG` too.
        let key = bare(&name);
        let known = cores.get(&key) == Some(&1) || there.contains(&values::name_key(&name));
        if key.is_empty() || known {
            continue;
        }
        let one = named.entry(key).or_default();
        *one.0.entry(name).or_default() += 1;
        let mail = mail
            .as_deref()
            .and_then(|m| values::mail(values::parts(m).next()?));
        one.1.extend(mail.as_deref().and_then(mail_domain));
    }
    let all = named.into_iter().map(|(key, (names, domains))| {
        let mut data = Map::new();
        // As most of them write it.
        let name = names
            .into_iter()
            .max_by_key(|(_, n)| *n)
            .map(|(name, _)| name);
        data.insert("=name".into(), name.into());
        // Two addresses that end differently do not say which one is theirs.
        if let (1, Some(domain)) = (domains.len(), domains.into_iter().next()) {
            data.insert("=domain".into(), domain.into());
        }
        Outside {
            of: ImportKind::Company,
            id: format!("name:{key}"),
            data,
        }
    });
    let all = all.collect();
    keep(tx, run, all).await
}
/// Whether the name of a stage says that a deal ends there.
fn ends(name: &str) -> Option<StageKind> {
    let name = name.to_lowercase();
    let any = |words: &[&str]| words.iter().any(|w| name.contains(w));
    if any(&["lost", "verloren", "abgelehnt", "absage"]) {
        Some(StageKind::Lost)
    } else if any(&["won", "gewonnen"]) {
        Some(StageKind::Won)
    } else {
        None
    }
}
/// A file of deals names pipelines and stages, and says nothing about their order.
async fn pipelines(tx: &mut Tx<'_>, run: &mut Run) -> Result<(), ErrorCode> {
    drop_derived(tx, run, ImportKind::Pipeline, "name:").await?;
    let mut all: BTreeMap<String, (Option<String>, BTreeMap<String, String>)> = BTreeMap::new();
    for [pipeline, stage] in cells(tx, run, ImportKind::Deal, ["pipeline", "stage"]).await? {
        let key = pipeline
            .as_deref()
            .map(values::squeezed)
            .unwrap_or_default();
        let one = all
            .entry(key)
            .or_insert_with(|| (pipeline, BTreeMap::new()));
        if let Some(stage) = stage {
            one.1.insert(values::squeezed(&stage), stage);
        }
    }
    let all = all.into_iter().map(|(key, (name, stages))| {
        let stages: Vec<Value> = stages
            .into_iter()
            .map(|(key, name)| json!({"outside": key, "kind": ends(&name).unwrap_or(StageKind::Open), "name": name}))
            .collect();
        let mut data = Map::new();
        data.insert("name".into(), json!(name));
        data.insert("stages".into(), stages.into());
        Outside { of: ImportKind::Pipeline, id: format!("name:{key}"), data }
    });
    let all = all.collect();
    keep(tx, run, all).await
}
