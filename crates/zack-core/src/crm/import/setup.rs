//! Own fields and pipelines come before the records that use them. Only an admin can make them.
use super::shape::{Pipe, Sense};
use super::write::{Does, Done, Line, Links, before, link};
use super::{Run, values};
use crate::Tx;
use crate::access::{Viewer, db, json, unjson, wire};
use crate::crm::setup::{fields, pipelines};
use crate::sync::Frame;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sqlx::Row;
use std::collections::BTreeMap;
use zack_proto::{ErrorCode::*, *};

/// As many own fields and stages as Zack can hold.
const FIELDS: usize = 300;
const STAGES: usize = 30;
const OPTIONS: usize = 200;

/// A field on its way in, see `settle::fields`.
#[derive(Deserialize)]
struct NewField {
    of: CrmKind,
    key: String,
    name: String,
    r#type: FieldType,
    options: Vec<FieldOption>,
}
/// A pipeline on its way in. The reader writes the same.
#[derive(Deserialize)]
struct NewPipeline {
    name: Option<String>,
    #[serde(default)]
    stages: Vec<NewStage>,
}
#[derive(Deserialize)]
struct NewStage {
    outside: String,
    name: String,
    kind: StageKind,
    #[serde(default)]
    probability: Option<u8>,
}
/// Where the stages of a pipeline there are here.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Plan {
    /// Id there, id here, what it is.
    stages: Vec<(String, Id, StageKind)>,
}

