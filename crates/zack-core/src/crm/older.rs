//! What a program of 1.0 means when it saves a contact. It knows no companies and no deals: there,
//! the contact itself has a stage, a company as text and a next issue. So its customer follows.
//!
//! A customer stands where the furthest of its people does, see [`far`]. A save there that changes
//! this moves the deal, and never undoes what somebody did in 1.1 meanwhile.
use super::query::Setup;
use super::upgrade::{MOST, far, key, name_customer, place, step, steps};
use super::{companies, deals, hand, links};
use crate::access::{Viewer, accountable, because, db, json, unjson, wire};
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
    .bind(wire(&scope))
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

/// The stage of this pipeline that means the same. A team may have others by now: the third open one
/// is the offer, and the last one if there are fewer.
fn meant(pipeline: &Pipeline, stage: &Stage) -> Option<Id> {
    let of = |kind| pipeline.stages.iter().filter(move |s| s.kind == kind);
    let found = match stage {
        Stage::Won => of(StageKind::Won).next(),
        Stage::Lost => of(StageKind::Lost).next(),
        still => of(StageKind::Open).take(place(still) + 1).last(),
    };
    found.map(|s| s.id)
}
/// Where a deal that stands `at` goes when its people were at `was` before a save and are at `is`
/// now. It follows them, unless somebody moved it in 1.1 meanwhile: then only further on.
fn goes(pipeline: &Pipeline, at: Id, was: Option<Stage>, is: Option<Stage>) -> Option<Id> {
    let far = |id: Id| {
        let open = pipeline.stages.iter().filter(|s| s.kind == StageKind::Open);
        match pipeline.stages.iter().find(|s| s.id == id)?.kind {
            StageKind::Lost => Some(0),
            StageKind::Open => open.map(|s| s.id).position(|s| s == id).map(|n| n + 1),
            StageKind::Won => Some(usize::MAX),
        }
    };
    let was = was.and_then(|s| meant(pipeline, &s));
    let is = is.and_then(|s| meant(pipeline, &s))?;
    let follows = was.is_some_and(|was| far(was) == far(at));
    (was != Some(is) && (follows || far(is) > far(at))).then_some(is)
}

