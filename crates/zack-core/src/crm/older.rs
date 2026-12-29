//! What a program of 1.0 means when it saves a contact. It knows no companies and no deals: there,
//! the contact itself has a stage, a company as text and a next issue. So its customer follows.
//!
//! It sees the stage that the contact had, not where the deal is by now. What it says moves the
//! deal in the direction it went, and never undoes what somebody did in 1.1 meanwhile.
use super::query::Setup;
use super::upgrade::{MOST, key, name_customer, place};
use super::{companies, deals, hand, links};
use crate::access::{Viewer, accountable, because, db, json, unjson};
use crate::sync::Frame;
use crate::{Call, Tx};
use serde_json::json;
use zack_proto::{ErrorCode::*, *};

/// The company with this name among those that this contact may point at, made if it is missing.
/// None if the text names nobody, like a dash.
pub(crate) async fn firm(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    name: &str,
    scope: Scope,
) -> Result<Option<Id>, ErrorCode> {
    let Some(wanted) = key(name) else {
        return Ok(None);
    };
    let all: Vec<(Id, String, Id)> = sqlx::query_as(
        "SELECT id,name,creator_id FROM companies WHERE workspace_id=$1 AND scope=$2 AND archived_at IS NULL ORDER BY created_at,id",
    )
    .bind(viewer.workspace)
    .bind(crate::access::wire(&scope))
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (id, name, creator) in all {
        let theirs = scope == Scope::Workspace
            || accountable(tx, viewer.workspace, creator).await? == viewer.owner;
        if theirs && key(&name).as_ref() == Some(&wanted) {
            return Ok(Some(id));
        }
    }
    let mut new = companies::blank(Id::new_v4(), viewer.actor);
    new.name = name.trim().to_owned();
    new.scope = scope;
    let hand = if viewer.human {
        vec!["name".into()]
    } else {
        vec![]
    };
    let made = companies::write(tx, call, viewer, None, new, hand).await?;
    Ok(Some(made.id))
}

fn open(stage: Stage) -> bool {
    matches!(stage, Stage::Lead | Stage::Talking | Stage::Offer)
}
/// Whether the deal goes where the contact went, from `at` to `to` in the order of the open stages.
/// `others` are the stages of the other people on it.
fn goes(
    (kind, at, to): (StageKind, usize, usize),
    (old, new): (Option<Stage>, Stage),
    others: &[Stage],
) -> bool {
    let lost = others.iter().all(|o| *o == Stage::Lost);
    match new {
        Stage::Won => kind != StageKind::Won,
        // One who says no does not speak for the others. Neither does a program that still shows
        // them open, once it was won.
        Stage::Lost => lost && (kind == StageKind::Open || old == Some(Stage::Won)),
        _ if kind != StageKind::Open => old.is_some_and(|o| !open(o)),
        _ => match old.filter(|o| open(*o) && place(o) > place(&new)) {
            Some(_) => to < at && others.iter().all(|o| !open(*o) || place(o) <= place(&new)),
            None => to > at,
        },
    }
}
/// The stage of this pipeline that means the same, and its place among the open ones. A team may
/// have others by now: the third open one is the offer, and the last one if there are fewer.
fn meant(pipeline: &Pipeline, stage: &Stage) -> Option<(Id, usize)> {
    let of = |kind| pipeline.stages.iter().filter(move |s| s.kind == kind);
    let (kind, n) = match stage {
        Stage::Won => (StageKind::Won, 0),
        Stage::Lost => (StageKind::Lost, 0),
        still => (StageKind::Open, place(still)),
    };
    let n = n.min(of(kind).count().checked_sub(1)?);
    of(kind).nth(n).map(|s| (s.id, n))
}

/// The deal of a contact, or one of its company: an open one first, then the latest.
async fn deal_of(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    contact: &Contact,
) -> Result<Option<(Deal, StageKind)>, ErrorCode> {
    let firm = contact.companies.iter().flatten().next();
    let rows: Vec<(Id, String)> = sqlx::query_as(
        "SELECT id,state FROM deals WHERE workspace_id=$1 AND archived_at IS NULL AND scope=$2
           AND (contacts @> ARRAY[$3] OR companies @> ARRAY[$4])
         ORDER BY contacts @> ARRAY[$3] DESC,state='open' DESC,stage_since DESC,id",
    )
    .bind(viewer.workspace)
    .bind(crate::access::wire(&contact.scope))
    .bind(contact.id)
    .bind(firm)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for (id, state) in rows {
        // Somebody else's private deal is not there.
        if let Some(deal) = deals::deals(tx, viewer, &[id]).await?.pop() {
            return Ok(Some((deal, unjson(state.into())?)));
        }
    }
    Ok(None)
}

