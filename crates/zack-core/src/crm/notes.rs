//! What was said and done with customers: page by page, whom it is about, and when it last happened.
use super::kin::Kin;
use super::links::KINDS;
use crate::access::{
    Cursor, Get, Viewer, accountable, db, object, page_size, total, visible, wire,
};
use crate::contacts::{note, some};
use crate::sync::{Audience, Frame, Origin};
use crate::{Call, Tx, deal_visible, human_of, names_no_firm, note_visible};
use sqlx::Row;
use zack_proto::{ErrorCode::*, *};

/// Newest first, and pinned ones before all others.
pub async fn note_list(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    input: NoteListInput,
) -> Result<NoteListOutput, ErrorCode> {
    let viewer = Viewer::load(tx, call.auth).await?;
    let limit = page_size(input.limit)?;
    let on = [
        ("contact", input.contact),
        ("company", input.company),
        ("deal", input.deal),
    ];
    for (kind, id) in on {
        if let Some(id) = id
            && !visible(tx, &viewer, kind, id).await?
        {
            // Hidden and missing are the same empty list.
            return Ok(List {
                items: vec![],
                cursor: None,
                total_count: 0,
            });
        }
    }
    let kinds: Vec<String> = input.kinds.iter().flatten().map(wire).collect();
    let asked = (input.id, input.contact, input.company, input.deal);
    let more = (&kinds, &input.text, input.from, input.to);
    let cursors = Cursor::new(call.auth, &("note.list", asked, more))?;
    let after: Option<(bool, Time, Id)> = cursors.read(input.cursor.as_deref())?;
    // What belongs to the customer first, so that the index finds the notes about it.
    let customer = match (input.id, input.contact, input.company) {
        (Some(_), ..) => None,
        (_, Some(id), _) => Some((CrmKind::Contact, id)),
        (.., id) => id.map(|id| (CrmKind::Company, id)),
    };
    // Of those that are loose only what names no firm.
    let (loose, deals) = match customer {
        Some((kind, id)) => {
            let kin = Kin::of(tx, &viewer, kind, &[id]).await?;
            (kin.ids(true), kin.ids(false))
        }
        None => (vec![], vec![]),
    };
    // Only what the caller asked by is in the statement, so that each question has its index.
    let place = match (input.id, input.contact, input.company) {
        (Some(_), ..) => "n.id=$5",
        (_, Some(_), _) => {
            "(n.contacts @> ARRAY[$5::uuid] OR n.deals<>'{}' AND n.deals && $15::uuid[])"
        }
        (.., Some(_)) => {
            concat!(
                "(n.companies<>'{}' AND n.companies @> ARRAY[$5::uuid] OR n.deals<>'{}' AND n.deals && $15::uuid[]
                  OR (n.contacts && $6 OR n.deals<>'{}' AND n.deals && $6) AND ",
                names_no_firm!("n.companies", "n.deals"),
                ")"
            )
        }
        _ => "n.deals<>'{}' AND n.deals @> ARRAY[$5::uuid]",
    };
    let named = input.id.or(input.contact).or(input.company).or(input.deal);
    let rows = sqlx::query(&format!(
        "WITH found AS (SELECT n.id,n.pinned,n.at,count(*) OVER () AS total FROM contact_notes n
           WHERE n.workspace_id=$1 AND {place} AND ($6::uuid[],$15::uuid[]) IS NOT NULL AND n.archived_at IS NULL AND {}
             AND ($7::text[]='{{}}' OR n.kind=ANY($7))
             AND ($8::date IS NULL OR n.at>=$8::date::timestamp AT TIME ZONE 'UTC')
             AND ($9::date IS NULL OR n.at<($9::date+1)::timestamp AT TIME ZONE 'UTC')
             AND ($10::text[]='{{}}' OR concat_ws(' ',n.title,n.text,array_to_string(n.attendees,' '),n.sender,array_to_string(n.receivers,' ')) ILIKE ALL($10))),
         page AS (SELECT * FROM found WHERE $11::boolean IS NULL OR (pinned,at,id)<($11,$12::timestamptz,$13::uuid)
           ORDER BY pinned DESC,at DESC,id DESC LIMIT $14)
         SELECT n.*,page.total FROM page JOIN contact_notes n ON n.workspace_id=$1 AND n.id=page.id
         ORDER BY n.pinned DESC,n.at DESC,n.id DESC",
        note_visible!()
    ))
    .bind(viewer.workspace)
    .bind(viewer.actor)
    .bind(viewer.owner)
    .bind(viewer.delegated)
    .bind(named)
    .bind(loose)
    .bind(kinds)
    .bind(input.from)
    .bind(input.to)
    .bind(words(input.text.as_deref()))
    .bind(after.map(|a| a.0))
    .bind(after.map(|a| a.1))
    .bind(after.map(|a| a.2))
    .bind(limit + 1)
    .bind(deals)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let total_count = total(&rows)?;
    let mut items = rows.iter().map(note).collect::<Result<Vec<_>, _>>()?;
    let more = items.len() as i64 > limit;
    items.truncate(limit as usize);
    let last = items.last().filter(|_| more);
    let cursor = last
        .map(|n| cursors.write(&(n.pinned == Some(true), n.at, n.id)))
        .transpose()?;
    Ok(List {
        items,
        cursor,
        total_count,
    })
}

