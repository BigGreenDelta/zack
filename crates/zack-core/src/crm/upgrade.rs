//! What a team brings from 1.0, once: a contact had the name of its company as text and one of five
//! stages. Those with the same company become one firm, and each firm and each person without one
//! gets a deal in the stage where the contact stood.
//!
//! It runs with the first use, in its transaction and under the lock of the workspace. The first
//! pipeline is there from then on, so it never runs again. Nobody changed a contact or an issue, so
//! their revisions stay, and what a computer of 1.0 wrote while it was offline still fits.
use super::links::{self, circle};
use super::{companies, deals, notes};
use crate::access::{Get, db, json, object, wire};
use crate::contacts::{self, some};
use crate::sync::{Audience, Frame, Origin, diff};
use crate::{Tx, human_of};
use serde_json::{Value, json};
use sqlx::Row;
use std::collections::{BTreeMap, HashMap, HashSet};
use zack_proto::{ErrorCode::*, *};

/// The history says with it that nobody did this but the update.
const OP: &str = "sweep.customers";
/// So many records a deal or an issue names at most, as the database has it.
pub(super) const MOST: usize = 50;

struct Person {
    id: Id,
    name: String,
    company: Option<String>,
    mails: Vec<String>,
    stage: Stage,
    owner: Option<Id>,
    next: Option<Id>,
    words: Option<String>,
    project: Option<Id>,
    /// Its project is still worked on.
    active: bool,
    creator: Id,
    /// The human behind the creator.
    whose: Id,
    scope: Scope,
    archived: bool,
    created: Time,
}
/// Who sees it: everybody, or this person.
type Reach = Option<Id>;
/// A firm with its people, or somebody without one.
struct Customer {
    reach: Reach,
    /// Those that are not archived come first, and of them the one who is furthest.
    people: Vec<Person>,
    company: Option<Id>,
    name: String,
    domain: Option<String>,
    deal: Id,
}

/// How far somebody is. A customer is as far as the furthest of its people: one who buys is enough,
/// and lost needs all of them.
pub(super) fn far(stage: &Stage) -> u8 {
    match stage {
        Stage::Won => 5,
        Stage::Offer => 4,
        Stage::Talking => 3,
        Stage::Lead => 2,
        Stage::Lost => 1,
    }
}
/// A next step in words, with its day. A deal has no other place for that day.
pub(super) fn step(words: &str, on: Option<Date>) -> Option<String> {
    let words = words.trim();
    let day = on.map(|on| format!(" ({on})")).unwrap_or_default();
    (!words.is_empty()).then(|| format!("{words}{day}"))
}
/// Those of all people of a deal, as long as there is room.
pub(super) fn steps(all: &[&str]) -> Option<String> {
    (!all.is_empty()).then(|| all.join("; ").chars().take(1000).collect())
}
/// The place of a stage in the first pipeline, which has the five of 1.0.
pub(super) fn place(stage: &Stage) -> usize {
    match stage {
        Stage::Lead => 0,
        Stage::Talking => 1,
        Stage::Offer => 2,
        Stage::Won => 3,
        Stage::Lost => 4,
    }
}
/// The same for every way to write one company. None if the text names nobody, like a dash.
pub(super) fn key(company: &str) -> Option<String> {
    // `Müller` and `Mueller` are one name.
    let company = company.to_lowercase();
    let company = [("ä", "ae"), ("ö", "oe"), ("ü", "ue")]
        .iter()
        .fold(company, |name, (from, to)| name.replace(from, to));
    let key: String = same::core(&company).split_whitespace().collect();
    key.chars().any(char::is_alphanumeric).then_some(key)
}

