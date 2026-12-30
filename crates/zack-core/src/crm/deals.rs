//! Deals and their way through a pipeline.
//!
//! A deal is in one stage. `state` says what that stage is, so that nobody has to read the pipeline
//! to count what was won.
use super::hand::{by_hand, put_back};
use super::query::{Query, Setup};
use super::{links, setup};
use crate::access::{
    Cursor, Get, Viewer, accountable, cited, db, json, now, object, page_size, person, refuse,
    rows_by_id, unjson, visible, wire, wrong,
};
use crate::contacts::{some, values};
use crate::projects::{guard, labels, projects};
use crate::sync::{Audience, Frame, bump_epoch, diff};
use crate::{Call, Tx, deal_visible};
use chrono::{Datelike, Months};
use sqlx::{Row, postgres::PgRow};
use std::collections::BTreeSet;
use zack_proto::{ErrorCode::*, rules, *};

// ---- Reading ----

fn deal(row: &PgRow) -> Result<Deal, ErrorCode> {
    Ok(Deal {
        id: row.get("id"),
        rev: row.rev_of("rev")?,
        name: row.get("name"),
        cents: row.get("cents"),
        currency: row.get("currency"),
        pipeline: row.get("pipeline_id"),
        stage: row.get("stage_id"),
        close_on: row.get("close_on"),
        owner: row.get("owner_id"),
        companies: some(row.get("companies")),
        contacts: some(row.get("contacts")),
        next: row.get("next"),
        about: row.get("about"),
        reason: row.get("reason"),
        project: row.get("project_id"),
        labels: some(row.get("labels")),
        fields: values(row)?,
        source: row.get("source"),
        stage_since: row.get("stage_since"),
        closed: row.get("closed_at"),
        last: row.get("last_at"),
        contacted: row.get("contacted_at"),
        scope: row.code("scope")?,
        creator: row.get("creator_id"),
        created: row.get("created_at"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}
/// Those of the deals that this viewer sees, archived ones as well.
pub(crate) async fn deals(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    ids: &[Id],
) -> Result<Vec<Deal>, ErrorCode> {
    sqlx::query(concat!(
        "SELECT d.* FROM deals d WHERE d.workspace_id=$1 AND d.id=ANY($5) AND ",
        deal_visible!(),
        " ORDER BY d.id"
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?
    .iter()
    .map(deal)
    .collect()
}
/// Whoever they belong to, for the frame of the running commit.
pub(crate) async fn stored(
    tx: &mut Tx<'_>,
    workspace: Id,
    ids: &[Id],
) -> Result<Vec<Deal>, ErrorCode> {
    let sql = "SELECT * FROM deals WHERE workspace_id=$1 AND id=ANY($2)";
    let rows = rows_by_id(tx, workspace, ids, sql).await?;
    rows.iter().map(deal).collect()
}
pub(crate) async fn audience(
    tx: &mut Tx<'_>,
    workspace: Id,
    id: Id,
) -> Result<Audience, ErrorCode> {
    match stored(tx, workspace, &[id]).await?.pop() {
        Some(d) => links::circle(tx, workspace, d.scope, d.creator).await,
        None => Ok(Audience::default()),
    }
}

pub async fn deal_list(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: DealListInput,
) -> Result<DealListOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let limit = page_size(input.limit)?;
    let mut asked = json(&input)?;
    if let Some(asked) = asked.as_object_mut() {
        asked.retain(|name, _| name != "cursor" && name != "limit");
    }
    let cursors = Cursor::new(call.auth, &("deal.list", asked))?;
    let after = cursors.read(input.cursor.as_deref())?;
    let setup = Setup::load(tx, &viewer).await?;
    let (rules, sort) = (input.rules.as_deref(), input.sort.as_deref());
    let text = input.text.as_deref();
    let mut q = Query::new(CrmKind::Deal, rules, sort, text, &viewer, &setup)?;
    // What an agent looks after belongs to its person.
    let owner = match input.owner {
        Some(owner) => Some(keeper(tx, viewer.workspace, owner).await?),
        None => None,
    };
    let stage = match &input.stage {
        Some(stage) => Some(find(&setup.pipelines, stage, input.pipeline)?.1.id),
        None => None,
    };
    for (column, id) in [
        ("d.id", input.id),
        ("d.pipeline_id", input.pipeline),
        ("d.stage_id", stage),
        ("d.owner_id", owner),
    ] {
        if let Some(id) = id {
            let id = q.bind(id);
            q.and(format!("{column}={id}"));
        }
    }
    for (column, id) in [
        ("d.companies", input.company),
        ("d.contacts", input.contact),
    ] {
        if let Some(id) = id {
            let id = q.bind(id);
            q.and(format!("{column} @> ARRAY[{id}::uuid]"));
        }
    }
    if let Some(state) = &input.state {
        let state = q.bind(wire(state));
        q.and(format!("d.state={state}"));
    }
    // Naming a deal finds it either way.
    match input.archived.or(input.id.is_none().then_some(false)) {
        Some(true) => q.and("d.archived_at IS NOT NULL"),
        Some(false) => q.and("d.archived_at IS NULL"),
        None => {}
    }
    let columns =
        "d.stage_id,d.currency,count(*) AS count,COALESCE(sum(d.cents),0)::bigint AS cents";
    let mut sums = Vec::new();
    for row in q.all(tx, columns, "GROUP BY 1,2 ORDER BY 2").await? {
        sums.push(DealSum {
            stage: row.get("stage_id"),
            currency: row.get("currency"),
            count: count(row.get("count"))?,
            cents: row.get("cents"),
        });
    }
    let order: Vec<Id> = rules::stages(&setup.pipelines).map(|s| s.id).collect();
    sums.sort_by_key(|sum| order.iter().position(|s| *s == sum.stage));
    let page = q.page(tx, "d.*", limit, after).await?;
    Ok(DealListOutput {
        items: page.rows.iter().map(deal).collect::<Result<_, _>>()?,
        cursor: page.next.map(|p| cursors.write(&p)).transpose()?,
        total_count: sums.iter().map(|s| s.count).sum(),
        sums,
    })
}
pub(crate) fn count(n: i64) -> Result<u32, ErrorCode> {
    n.try_into().map_err(|_| Unavailable)
}

// ---- Saving ----

fn last_of_month(day: Date) -> Option<Date> {
    let first = day.with_day(1)?.checked_add_months(Months::new(1))?;
    first.pred_opt()
}
fn state_of(pipelines: &[Pipeline], deal: &Deal) -> StageKind {
    // A deal always has its stage: `setup` lets none go that is in use.
    rules::stage(deal, pipelines).map_or(StageKind::Open, |s| s.kind)
}

/// The stage that is meant, of this pipeline if there is one. An id that nobody has is refused
/// without a word, a name with those that there are.
fn find<'a>(
    all: &'a [Pipeline],
    stage: &StageRef,
    of: Option<Id>,
) -> Result<(&'a Pipeline, &'a DealStage), ErrorCode> {
    let mut each = all
        .iter()
        .filter(|p| of.is_none_or(|id| id == p.id))
        .flat_map(|p| p.stages.iter().map(move |s| (p, s)));
    let name = match stage {
        StageRef::Id(id) => {
            let found = each.find(|(_, s)| s.id == *id);
            return found.ok_or_else(|| wrong("stage"));
        }
        StageRef::Name(name) => name,
    };
    let each: Vec<_> = each.filter(|(p, _)| !p.archived).collect();
    let same = |s: &DealStage| rules::fold(&s.name) == rules::fold(name);
    let found: Vec<_> = each.iter().copied().filter(|(_, s)| same(s)).collect();
    if let [one] = found[..] {
        return Ok(one);
    }
    let told = |all: Vec<(&Pipeline, &DealStage)>| {
        let all = all.iter().take(30);
        let all = all.map(|(p, s)| format!("{} in {} ({})", &*s.name, p.name, s.id));
        all.collect::<Vec<_>>().join(", ")
    };
    let said = match found.is_empty() {
        true => format!("No stage is called {}. There are: {}.", &**name, told(each)),
        false => format!("Several stages are called {}: {}.", &**name, told(found)),
    };
    Err(refuse(
        InvalidInput,
        said,
        "Send the id of the one you mean.",
    ))
}

/// Where the deal goes. A stage says its pipeline, a pipeline alone means its first open stage, and
/// a new deal starts in the first pipeline.
fn place<'a>(
    all: &'a [Pipeline],
    input: &DealSaveInput,
    old: Option<&Deal>,
) -> Result<(&'a Pipeline, &'a DealStage), ErrorCode> {
    let pipeline = |id: Id| all.iter().find(|p| p.id == id);
    let begin = |p: &'a Pipeline| {
        let first = p.stages.iter().find(|s| s.kind == StageKind::Open);
        first.map(|s| (p, s)).ok_or(Unavailable)
    };
    if let Some(stage) = &input.stage {
        // A name means the stage of its own pipeline first.
        let first = || all.iter().find(|p| !p.archived).map(|p| p.id);
        let own = old.map(|d| d.pipeline).or_else(first);
        if input.pipeline.is_none()
            && matches!(stage, StageRef::Name(_))
            && let Ok(own) = find(all, stage, own)
        {
            return Ok(own);
        }
        return find(all, stage, input.pipeline);
    }
    match (input.pipeline, old) {
        (Some(id), old) if old.is_none_or(|o| o.pipeline != id) => {
            begin(pipeline(id).ok_or_else(|| wrong("pipeline"))?)
        }
        (_, Some(old)) => {
            let p = pipeline(old.pipeline).ok_or(Unavailable)?;
            let s = p.stages.iter().find(|s| s.id == old.stage);
            Ok((p, s.ok_or(Unavailable)?))
        }
        (_, None) => begin(all.iter().find(|p| !p.archived).ok_or(Unavailable)?),
    }
}

/// The person behind this member. Whoever nobody knows stays as they are and is refused later.
pub(crate) async fn keeper(tx: &mut Tx<'_>, workspace: Id, member: Id) -> Result<Id, ErrorCode> {
    match accountable(tx, workspace, member).await {
        Err(NotFound) => Ok(member),
        found => found,
    }
}

/// The clocks of a deal when a save is taken back.
struct Past {
    closed: Option<Time>,
    since: Time,
}

pub async fn deal_save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: DealSaveInput,
) -> Result<DealSaveOutput, ErrorCode> {
    save(tx, call, input, None).await
}