/// The words of a search as patterns. A note has to have all of them, anywhere.
fn words(text: Option<&str>) -> Vec<String> {
    let words = text.unwrap_or_default().split_whitespace().take(10);
    words
        .map(|w| {
            let w = w
                .replace('\\', r"\\")
                .replace('%', r"\%")
                .replace('_', r"\_");
            format!("%{w}%")
        })
        .collect()
}

/// What a new note is about as well, where its writer left it out: the main company of its contacts
/// and their open deals. Something private is added only to what is private anyway, or the others
/// would never see the note.
pub(crate) async fn belongs(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    about: &mut About,
) -> Result<(), ErrorCode> {
    if about.contacts().is_empty() {
        return Ok(());
    }
    if about.companies.is_none() {
        let found: Vec<Id> = sqlx::query_scalar(
            "SELECT c.id FROM unnest($2::uuid[]) WITH ORDINALITY o(id,place) JOIN contacts k ON k.workspace_id=$1 AND k.id=o.id
             JOIN companies c ON c.workspace_id=$1 AND c.id=k.companies[1] WHERE c.archived_at IS NULL
               AND (c.scope='workspace' OR EXISTS(SELECT FROM contacts p WHERE p.workspace_id=$1 AND p.id=ANY($2) AND p.scope='private'))
             GROUP BY c.id ORDER BY min(o.place) LIMIT 50",
        )
        .bind(viewer.workspace)
        .bind(about.contacts())
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        about.companies = some(found);
    }
    if about.deals.is_none() {
        let found: Vec<Id> = sqlx::query_scalar(concat!(
            "SELECT d.id FROM deals d WHERE d.workspace_id=$1 AND d.contacts<>'{}' AND d.contacts && $5 AND d.state='open' AND d.archived_at IS NULL
               AND (d.scope='workspace' OR EXISTS(SELECT FROM contacts p WHERE p.workspace_id=$1 AND p.id=ANY($5) AND p.scope='private')) AND ",
            deal_visible!(),
            " ORDER BY d.created_at DESC,d.id LIMIT 50"
        ))
        .bind(viewer.workspace)
        .bind(viewer.actor)
        .bind(viewer.owner)
        .bind(viewer.delegated)
        .bind(about.contacts())
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        about.deals = some(found);
    }
    Ok(())
}
/// Everything that a note is about, as subjects of its history.
pub(crate) fn subjects(about: &About) -> impl Iterator<Item = Ref> + '_ {
    let all = [about.contacts(), about.companies(), about.deals()];
    let each = |((kind, _), ids): ((&'static str, &str), &'_ [Id])| {
        ids.iter()
            .map(move |id| object(kind, *id))
            .collect::<Vec<_>>()
    };
    KINDS.into_iter().zip(all).flat_map(each)
}
/// Whether this person looks after what a note is about: as the owner, and without one as whoever
/// added it. The people it is about come first, then their companies, then the deals.
pub(crate) async fn looks_after(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    about: &About,
) -> Result<bool, ErrorCode> {
    let named = [about.contacts(), about.companies(), about.deals()];
    let first = KINDS
        .into_iter()
        .zip(named)
        .find(|(_, ids)| !ids.is_empty());
    let Some(((_, table), ids)) = first.filter(|_| viewer.human) else {
        return Ok(false);
    };
    sqlx::query_scalar(&format!(
        "SELECT EXISTS(SELECT FROM {table} r WHERE r.workspace_id=$1 AND r.id=ANY($2) AND $3={})",
        human_of!("r.workspace_id", "COALESCE(r.owner_id,r.creator_id)")
    ))
    .bind(viewer.workspace)
    .bind(ids)
    .bind(viewer.owner)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)
}

// ---- When something last happened ----