/// Brings the customer after a contact that a program of 1.0 has just saved.
pub(crate) async fn carry(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    (old, new, told): (Option<&Contact>, &Contact, bool),
) -> Result<(), ErrorCode> {
    if new.archived || hand::undoing(tx).await? {
        return Ok(());
    }
    // 1.0 shows everybody with a stage, so somebody who is new or comes back gets one, too.
    let old = old.filter(|o| !o.archived);
    let staged = old.is_none_or(|o| o.stage != new.stage);
    let mut deal = deal_of(tx, viewer, new).await?;
    let on = |d: &Deal| d.contacts.iter().flatten().any(|c| *c == new.id);
    // What their company won or lost before is over. This is something new.
    let over = |(d, kind): &(Deal, StageKind)| {
        !on(d) && *kind != StageKind::Open && matches!(new.stage, Stage::Talking | Stage::Offer)
    };
    if staged && deal.as_ref().is_some_and(over) {
        deal = None;
    }
    let known = Setup::load(tx, viewer).await?;
    let deal = match deal {
        Some((deal, kind)) if on(&deal) || staged => {
            let id = deal.id;
            let patch = follow(tx, viewer, &known, (deal, kind), (old, new, staged)).await?;
            if let Some(mut patch) = patch {
                patch["told"] = told.into();
                match Box::pin(deals::deal_save(tx, call, unjson(patch)?)).await {
                    Ok(_) => {}
                    Err(Unavailable) => return Err(Unavailable),
                    // The deal of a colleague stays as it is, and the person is there all the same.
                    Err(_) if old.is_none() => because(None),
                    Err(no) => return Err(no),
                }
            }
            Some(id)
        }
        None if staged => begin(tx, call, viewer, &known, new).await?,
        _ => None,
    };
    let next = new.next.filter(|n| old.and_then(|o| o.next) != Some(*n));
    match next {
        Some(next) => tie(tx, call, viewer, next, (new, deal)).await,
        None => Ok(()),
    }
}

/// What changes in the deal. None if nothing does.
async fn follow(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: &Setup,
    (deal, kind): (Deal, StageKind),
    (old, new, staged): (Option<&Contact>, &Contact, bool),
) -> Result<Option<serde_json::Value>, ErrorCode> {
    let mut patch = json!({"id": deal.id, "expected": deal.rev});
    let people = deal.contacts.clone().unwrap_or_default();
    let others: Vec<Id> = people.iter().copied().filter(|c| *c != new.id).collect();
    if others.len() == people.len() && people.len() < MOST {
        let mut all = people.clone();
        all.push(new.id);
        patch["contacts"] = json(&all)?;
    }
    let pipeline = known.pipelines.iter().find(|p| p.id == deal.pipeline);
    if let Some(pipeline) = pipeline.filter(|p| staged && !p.archived)
        && let Some((stage, to)) = meant(pipeline, &new.stage)
    {
        let stages: Vec<String> = sqlx::query_scalar(
            "SELECT stage FROM contacts WHERE workspace_id=$1 AND id=ANY($2) AND archived_at IS NULL",
        )
        .bind(viewer.workspace)
        .bind(&others)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        let stages: Vec<Stage> = stages
            .into_iter()
            .map(|s| unjson(s.into()))
            .collect::<Result<_, _>>()?;
        let mut open = pipeline.stages.iter().filter(|s| s.kind == StageKind::Open);
        let at = open.position(|s| s.id == deal.stage).unwrap_or_default();
        if stage != deal.stage && goes((kind, at, to), (old.map(|o| o.stage), new.stage), &stages) {
            patch["stage"] = json(&stage)?;
        }
    }
    // Where somebody is alone on it, the deal is what 1.0 shows as the contact.
    if let Some(old) = old.filter(|_| others.is_empty()) {
        if old.project != new.project && deal.project == old.project {
            patch["project"] = json(&new.project)?;
        }
        if old.owner != new.owner && deal.owner == old.owner {
            patch["owner"] = json(&new.owner)?;
        }
        if old.companies != new.companies && deal.companies == old.companies {
            patch["companies"] = json(&new.companies.clone().unwrap_or_default())?;
        }
        let (was, is) = (named(old), named(new));
        if was != is && deal.name == was {
            patch["name"] = is.into();
        }
    }
    let some = patch.as_object().is_some_and(|p| p.len() > 2);
    Ok(some.then_some(patch))
}
/// As the update names a deal: after the company, or else after the person.
fn named(contact: &Contact) -> String {
    let firm = contact.company.as_ref();
    let firm = firm.filter(|_| contact.companies.is_some());
    firm.unwrap_or(&contact.name).clone()
}

