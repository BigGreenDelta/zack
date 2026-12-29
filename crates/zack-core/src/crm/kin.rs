//! What counts for a customer. A firm is its people and its deals as well, and a deal that names no
//! firm belongs to its people. So the last time with one of them is the last time with the firm, and
//! its next issue is the next one about any of them.
//!
//! Each record keeps the dates of its own notes. They are put together when somebody looks, out of
//! what that person sees: nobody's count tells of a record that is private to somebody else.
use super::links::KINDS;
use super::query::visible;
use crate::access::{Get, Viewer, db};
use crate::{Tx, issue_live};
use sqlx::{Row, postgres::PgRow};
use std::collections::HashMap;
use zack_proto::*;

/// Who belongs to each customer: `whose` it is, the table it stands `at`, its `id` and its dates. One
/// can be there twice. The binds are those of [`super::query`]. `among` is a list of customers, for
/// whoever does not want all of them.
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
            "SELECT whose,'contacts' AS at,p.id,p.last_at,p.contacted_at FROM contacts p,unnest(p.companies) whose
               WHERE p.workspace_id=$1 AND p.companies<>'{{}}' AND {} AND {one} AND {people}
             UNION ALL SELECT whose,'deals',o.id,o.last_at,o.contacted_at FROM deals o,unnest(o.companies) whose
               WHERE o.workspace_id=$1 AND o.companies<>'{{}}' AND {} AND {one} AND {deals}
             UNION ALL SELECT whose,'deals',o.id,o.last_at,o.contacted_at FROM deals o,unnest(o.contacts) one,contacts p,unnest(p.companies) whose
               WHERE o.workspace_id=$1 AND o.companies='{{}}' AND o.contacts<>'{{}}' AND {few} AND {deals}
                 AND p.workspace_id=$1 AND p.id=one AND p.companies<>'{{}}' AND {one} AND {people}",
            only("p.companies"),
            only("o.companies")
        ),
        // A deal with a firm is the firm's. Somebody without a firm has nothing but the deal.
        CrmKind::Contact => format!(
            "SELECT whose,'deals' AS at,o.id,o.last_at,o.contacted_at FROM deals o,unnest(o.contacts) whose
               WHERE o.workspace_id=$1 AND o.contacts<>'{{}}' AND {} AND {one} AND {deals}
                 AND (o.companies='{{}}' OR EXISTS(SELECT FROM contacts p WHERE p.workspace_id=$1 AND p.id=whose AND p.companies='{{}}'))",
            only("o.contacts")
        ),
        // A deal is only itself.
        CrmKind::Deal | CrmKind::Task => {
            "SELECT NULL::uuid AS whose,NULL::text AS at,NULL::uuid AS id,NULL::timestamptz AS last_at,NULL::timestamptz AS contacted_at WHERE false".into()
        }
    }
}

/// `last` and `contacted` of all that belongs to each customer, without its own.
pub(crate) fn dates(kind: CrmKind) -> String {
    let kin = kin(kind, None);
    format!(
        "SELECT whose,max(last_at) AS last,max(contacted_at) AS contacted FROM ({kin}) kin GROUP BY whose"
    )
}
/// The first day of an open issue of each customer, as `whose` and `value`. The issues and the
/// customers lie in one pile, sorted by the record that both name. A join would be shorter, and can
/// take minutes right after an import, while Postgres does not know yet how much there is.
pub(crate) fn due(kind: CrmKind) -> String {
    let own = table(kind);
    let open = open();
    let days = |at: &str, whose: &str| {
        format!(
            "SELECT '{at}' AS at,one AS id,{whose} AS whose,i.due_on AS day FROM issues i,unnest(i.about_{at}) one
               WHERE i.about_{at}<>'{{}}' AND i.due_on IS NOT NULL AND {open}"
        )
    };
    let kin = kin(kind, None);
    // What is about the customer itself has its day already.
    let mut pile = vec![
        days(own, "one"),
        format!("SELECT at,id,whose,NULL::date FROM ({kin}) kin"),
    ];
    let others: &[&str] = match kind {
        CrmKind::Company => &["contacts", "deals"],
        CrmKind::Contact => &["deals"],
        CrmKind::Deal | CrmKind::Task => &[],
    };
    pile.extend(others.iter().map(|at| days(at, "NULL::uuid")));
    let pile = pile.join(" UNION ALL ");
    format!(
        "SELECT whose,min(day) AS value FROM (SELECT whose,min(day) OVER (PARTITION BY at,id) AS day FROM ({pile}) pile) days
         WHERE whose IS NOT NULL AND day IS NOT NULL GROUP BY whose"
    )
}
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
            last: row.get("last_at"),
            contacted: row.get("contacted_at"),
        };
        let mut all: Vec<One> = rows.iter().map(one).collect();
        // A deal can belong to a firm by two of its people.
        all.sort_unstable_by_key(|o| (o.whose, o.id));
        all.dedup_by_key(|o| (o.whose, o.id));
        Ok(Self { kind, all })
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
        for (_, table) in KINDS {
            let mut whose: HashMap<Id, Vec<Id>> = HashMap::new();
            if table == self::table(self.kind) {
                whose.extend(ids.iter().map(|id| (*id, vec![*id])));
            }
            for (customer, id) in self.at(table) {
                whose.entry(id).or_default().push(customer);
            }
            if whose.is_empty() {
                continue;
            }
            let about: Vec<Id> = whose.keys().copied().collect();
            let rows = sqlx::query(&format!(
                "SELECT DISTINCT ON (o.id) o.id AS about,i.id,i.number,i.title,i.task,i.due_on,i.due_time,i.assignee_id
                 FROM issues i CROSS JOIN LATERAL unnest(i.about_{table}) o(id)
                 WHERE i.about_{table}<>'{{}}' AND i.about_{table} && $5 AND o.id=ANY($5) AND {}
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