/// Those that belong together, by company and by who sees them.
fn sorted(all: Vec<Person>) -> Vec<Customer> {
    let mut firms: BTreeMap<(Reach, String), Vec<Person>> = BTreeMap::new();
    let mut groups = vec![];
    for one in all {
        let reach = (one.scope == Scope::Private).then_some(one.whose);
        match one.company.as_deref().and_then(key) {
            Some(key) => firms.entry((reach, key)).or_default().push(one),
            None => groups.push((reach, false, vec![one])),
        }
    }
    groups.extend(
        firms
            .into_iter()
            .map(|((reach, _), people)| (reach, true, people)),
    );
    let mut customers = vec![];
    for (reach, firm, mut people) in groups {
        people.sort_by_key(|p| (p.archived, u8::MAX - far(&p.stage), p.created, p.id));
        // Nobody saw those that were put away, so they stay as they are.
        if people.first().is_none_or(|p| p.archived) {
            continue;
        }
        let name = if firm {
            spelled(&people)
        } else {
            people[0].name.clone()
        };
        customers.push(Customer {
            reach,
            name,
            domain: domain(&people).filter(|_| firm),
            people,
            company: firm.then(Id::new_v4),
            deal: Id::new_v4(),
        });
    }
    // A domain belongs to one company of those that somebody sees: a shared one before a private
    // one, then the one with the most people. The others go without.
    customers.sort_by_key(|c| {
        let first = c.people.iter().map(|p| p.created).min();
        (c.reach.is_some(), usize::MAX - c.people.len(), first)
    });
    let mut taken: HashSet<(Reach, String)> = HashSet::new();
    for c in &mut customers {
        c.domain = c
            .domain
            .take()
            .filter(|d| !taken.contains(&(None, d.clone())) && taken.insert((c.reach, d.clone())));
    }
    customers
}
/// As most of them write it, and of those the longest, which has the legal form.
fn spelled(people: &[Person]) -> String {
    let mut ways: BTreeMap<&str, usize> = BTreeMap::new();
    for name in people.iter().filter_map(|p| p.company.as_deref()) {
        *ways.entry(name.trim()).or_default() += 1;
    }
    let best = ways
        .into_iter()
        .max_by_key(|(name, n)| (*n, name.chars().count()));
    best.map(|(name, _)| name.to_owned()).unwrap_or_default()
}
/// The one domain in their addresses. Two do not say which one is theirs.
fn domain(people: &[Person]) -> Option<String> {
    let all = people.iter().flat_map(|p| &p.mails);
    let all: HashSet<String> = all.filter_map(|m| same::mail_domain(m)).collect();
    let mut all = all.into_iter();
    all.next().filter(|_| all.next().is_none())
}