/// Own fields that the values can go into, with those that this run is going to make.
pub(super) async fn sense(tx: &mut Tx<'_>, run: &Run, of: ImportKind) -> Result<Sense, ErrorCode> {
    let mut own = std::collections::HashMap::new();
    let mut pipes = vec![];
    if let Some(kind) = super::settle::owns(of) {
        for f in fields(tx, run.auth.workspace, Some(kind)).await? {
            if !f.archived {
                own.insert((kind, f.key), (f.r#type, f.options.unwrap_or_default()));
            }
        }
        for (data, _) in staged(tx, run, ImportKind::Field).await? {
            let new: NewField = unjson(data)?;
            if new.of != kind {
                continue;
            }
            let held = own.entry((kind, new.key)).or_insert((new.r#type, vec![]));
            for option in new.options {
                if held.1.len() < OPTIONS && !held.1.iter().any(|o| o.key == option.key) {
                    held.1.push(option);
                }
            }
        }
    }
    if of == ImportKind::Deal {
        let rows = sqlx::query(
            "SELECT outside_id,is_id,plan FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of='pipeline'
               AND does<>'left_out' AND is_id IS NOT NULL ORDER BY place",
        )
        .bind(run.auth.workspace)
        .bind(run.id)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        for row in rows {
            let plan: Plan = unjson(row.get("plan"))?;
            pipes.push(Pipe {
                outside: row.get("outside_id"),
                id: row.get("is_id"),
                stages: plan.stages,
            });
        }
        if pipes.is_empty() {
            // Nothing there says anything about pipelines, so everything begins in the first one.
            let all = pipelines(tx, run.auth.workspace, None).await?;
            pipes.extend(all.into_iter().find(|p| !p.archived).map(|p| {
                Pipe {
                    outside: String::new(),
                    id: p.id,
                    stages: p
                        .stages
                        .iter()
                        .map(|s| (values::squeezed(&s.name), s.id, s.kind))
                        .collect(),
                }
            }));
        }
    }
    let currency: Option<String> =
        sqlx::query_scalar("SELECT currency FROM crm_settings WHERE workspace_id=$1")
            .bind(run.auth.workspace)
            .fetch_optional(&mut **tx)
            .await
            .map_err(db)?;
    let people = run
        .people
        .iter()
        .map(|p| (p.outside.clone(), (p.is, p.name.clone())));
    Ok(Sense {
        clock: clock(tx, &run.zone).await?,
        currency: currency.unwrap_or_else(|| "EUR".into()),
        fields: Sense::reads(run, of),
        people: people.collect(),
        own,
        pipes,
    })
}
/// Rows of a kind that are or will be here.
async fn staged(
    tx: &mut Tx<'_>,
    run: &Run,
    of: ImportKind,
) -> Result<Vec<(Value, Option<Id>)>, ErrorCode> {
    sqlx::query_as(
        "SELECT data,is_id FROM import_rows WHERE workspace_id=$1 AND run_id=$2 AND of=$3 AND does IN ('new','changed') ORDER BY place",
    )
    .bind(run.auth.workspace)
    .bind(run.id)
    .bind(wire(&of))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}
/// When the clocks of a place were changed. Files say what the clock showed.
async fn clock(tx: &mut Tx<'_>, zone: &str) -> Result<values::Clock, ErrorCode> {
    if zone == "UTC" {
        return Ok(values::Clock::default());
    }
    let turns: Vec<(Time, i64)> = sqlx::query_as(
        "WITH days AS (SELECT d,extract(epoch FROM (d AT TIME ZONE $1)-(d AT TIME ZONE 'UTC'))::bigint AS o
             FROM generate_series('1970-01-01Z'::timestamptz,'2050-01-01Z'::timestamptz,'24 hours') d),
           turns AS (SELECT d FROM (SELECT d,o,lead(o) OVER (ORDER BY d) AS next FROM days) x WHERE next<>o),
           fine AS (SELECT t,o,lag(o) OVER (PARTITION BY d ORDER BY t) AS was FROM (SELECT d,t,
               extract(epoch FROM (t AT TIME ZONE $1)-(t AT TIME ZONE 'UTC'))::bigint AS o
             FROM turns,generate_series(d,d+interval '24 hours',interval '15 minutes') t) x)
         (SELECT d,o FROM days ORDER BY d LIMIT 1) UNION ALL SELECT t,o FROM fine WHERE o<>was ORDER BY 1",
    )
    .bind(zone)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    Ok(values::Clock(turns))
}

pub(super) async fn work(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
    of: ImportKind,
    lines: Vec<Line>,
) -> Result<Vec<Done>, ErrorCode> {
    match of {
        ImportKind::Field => make_fields(tx, viewer, run, frame, lines).await,
        _ => make_pipelines(tx, viewer, run, frame, lines).await,
    }
}

async fn make_fields(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
    lines: Vec<Line>,
) -> Result<Vec<Done>, ErrorCode> {
    let workspace = viewer.workspace;
    let dry = run.state == ImportState::Reading;
    let mut all = fields(tx, workspace, None).await?;
    let mut done = vec![];
    for line in lines {
        let new: NewField = unjson(Value::Object(line.data.clone()))?;
        let name = values::cut(&new.name, 180).0;
        let who = (Some(line.outside.clone()), Some(name.clone()));
        let of = ImportKind::Field;
        let count = all.iter().filter(|f| f.of == new.of).count();
        let held = all.iter_mut().find(|f| f.of == new.of && f.key == new.key);
        let Some(held) = held else {
            let why = match () {
                () if !viewer.admin => Some(ImportWhy::AdminOnly),
                () if count >= FIELDS => Some(ImportWhy::TooMany),
                () => None,
            };
            if let Some(why) = why {
                run.problem(of, who, why, Some(name));
                done.push(Done::out(line));
                continue;
            }
            let id = line.is.unwrap_or_else(Id::new_v4);
            let mut field = Field {
                id,
                rev: Rev::from(1),
                of: new.of,
                key: new.key,
                name,
                r#type: new.r#type,
                options: Some(new.options).filter(|o| !o.is_empty()),
                group: None,
                required: None,
                position: 0.0,
                archived: false,
            };
            if !dry {
                field.position = sqlx::query_scalar(
                    "INSERT INTO crm_fields(workspace_id,id,of,key,name,type,options,position)
                     SELECT $1,$2,$3,$4,$5,$6,$7,COALESCE(max(position)+1000,0) FROM crm_fields WHERE workspace_id=$1 AND of=$3
                     RETURNING position",
                )
                .bind(workspace)
                .bind(id)
                .bind(wire(&field.of))
                .bind(&field.key)
                .bind(&field.name)
                .bind(wire(&field.r#type))
                .bind(json(&field.options.clone().unwrap_or_default())?)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                before(tx, run, of, id, None, &Map::new(), 1).await?;
                frame.upsert("crm_field", id, Rev::from(1));
            }
            all.push(field);
            done.push(Done::is(line, id, Does::New));
            continue;
        };
        // One that is off stays off, and its values stay there.
        let list = matches!(held.r#type, FieldType::Choice | FieldType::Choices) && !held.archived;
        let old = held.options.clone().unwrap_or_default();
        let mut options = old.clone();
        for option in new.options.into_iter().filter(|_| list && viewer.admin) {
            if options.len() < OPTIONS && !options.iter().any(|o| o.key == option.key) {
                options.push(option);
            }
        }
        let changed = options.len() != old.len();
        let id = held.id;
        if changed {
            held.options = Some(options.clone());
            if !dry {
                let rev: i64 = sqlx::query_scalar(
                    "UPDATE crm_fields SET options=$3,rev=rev+1,updated_at=now() WHERE workspace_id=$1 AND id=$2 RETURNING rev",
                )
                .bind(workspace)
                .bind(id)
                .bind(json(&options)?)
                .fetch_one(&mut **tx)
                .await
                .map_err(db)?;
                let (was, wrote) = (json!({"options": old}), json!({"options": options}));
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
                frame.upsert("crm_field", id, Rev::new(rev)?);
            }
        }
        let does = if changed { Does::Changed } else { Does::Same };
        done.push(Done::is(line, id, does));
    }
    Ok(done)
}

async fn make_pipelines(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &mut Run,
    frame: &mut Frame,
    lines: Vec<Line>,
) -> Result<Vec<Done>, ErrorCode> {
    let workspace = viewer.workspace;
    let dry = run.state == ImportState::Reading;
    let of = ImportKind::Pipeline;
    let mut all = pipelines(tx, workspace, None).await?;
    let mut done = vec![];
    for line in lines {
        let new: NewPipeline = unjson(Value::Object(line.data.clone()))?;
        let name = new
            .name
            .as_deref()
            .map(|n| values::cut(n, 180).0)
            .filter(|n| !n.is_empty());
        let who = (Some(line.outside.clone()), name.clone());
        let stage_there = |s: &NewStage| {
            format!("{}/{}", line.outside, s.outside)
                .chars()
                .take(200)
                .collect::<String>()
        };
        let asked: Vec<String> = new.stages.iter().map(stage_there).collect();
        let linked = link(tx, run, "pipeline", std::slice::from_ref(&line.outside)).await?;
        let linked_stages = link(tx, run, "stage", &asked).await?;
        let by_name = |p: &&Pipeline| {
            !p.archived
                && name
                    .as_deref()
                    .is_none_or(|n| values::squeezed(&p.name) == values::squeezed(n))
        };
        let held = linked
            .get(&line.outside)
            .and_then(|l| all.iter().position(|p| p.id == l.id && !p.archived));
        let held = held.or_else(|| all.iter().position(|p| by_name(&p)));
        // The ids that the look before gave to what is new.
        let planned: Plan = line
            .plan
            .clone()
            .map(unjson)
            .transpose()?
            .unwrap_or_default();
        let given = |outside: &str| {
            planned
                .stages
                .iter()
                .find(|(o, ..)| o == outside)
                .map(|(_, id, _)| *id)
        };
        let mut stages = held.map(|n| all[n].stages.clone()).unwrap_or_default();
        let old = stages.clone();
        let mut plan = Plan::default();
        let mut missing = vec![];
        for stage in &new.stages {
            let small = values::squeezed(&stage.name);
            let by_link = linked_stages
                .get(&stage_there(stage))
                .and_then(|l| stages.iter().find(|s| s.id == l.id));
            let by_name = || {
                stages.iter().find(|s| {
                    values::squeezed(&s.name) == small && (s.kind == stage.kind || held.is_some())
                })
            };
            // There is one stage for what is won, whatever it is called there.
            let won = || {
                stages
                    .iter()
                    .find(|s| stage.kind == StageKind::Won && s.kind == StageKind::Won)
            };
            let one_lost = new
                .stages
                .iter()
                .filter(|s| s.kind == StageKind::Lost)
                .count()
                == 1;
            let lost = || {
                let mut all = stages.iter().filter(|s| s.kind == StageKind::Lost);
                let first = all
                    .next()
                    .filter(|_| stage.kind == StageKind::Lost && one_lost);
                first.filter(|_| all.next().is_none())
            };
            if let Some(s) = by_link.or_else(by_name).or_else(won).or_else(lost) {
                plan.stages.push((stage.outside.clone(), s.id, s.kind));
                continue;
            }
            if !viewer.admin || stages.len() >= STAGES {
                missing.push(stage.name.clone());
                continue;
            }
            let made = made(
                &stage.name,
                stage.kind,
                stage.probability,
                given(&stage.outside),
            )?;
            plan.stages
                .push((stage.outside.clone(), made.id, made.kind));
            // What ends stands at the end.
            let place = match made.kind {
                StageKind::Open => stages.iter().position(|s| s.kind != StageKind::Open),
                StageKind::Won => stages.iter().position(|s| s.kind == StageKind::Lost),
                StageKind::Lost => None,
            };
            stages.insert(place.unwrap_or(stages.len()), made);
        }
        if held.is_none() && !viewer.admin {
            run.problem(of, who, ImportWhy::AdminOnly, name);
            done.push(Done::out(line));
            continue;
        }
        if held.is_none() {
            // Every pipeline has all three.
            for (kind, name) in [
                (StageKind::Open, "Open"),
                (StageKind::Won, "Won"),
                (StageKind::Lost, "Lost"),
            ] {
                if !stages.iter().any(|s| s.kind == kind) {
                    let key = format!("+{}", wire(&kind));
                    let made = made(name, kind, None, given(&key))?;
                    plan.stages.push((key, made.id, kind));
                    let place = match kind {
                        StageKind::Open => Some(0),
                        StageKind::Won => stages.iter().position(|s| s.kind == StageKind::Lost),
                        StageKind::Lost => None,
                    };
                    stages.insert(place.unwrap_or(stages.len()), made);
                }
            }
            spread(&mut stages, &new.stages);
        }
        for name in missing {
            let why = if viewer.admin {
                ImportWhy::TooMany
            } else {
                ImportWhy::AdminOnly
            };
            run.problem(of, who.clone(), why, Some(name));
        }
        let (id, does) = match held {
            Some(n) if stages == old => (all[n].id, Does::Same),
            Some(n) => (all[n].id, Does::Changed),
            None => (line.is.unwrap_or_else(Id::new_v4), Does::New),
        };
        match held {
            Some(n) => all[n].stages = stages.clone(),
            None => all.push(Pipeline {
                id,
                rev: Rev::from(1),
                name: name.clone().unwrap_or_else(|| "Sales".into()),
                position: 0.0,
                stages: stages.clone(),
                goals: None,
                archived: false,
            }),
        }
        if !dry && does != Does::Same {
            let rev: i64 = sqlx::query_scalar(
                "INSERT INTO crm_pipelines AS p(workspace_id,id,name,stages,position)
                 SELECT $1,$2,$3,$4,COALESCE(max(position)+1000,0) FROM crm_pipelines WHERE workspace_id=$1
                 ON CONFLICT(workspace_id,id) DO UPDATE SET stages=excluded.stages,rev=p.rev+1,updated_at=now() RETURNING rev",
            )
            .bind(workspace)
            .bind(id)
            .bind(name.as_deref().unwrap_or("Sales"))
            .bind(json(&stages)?)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
            let was = json!({"stages": old});
            let was = was.as_object().filter(|_| does == Does::Changed);
            let wrote = json!({"stages": stages});
            before(
                tx,
                run,
                of,
                id,
                was,
                wrote.as_object().ok_or(Unavailable)?,
                rev,
            )
            .await?;
            frame.upsert("crm_pipeline", id, Rev::new(rev)?);
        }
        if !dry {
            let mut links = Links::default();
            for (outside, stage, _) in plan.stages.iter().filter(|(o, ..)| !o.starts_with('+')) {
                let there = format!("{}/{outside}", line.outside)
                    .chars()
                    .take(200)
                    .collect();
                links.add("stage", there, *stage, Map::new());
            }
            links.save(tx, run).await?;
        }
        let mut one = Done::is(line, id, does);
        one.plan = json(&plan)?;
        done.push(one);
    }
    Ok(done)
}
fn made(
    name: &str,
    kind: StageKind,
    probability: Option<u8>,
    id: Option<Id>,
) -> Result<DealStage, ErrorCode> {
    Ok(DealStage {
        id: id.unwrap_or_else(Id::new_v4),
        name: Short::new(&values::cut(name, 80).0).ok_or(Unavailable)?,
        kind,
        probability: match kind {
            StageKind::Open => probability.unwrap_or(50).min(99),
            StageKind::Won => 100,
            StageKind::Lost => 0,
        },
        stale_days: None,
        needs: None,
        on_enter: None,
    })
}
/// Nobody said how likely a stage is, so each one is a bit more likely than the one before.
fn spread(stages: &mut [DealStage], new: &[NewStage]) {
    let said: BTreeMap<String, u8> = new
        .iter()
        .filter_map(|s| Some((values::squeezed(&s.name), s.probability?)))
        .collect();
    let open = stages.iter().filter(|s| s.kind == StageKind::Open).count();
    for (n, stage) in stages
        .iter_mut()
        .filter(|s| s.kind == StageKind::Open)
        .enumerate()
    {
        if !said.contains_key(&values::squeezed(&stage.name)) {
            stage.probability = u8::try_from((n + 1) * 100 / (open + 1)).unwrap_or(50);
        }
    }
}