/// The first deal of somebody who has none.
async fn begin(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    known: &Setup,
    contact: &Contact,
) -> Result<Option<Id>, ErrorCode> {
    let first = known.pipelines.iter().find(|p| !p.archived);
    let Some((stage, _)) = first.and_then(|p| meant(p, &contact.stage)) else {
        return Ok(None);
    };
    // Nobody looks after a deal that is hidden from them.
    let whose = accountable(tx, viewer.workspace, contact.creator).await?;
    let owner = contact
        .owner
        .filter(|o| contact.scope != Scope::Private || *o == whose);
    let firm: Vec<Id> = contact
        .companies
        .iter()
        .flatten()
        .copied()
        .take(1)
        .collect();
    let id = Id::new_v4();
    let new = json!({"id": id, "expected": "0", "name": named(contact), "stage": stage, "project": contact.project,
        "owner": owner, "companies": firm, "contacts": [contact.id], "close_on": null, "scope": contact.scope});
    Box::pin(deals::deal_save(tx, call, unjson(new)?)).await?;
    Ok(Some(id))
}

/// The next issue is about this customer from now on, if whoever saves may edit it. A shared issue
/// names nobody who is private.
async fn tie(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    viewer: &Viewer,
    issue: Id,
    (contact, deal): (&Contact, Option<Id>),
) -> Result<(), ErrorCode> {
    let held = match crate::issues::lock(tx, viewer, issue).await {
        Err(NotFound) => return Ok(()),
        held => held?,
    };
    if !held.editable(viewer) {
        return Ok(());
    }
    let issue = &held.issue;
    let wanted = About {
        contacts: Some(vec![contact.id]),
        companies: contact.companies.clone(),
        deals: deal.map(|d| vec![d]),
    };
    let wanted = links::fitting(tx, viewer, issue.scope, &wanted).await?;
    let before = issue.about.clone().unwrap_or_default();
    let mut after = before.clone();
    for (all, more) in [
        (&mut after.contacts, wanted.contacts),
        (&mut after.companies, wanted.companies),
        (&mut after.deals, wanted.deals),
    ] {
        for id in more.into_iter().flatten() {
            let held = all.as_deref().unwrap_or_default();
            if !held.contains(&id) && held.len() < MOST {
                all.get_or_insert_default().push(id);
            }
        }
    }
    if before == after {
        return Ok(());
    }
    let (mut told, mut frame) = (Frame::default(), Frame::default());
    let which = (issue.id, issue.rev, held.audience());
    let how = ("issue.update", &mut told, &mut frame);
    name_customer(tx, viewer.workspace, which, (&before, &after), how).await?;
    told.stage(tx, call.auth).await?;
    frame.stage(tx, call.auth).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use Stage::*;

    #[test]
    fn the_deal_goes_the_way_of_the_contact() {
        let (o, w, l) = (StageKind::Open, StageKind::Won, StageKind::Lost);
        for (deal, change, others, want, why) in [
            ((o, 0, 1), (Some(Lead), Talking), &[][..], true, "forwards"),
            (
                (o, 2, 1),
                (Some(Lead), Talking),
                &[],
                false,
                "it is further by now",
            ),
            (
                (o, 2, 1),
                (Some(Offer), Talking),
                &[Lead, Won],
                true,
                "back",
            ),
            (
                (o, 2, 0),
                (Some(Offer), Lead),
                &[Talking],
                false,
                "somebody is further",
            ),
            (
                (o, 2, 0),
                (None, Lead),
                &[],
                false,
                "a new person at an old customer",
            ),
            (
                (o, 1, 2),
                (None, Offer),
                &[Lead],
                true,
                "a new person who is further",
            ),
            (
                (o, 1, 0),
                (Some(Offer), Won),
                &[Offer],
                true,
                "one who buys is enough",
            ),
            (
                (l, 0, 0),
                (Some(Offer), Won),
                &[],
                true,
                "it was won after all",
            ),
            ((w, 0, 0), (Some(Offer), Won), &[], false, "it is there"),
            (
                (o, 1, 0),
                (Some(Talking), Lost),
                &[Lost],
                true,
                "nobody is left",
            ),
            (
                (o, 1, 0),
                (Some(Talking), Lost),
                &[Lead],
                false,
                "somebody is left",
            ),
            (
                (w, 0, 0),
                (Some(Talking), Lost),
                &[],
                false,
                "won in 1.1 meanwhile",
            ),
            ((w, 0, 0), (Some(Won), Lost), &[], true, "lost after all"),
            (
                (w, 0, 1),
                (Some(Lead), Talking),
                &[],
                false,
                "won in 1.1 meanwhile",
            ),
            ((w, 0, 1), (Some(Won), Talking), &[], true, "open again"),
        ] {
            assert_eq!(goes(deal, change, others), want, "{why}");
        }
    }
}