async fn people(tx: &mut Tx<'_>, workspace: Id) -> Result<Vec<Person>, ErrorCode> {
    let rows = sqlx::query(concat!(
        "SELECT k.*,",
        human_of!("k.workspace_id", "k.creator_id"),
        " AS whose,",
        human_of!("k.workspace_id", "k.owner_id"),
        " AS keeper,EXISTS(SELECT FROM projects p WHERE p.workspace_id=$1 AND p.id=k.project_id AND p.archived_at IS NULL) AS active
         FROM contacts k WHERE k.workspace_id=$1 ORDER BY k.created_at,k.id"
    ))
    .bind(workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |row: sqlx::postgres::PgRow| {
        let mut mails: Vec<String> = row.get("emails");
        mails.extend(row.get::<Option<String>, _>("email"));
        let (scope, whose): (Scope, Id) = (row.code("scope")?, row.get("whose"));
        Ok(Person {
            id: row.get("id"),
            name: row.get("name"),
            company: row.get("company"),
            mails,
            stage: row.code("stage")?,
            // Nobody looks after a record that is hidden from them.
            owner: row
                .get::<Option<Id>, _>("keeper")
                .filter(|o| scope != Scope::Private || *o == whose),
            next: row.get("next_id"),
            words: row
                .get::<Option<&str>, _>("next_step")
                .and_then(|words| step(words, row.get("next_on"))),
            project: row.get("project_id"),
            active: row.get("active"),
            creator: row.get("creator_id"),
            whose,
            scope,
            archived: row.get::<Option<Time>, _>("archived_at").is_some(),
            created: row.get("created_at"),
        })
    };
    rows.into_iter().map(one).collect()
}

/// When a field of a contact was last written, and whether a person did it.
type Said = HashMap<(Id, String), (Time, bool)>;
async fn said(tx: &mut Tx<'_>, workspace: Id, people: &[Person]) -> Result<Said, ErrorCode> {
    let subjects: Vec<String> = people
        .iter()
        .map(|p| object("contact", p.id).to_string())
        .collect();
    let rows: Vec<(Id, String, Time, bool)> = sqlx::query_as(
        "SELECT DISTINCT ON (c->>'subject',c->>'field') split_part(c->>'subject',':',2)::uuid,c->>'field',e.created_at,
           a.kind='human' AND NOT (c->>'field'='stage' AND c->>'after'='lead' AND COALESCE(c->'before','null')='null')
         FROM audit_events e JOIN actors a ON a.workspace_id=e.workspace_id AND a.id=e.actor_id
         CROSS JOIN LATERAL jsonb_array_elements(e.safe_changes) c
         WHERE e.workspace_id=$1 AND e.subjects && $2 AND c->>'subject'=ANY($2)
           AND c->>'field' IN ('stage','company','owner','project','next_step')
         ORDER BY c->>'subject',c->>'field',e.sync_seq DESC,e.created_at DESC",
    )
    .bind(workspace)
    .bind(subjects)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |(id, field, at, person)| ((id, field), (at, person));
    Ok(rows.into_iter().map(one).collect())
}

/// Makes the customers of the first pipeline out of the contacts. The caller holds the workspace
/// lock, stages `frame` and has made the pipeline just now.
pub(super) async fn customers(
    tx: &mut Tx<'_>,
    workspace: Id,
    (pipeline, stages): (Id, &[DealStage]),
    frame: &mut Frame,
) -> Result<(), ErrorCode> {
    let all = people(tx, workspace).await?;
    if all.is_empty() {
        return Ok(());
    }
    let said = said(tx, workspace, &all).await?;
    let customers = sorted(all);
    let ids = |of: fn(&Person) -> bool| -> Vec<Id> {
        let all = customers.iter().flat_map(|c| &c.people);
        all.filter(|p| of(p)).map(|p| p.id).collect()
    };
    let everybody = ids(|_| true);
    let before = by_id(
        contacts::stored(tx, workspace, &everybody).await?,
        |c: &Contact| c.id,
    );
    write(tx, workspace, &customers, &said, (pipeline, stages)).await?;

    // Every person and what was said with them leads to the firm and the deal.
    let mut ways = vec![];
    for c in &customers {
        for p in &c.people {
            let deal = (!p.archived).then_some(c.deal);
            ways.push(json!({"id": p.id, "company": c.company, "deal": deal, "name": c.name, "reach": c.reach}));
        }
    }
    let ways = Value::Array(ways);
    sqlx::query(
        "UPDATE contacts k SET companies=ARRAY[w.company],company=left(w.name,160)
         FROM jsonb_to_recordset($2) w(id uuid,company uuid,name text)
         WHERE k.workspace_id=$1 AND k.id=w.id AND w.company IS NOT NULL",
    )
    .bind(workspace)
    .bind(&ways)
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    // Each of these has the audience of its person, so whoever saw the note goes on seeing it. One
    // about private people of two members is seen by nobody, and says nothing of itself to either.
    let notes: Vec<(Id, i64, bool, Vec<Id>)> = sqlx::query_as(
        "UPDATE contact_notes n SET companies=a.companies,deals=a.deals
         FROM (SELECT n.id,array_remove(array_agg(DISTINCT w.company),NULL) AS companies,array_remove(array_agg(DISTINCT w.deal),NULL) AS deals
               FROM contact_notes n JOIN jsonb_to_recordset($2) w(id uuid,company uuid,deal uuid,reach uuid) ON w.id=ANY(n.contacts)
               WHERE n.workspace_id=$1 AND n.companies='{}' AND n.deals='{}' GROUP BY n.id
               HAVING count(DISTINCT w.reach)<2) a
         WHERE n.workspace_id=$1 AND n.id=a.id AND (a.companies<>'{}' OR a.deals<>'{}')
         RETURNING n.id,n.rev,n.archived_at IS NOT NULL,n.contacts",
    )
    .bind(workspace)
    .bind(&ways)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;

    let after = by_id(
        contacts::stored(tx, workspace, &everybody).await?,
        |c: &Contact| c.id,
    );
    let firms: Vec<Id> = customers.iter().filter_map(|c| c.company).collect();
    let made = companies::stored(tx, workspace, &firms).await?;
    let made = by_id(made, |c: &Company| c.id);
    let sales: Vec<Id> = customers.iter().map(|c| c.deal).collect();
    let sold = deals::stored(tx, workspace, &sales).await?;
    let sold = by_id(sold, |d: &Deal| d.id);
    // Every event needs somebody, so it is whoever added the person. The words name nobody.
    let mut frames: BTreeMap<Id, Frame> = BTreeMap::new();
    for c in &customers {
        let first = &c.people[0];
        let audience = circle(tx, workspace, first.scope, first.creator).await?;
        let deal = sold.get(&c.deal).ok_or(Unavailable)?;
        let (mut subjects, mut changes) = (vec![], vec![]);
        let mut news = |subject: Ref, old: Option<Value>, new: Value| {
            changes.extend(diff(&subject, old.as_ref(), Some(&new)));
            subjects.push(subject);
        };
        news(object("deal", c.deal), None, json(deal)?);
        frame.upsert("deal", c.deal, deal.rev);
        if let Some(id) = c.company {
            let company = made.get(&id).ok_or(Unavailable)?;
            news(object("company", id), None, json(company)?);
            frame.upsert("company", id, company.rev);
        }
        for p in &c.people {
            let (old, new) = before.get(&p.id).zip(after.get(&p.id)).ok_or(Unavailable)?;
            news(object("contact", p.id), Some(json(old)?), json(new)?);
            if old != new {
                frame.follow("contact", p.id, new.rev, audience.clone());
            }
        }
        let told = frames.entry(first.whose).or_default();
        told.event(OP, subjects, changes, false, audience);
    }
    for (id, rev, archived, contacts) in notes {
        // Replicas drop a removed note, and nobody gets one that was gone before.
        if !archived {
            let about = About {
                contacts: Some(contacts),
                ..About::default()
            };
            let audience = links::audience(tx, workspace, &about).await?;
            frame.follow("contact_note", id, Rev::new(rev)?, audience);
        }
    }
    let about = About {
        contacts: None,
        companies: some(firms),
        deals: some(sales),
    };
    notes::recount(tx, workspace, frame, &about, None).await?;
    issues(tx, workspace, &customers, frame, &mut frames).await?;
    for (actor, told) in frames {
        let origin = Origin {
            workspace,
            actor,
            connection: None,
        };
        told.stage_any(tx, origin).await?;
    }

    let mut found = vec![];
    for (kind, all) in [
        (EntityKind::Company, about.companies()),
        (EntityKind::Contact, &everybody),
        (EntityKind::Deal, about.deals()),
    ] {
        found.extend(all.iter().map(|id| (kind, *id)));
    }
    crate::backlinks::refresh_in_frame(tx, workspace, frame, found).await
}
fn by_id<T>(all: Vec<T>, id: impl Fn(&T) -> Id) -> HashMap<Id, T> {
    all.into_iter().map(|one| (id(&one), one)).collect()
}

/// The firms and the deals themselves.
async fn write(
    tx: &mut Tx<'_>,
    workspace: Id,
    customers: &[Customer],
    said: &Said,
    (pipeline, stages): (Id, &[DealStage]),
) -> Result<(), ErrorCode> {
    let currency: String =
        sqlx::query_scalar("SELECT currency FROM crm_settings WHERE workspace_id=$1")
            .bind(workspace)
            .fetch_one(&mut **tx)
            .await
            .map_err(db)?;
    let (mut firms, mut sales) = (vec![], vec![]);
    for c in customers {
        let first = &c.people[0];
        let active = || c.people.iter().filter(|p| !p.archived);
        let wrote = |p: &Person, field: &str| said.get(&(p.id, field.to_owned())).copied();
        let mut hand = vec![];
        let mut hands = |field: &str, from: Option<&Person>, was: &str| {
            if from.and_then(|p| wrote(p, was)).is_some_and(|w| w.1) {
                hand.push(field.to_owned());
            }
        };
        let owner = active().find(|p| p.owner.is_some());
        let project = active()
            .find(|p| p.active)
            .or_else(|| active().find(|p| p.project.is_some()));
        let mut words: Vec<&str> = vec![];
        for word in active().filter_map(|p| p.words.as_deref()) {
            if !words.contains(&word) {
                words.push(word);
            }
        }
        hands("owner", owner, "owner");
        hands("project", project, "project");
        hands("stage", Some(first), "stage");
        let spoke = active().find(|p| p.words.is_some());
        hands("next", spoke, "next_step");
        hand.sort();
        let (stage, kind) = stages
            .get(place(&first.stage))
            .map(|s| (s.id, s.kind))
            .ok_or(Unavailable)?;
        let since = wrote(first, "stage").map_or(first.created, |w| w.0);
        let closed = (kind != StageKind::Open).then_some(since);
        let contacts: Vec<Id> = active().map(|p| p.id).take(MOST).collect();
        let words = steps(&words);
        let owner = owner.and_then(|p| p.owner);
        let common = json!({"workspace_id": workspace, "creator_id": first.creator, "owner_id": owner,
            "created_at": c.people.iter().map(|p| p.created).min(), "scope": wire(&first.scope),
            "name": c.name.chars().take(180).collect::<String>()});
        let with = |more: Value| {
            let mut row = common.clone();
            if let (Some(row), Value::Object(more)) = (row.as_object_mut(), more) {
                row.extend(more);
            }
            row
        };
        if let Some(id) = c.company {
            let mut hand = vec![];
            let by = |field: &str| active().any(|p| wrote(p, field).is_some_and(|w| w.1));
            hand.extend(by("company").then_some("name"));
            hand.extend((owner.is_some() && by("owner")).then_some("owner"));
            firms.push(with(json!({"id": id, "domain": c.domain, "by_hand": hand})));
        }
        let company: Vec<Id> = c.company.into_iter().collect();
        sales.push(with(
            json!({"id": c.deal, "project_id": project.and_then(|p| p.project),
            "pipeline_id": pipeline, "stage_id": stage, "state": wire(&kind), "currency": currency,
            "close_on": closed.map(|t| t.date_naive()), "closed_at": closed, "stage_since": since,
            "companies": company, "contacts": contacts, "next": words, "by_hand": hand}),
        ));
    }
    for (table, columns, rows) in [
        (
            "companies",
            "workspace_id,id,created_at,creator_id,owner_id,scope,name,domain,by_hand",
            firms,
        ),
        (
            "deals",
            "workspace_id,id,created_at,creator_id,owner_id,scope,name,project_id,pipeline_id,stage_id,state,currency,close_on,closed_at,
             stage_since,companies,contacts,next,by_hand",
            sales,
        ),
    ] {
        sqlx::query(&format!(
            "INSERT INTO {table}({columns}) SELECT {columns} FROM jsonb_populate_recordset(NULL::{table},$1)"
        ))
        .bind(Value::Array(rows))
        .execute(&mut **tx)
        .await
        .map_err(db)?;
    }
    Ok(())
}

/// The next issue of a contact is about its customer from now on. A shared issue names nobody who
/// is private. That contact keeps its next issue all the same.
async fn issues(
    tx: &mut Tx<'_>,
    workspace: Id,
    customers: &[Customer],
    frame: &mut Frame,
    frames: &mut BTreeMap<Id, Frame>,
) -> Result<(), ErrorCode> {
    let mut wanted: BTreeMap<Id, Vec<(&Customer, Id)>> = BTreeMap::new();
    for c in customers {
        for p in c.people.iter().filter(|p| !p.archived) {
            if let Some(next) = p.next {
                wanted.entry(next).or_default().push((c, p.id));
            }
        }
    }
    let ids: Vec<Id> = wanted.keys().copied().collect();
    let rows = sqlx::query(concat!(
        "SELECT i.id,i.rev,i.scope,i.creator_id,i.about_contacts,i.about_companies,i.about_deals,",
        human_of!("i.workspace_id", "i.creator_id"),
        " AS whose FROM issues i WHERE i.workspace_id=$1 AND i.id=ANY($2) AND i.archived_at IS NULL AND NOT i.withdrawn ORDER BY i.id"
    ))
    .bind(workspace)
    .bind(ids)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    for row in &rows {
        let (id, whose): (Id, Id) = (row.get("id"), row.get("whose"));
        let scope: Scope = row.code("scope")?;
        let private = (scope == Scope::Private).then_some(whose);
        let mut lists: [Vec<Id>; 3] =
            ["about_contacts", "about_companies", "about_deals"].map(|c| row.get(c));
        let about = |[contacts, companies, deals]: &[Vec<Id>; 3]| About {
            contacts: some(contacts.clone()),
            companies: some(companies.clone()),
            deals: some(deals.clone()),
        };
        let before = about(&lists);
        for (c, contact) in &wanted[&id] {
            if c.reach.is_some() && c.reach != private {
                continue;
            }
            for (list, new) in lists
                .iter_mut()
                .zip([Some(*contact), c.company, Some(c.deal)])
            {
                if let Some(new) = new.filter(|n| !list.contains(n) && list.len() < MOST) {
                    list.push(new);
                }
            }
        }
        let after = about(&lists);
        if before == after {
            continue;
        }
        let audience = circle(tx, workspace, scope, row.get("creator_id")).await?;
        let which = (id, row.rev_of("rev")?, audience);
        let told = frames.entry(whose).or_default();
        name_customer(tx, workspace, which, (&before, &after), (OP, told, frame)).await?;
    }
    Ok(())
}
/// Stores what an issue is about, with the event in `told` and the row in `frame`. Nobody changed
/// the issue itself, so its revision stays, and what is on its way to it still fits.
pub(super) async fn name_customer(
    tx: &mut Tx<'_>,
    workspace: Id,
    (id, rev, audience): (Id, Rev, Audience),
    (before, after): (&About, &About),
    (op, told, frame): (&str, &mut Frame, &mut Frame),
) -> Result<(), ErrorCode> {
    sqlx::query(
        "UPDATE issues SET about_contacts=$3,about_companies=$4,about_deals=$5 WHERE workspace_id=$1 AND id=$2",
    )
    .bind(workspace)
    .bind(id)
    .bind(after.contacts())
    .bind(after.companies())
    .bind(after.deals())
    .execute(&mut **tx)
    .await
    .map_err(db)?;
    let subject = object("issue", id);
    let change = Change {
        subject: subject.clone(),
        field: "about".into(),
        before: (*before != About::default())
            .then(|| json(before))
            .transpose()?,
        after: Some(json(after)?),
    };
    told.event(op, vec![subject], vec![change], op != OP, audience.clone());
    frame.follow("issue", id, rev, audience);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_company_has_many_spellings() {
        for name in ["Acme Bau GmbH", "acme  bau", "AcmeBau", "ACME Bau G.m.b.H."] {
            assert_eq!(key(name).as_deref(), Some("acmebau"), "{name}");
        }
        assert_eq!(key("Müller & Söhne KG"), key("MUELLER & Soehne"));
        for (a, b) in [("Acme Bau", "Acme Holz"), ("Baur", "Bauer")] {
            assert_ne!(key(a), key(b));
        }
        for none in ["", " ", "-", "?", "..."] {
            assert_eq!(key(none), None, "{none}");
        }
    }
}
