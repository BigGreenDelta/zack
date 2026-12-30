//! What counts for a customer. A firm is its people and its deals as well, and a deal that names no
//! firm belongs to its people. So the last time with one of them is the last time with the firm, and
//! its next issue is the next one about any of them.
//!
//! People change firms, and what was said about the old one stays there. So whatever names a firm,
//! itself or through a deal, counts for that firm alone. What names none counts for the firm that its
//! person is in now ([`names_no_firm`]).
//!
//! Each record keeps the dates of its own notes. They are put together when somebody looks, out of
//! what that person sees: nobody's count tells of a record that is private to somebody else.
use super::links::KINDS;
use super::notes::REACHED;
use super::query::visible;
use crate::access::{Get, Viewer, db};
use crate::{Tx, issue_live, names_no_firm};
use sqlx::{Row, postgres::PgRow};
use std::collections::HashMap;
use zack_proto::*;

/// Who belongs to each customer: `whose` it is, the table it stands `at`, its `id` and its dates. Of
/// one that is `loose` only what names no firm counts ([`said`]), and that is never later than its
/// dates. One can be there twice. The binds are those of [`super::query`]. `among` is a list of
/// customers, for whoever does not want all of them.
fn kin(kind: CrmKind, among: Option<&str>) -> String {
    let (people, deals) = (visible("p"), visible("o"));
    let all = |some: &dyn Fn(&str) -> String| among.map_or_else(|| "true".into(), some);
    let only = |of: &str| all(&|ids| format!("{of} && {ids}"));
    let one = all(&|ids| format!("whose=ANY({ids})"));
    // For the index, where it is about a few firms.
    let few = all(&|ids| {
        format!(
            "o.contacts && ARRAY(SELECT q.id FROM contacts q WHERE q.workspace_id=$1 AND q.companies<>'{{}}' AND q.companies && {ids})"
        )
    });
    match kind {
        CrmKind::Company => format!(
            "SELECT whose,'contacts' AS at,p.id,true AS loose,p.last_at,p.contacted_at FROM contacts p,unnest(p.companies) whose
               WHERE p.workspace_id=$1 AND p.companies<>'{{}}' AND {} AND {one} AND {people}
             UNION ALL SELECT whose,'deals',o.id,false,o.last_at,o.contacted_at FROM deals o,unnest(o.companies) whose
               WHERE o.workspace_id=$1 AND o.companies<>'{{}}' AND {} AND {one} AND {deals}
             UNION ALL SELECT whose,'deals',o.id,true,o.last_at,o.contacted_at FROM (SELECT o.id,o.last_at,o.contacted_at,one FROM deals o,unnest(o.contacts) one
                 WHERE o.workspace_id=$1 AND o.companies='{{}}' AND o.contacts<>'{{}}' AND {few} AND {deals} OFFSET 0) o,contacts p,unnest(p.companies) whose
               WHERE p.workspace_id=$1 AND p.id=one AND p.companies<>'{{}}' AND {one} AND {people}",
            only("p.companies"),
            only("o.companies")
        ),
        // A deal with a firm is the firm's. Somebody without a firm has nothing but the deal.
        CrmKind::Contact => format!(
            "SELECT whose,'deals' AS at,o.id,false AS loose,o.last_at,o.contacted_at FROM deals o,unnest(o.contacts) whose
               WHERE o.workspace_id=$1 AND o.contacts<>'{{}}' AND {} AND {one} AND {deals}
                 AND (o.companies='{{}}' OR EXISTS(SELECT FROM contacts p WHERE p.workspace_id=$1 AND p.id=whose AND p.companies='{{}}'))",
            only("o.contacts")
        ),
        // A deal is only itself.
        CrmKind::Deal | CrmKind::Task => {
            "SELECT NULL::uuid AS whose,NULL::text AS at,NULL::uuid AS id,false AS loose,NULL::timestamptz AS last_at,NULL::timestamptz AS contacted_at WHERE false".into()
        }
    }
}

