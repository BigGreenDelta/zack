//! One page of what a team sells. Everything is counted by Postgres over the deals, notes and tasks
//! that the viewer may see, so a sum says nothing about what somebody keeps private.
use super::{deals, query::Setup};
use crate::access::{Viewer, accountable, db, refuse, wrong};
use crate::{
    Call, Tx, deal_stage, deal_visible, deal_weighted, human_of, issue_visible, note_visible,
};
use chrono::{Datelike, Months};
use sqlx::{Row, postgres::PgRow};
use std::collections::BTreeMap;
use zack_proto::{ErrorCode::*, *};

/// A report over more than this answers nobody's question.
const YEARS: i32 = 10;

/// The deals of the report, each with its owner and the day it was made on. Binds
/// $5 pipeline, $6 person, $7 and $8 the first and the last day, $9 zone.
///
/// A closed deal counts on its closing day, which never lies ahead.
macro_rules! mine {
    () => {
        concat!(
            "WITH mine AS (SELECT d.id,d.stage_id,d.state,d.currency,COALESCE(d.cents,0) AS cents,COALESCE(",
            deal_weighted!("COALESCE(d.probability,s.probability)"),
            ",0) AS weighted,d.close_on,d.reason,(d.created_at AT TIME ZONE $9)::date AS made,d.owner_id AS person FROM deals d ",
            deal_stage!(),
            " WHERE d.workspace_id=$1 AND d.archived_at IS NULL AND ($5::uuid IS NULL OR d.pipeline_id=$5) AND ",
            deal_visible!(),
            "), f AS (SELECT *,state='open' OR close_on BETWEEN $7 AND $8 AS here FROM mine WHERE $6::uuid IS NULL OR person=$6)"
        )
    };
}

#[derive(Default, Clone)]
struct Sum {
    count: u32,
    money: BTreeMap<String, i64>,
}
impl Sum {
    fn add(&mut self, count: u32, currency: &str, cents: i64) {
        self.count += count;
        *self.money.entry(currency.to_owned()).or_default() += cents;
    }
    fn done(self) -> ReportSum {
        ReportSum {
            count: self.count,
            money: money(self.money),
        }
    }
}
fn money(all: BTreeMap<String, i64>) -> Vec<Money> {
    let one = |(currency, cents)| Money { currency, cents };
    all.into_iter().map(one).collect()
}

/// The days that were asked for. A side that is left out makes it a whole year.
fn span(input: &CrmReportInput, today: Date) -> Result<(Date, Date), ErrorCode> {
    let year = |day: Option<Date>| day.unwrap_or(today).year();
    let from = input
        .from
        .or_else(|| Date::from_ymd_opt(year(input.to), 1, 1));
    let to = input
        .to
        .or_else(|| Date::from_ymd_opt(year(input.from), 12, 31));
    let (from, to) = (from.ok_or(InvalidInput)?, to.ok_or(InvalidInput)?);
    if to < from || to.year() - from.year() > YEARS {
        return Err(refuse(
            InvalidInput,
            format!("A report covers at most {YEARS} years."),
            "Ask for a shorter time.",
        ));
    }
    Ok((from, to))
}
/// The first days of all months, also of those in which nothing happened.
fn months(from: Date, to: Date) -> Vec<Date> {
    let first = from.with_day(1);
    std::iter::successors(first, |m| m.checked_add_months(Months::new(1)))
        .take_while(|m| *m <= to)
        .collect()
}

#[derive(Default)]
struct Person {
    won: Sum,
    lost: Sum,
    open: Sum,
    goal: BTreeMap<String, i64>,
    /// Notes, calls, emails, meetings, tasks.
    did: [u32; 5],
}
#[derive(Default)]
struct Month {
    won: BTreeMap<String, i64>,
    open: BTreeMap<String, i64>,
    weighted: BTreeMap<String, i64>,
}