/// Takes one save back. The stage, the closing and the reason come back as they were.
pub(crate) async fn undo(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    id: Id,
    changes: &[Change],
) -> Result<(), ErrorCode> {
    let held = deals(tx, viewer, &[id]).await?.pop();
    let held = held.ok_or(StaleRevision)?;
    let current = json(&held)?;
    if changes
        .iter()
        .any(|c| c.field == "name" && c.before.is_none())
    {
        if held.rev != Rev::from(1) {
            return Err(StaleRevision);
        }
        let gone = serde_json::json!({"id":id,"expected":held.rev,"archived":true});
        let past = Past {
            closed: held.closed,
            since: held.stage_since,
        };
        save(tx, call, unjson(gone)?, Some(past)).await?;
        return Ok(());
    }
    // Others change these beside a save.
    let beside = ["stage_since", "last", "contacted"];
    let own = changes.iter().filter(|c| !beside.contains(&&*c.field));
    let own: Vec<Change> = own.cloned().collect();
    let old = crate::audit::reverted(current.clone(), &own)?;
    let back = put_back(&current, &old, &own);
    let was = |field: &str| changes.iter().find(|c| c.field == field);
    let since = was("stage_since").and_then(|c| c.before.clone());
    let past = Past {
        closed: old.get("closed").cloned().map(unjson).transpose()?,
        since: match since.filter(|_| was("stage").is_some()) {
            Some(since) => unjson(since)?,
            None => held.stage_since,
        },
    };
    save(tx, call, unjson(back)?, Some(past)).await?;
    Ok(())
}