/// The notes that name no firm: `id` is one of the people and deals that they name. `among` is a list
/// of those, as in [`kin`]. Like the stored dates it never tells of a private note with a record that
/// everybody sees.
fn said(among: Option<&str>) -> String {
    // The list and what is private are looked up once for all notes, as in `names_no_firm`. The notes
    // of the others are out before anybody looks closer.
    let among = among.map_or_else(
        || "true".into(),
        |ids| format!("(one IN (SELECT unnest({ids}))) IS TRUE"),
    );
    let private = "IN (SELECT id FROM contacts WHERE workspace_id=$1 AND scope='private' UNION ALL SELECT id FROM deals WHERE workspace_id=$1 AND scope='private')";
    format!(
        "SELECT one AS id,n.at AS last_at,CASE WHEN {REACHED} THEN n.at END AS contacted_at FROM (
           SELECT one,n.at,n.kind,n.outcome,n.direction,n.contacts,n.companies,n.deals FROM contact_notes n,unnest(n.contacts||n.deals) one
           WHERE n.workspace_id=$1 AND n.companies='{{}}' AND n.archived_at IS NULL AND n.at<=now() AND {among} OFFSET 0) n
         WHERE {}
           AND (cardinality(n.contacts)+cardinality(n.deals)=1 OR one {private}
             OR NOT (SELECT bool_or(x {private}) FROM unnest(n.contacts||n.deals) x))",
        names_no_firm!("n.companies", "n.deals")
    )
}
/// `last` and `contacted` of all that belongs to each customer, without its own. The notes and the
/// customers lie in one pile, sorted by the record that both name. A join would be shorter, and can
/// take minutes right after an import, while Postgres does not know yet how much there is.
pub(crate) fn dates(kind: CrmKind) -> String {
    // The dates of what is loose are found among the notes.
    let mut pile = format!(
        "SELECT id,whose,CASE WHEN NOT loose THEN last_at END AS last_at,CASE WHEN NOT loose THEN contacted_at END AS contacted_at FROM ({}) kin",
        kin(kind, None)
    );
    if kind == CrmKind::Company {
        pile += &format!(
            " UNION ALL SELECT id,NULL::uuid,last_at,contacted_at FROM ({}) said",
            said(None)
        );
    }
    format!(
        "SELECT whose,max(last) AS last,max(contacted) AS contacted FROM (
           SELECT whose,max(last_at) OVER (PARTITION BY id) AS last,max(contacted_at) OVER (PARTITION BY id) AS contacted FROM ({pile}) pile) dates
         WHERE whose IS NOT NULL GROUP BY whose"
    )
}
/// The first day of an open issue of each customer, as `whose` and `value`, out of one pile as well.
pub(crate) fn due(kind: CrmKind) -> String {
    let own = table(kind);
    let open = open();
    let days = |ids: &str, whose: &str, loose: bool| {
        let only = if loose { NO_FIRM } else { "true" };
        format!(
            "SELECT one AS id,{loose} AS loose,{whose} AS whose,i.due_on AS day FROM issues i,unnest({ids}) one
               WHERE {ids}<>'{{}}' AND i.due_on IS NOT NULL AND {only} AND {open}"
        )
    };
    let mut pile = vec![
        // What is about the customer itself has its day already.
        days(&format!("i.about_{own}"), "one", false),
        format!(
            "SELECT id,loose,whose,NULL::date FROM ({}) kin",
            kin(kind, None)
        ),
    ];
    if kind != CrmKind::Deal {
        pile.push(days("i.about_deals", "NULL::uuid", false));
    }
    if kind == CrmKind::Company {
        pile.push(days("i.about_contacts||i.about_deals", "NULL::uuid", true));
    }
    let pile = pile.join(" UNION ALL ");
    format!(
        "SELECT whose,min(day) AS value FROM (SELECT whose,min(day) OVER (PARTITION BY id,loose) AS day FROM ({pile}) pile) days
         WHERE whose IS NOT NULL AND day IS NOT NULL GROUP BY whose"
    )
}
/// Whether issue `i` names no firm.
const NO_FIRM: &str = names_no_firm!("i.about_companies", "i.about_deals");
/// What makes issue `i` one that somebody still has to do, and that the viewer sees.
fn open() -> String {
    format!(
        "i.workspace_id=$1 AND i.status NOT IN ('done','canceled') AND {} AND {}",
        issue_live!(),
        visible("i")
    )
}
fn table(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => KINDS[0].1,
        CrmKind::Company => KINDS[1].1,
        CrmKind::Deal | CrmKind::Task => KINDS[2].1,
    }
}

