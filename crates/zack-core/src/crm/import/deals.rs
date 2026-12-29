//! Which deal here a line is about that no id and no link leads to.
//!
//! A line without an id is the deal of its customer with the same name. And a team that comes from 1.0
//! has a deal for each customer that only the conversion made (see `crm::upgrade`). As long as nobody
//! touched it, the first deal that comes over for the customer takes its place.
use super::Run;
use super::links::Link;
use super::values::name_key;
use crate::access::{Viewer, db, wire};
use crate::{Tx, human_of};
use serde_json::{Map, Value};
use zack_proto::*;

/// The customers of a line or a deal.
pub(super) struct Ends {
    pub companies: Vec<Id>,
    pub contacts: Vec<Id>,
}
impl Ends {
    /// The company says it. Only where one of the two has none, the person does.
    fn meet(&self, other: &Self) -> bool {
        let any = |a: &[Id], b: &[Id]| a.iter().any(|id| b.contains(id));
        match self.companies.is_empty() || other.companies.is_empty() {
            true => any(&self.contacts, &other.contacts),
            false => any(&self.companies, &other.companies),
        }
    }
}
/// A deal that no line of the run is yet.
pub(super) struct Free {
    pub id: Id,
    name: String,
    ends: Ends,
    /// Nobody but the conversion of 1.0 ever wrote in it.
    pub converted: bool,
    /// What an earlier line without an id said about it.
    pub link: Option<Link>,
}
pub(super) async fn free(
    tx: &mut Tx<'_>,
    viewer: &Viewer,
    run: &Run,
    lines: &[Ends],
    first: i64,
) -> Result<Vec<Free>, ErrorCode> {
    let all = |of: fn(&Ends) -> &Vec<Id>| lines.iter().flat_map(of).copied().collect::<Vec<Id>>();
    type Found = (
        Id,
        String,
        Vec<Id>,
        Vec<Id>,
        bool,
        Option<String>,
        Option<Value>,
    );
    let rows: Vec<Found> = sqlx::query_as(&format!(
        "SELECT k.id,k.name,k.companies,k.contacts,NOT EXISTS(SELECT FROM import_links o WHERE o.workspace_id=$1 AND o.kind='deal' AND o.id=k.id)
             AND COALESCE((SELECT bool_and(e.op='sweep.customers') FROM audit_events e WHERE e.workspace_id=$1 AND e.subjects @> ARRAY['deal:'||k.id]
               AND e.safe_changes @> jsonb_build_array(jsonb_build_object('subject','deal:'||k.id))),false),
           l.account,l.seen
         FROM deals k LEFT JOIN LATERAL (SELECT account,seen FROM import_links WHERE workspace_id=$1 AND kind='deal' AND id=k.id
             AND starts_with(outside_id,'line:') ORDER BY updated_at DESC LIMIT 1) l ON true
         WHERE k.workspace_id=$1 AND k.archived_at IS NULL AND k.scope=$2 AND (k.scope='workspace' OR {}=$3) AND (k.companies && $4 OR k.contacts && $5)
           AND NOT EXISTS(SELECT FROM import_rows r WHERE r.workspace_id=$1 AND r.run_id=$6 AND r.of='deal' AND r.is_id=k.id AND r.place<$7)
           AND NOT EXISTS(SELECT FROM import_rows r WHERE r.workspace_id=$1 AND r.run_id=$6 AND r.of='deal' AND r.outside_id=k.id::text)
           AND NOT EXISTS(SELECT FROM import_links o JOIN import_rows r ON r.workspace_id=$1 AND r.run_id=$6 AND r.of='deal' AND r.outside_id=o.outside_id
             WHERE o.workspace_id=$1 AND o.kind='deal' AND o.id=k.id)
         ORDER BY k.created_at,k.id",
        human_of!("k.workspace_id", "k.creator_id"),
    ))
    .bind(run.auth.workspace)
    .bind(wire(&run.scope))
    .bind(viewer.owner)
    .bind(all(|e| &e.companies))
    .bind(all(|e| &e.contacts))
    .bind(run.id)
    .bind(first)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let one = |(id, name, companies, contacts, converted, account, seen): Found| Free {
        id,
        name: name_key(&name),
        ends: Ends {
            companies,
            contacts,
        },
        converted,
        link: account.zip(seen).map(|(account, seen)| Link {
            account,
            id,
            seen: match seen {
                Value::Object(seen) => seen,
                _ => Map::new(),
            },
        }),
    };
    Ok(rows.into_iter().map(one).collect())
}
/// The deal that a new line is, if it is one of these. No other line is it then.
pub(super) fn take(free: &mut Vec<Free>, outside: &str, name: &str, ends: &Ends) -> Option<Free> {
    let name = name_key(name);
    let same = |f: &Free| outside.starts_with("line:") && f.name == name && f.ends.meet(ends);
    let at = free.iter().position(same);
    let at = at.or_else(|| free.iter().position(|f| f.converted && f.ends.meet(ends)))?;
    Some(free.remove(at))
}