/// Whether they heard from us in note `n`: a call that reached somebody, a meeting that took place, or a
/// mail that we sent.
pub(crate) const REACHED: &str = "(n.kind='call' AND COALESCE(n.outcome,'') NOT IN ('no_answer','busy','voicemail','wrong_number')
    OR n.kind='meeting' AND COALESCE(n.outcome,'') NOT IN ('moved','no_show','canceled') OR n.kind='email' AND n.direction='out')";
/// Whether note `n` is about something that not everybody sees.
pub(super) const PRIVATE: &str = "(EXISTS(SELECT FROM contacts x WHERE x.workspace_id=n.workspace_id AND x.id=ANY(n.contacts) AND x.scope='private')
    OR EXISTS(SELECT FROM companies x WHERE x.workspace_id=n.workspace_id AND x.id=ANY(n.companies) AND x.scope='private')
    OR EXISTS(SELECT FROM deals x WHERE x.workspace_id=n.workspace_id AND x.id=ANY(n.deals) AND x.scope='private'))";

/// `last` and `contacted` of everything a saved note is about, and was about before. A new note only
/// moves them forward. Older ones are looked at only where this note was the last one. A shared
/// record never tells of a private note, and what is still to come has not happened.
pub(crate) async fn happened(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    before: Option<&ContactNote>,
    after: &ContactNote,
) -> Result<(), ErrorCode> {
    if let Some(old) = before {
        let about = old.about.clone().unwrap_or_default();
        recount(tx, workspace, frame, &about, Some(old.at)).await?;
    }
    if after.archived {
        return Ok(());
    }
    let about = after.about.clone().unwrap_or_default();
    let ids = [about.contacts(), about.companies(), about.deals()];
    for ((kind, table), ids) in KINDS.into_iter().zip(ids) {
        if ids.is_empty() {
            continue;
        }
        let rows = sqlx::query(&format!(
            "UPDATE {table} r SET last_at=greatest(r.last_at,n.at),contacted_at=CASE WHEN {REACHED} THEN greatest(r.contacted_at,n.at) ELSE r.contacted_at END
             FROM contact_notes n WHERE n.workspace_id=$1 AND n.id=$2 AND n.at<=clock_timestamp() AND r.workspace_id=$1 AND r.id=ANY($3)
               AND (r.last_at IS NULL OR r.last_at<n.at OR {REACHED} AND (r.contacted_at IS NULL OR r.contacted_at<n.at))
               AND (r.scope='private' OR NOT {PRIVATE}) RETURNING r.id,r.rev,r.scope,r.creator_id"
        ))
        .bind(workspace)
        .bind(after.id)
        .bind(ids)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        told(tx, workspace, frame, kind, &rows).await?;
    }
    Ok(())
}
/// Looks up `last` and `contacted` of these records again. With a moment only of those that have it
/// from there. For whoever moves or takes away notes: a merge, an import, a changed audience.
pub(crate) async fn recount(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    about: &About,
    from: Option<Time>,
) -> Result<(), ErrorCode> {
    let ids = [about.contacts(), about.companies(), about.deals()];
    for ((kind, table), ids) in KINDS.into_iter().zip(ids) {
        if ids.is_empty() {
            continue;
        }
        // The column of a note is called like the table of what it is about. The notes of all records are
        // looked up at once: after an import each look into their index has a long way.
        let rows = sqlx::query(&format!(
            "WITH these AS MATERIALIZED (SELECT r.id,r.scope FROM {table} r WHERE r.workspace_id=$1 AND r.id=ANY($2)
               AND ($3::timestamptz IS NULL OR r.last_at=$3 OR r.contacted_at=$3)),
             said AS MATERIALIZED (SELECT n.at,n.{table} AS about,{REACHED} AS reached,{PRIVATE} AS private FROM contact_notes n
               WHERE n.workspace_id=$1 AND n.{table}<>'{{}}' AND n.{table} && ARRAY(SELECT id FROM these)
                 AND n.archived_at IS NULL AND n.at<=clock_timestamp())
             UPDATE {table} r SET last_at=v.last,contacted_at=v.contacted
             FROM (SELECT t.id,max(s.at) AS last,max(s.at) FILTER (WHERE s.reached) AS contacted FROM these t
               LEFT JOIN (SELECT id,said.* FROM said CROSS JOIN LATERAL unnest(about) id) s ON s.id=t.id AND (t.scope='private' OR NOT s.private)
               GROUP BY t.id) v
             WHERE r.workspace_id=$1 AND r.id=v.id AND (r.last_at,r.contacted_at) IS DISTINCT FROM (v.last,v.contacted)
             RETURNING r.id,r.rev,r.scope,r.creator_id"
        ))
        .bind(workspace)
        .bind(ids)
        .bind(from)
        .fetch_all(&mut **tx)
        .await
        .map_err(db)?;
        told(tx, workspace, frame, kind, &rows).await?;
    }
    Ok(())
}
/// Note `n` lies back by now, and what it is about has not heard of it: what was planned has
/// happened, or the note is from before there were such dates.
pub(crate) fn arrived() -> String {
    let behind = |table: &str, on: &str| {
        format!(
            "EXISTS(SELECT FROM {table} r WHERE r.workspace_id=n.workspace_id AND {on}
               AND (r.last_at IS NULL OR r.last_at<n.at) AND (r.scope='private' OR NOT {PRIVATE}))"
        )
    };
    // Every old note has a first contact. The others are only looked at while they are new.
    format!(
        "n.archived_at IS NULL AND n.at<=now() AND ({} OR n.at>now()-interval '2 days' AND ({} OR {} OR {}))",
        behind("contacts", "r.id=n.contact_id"),
        behind("contacts", "r.id=ANY(n.contacts)"),
        behind("companies", "r.id=ANY(n.companies)"),
        behind("deals", "r.id=ANY(n.deals)")
    )
}
/// Brings the dates of these up to now. The next run takes what is left.
pub(crate) async fn arrive(tx: &mut Tx<'_>, workspace: Id) -> Result<u32, ErrorCode> {
    let rows = sqlx::query(&format!(
        "SELECT n.contacts,n.companies,n.deals,n.author_id FROM contact_notes n
         WHERE n.workspace_id=$1 AND {} ORDER BY n.at DESC LIMIT 1000",
        arrived()
    ))
    .bind(workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let Some(first) = rows.first() else {
        return Ok(0);
    };
    let all = |column: &str| -> Option<Vec<Id>> {
        let mut ids: Vec<Id> = rows
            .iter()
            .flat_map(|r| r.get::<Vec<Id>, _>(column))
            .collect();
        ids.sort_unstable();
        ids.dedup();
        some(ids)
    };
    let about = About {
        contacts: all("contacts"),
        companies: all("companies"),
        deals: all("deals"),
    };
    let mut frame = Frame::default();
    recount(tx, workspace, &mut frame, &about, None).await?;
    let origin = Origin {
        workspace,
        actor: accountable(tx, workspace, first.get("author_id")).await?,
        connection: None,
    };
    frame.stage_any(tx, origin).await?;
    u32::try_from(rows.len()).map_err(|_| Unavailable)
}
/// A record went private or became shared, and its notes with it. The dates of everything else that
/// these notes are about follow.
pub(crate) async fn turned(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    kind: &str,
    id: Id,
) -> Result<(), ErrorCode> {
    let Some((_, table)) = KINDS.into_iter().find(|(k, _)| *k == kind) else {
        return Err(Unavailable);
    };
    let (contacts, companies, deals): (Vec<Id>, Vec<Id>, Vec<Id>) = sqlx::query_as(&format!(
        "WITH n AS (SELECT contacts,companies,deals FROM contact_notes WHERE workspace_id=$1 AND {table} @> ARRAY[$2::uuid]
             AND {table}<>'{{}}' AND archived_at IS NULL)
         SELECT ARRAY(SELECT DISTINCT unnest(contacts) FROM n),ARRAY(SELECT DISTINCT unnest(companies) FROM n),ARRAY(SELECT DISTINCT unnest(deals) FROM n)"
    ))
    .bind(workspace)
    .bind(id)
    .fetch_one(&mut **tx)
    .await
    .map_err(db)?;
    let about = About {
        contacts: some(contacts),
        companies: some(companies),
        deals: some(deals),
    };
    recount(tx, workspace, frame, &about, None).await
}
/// Tells the replicas of a date that moved. Nobody changed the record, so its revision stays, and
/// nobody who is writing in it has to begin again.
async fn told(
    tx: &mut Tx<'_>,
    workspace: Id,
    frame: &mut Frame,
    kind: &str,
    rows: &[sqlx::postgres::PgRow],
) -> Result<(), ErrorCode> {
    for row in rows {
        let to: Audience =
            super::links::circle(tx, workspace, row.code("scope")?, row.get("creator_id")).await?;
        frame.follow(kind, row.get("id"), row.rev_of("rev")?, to);
    }
    Ok(())
}