pub async fn crm_report(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: CrmReportInput,
) -> Result<CrmReportOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let workspace = viewer.workspace;
    let Setup {
        zone,
        pipelines,
        now,
        ..
    } = Setup::load(tx, &viewer).await?;
    let (from, to) = span(&input, crate::time::day_in(tx, now, &zone).await?)?;
    // What an agent looks after counts for its person.
    let owner = match input.owner {
        Some(owner) => Some(
            accountable(tx, workspace, owner)
                .await
                .map_err(|_| wrong("owner"))?,
        ),
        None => None,
    };
    if input
        .pipeline
        .is_some_and(|id| !pipelines.iter().any(|p| p.id == id))
    {
        return Err(wrong("pipeline"));
    }
    macro_rules! ask {
        ($sql:expr) => {
            sqlx::query($sql)
                .bind(workspace)
                .bind(viewer.actor)
                .bind(viewer.owner)
                .bind(viewer.delegated)
                .bind(input.pipeline)
                .bind(owner)
                .bind(from)
                .bind(to)
                .bind(&zone)
                .fetch_all(&mut **tx)
                .await
                .map_err(db)?
        };
    }

    let days = months(from, to);
    let mut each: Vec<Month> = days.iter().map(|_| Month::default()).collect();
    let at = |day: Date| days.iter().position(|m| Some(*m) == day.with_day(1));
    let [mut won, mut lost, mut created, mut open] = std::array::from_fn(|_| Sum::default());
    let mut weighted = BTreeMap::new();
    let mut stages: BTreeMap<Id, Sum> = BTreeMap::new();
    let mut reasons: BTreeMap<Option<String>, (String, Sum)> = BTreeMap::new();
    let mut people: BTreeMap<Option<Id>, Person> = BTreeMap::new();

    let rows = ask!(concat!(
        mine!(),
        " SELECT state,stage_id,person,currency,CASE WHEN state<>'lost' THEN date_trunc('month',close_on)::date END AS month,
             CASE WHEN state='lost' THEN NULLIF(btrim(reason),'') END AS why,
             count(*) AS count,sum(cents)::bigint AS cents,sum(weighted)::bigint AS weighted
           FROM f WHERE here GROUP BY 1,2,3,4,5,6 ORDER BY 1,2,3,4,5,6"
    ));
    for row in &rows {
        let currency: &str = row.get("currency");
        let (n, cents) = (number(row, "count")?, row.get("cents"));
        let person = people.entry(row.get("person")).or_default();
        let month = row.get::<Option<Date>, _>("month").and_then(at);
        stages
            .entry(row.get("stage_id"))
            .or_default()
            .add(n, currency, cents);
        match row.get("state") {
            "won" => {
                won.add(n, currency, cents);
                person.won.add(n, currency, cents);
                if let Some(m) = month {
                    *each[m].won.entry(currency.into()).or_default() += cents;
                }
            }
            "lost" => {
                lost.add(n, currency, cents);
                person.lost.add(n, currency, cents);
                let why: Option<String> = row.get("why");
                // "Price" and "price" are one reason, written as it came first.
                let key = why.as_ref().map(|w| w.to_lowercase());
                let entry = reasons.entry(key);
                let entry = entry.or_insert_with(|| (why.unwrap_or_default(), Sum::default()));
                entry.1.add(n, currency, cents);
            }
            _ => {
                let likely: i64 = row.get("weighted");
                open.add(n, currency, cents);
                person.open.add(n, currency, cents);
                *weighted.entry(currency.to_owned()).or_default() += likely;
                if let Some(m) = month {
                    *each[m].open.entry(currency.into()).or_default() += cents;
                    *each[m].weighted.entry(currency.into()).or_default() += likely;
                }
            }
        }
    }
    let rows = ask!(concat!(
        mine!(),
        " SELECT currency,count(*) AS count,sum(cents)::bigint AS cents FROM f WHERE made BETWEEN $7 AND $8 GROUP BY 1"
    ));
    for row in &rows {
        created.add(number(row, "count")?, row.get("currency"), row.get("cents"));
    }
    // Ported from `wonDealStats` in `src/features/stats/wonDealStats.ts` of warpdrive (MIT, 0040c18f):
    // a deal that was written down after it was won took no time.
    let rows = ask!(concat!(
        mine!(),
        " SELECT avg(close_on-made) FILTER (WHERE close_on>=made)::float8 AS days FROM f WHERE here AND state='won'"
    ));
    let days_to_win = rows.first().and_then(|r| r.get("days"));

    // Ported from `stageConversion` in `src/features/stats/stageConversion.ts` of warpdrive (MIT,
    // 0040c18f), and changed: it counts who came to a stage in this time, not who was made in it, and
    // the mean of the stays instead of the median. A deal that went back later still went on. The moves
    // are read once, from the last one back, so that each knows what came after it.
    let rows = ask!(concat!(
        "WITH ranks AS (SELECT p.id AS pipeline_id,(x.stage->>'id')::uuid AS stage_id,x.n FROM crm_pipelines p
           CROSS JOIN LATERAL jsonb_array_elements(p.stages) WITH ORDINALITY x(stage,n) WHERE p.workspace_id=$1),
         moves AS (SELECT m.deal_id,m.pipeline_id,m.stage_id,m.state,m.at,r.n,lag(m.at) OVER later AS until,
             bool_or(m.state='won') OVER (later ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS won,
             max(r.n) FILTER (WHERE m.state='open') OVER (PARTITION BY m.deal_id,m.pipeline_id ORDER BY m.at DESC,m.id DESC
               ROWS BETWEEN UNBOUNDED PRECEDING AND 1 PRECEDING) AS furthest
           FROM deal_moves m JOIN deals d ON d.workspace_id=$1 AND d.id=m.deal_id
           LEFT JOIN ranks r ON r.pipeline_id=m.pipeline_id AND r.stage_id=m.stage_id
           WHERE m.workspace_id=$1 AND d.archived_at IS NULL AND ($6::uuid IS NULL OR $6=d.owner_id) AND ",
        deal_visible!(),
        " WINDOW later AS (PARTITION BY m.deal_id ORDER BY m.at DESC,m.id DESC)) SELECT m.stage_id,count(DISTINCT m.deal_id) AS came,
             count(DISTINCT m.deal_id) FILTER (WHERE m.state='won' OR m.won OR m.furthest>m.n) AS went_on,
             (avg(extract(epoch FROM COALESCE(m.until,now())-m.at)) FILTER (WHERE m.state='open')/86400)::float8 AS days
           FROM moves m WHERE ($5::uuid IS NULL OR m.pipeline_id=$5) AND (m.at AT TIME ZONE $9)::date BETWEEN $7 AND $8 GROUP BY 1"
    ));
    let mut passed = BTreeMap::new();
    for row in &rows {
        let one = (
            number(row, "came")?,
            number(row, "went_on")?,
            row.get::<Option<f64>, _>("days"),
        );
        passed.insert(row.get::<Id, _>("stage_id"), one);
    }

    // What people did with customers does not belong to one pipeline.
    let rows = ask!(concat!(
        "SELECT person,kind,count(*) AS count FROM (SELECT n.kind,",
        human_of!("n.workspace_id", "n.author_id"),
        " AS person FROM contact_notes n WHERE n.workspace_id=$1 AND n.archived_at IS NULL
             AND n.at>=($7::date::timestamp AT TIME ZONE $9) AND n.at<(($8::date+1)::timestamp AT TIME ZONE $9) AND ",
        note_visible!(),
        " UNION ALL SELECT 'task',",
        human_of!("i.workspace_id", "i.assignee_id"),
        " FROM issues i WHERE i.workspace_id=$1 AND i.archived_at IS NULL AND i.status='done' AND i.assignee_id IS NOT NULL
             AND (i.task IS NOT NULL OR i.about_contacts<>'{}' OR i.about_companies<>'{}' OR i.about_deals<>'{}') AND ",
        issue_visible!(),
        " AND (COALESCE((SELECT e.created_at FROM audit_events e WHERE e.workspace_id=$1 AND e.subjects[1]='issue:'||i.id
               AND EXISTS(SELECT FROM jsonb_array_elements(e.safe_changes) c WHERE c->>'field'='status' AND c->>'after'='done')
               ORDER BY e.sync_seq DESC LIMIT 1),i.updated_at) AT TIME ZONE $9)::date BETWEEN $7 AND $8) w
         WHERE ($6::uuid IS NULL OR person=$6) AND $5::uuid IS NOT DISTINCT FROM $5::uuid GROUP BY 1,2"
    ));
    for row in &rows {
        let kinds = ["note", "call", "email", "meeting", "task"];
        let kind = kinds.iter().position(|k| *k == row.get::<&str, _>("kind"));
        let person = people.entry(row.get("person")).or_default();
        person.did[kind.ok_or(Unavailable)?] = number(row, "count")?;
    }

    let mut goal: BTreeMap<String, i64> = BTreeMap::new();
    let mut lines = Vec::new();
    for pipeline in &pipelines {
        let asked = input.pipeline == Some(pipeline.id);
        if input.pipeline.is_some() && !asked {
            continue;
        }
        let used = |s: &DealStage| stages.contains_key(&s.id) || passed.contains_key(&s.id);
        if pipeline.archived && !asked && !pipeline.stages.iter().any(used) {
            continue;
        }
        for stage in &pipeline.stages {
            let (came, went_on, days) = passed.get(&stage.id).copied().unwrap_or_default();
            lines.push(ReportStage {
                pipeline: pipeline.id,
                stage: stage.id,
                now: stages.get(&stage.id).cloned().unwrap_or_default().done(),
                came,
                went_on,
                days,
            });
        }
        // Nobody works for the goals of a pipeline that is away.
        let goals = pipeline.goals.iter().flatten();
        for g in goals.filter(|g| !pipeline.archived && owner.is_none_or(|o| o == g.person)) {
            let (currency, cents) = (&g.money.currency, g.money.cents);
            *goal.entry(currency.clone()).or_default() += cents;
            let theirs = &mut people.entry(Some(g.person)).or_default().goal;
            *theirs.entry(currency.clone()).or_default() += cents * each.len() as i64;
        }
    }
    let aim = |goal: BTreeMap<String, i64>| (!goal.is_empty()).then(|| money(goal));
    Ok(CrmReportOutput {
        from,
        to,
        won: won.done(),
        lost: lost.done(),
        created: created.done(),
        open: open.done(),
        weighted: money(weighted),
        days_to_win,
        months: days
            .iter()
            .zip(each)
            .map(|(month, m)| ReportMonth {
                month: *month,
                won: money(m.won),
                open: money(m.open),
                weighted: money(m.weighted),
                goal: aim(goal.clone()),
            })
            .collect(),
        stages: lines,
        people: people
            .into_iter()
            .map(|(person, p)| {
                let [notes, calls, emails, meetings, tasks] = p.did;
                ReportPerson {
                    person,
                    won: p.won.done(),
                    lost: p.lost.done(),
                    open: p.open.done(),
                    goal: aim(p.goal),
                    notes,
                    calls,
                    emails,
                    meetings,
                    tasks,
                }
            })
            .collect(),
        reasons: reasons
            .into_iter()
            .map(|(key, (why, lost))| ReportReason {
                reason: key.map(|_| why),
                lost: lost.done(),
            })
            .collect(),
    })
}
fn number(row: &PgRow, name: &str) -> Result<u32, ErrorCode> {
    deals::count(row.get(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_without_an_end_is_a_year() {
        let day = |t: &str| t.parse::<Date>().unwrap();
        let ask = |from: Option<&str>, to: Option<&str>| {
            let input = CrmReportInput {
                from: from.map(day),
                to: to.map(day),
                owner: None,
                pipeline: None,
            };
            span(&input, day("2026-12-29"))
        };
        assert_eq!(ask(None, None), Ok((day("2026-01-01"), day("2026-12-31"))));
        assert_eq!(
            ask(Some("2024-03-05"), None),
            Ok((day("2024-03-05"), day("2024-12-31")))
        );
        assert_eq!(
            ask(None, Some("2024-03-05")),
            Ok((day("2024-01-01"), day("2024-03-05")))
        );
        assert_eq!(
            ask(Some("1990-01-01"), Some("2026-01-01")),
            Err(InvalidInput)
        );
        let all = months(day("2025-11-30"), day("2026-02-01"));
        assert_eq!(
            all,
            ["2025-11-01", "2025-12-01", "2026-01-01", "2026-02-01"].map(day)
        );
    }
}