async fn save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: DealSaveInput,
    past: Option<Past>,
) -> Result<Deal, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let workspace = viewer.workspace;
    let before = stored(tx, workspace, &[input.id]).await?.pop();
    // Somebody else's private deal looks missing, whatever revision was expected.
    if before.is_some() && !visible(tx, &viewer, "deal", input.id).await? {
        return Err(NotFound);
    }
    let old = before.as_ref();
    guard(input.expected, old.map(|d| d.rev))?;
    setup::first_use(tx, call.auth).await?;
    let known = Setup::load(tx, &viewer).await?;
    let all = &known.pipelines;
    let (pipeline, stage) = place(all, &input, old)?;
    let moved = old.is_none_or(|d| d.stage != stage.id);
    if moved && past.is_none() && pipeline.archived {
        return Err(refuse(
            InvalidTransition,
            format!("The pipeline {} is archived.", pipeline.name),
            "Bring it back first, or name a stage of another one.",
        ));
    }
    // What was sent is somebody's word. Everything else follows from it.
    let sent = named(&json(&input)?);
    let mut input = input;
    if let Some(owner) = input.owner.flatten() {
        input.owner = Some(Some(keeper(tx, workspace, owner).await?));
    }
    let start = old.map(json).transpose()?.unwrap_or_default();
    let scope = input.scope.or(old.map(|d| d.scope));
    let scope = scope.unwrap_or(Scope::Workspace);
    let turned = old.is_none_or(|d| d.scope != scope);
    allowed(tx, &viewer, old, scope).await?;

    let state = stage.kind;
    let was = old.map(|d| state_of(all, d));
    let open = state == StageKind::Open;
    let same = was == Some(state);
    let time = now(tx).await?;
    let today = crate::time::day_in(tx, time, &known.zone).await?;
    let text = |new: Option<Option<String>>, old: Option<&Option<String>>| match new {
        Some(new) => new,
        None => old.cloned().flatten(),
    };
    let close_on = match input.close_on {
        Some(day) => day,
        None if old.is_none() => last_of_month(today),
        None => old.and_then(|d| d.close_on),
    };
    let reason = input.reason.map(|r| r.and_then(Short::filled));
    if open && past.is_none() && matches!(reason, Some(Some(_))) {
        return Err(refuse(
            InvalidInput,
            "This deal is open, so there is no reason why it was won or lost.".into(),
            "Send reason together with a stage that is won or lost.",
        ));
    }
    // The day changes when a deal closes and when somebody sends another one. For whoever edits it
    // somewhere else it may still be yesterday.
    let settled = same && close_on.is_some() && old.is_some_and(|d| d.close_on == close_on);
    // Ported from `applyStatusTransition` in `src/features/deals/statusTransition.ts` of warpdrive
    // (MIT, 0040c18f): the first closing stays, and reopening clears it and the reason.
    let closed = match (&past, old) {
        _ if open => None,
        (Some(past), _) => past.closed.or(Some(time)),
        (None, Some(old)) if same => old.closed,
        _ => Some(time),
    };
    let reason = match reason {
        _ if open => None,
        Some(new) => new,
        None if same => old.and_then(|d| d.reason.clone()),
        None => None,
    };
    let own = input.fields.as_ref();
    let held = old.and_then(|d| d.fields.as_ref());
    let own = setup::own_fields(tx, workspace, CrmKind::Deal, own, held).await?;
    let currency = match input.currency.map(|c| c.to_string()) {
        Some(new) => new,
        None => match old {
            Some(old) => old.currency.clone(),
            None => {
                setup::settings(tx, workspace)
                    .await?
                    .ok_or(Unavailable)?
                    .currency
            }
        },
    };
    let creator = old.map_or(viewer.actor, |d| d.creator);
    let name = input.name.map(|n| n.to_string());
    let deal = Deal {
        id: input.id,
        rev: old.map_or(Rev::from(1), |d| d.rev),
        name: name
            .or(old.map(|d| d.name.clone()))
            .ok_or_else(|| wrong("name"))?,
        cents: input.cents.unwrap_or(old.and_then(|d| d.cents)),
        currency,
        pipeline: pipeline.id,
        stage: stage.id,
        // A closed deal closed today or earlier.
        close_on: match close_on {
            _ if open || past.is_some() || settled => close_on,
            Some(day) if day <= today => Some(day),
            _ => Some(today),
        },
        owner: match input.owner {
            Some(owner) => owner,
            None => old.map_or(Some(viewer.owner), |d| d.owner),
        },
        companies: input.companies.or(old.and_then(|d| d.companies.clone())),
        contacts: input.contacts.or(old.and_then(|d| d.contacts.clone())),
        next: text(
            input.next.map(|n| n.and_then(Short::filled)),
            old.map(|d| &d.next),
        ),
        about: text(
            input.about.map(|n| n.and_then(Short::filled)),
            old.map(|d| &d.about),
        ),
        reason,
        project: input.project.unwrap_or(old.and_then(|d| d.project)),
        labels: input.labels.or(old.and_then(|d| d.labels.clone())),
        fields: (!own.is_empty()).then_some(own),
        source: old.and_then(|d| d.source.clone()),
        stage_since: match (&past, old) {
            (Some(past), _) => past.since,
            (None, Some(old)) if !moved => old.stage_since,
            _ => time,
        },
        closed,
        last: old.and_then(|d| d.last),
        contacted: old.and_then(|d| d.contacted),
        scope,
        creator,
        created: old.map_or(time, |d| d.created),
        archived: input.archived.unwrap_or(old.is_some_and(|d| d.archived)),
    };
    check(tx, &viewer, old, &deal).await?;
    let mut derived = named(&start);
    derived.extend(named(&json(&deal)?));
    // What was there before is nobody's new word.
    derived.retain(|name| past.is_some() || !sent.contains(name));
    let derived: Vec<&str> = derived.iter().map(String::as_str).collect();
    let told = input.told == Some(true);
    let versions = (&start, &deal);
    let hand = by_hand(tx, &viewer, ("deal", deal.id), versions, told, &derived).await?;

    let mut frame = Frame::default();
    let row = write(tx, workspace, &deal, state, &hand).await?;
    let saved = self::deal(&row)?;
    let fate = old.is_some_and(|b| b.archived != saved.archived);
    if old.is_some() && turned || fate && cited(tx, workspace, "deal", saved.id).await? {
        bump_epoch(tx, workspace).await?;
    }
    // The stricter of both audiences keeps what was private out of the shared history.
    let strict = old.filter(|b| b.scope == Scope::Private).unwrap_or(&saved);
    let audience = links::circle(tx, workspace, strict.scope, strict.creator).await?;
    let subject = object("deal", saved.id);
    let start = old.map(json).transpose()?;
    let changes = diff(&subject, start.as_ref(), Some(&json(&saved)?));
    frame.event("deal.save", vec![subject], changes, true, audience.clone());
    frame.upsert("deal", saved.id, saved.rev);
    if old.is_some() && turned {
        super::notes::turned(tx, workspace, &mut frame, "deal", saved.id).await?;
        if saved.scope == Scope::Private {
            links::loosen(tx, workspace, &mut frame, "deal", saved.id, &audience).await?;
        }
    }
    frame.stage(tx, call.auth).await?;
    Ok(saved)
}
/// The names of the fields that are there, own ones as `fields.key`.
fn named(value: &serde_json::Value) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for (name, value) in value.as_object().into_iter().flatten() {
        match value.as_object().filter(|_| name == "fields") {
            Some(own) => names.extend(own.keys().map(|key| format!("fields.{key}"))),
            None => drop(names.insert(name.clone())),
        }
    }
    names
}