/// What belongs to some customers, looked up once.
pub(crate) struct Kin {
    kind: CrmKind,
    all: Vec<One>,
}
struct One {
    whose: Id,
    at: String,
    id: Id,
    loose: bool,
    last: Option<Time>,
    contacted: Option<Time>,
}
impl Kin {
    pub async fn of(
        tx: &mut Tx<'_>,
        viewer: &Viewer,
        kind: CrmKind,
        ids: &[Id],
    ) -> Result<Self, ErrorCode> {
        let rows = sqlx::query(&kin(kind, Some("$5::uuid[]")))
            .bind(viewer.workspace)
            .bind(viewer.actor)
            .bind(viewer.owner)
            .bind(viewer.delegated)
            .bind(ids)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
        let one = |row: &PgRow| One {
            whose: row.get("whose"),
            at: row.get("at"),
            id: row.get("id"),
            loose: row.get("loose"),
            last: row.get("last_at"),
            contacted: row.get("contacted_at"),
        };
        let mut all: Vec<One> = rows.iter().map(one).collect();
        // A deal can belong to a firm by two of its people.
        all.sort_unstable_by_key(|o| (o.whose, o.id));
        all.dedup_by_key(|o| (o.whose, o.id));
        Ok(Self { kind, all })
    }
    /// With the dates of what is loose, for [`Kin::count`]. `own` are those that the customers have of
    /// their own. Where these are later than all of somebody's, nobody has to look at their notes.
    pub async fn dated(
        mut self,
        tx: &mut Tx<'_>,
        viewer: &Viewer,
        own: impl Iterator<Item = (Id, Option<Time>, Option<Time>)>,
    ) -> Result<Self, ErrorCode> {
        let mut known: HashMap<Id, _> = own.map(|(id, l, c)| (id, (l, c))).collect();
        for one in self.all.iter().filter(|o| !o.loose) {
            let (last, contacted) = known.entry(one.whose).or_default();
            *last = (*last).max(one.last);
            *contacted = (*contacted).max(one.contacted);
        }
        let later = |o: &One| {
            let (last, contacted) = known.get(&o.whose).copied().unwrap_or_default();
            o.last > last || o.contacted > contacted
        };
        let loose = self.all.iter().filter(|o| o.loose && later(o));
        let loose: Vec<Id> = loose.map(|o| o.id).collect();
        let mut dates: HashMap<Id, (Option<Time>, Option<Time>)> = HashMap::new();
        if !loose.is_empty() {
            let rows: Vec<(Id, Option<Time>, Option<Time>)> = sqlx::query_as(&format!(
                "SELECT id,max(last_at),max(contacted_at) FROM ({}) said GROUP BY id",
                said(Some("$2::uuid[]"))
            ))
            .bind(viewer.workspace)
            .bind(loose)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
            dates.extend(rows.into_iter().map(|(id, l, c)| (id, (l, c))));
        }
        for one in self.all.iter_mut().filter(|o| o.loose) {
            (one.last, one.contacted) = dates.get(&one.id).copied().unwrap_or_default();
        }
        Ok(self)
    }
    /// Those of whom only what names no firm counts, or those of whom all does.
    pub fn ids(&self, loose: bool) -> Vec<Id> {
        let all = self.all.iter().filter(|o| o.loose == loose);
        all.map(|o| o.id).collect()
    }
    /// Those of them in this table, with whose they are.
    pub fn at(&self, table: &str) -> impl Iterator<Item = (Id, Id)> {
        let all = self.all.iter().filter(move |o| o.at == table);
        all.map(|o| (o.whose, o.id))
    }
    /// Moves the dates that a record has of its own on to those of all that belongs to it.
    pub fn count(&self, whose: Id, last: &mut Option<Time>, contacted: &mut Option<Time>) {
        let from = self.all.partition_point(|o| o.whose < whose);
        for one in self.all[from..].iter().take_while(|o| o.whose == whose) {
            *last = (*last).max(one.last);
            *contacted = (*contacted).max(one.contacted);
        }
    }
    /// The open issue about each of these customers that is due first, among those that the viewer
    /// sees. One without a day comes last.
    pub async fn next_tasks(
        &self,
        tx: &mut Tx<'_>,
        viewer: &Viewer,
        ids: &[Id],
    ) -> Result<HashMap<Id, NextTask>, ErrorCode> {
        let mut first: HashMap<Id, (Order, NextTask)> = HashMap::new();
        let all = KINDS.iter().flat_map(|(_, t)| [(*t, false), (*t, true)]);
        for (table, loose) in all {
            let mut whose: HashMap<Id, Vec<Id>> = HashMap::new();
            if table == self::table(self.kind) && !loose {
                whose.extend(ids.iter().map(|id| (*id, vec![*id])));
            }
            for one in self
                .all
                .iter()
                .filter(|o| o.at == table && o.loose == loose)
            {
                whose.entry(one.id).or_default().push(one.whose);
            }
            if whose.is_empty() {
                continue;
            }
            let about: Vec<Id> = whose.keys().copied().collect();
            let only = if loose { NO_FIRM } else { "true" };
            let rows = sqlx::query(&format!(
                "SELECT DISTINCT ON (o.id) o.id AS about,i.id,i.number,i.title,i.task,i.due_on,i.due_time,i.assignee_id
                 FROM issues i CROSS JOIN LATERAL unnest(i.about_{table}) o(id)
                 WHERE i.about_{table}<>'{{}}' AND i.about_{table} && $5 AND o.id=ANY($5) AND {only} AND {}
                 ORDER BY o.id,i.due_on NULLS LAST,i.due_time NULLS LAST,i.number",
                open()
            ))
            .bind(viewer.workspace)
            .bind(viewer.actor)
            .bind(viewer.owner)
            .bind(viewer.delegated)
            .bind(about)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
            for row in &rows {
                let (order, task) = next(row)?;
                for customer in whose.get(&row.get("about")).into_iter().flatten() {
                    if first.get(customer).is_none_or(|(known, _)| order < *known) {
                        first.insert(*customer, (order.clone(), task.clone()));
                    }
                }
            }
        }
        Ok(first
            .into_iter()
            .map(|(id, (_, task))| (id, task))
            .collect())
    }
}
/// What comes first: the earlier day, then the earlier time, each before none, then the lower number.
type Order = ((bool, Option<Date>), (bool, Option<String>), i64);
fn next(row: &PgRow) -> Result<(Order, NextTask), ErrorCode> {
    let task = NextTask {
        id: row.get("id"),
        title: row.get("title"),
        task: row.maybe("task")?,
        due_on: row.get("due_on"),
        due_time: row.get("due_time"),
        assignee: row.get("assignee_id"),
    };
    let order = (
        (task.due_on.is_none(), task.due_on),
        (task.due_time.is_none(), task.due_time.clone()),
        row.get("number"),
    );
    Ok((order, task))
}