/// The deal that names this contact or this company: an open one first, then the latest.
async fn deal_of(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    scope: Scope,
    (contact, firm): (Option<Id>, Option<Id>),
) -> Result<Option<Deal>, ErrorCode> {
    let ids: Vec<Id> = sqlx::query_scalar(
        "SELECT id FROM deals WHERE workspace_id=$1 AND archived_at IS NULL AND scope=$2
           AND (contacts @> ARRAY[$3] OR companies @> ARRAY[$4])
         ORDER BY state='open' DESC,stage_since DESC,id",
    )
    .bind(viewer.workspace)
    .bind(wire(&scope))
    .bind(contact)
    .bind(firm)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for id in ids {
        // Somebody else's private deal is not there.
        if let Some(deal) = deals::deals(tx, viewer, &[id]).await?.pop() {
            return Ok(Some(deal));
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
    if hand::undoing(tx).await? {
        return Ok(());
    }
    let own = deal_of(tx, viewer, new.scope, (Some(new.id), None)).await?;
    // 1.0 shows everybody with a stage, so somebody who is new or comes back gets one, too.
    let there = old.filter(|o| !o.archived);
    let firm = main(new);
    let moved = there.is_some_and(|o| main(o) != firm) && !new.archived;
    let home = match firm {
        Some(_) if own.is_none() || moved => deal_of(tx, viewer, new.scope, (None, firm)).await?,
        _ => None,
    };
    let known = Setup::load(tx, viewer).await?;
    // Alone on it, somebody takes the deal along to a firm that has none.
    let stays = |d: &Deal| {
        !moved
            || d.companies.iter().flatten().any(|c| Some(*c) == firm)
            || home.is_none() && d.contacts.iter().flatten().count() == 1
    };
    let deal = match own {
        Some(deal) if stays(&deal) => {
            let patch = follow(tx, viewer, &known, &deal, (old, Some(new))).await?;
            save(tx, call, patch, told).await?;
            Some(deal.id)
        }
        _ if new.archived => None,
        own => {
            if let Some(deal) = &own {
                let patch = follow(tx, viewer, &known, deal, (old, None)).await?;
                save(tx, call, patch, told).await?;
            }
            let news = |o: &Contact| o.stage != new.stage || said(o) != said(new);
            match home {
                _ if !moved && !there.is_none_or(news) => None,
                Some(deal) => {
                    // Whoever was at the firm without a place on the deal counted there before.
                    let before = there.filter(|_| !moved);
                    let patch = follow(tx, viewer, &known, &deal, (before, Some(new))).await?;
                    match save(tx, call, patch, told).await {
                        // The deal of a colleague stays as it is, and the person is there all the same.
                        Err(no) if there.is_none() && no != Unavailable => because(None),
                        saved => saved?,
                    }
                    Some(deal.id)
                }
                None => begin(tx, call, viewer, &known, new).await?,
            }
        }
    };
    let next = new.next.filter(|n| there.and_then(|o| o.next) != Some(*n));
    match next.filter(|_| !new.archived) {
        Some(next) => tie(tx, call, viewer, next, (new, deal)).await,
        None => Ok(()),
    }
}
fn main(contact: &Contact) -> Option<Id> {
    contact.companies.iter().flatten().next().copied()
}
/// The next step of a contact in words.
fn said(contact: &Contact) -> Option<String> {
    let words = contact.next_step.as_deref()?;
    step(words, contact.next_on)
}
async fn save(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    mut patch: serde_json::Value,
    told: bool,
) -> Result<(), ErrorCode> {
    // The id and the revision alone say nothing.
    if patch.as_object().is_some_and(|p| p.len() > 2) {
        patch["told"] = told.into();
        Box::pin(deals::deal_save(tx, call, unjson(patch)?)).await?;
    }
    Ok(())
}

/// What changes in a deal with one of its people, as they were there before and are now. None:
/// they were not there, or they are not any more.
async fn follow(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    known: &Setup,
    deal: &Deal,
    (old, new): (Option<&Contact>, Option<&Contact>),
) -> Result<serde_json::Value, ErrorCode> {
    let mut patch = json!({"id": deal.id, "expected": deal.rev});
    let who = new.or(old).ok_or(Unavailable)?.id;
    let mut people = deal.contacts.clone().unwrap_or_default();
    let named = people.contains(&who);
    people.retain(|c| *c != who);
    let stages: Vec<String> = sqlx::query_scalar(
        "SELECT stage FROM contacts WHERE workspace_id=$1 AND id=ANY($2) AND archived_at IS NULL",
    )
    .bind(viewer.workspace)
    .bind(&people)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let stages = stages.into_iter().map(|s| unjson(s.into()));
    let stages: Vec<Stage> = stages.collect::<Result<_, _>>()?;
    let furthest = |one: Option<&Contact>| {
        let one = one.filter(|c| !c.archived).map(|c| c.stage);
        stages.iter().copied().chain(one).max_by_key(far)
    };
    let pipeline = known.pipelines.iter().find(|p| p.id == deal.pipeline);
    if let Some(pipeline) = pipeline.filter(|p| !p.archived)
        && let Some(stage) = goes(pipeline, deal.stage, furthest(old), furthest(new))
    {
        patch["stage"] = json(&stage)?;
    }
    let (was, is) = (old.and_then(said), new.and_then(said));
    if was != is {
        let held = deal.next.as_deref().unwrap_or_default().split("; ");
        let gone =
            |w: &&str| w.is_empty() || Some(*w) == was.as_deref() || Some(*w) == is.as_deref();
        let words: Vec<&str> = held.filter(|w| !gone(w)).chain(is.as_deref()).collect();
        patch["next"] = steps(&words).into();
    }
    match (old, new) {
        (_, None) => {
            // A firm stays a customer. Without one, this was the person alone.
            if people.is_empty() && deal.companies.is_none() {
                patch["archived"] = true.into();
            }
            patch["contacts"] = json(&people)?;
        }
        (_, Some(_)) if !named && people.len() < MOST => {
            people.push(who);
            patch["contacts"] = json(&people)?;
        }
        // Where somebody is alone on it, the deal is what 1.0 shows as the contact.
        (Some(old), Some(new)) if named && people.is_empty() => {
            if old.project != new.project && deal.project == old.project {
                patch["project"] = json(&new.project)?;
            }
            if old.owner != new.owner && deal.owner == old.owner {
                patch["owner"] = json(&new.owner)?;
            }
            if old.companies != new.companies && deal.companies == old.companies {
                patch["companies"] = json(&new.companies.clone().unwrap_or_default())?;
            }
            let (was, is) = (called(old), called(new));
            if was != is && deal.name == was {
                patch["name"] = is.into();
            }
        }
        _ => {}
    }
    Ok(patch)
}
/// As the update names a deal: after the company, or else after the person.
fn called(contact: &Contact) -> String {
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
    let Some(stage) = first.and_then(|p| meant(p, &contact.stage)) else {
        return Ok(None);
    };
    // Nobody looks after a deal that is hidden from them.
    let whose = accountable(tx, viewer.workspace, contact.creator).await?;
    let owner = contact
        .owner
        .filter(|o| contact.scope != Scope::Private || *o == whose);
    let firm: Vec<Id> = main(contact).into_iter().collect();
    let id = Id::new_v4();
    let new = json!({"id": id, "expected": "0", "name": called(contact), "stage": stage, "next": said(contact), "project": contact.project,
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
    fn the_deal_follows_its_people() {
        let ids: [Id; 6] = std::array::from_fn(|_| Id::new_v4());
        let kinds = ["open", "open", "open", "open", "won", "lost"];
        let stages = ids.iter().zip(kinds);
        let stages: Vec<_> = stages
            .map(|(id, kind)| json!({"id": id, "name": kind, "kind": kind}))
            .collect();
        let pipeline = json!({"id": Id::nil(), "rev": "1", "name": "Sales", "position": 0.0,
            "stages": stages, "archived": false});
        let mut pipeline: Pipeline = unjson(pipeline).unwrap();
        for (at, was, is, to, why) in [
            (0, Some(Lead), Some(Offer), Some(2), "forwards"),
            (2, Some(Offer), Some(Lead), Some(0), "back"),
            (2, Some(Offer), Some(Offer), None, "nothing changed"),
            (4, Some(Won), Some(Talking), Some(1), "open again"),
            (1, Some(Talking), Some(Lost), Some(5), "nobody is left"),
            (5, Some(Lost), Some(Lead), Some(0), "a new one"),
            (3, Some(Lead), Some(Offer), None, "further by now in 1.1"),
            (4, Some(Lead), Some(Offer), None, "won meanwhile in 1.1"),
            (
                1,
                Some(Offer),
                Some(Offer),
                None,
                "back in 1.1, and nobody moved",
            ),
            (
                1,
                Some(Lead),
                Some(Won),
                Some(4),
                "further than what 1.1 did",
            ),
            (0, None, Some(Talking), Some(1), "the first person"),
            (1, Some(Talking), None, None, "nobody at all"),
        ] {
            let found = goes(&pipeline, ids[at], was, is);
            assert_eq!(found, to.map(|n: usize| ids[n]), "{why}");
        }
        // With fewer stages, the last open one is all that is still open.
        pipeline.stages.drain(1..4);
        assert_eq!(meant(&pipeline, &Offer), Some(ids[0]));
        assert_eq!(goes(&pipeline, ids[0], Some(Offer), Some(Lead)), None);
    }
}