/// Who may write this deal, and who decides for whom it is. The same rules as for a contact.
async fn allowed(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    old: Option<&Deal>,
    scope: Scope,
) -> Result<(), ErrorCode> {
    let workspace = viewer.workspace;
    if let Some(owner) = old.and_then(|d| d.owner).filter(|_| !viewer.human)
        && accountable(tx, workspace, owner).await? != viewer.owner
    {
        return Err(refuse(
            Forbidden,
            "An agent changes only deals of its own person and ones without an owner.".into(),
            "Leave a note on the deal with note.save.",
        ));
    }
    if let Some(old) = old.filter(|d| d.scope != scope) {
        let owner = accountable(tx, workspace, old.creator).await?;
        if !viewer.decides_audience(owner) {
            return Err(refuse(
                Forbidden,
                "Only whoever added a deal decides who sees it.".into(),
                "Ask them to change it.",
            ));
        }
    }
    // An agent that reads nothing private would lock itself out of what it wrote.
    let hides = scope == Scope::Private && old.is_none_or(|d| d.scope != scope);
    if hides && !viewer.delegated {
        return Err(Forbidden);
    }
    Ok(())
}
/// Everything a deal names is there, and nobody learns of something private through it.
async fn check(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    old: Option<&Deal>,
    new: &Deal,
) -> Result<(), ErrorCode> {
    let workspace = viewer.workspace;
    if new
        .cents
        .is_some_and(|c| !(-setup::MOST..=setup::MOST).contains(&c))
    {
        return Err(wrong("cents"));
    }
    if let Some(project) = new
        .project
        .filter(|p| old.and_then(|d| d.project) != Some(*p))
        && projects(tx, workspace, &[project]).await?.is_empty()
    {
        return Err(wrong("project"));
    }
    let known = old.and_then(|d| d.labels.as_deref()).unwrap_or_default();
    let added = new.labels.iter().flatten().filter(|l| !known.contains(l));
    let added: Vec<Id> = added.copied().collect();
    if !added.is_empty() && labels(tx, workspace, &added).await?.len() != added.len() {
        return Err(wrong("labels"));
    }
    let private = new.scope == Scope::Private;
    let turned = old.is_none_or(|d| d.scope != new.scope);
    if let Some(owner) = new.owner {
        let given = old.and_then(|d| d.owner) != Some(owner);
        if given && person(tx, workspace, owner).await.is_err() {
            return Err(wrong("owner"));
        }
        // Nobody looks after a deal that is hidden from them.
        if private
            && (given || turned)
            && accountable(tx, workspace, owner).await?
                != accountable(tx, workspace, new.creator).await?
        {
            return Err(refuse(
                InvalidTransition,
                "A private deal can only belong to the person who added it.".into(),
                "Make them the owner first, or keep the deal shared.",
            ));
        }
    }
    // What was named before is only asked again when more people get to see it.
    let again = old.is_none_or(|d| d.archived && !new.archived) || turned && !private;
    let fresh = |now: &Option<Vec<Id>>, before: Option<&Option<Vec<Id>>>| {
        let before = before.and_then(|b| b.as_deref()).unwrap_or_default();
        let now = now.iter().flatten().copied();
        some(now.filter(|id| again || !before.contains(id)).collect())
    };
    let contacts = About {
        contacts: fresh(&new.contacts, old.map(|d| &d.contacts)),
        ..About::default()
    };
    links::fits(tx, viewer, Some(new.scope), &contacts, "contacts").await?;
    let companies = About {
        companies: fresh(&new.companies, old.map(|d| &d.companies)),
        ..About::default()
    };
    links::fits(tx, viewer, Some(new.scope), &companies, "companies").await?;
    if old.is_some() && turned && private {
        links::unnamed(tx, workspace, "deal", new.id).await?;
    }
    Ok(())
}
async fn write(
    tx: &mut Tx<'_>,
    workspace: Id,
    deal: &Deal,
    state: StageKind,
    hand: &[String],
) -> Result<PgRow, ErrorCode> {
    let list = |ids: &Option<Vec<Id>>| ids.clone().unwrap_or_default();
    sqlx::query(
        "INSERT INTO deals AS d(workspace_id,id,creator_id,name,cents,currency,pipeline_id,stage_id,state,close_on,owner_id,
           companies,contacts,next,about,reason,project_id,labels,fields,stage_since,closed_at,scope,archived_at,by_hand)
         VALUES($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12,$13,$14,$15,$16,$17,$18,$19,$20,$21,$22,
           CASE WHEN $23 THEN now() END,$24)
         ON CONFLICT(workspace_id,id) DO UPDATE SET name=excluded.name,cents=excluded.cents,currency=excluded.currency,
           pipeline_id=excluded.pipeline_id,stage_id=excluded.stage_id,state=excluded.state,close_on=excluded.close_on,
           owner_id=excluded.owner_id,companies=excluded.companies,contacts=excluded.contacts,next=excluded.next,about=excluded.about,reason=excluded.reason,
           project_id=excluded.project_id,labels=excluded.labels,fields=excluded.fields,stage_since=excluded.stage_since,closed_at=excluded.closed_at,scope=excluded.scope,by_hand=excluded.by_hand,
           archived_at=CASE WHEN $23 THEN COALESCE(d.archived_at,now()) END,rev=d.rev+1,updated_at=now() RETURNING *",
    )
    .bind(workspace)
    .bind(deal.id)
    .bind(deal.creator)
    .bind(&deal.name)
    .bind(deal.cents)
    .bind(&deal.currency)
    .bind(deal.pipeline)
    .bind(deal.stage)
    .bind(wire(&state))
    .bind(deal.close_on)
    .bind(deal.owner)
    .bind(list(&deal.companies))
    .bind(list(&deal.contacts))
    .bind(&deal.next)
    .bind(&deal.about)
    .bind(&deal.reason)
    .bind(deal.project)
    .bind(list(&deal.labels))
    .bind(json(&deal.fields.clone().unwrap_or_default())?)
    .bind(deal.stage_since)
    .bind(deal.closed)
    .bind(wire(&deal.scope))
    .bind(deal.archived)
    .bind(hand)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

/// When these deals went from one stage to another, newest first: `at`, `from_stage`, `stage_id` and
/// `who`. The history knows it, and shows a viewer only what they may read.
pub async fn moves(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    deals: &[Id],
    from: Option<Time>,
    until: Option<Time>,
) -> Result<Vec<PgRow>, ErrorCode> {
    let subjects: Vec<String> = deals
        .iter()
        .map(|id| object("deal", *id).to_string())
        .collect();
    sqlx::query(&format!(
        "SELECT f.created_at AS at,(c->>'before')::uuid AS from_stage,(c->>'after')::uuid AS stage_id,a.name AS who
         FROM ({} AND e.subjects[1]=ANY($5) AND ($6::timestamptz IS NULL OR e.created_at>=$6)
             AND ($7::timestamptz IS NULL OR e.created_at<$7)) f
         CROSS JOIN LATERAL jsonb_array_elements(f.safe_changes) c
         LEFT JOIN actors a ON a.workspace_id=f.workspace_id AND a.id=f.actor_id
         WHERE c->>'field'='stage' AND c->>'before' IS NOT NULL ORDER BY at DESC LIMIT 10",
        crate::audit::readable_sql()
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(subjects)
    .bind(from)
    .bind(until)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)
}

/// The id, the new revision, whether it is private, and who made it.
pub(crate) type Follows = (Id, i64, bool, Id);
/// Records that changed only with something else. Each is news for those who see it.
pub(crate) async fn follow(
    tx: &mut Tx<'_>,
    workspace: Id,
    kind: &str,
    rows: Vec<Follows>,
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    for (id, rev, private, creator) in rows {
        let scope = match private {
            true => Scope::Private,
            false => Scope::Workspace,
        };
        let audience = links::circle(tx, workspace, scope, creator).await?;
        frame.follow(kind, id, Rev::new(rev)?, audience);
    }
    Ok(())
}
