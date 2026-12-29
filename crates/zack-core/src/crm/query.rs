//! The rules of a view as SQL. `zack_proto::rules` reads them once into a plan, for records in memory
//! and for this, so both mean the same. `tests/crm_rules.rs` compares the two.
//!
//! ```ignore
//! let setup = Setup::load(tx, &viewer).await?;
//! let mut q = Query::new(CrmKind::Deal, input.rules.as_ref(), input.sort.as_deref(), input.text.as_deref(), &viewer, &setup)?;
//! let owner = q.bind(input.owner);
//! q.and(format!("({owner}::uuid IS NULL OR d.owner_id={owner})"));
//! let page = q.page(tx, "d.*", limit, cursors.read(input.cursor.as_deref())?).await?;
//! ```
//!
//! The aliases are `k` for contacts, `c` for companies, `d` for deals and `i` for issues. What the
//! viewer may not see is already left out, archived records are not. `$1` to `$4` are the workspace,
//! the actor, the owning human and whether private records are readable, as in `access`.
use crate::access::{Viewer, db, scope_tx, total, unjson, unwire, wrong};
use crate::{Tx, human_of};
use serde::{Deserialize, Serialize};
use sqlx::postgres::{PgArguments, PgRow};
use sqlx::{Arguments, Encode, Postgres, Row, Type};
use zack_proto::crm_fields::{Holds, Known, Points, find};
use zack_proto::rules::{Asks, LETTERS, Order, Plan, Range, Seen, Test, stages};
use zack_proto::{ErrorCode::*, *};

/// What a query has to know of the team and of whoever looks.
#[derive(Debug, Clone)]
pub struct Setup {
    pub fields: Vec<Field>,
    pub pipelines: Vec<Pipeline>,
    pub now: Time,
    /// The time zone of the person behind the viewer, as Postgres names it.
    pub zone: String,
    offset: chrono::FixedOffset,
}
/// The time zone of a person, as Postgres names it. People say where they are for their morning mail
/// or for Slack. `$1` is the workspace, `$2` the person.
const ZONE: &str =
    "coalesce((SELECT CASE WHEN digest_zone<>'UTC' THEN digest_zone ELSE slack_zone END
    FROM actors WHERE workspace_id=$1 AND id=$2),'UTC')";
/// In which zone the days of whoever asks begin. A window that is told so finds the same records by
/// "today" as [`Query`].
pub async fn zone(pool: &sqlx::PgPool, who: &zack_proto::AuthContext) -> Result<String, ErrorCode> {
    let mut tx = pool.begin().await.map_err(db)?;
    scope_tx(&mut tx, who.workspace, Some(who.actor)).await?;
    // An agent has the days of the person it works for.
    let person = "SELECT coalesce(owner_id,id) FROM actors WHERE workspace_id=$1 AND id=$2";
    let person: Option<Id> = sqlx::query_scalar(person)
        .bind(who.workspace)
        .bind(who.actor)
        .fetch_optional(&mut *tx)
        .await
        .map_err(db)?;
    let zone = sqlx::query_scalar(&format!("SELECT {ZONE}"))
        .bind(who.workspace)
        .bind(person)
        .fetch_one(&mut *tx)
        .await
        .map_err(db)?;
    tx.commit().await.map_err(db)?;
    Ok(zone)
}
impl Setup {
    pub async fn load(tx: &mut Tx<'_>, viewer: &Viewer) -> Result<Self, ErrorCode> {
        let clock = sqlx::query(&format!(
            "SELECT now,zone,extract(epoch FROM (now AT TIME ZONE zone)-(now AT TIME ZONE 'UTC'))::int AS ahead
             FROM (SELECT clock_timestamp() AS now,{ZONE} AS zone) o",
        ))
        .bind(viewer.workspace)
        .bind(viewer.owner)
        .fetch_one(&mut **tx)
        .await
        .map_err(db)?;
        let fields =
            sqlx::query("SELECT * FROM crm_fields WHERE workspace_id=$1 ORDER BY position,id")
                .bind(viewer.workspace)
                .fetch_all(&mut **tx)
                .await
                .map_err(db)?;
        let pipelines =
            sqlx::query("SELECT * FROM crm_pipelines WHERE workspace_id=$1 ORDER BY position,id")
                .bind(viewer.workspace)
                .fetch_all(&mut **tx)
                .await
                .map_err(db)?;
        Ok(Self {
            fields: fields.iter().map(field).collect::<Result<_, _>>()?,
            pipelines: pipelines.iter().map(pipeline).collect::<Result<_, _>>()?,
            now: clock.get("now"),
            zone: clock.get("zone"),
            offset: chrono::FixedOffset::east_opt(clock.get("ahead")).ok_or(Unavailable)?,
        })
    }
}
pub(crate) fn field(row: &PgRow) -> Result<Field, ErrorCode> {
    let options: Vec<FieldOption> = unjson(row.get("options"))?;
    Ok(Field {
        id: row.get("id"),
        rev: Rev::new(row.get("rev"))?,
        of: unwire(row.get("of"))?,
        key: row.get("key"),
        name: row.get("name"),
        r#type: unwire(row.get("type"))?,
        options: (!options.is_empty()).then_some(options),
        group: row.get("group"),
        required: row.get::<bool, _>("required").then_some(true),
        position: row.get("position"),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}
pub(crate) fn pipeline(row: &PgRow) -> Result<Pipeline, ErrorCode> {
    let goals: Vec<Goal> = unjson(row.get("goals"))?;
    Ok(Pipeline {
        id: row.get("id"),
        rev: Rev::new(row.get("rev"))?,
        name: row.get("name"),
        position: row.get("position"),
        stages: unjson(row.get("stages"))?,
        goals: (!goals.is_empty()).then_some(goals),
        archived: row.get::<Option<Time>, _>("archived_at").is_some(),
    })
}

/// Where a page ended: what the last record is sorted by, and its id.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Place(Vec<Option<String>>, Id);
pub struct Page {
    pub rows: Vec<PgRow>,
    /// Over all pages.
    pub total: u32,
    /// Where the next one goes on, if there is one.
    pub next: Option<Place>,
}
impl Page {
    pub fn ids(&self) -> impl Iterator<Item = Id> {
        self.rows.iter().map(|r| r.get("id"))
    }
}

struct Sorted {
    sql: String,
    down: bool,
    /// Its type, for what a cursor brings back.
    cast: &'static str,
}
pub struct Query<'a> {
    table: &'static str,
    /// The name of the table in every statement.
    pub alias: &'static str,
    /// What is counted in other tables, once for all records: for each record alone, 50,000 contacts
    /// would take minutes.
    joins: Vec<(&'static str, String)>,
    wheres: Vec<String>,
    order: Vec<Sorted>,
    args: PgArguments,
    kind: CrmKind,
    setup: &'a Setup,
}
fn table(of: CrmKind) -> (&'static str, &'static str) {
    match of {
        CrmKind::Contact => ("contacts", "k"),
        CrmKind::Company => ("companies", "c"),
        CrmKind::Deal => ("deals", "d"),
        CrmKind::Task => ("issues", "i"),
    }
}
/// Row filter for any of the four tables, as `contact_visible` and `issue_visible` have it.
fn visible(alias: &str) -> String {
    let human = human_of!("o.workspace_id", "o.creator_id").replace("o.", &format!("{alias}."));
    format!("({alias}.scope='workspace' OR ($4 AND ({alias}.creator_id=$2 OR $3={human})))")
}
/// Small letters without the marks on them, as `rules::fold` writes them. Most texts are plain ones,
/// and for those the long way would be eight times the work.
fn fold(text: &str) -> String {
    let (from, to) = LETTERS;
    let small = "regexp_replace(normalize(lower(x),NFD),'[\\u0300-\\u036f]','','g')";
    format!(
        "(SELECT CASE WHEN octet_length(x)=length(x) THEN lower(x) ELSE replace(translate({small},'{from}','{to}'),'ß','ss') END FROM (SELECT {text} AS x) f)"
    )
}
/// `%` and `_` of a text are letters like all others.
fn literal(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

impl<'a> Query<'a> {
    /// Refuses what cannot be read and names `rules` or `sort`.
    pub fn new(
        kind: CrmKind,
        rules: Option<&Rules>,
        sort: Option<&[Sort]>,
        text: Option<&str>,
        viewer: &Viewer,
        setup: &'a Setup,
    ) -> Result<Self, ErrorCode> {
        let seen = Seen {
            // The owner of a customer or a deal is a person, so for an agent it is the one behind it.
            me: match kind {
                CrmKind::Task => viewer.actor,
                _ => viewer.owner,
            },
            now: setup.now,
            // Right for today. Where other days begin is a question for Postgres.
            zone: &setup.offset,
            fields: &setup.fields,
            pipelines: &setup.pipelines,
            others: &(),
        };
        let plan = Plan::new(kind, rules, text, &seen).map_err(|_| wrong("rules"))?;
        let order = Order::new(kind, sort, &setup.fields).map_err(|_| wrong("sort"))?;
        let (table, alias) = table(kind);
        let mut q = Self {
            table,
            alias,
            joins: vec![],
            wheres: vec![format!("{alias}.workspace_id=$1"), visible(alias)],
            order: vec![],
            args: PgArguments::default(),
            kind,
            setup,
        };
        q.bind(viewer.workspace);
        q.bind(viewer.actor);
        q.bind(viewer.owner);
        q.bind(viewer.delegated);
        // Postgres has to know the type of each, also where a statement does not use it.
        q.and("($2::uuid,$3::uuid,$4::boolean) IS NOT NULL");
        q.words(&plan);
        let any: Vec<String> = plan
            .any
            .iter()
            .map(|group| {
                let all: Vec<String> = group.iter().map(|t| q.test(t)).collect();
                format!("({})", all.join(" AND "))
            })
            .collect();
        if !any.is_empty() {
            q.and(format!("({})", any.join(" OR ")));
        }
        for (field, down) in order.by {
            let (sql, cast) = q.sorted(field);
            q.order.push(Sorted { sql, down, cast });
        }
        Ok(q)
    }
    /// One more value. What comes back is its place in the statement, like `$5`.
    pub fn bind<T>(&mut self, value: T) -> String
    where
        T: for<'q> Encode<'q, Postgres> + Type<Postgres>,
    {
        self.args
            .add(value)
            .expect("ids, texts and numbers can be written");
        format!("${}", self.args.len())
    }
    /// One more condition.
    pub fn and(&mut self, condition: impl Into<String>) {
        self.wheres.push(condition.into());
    }
    /// Another order than the one of a field, like the places on a board. `cast` is its type.
    pub fn by(&mut self, sql: &str, cast: &'static str) {
        self.order = vec![Sorted {
            sql: sql.into(),
            down: false,
            cast,
        }];
    }
    /// Nothing happened with it for so many days. One where nothing ever did counts from its first.
    pub fn quiet(&mut self, days: u32) {
        let (a, now, days) = (self.alias, self.setup.now, i64::from(days) * 24);
        let (now, hours) = (self.bind(now), self.bind(days as i32));
        self.and(format!(
            "greatest({a}.last_at,{a}.created_at)<={now}::timestamptz-make_interval(hours=>{hours}::int)"
        ));
    }
    /// A field as SQL, empty as null, for `and` and `all`: the sum of `weighted`, for example.
    pub fn field(&mut self, name: &str) -> Result<String, ErrorCode> {
        let field = find(self.kind, name, &self.setup.fields).ok_or(Unavailable)?;
        Ok(self.value(field))
    }
    fn from(&self) -> String {
        let (table, a) = (self.table, self.alias);
        let joins = self.joins.iter();
        let joins =
            joins.map(|(name, sql)| format!(" LEFT JOIN ({sql}) {name} ON {name}.whose={a}.id"));
        format!("{table} {a}{}", joins.collect::<String>())
    }
    /// `SELECT {columns} FROM … WHERE … {rest}` over everything that fits, without an order.
    pub async fn all(
        &self,
        tx: &mut Tx<'_>,
        columns: &str,
        rest: &str,
    ) -> Result<Vec<PgRow>, ErrorCode> {
        let (from, wheres) = (self.from(), self.wheres.join(" AND "));
        let sql = format!("SELECT {columns} FROM {from} WHERE {wheres} {rest}");
        sqlx::query_with(&sql, self.args.clone())
            .fetch_all(&mut **tx)
            .await
            .map_err(db)
    }
    /// The records after `after`, in their order.
    pub async fn page(
        &self,
        tx: &mut Tx<'_>,
        columns: &str,
        limit: i64,
        after: Option<Place>,
    ) -> Result<Page, ErrorCode> {
        let (table, a, from) = (self.table, self.alias, self.from());
        let wheres = self.wheres.join(" AND ");
        let mut args = self.args.clone();
        let mut bind = |value: Option<String>| {
            args.add(value).map_err(|_| Unavailable)?;
            Ok::<_, ErrorCode>(format!("${}::text", args.len()))
        };
        let (mut keys, mut order) = (String::new(), String::new());
        let (mut shown, mut same) = (String::new(), String::new());
        let mut later: Vec<String> = vec![];
        if after
            .as_ref()
            .is_some_and(|p| p.0.len() != self.order.len())
        {
            return Err(CursorExpired);
        }
        for (n, by) in self.order.iter().enumerate() {
            keys += &format!(",{} AS sort_{n}", by.sql);
            shown += &format!(",page.sort_{n}::text AS sort_{n}");
            let (way, beyond) = if by.down { ("DESC", "<") } else { ("ASC", ">") };
            order += &format!("page.sort_{n} {way} NULLS LAST,");
            let Some(Place(values, _)) = &after else {
                continue;
            };
            match &values[n] {
                // Nothing comes after nothing.
                None => same += &format!("page.sort_{n} IS NULL AND "),
                Some(value) => {
                    let value = format!("{}::{}", bind(Some(value.clone()))?, by.cast);
                    later.push(format!(
                        "({same}(page.sort_{n}{beyond}{value} OR page.sort_{n} IS NULL))"
                    ));
                    same += &format!("page.sort_{n}={value} AND ");
                }
            }
        }
        let after = match &after {
            None => "true".into(),
            Some(Place(_, id)) => {
                later.push(format!(
                    "({same}page.id>{}::uuid)",
                    bind(Some(id.to_string()))?
                ));
                later.join(" OR ")
            }
        };
        let most = bind(Some((limit + 1).to_string()))?;
        let sql = format!(
            "WITH page AS MATERIALIZED (SELECT {a}.id{keys},count(*) OVER () AS total FROM {from} WHERE {wheres}),
                  part AS (SELECT * FROM page WHERE {after} ORDER BY {order}page.id LIMIT {most}::bigint)
             SELECT {columns},page.id,page.total{shown} FROM part page JOIN {table} {a} ON {a}.workspace_id=$1 AND {a}.id=page.id
             ORDER BY {order}page.id"
        );
        let mut rows = sqlx::query_with(&sql, args)
            .fetch_all(&mut **tx)
            .await
            .map_err(db)?;
        let total = total(&rows)?;
        let more = rows.len() as i64 > limit;
        rows.truncate(limit as usize);
        let next = rows.last().filter(|_| more).map(|last| {
            let keys = 0..self.order.len();
            let keys = keys.map(|n| last.get(format!("sort_{n}").as_str()));
            Place(keys.collect(), last.get("id"))
        });
        Ok(Page { rows, total, next })
    }

    /// The value of a field, null where it is empty. Lists can be empty as well.
    fn value(&mut self, field: Known<'_>) -> String {
        let a = self.alias;
        let builtin = match field {
            Known::Own(field) => return self.own(field),
            Known::Builtin(b) => b,
        };
        let name = builtin.name;
        match name {
            "owner" | "project" | "parent" | "creator" | "pipeline" | "stage" | "assignee" => {
                format!("{a}.{name}_id")
            }
            "last" | "contacted" | "created" | "closed" => format!("{a}.{name}_at"),
            "about.contacts" | "about.companies" | "about.deals" => {
                format!("{a}.{}", name.replace('.', "_"))
            }
            "labels" if self.kind == CrmKind::Task => {
                "ARRAY(SELECT l.label_id FROM issue_labels l WHERE l.workspace_id=i.workspace_id AND l.issue_id=i.id)".into()
            }
            "priority" => format!("nullif({a}.priority,'none')"),
            "probability" => self.probability(),
            "weighted" => {
                let percent = self.probability();
                format!(concat!(crate::deal_weighted!("{}::int"), "::float8"), percent)
            }
            "stage_days" => {
                let now = self.bind(self.setup.now);
                format!("greatest(floor(extract(epoch FROM {now}::timestamptz-{a}.stage_since)/86400),0)::float8")
            }
            "stale" => {
                let still = stages(&self.setup.pipelines).map(|s| {
                    s.stale_days.filter(|_| s.kind == StageKind::Open).map(f64::from)
                });
                let days = self.of_stage(still.collect());
                let now = self.bind(self.setup.now);
                format!("coalesce(greatest({a}.stage_since,{a}.last_at)<={now}::timestamptz-{days}*interval '24 hours',false)")
            }
            "next_task" => self.next_task(),
            "contacts" if self.kind == CrmKind::Company => {
                let sql = format!(
                    "SELECT whose,count(*)::float8 AS value FROM contacts k,unnest(k.companies) whose
                     WHERE k.workspace_id=$1 AND k.companies<>'{{}}' AND k.archived_at IS NULL AND {} GROUP BY whose",
                    visible("k")
                );
                format!("coalesce({},0)", self.join("contacts_of", sql))
            }
            "open" | "won" => {
                let sql = format!(
                    "SELECT whose,max(cents)::float8 AS value FROM (SELECT whose,sum(d.cents) AS cents FROM deals d,unnest(d.companies) whose
                       WHERE d.workspace_id=$1 AND d.companies<>'{{}}' AND d.state='{name}' AND d.archived_at IS NULL AND {} GROUP BY whose,d.currency) s GROUP BY whose",
                    visible("d")
                );
                self.join(if name == "open" { "open_of" } else { "won_of" }, sql)
            }
            _ => match builtin.holds {
                Holds::Number | Holds::Money => format!("{a}.{name}::float8"),
                Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link => {
                    format!("nullif({a}.{name},'')")
                }
                _ => format!("{a}.{name}"),
            },
        }
    }
    /// What the stage of a deal says, one number for each in the order of `stages`.
    fn of_stage(&mut self, each: Vec<Option<f64>>) -> String {
        let ids: Vec<Id> = stages(&self.setup.pipelines).map(|s| s.id).collect();
        let (ids, each) = (self.bind(ids), self.bind(each));
        format!("({each}::float8[])[array_position({ids}::uuid[],d.stage_id)]")
    }
    fn probability(&mut self) -> String {
        let each = stages(&self.setup.pipelines).map(|s| Some(s.probability.into()));
        let of_stage = self.of_stage(each.collect());
        format!("coalesce(d.probability::float8,{of_stage})")
    }
    /// `sql` names a record in `whose` and has something for it in `value`.
    fn join(&mut self, name: &'static str, sql: String) -> String {
        if !self.joins.iter().any(|(known, _)| *known == name) {
            self.joins.push((name, sql));
        }
        format!("{name}.value")
    }
    fn next_task(&mut self) -> String {
        let about = match self.kind {
            CrmKind::Contact => "about_contacts",
            CrmKind::Company => "about_companies",
            CrmKind::Deal | CrmKind::Task => "about_deals",
        };
        let sql = format!(
            "SELECT whose,min(i.due_on) AS value FROM issues i,unnest(i.{about}) whose WHERE i.workspace_id=$1 AND i.{about}<>'{{}}'
               AND i.status NOT IN ('done','canceled') AND {} AND {} GROUP BY whose",
            crate::issue_live!(),
            visible("i")
        );
        self.join("next_task_of", sql)
    }
    /// A value that does not fit the type is none, as in `rules`.
    fn own(&mut self, field: &Field) -> String {
        let key = self.bind(field.key.clone());
        let a = self.alias;
        let (raw, text) = (
            format!("{a}.fields->{key}::text"),
            format!("{a}.fields->>{key}::text"),
        );
        let is = |kind: &str, sql: &str| {
            format!("(CASE WHEN jsonb_typeof({raw})='{kind}' THEN {sql} END)")
        };
        let shaped = |shape: &str, cast: &str| {
            format!(
                "(CASE WHEN ({text}) ~ '^{shape}$' AND pg_input_is_valid({text},'{cast}') THEN ({text})::{cast} END)"
            )
        };
        const DAY: &str = "[0-9]{4}-[0-9]{2}-[0-9]{2}";
        match field.r#type {
            FieldType::Yesno => is("boolean", &format!("({text})::boolean")),
            FieldType::Number | FieldType::Money | FieldType::Percent => {
                is("number", &format!("({text})::float8"))
            }
            FieldType::Date => shaped(DAY, "date"),
            FieldType::Moment => shaped(
                &format!("{DAY}T([01][0-9]|2[0-3]):[0-5][0-9]:[0-5][0-9]Z"),
                "timestamptz",
            ),
            FieldType::Person => shaped("[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}", "uuid"),
            FieldType::Choices => is(
                "array",
                &format!("ARRAY(SELECT jsonb_array_elements_text({raw}))"),
            ),
            _ => is("string", &format!("nullif({text},'')")),
        }
    }

    fn words(&mut self, plan: &Plan<'_>) {
        if plan.words.is_empty() {
            return;
        }
        let texts: Vec<String> = plan
            .searched
            .iter()
            .map(|field| match field.holds() {
                Holds::Texts => format!("array_to_string({},E'\\n')", self.value(*field)),
                _ => self.value(*field),
            })
            .collect();
        let all: Vec<String> = plan
            .words
            .iter()
            .map(|w| format!("%{}%", literal(w)))
            .collect();
        let all = self.bind(all);
        // A function takes a hundred values at most, and a team can have more fields of its own.
        let said = texts.iter().map(|t| format!("({t})::text"));
        let said = said.collect::<Vec<_>>().join(",");
        let said = fold(&format!("array_to_string(ARRAY[{said}],E'\\n')"));
        self.and(format!("{said} LIKE ALL({all}::text[])"));
    }
    /// Never null where `or_empty` would be true.
    fn test(&mut self, test: &Test<'_>) -> String {
        let value = self.value(test.field);
        let list = matches!(
            test.field.holds(),
            Holds::Texts | Holds::Choices | Holds::Many(_)
        );
        let there = match list {
            true => format!("coalesce(cardinality({value}),0)>0"),
            false => format!("({value}) IS NOT NULL"),
        };
        let asked = match &test.asks {
            Asks::Empty => return format!("NOT ({there})"),
            Asks::Filled if test.or_empty => return "true".into(),
            Asks::Filled => return there,
            asks => self.asked(&value, test.field.holds(), list, asks),
        };
        match test.or_empty {
            true => format!("({asked} OR NOT ({there}))"),
            false => format!("({there} AND {asked})"),
        }
    }
    fn asked(&mut self, value: &str, holds: Holds, list: bool, asks: &Asks) -> String {
        let turned = |not: bool, sql: String| if not { format!("NOT {sql}") } else { sql };
        let mut texts = |not: bool, how: &str, any: Vec<String>| {
            let any = self.bind(any);
            turned(
                not,
                match list {
                    true => format!(
                        "EXISTS(SELECT FROM unnest({value}) e WHERE {} {how} ANY({any}::text[]))",
                        fold("e")
                    ),
                    false => format!("({} {how} ANY({any}::text[]))", fold(value)),
                },
            )
        };
        match asks {
            Asks::Same { not, any } => return texts(*not, "=", any.clone()),
            Asks::Contains { not, any } => {
                let any = any.iter().map(|t| format!("%{}%", literal(t)));
                return texts(*not, "LIKE", any.collect());
            }
            Asks::Starts(any) => {
                let any = any.iter().map(|t| format!("{}%", literal(t)));
                return texts(false, "LIKE", any.collect());
            }
            _ => {}
        }
        match asks {
            Asks::Number { not, any } => {
                let any = self.bind(any.clone());
                turned(*not, format!("({value}=ANY({any}::float8[]))"))
            }
            Asks::More(than) => format!("{value}>{}::float8", self.bind(*than)),
            Asks::Less(than) => format!("{value}<{}::float8", self.bind(*than)),
            Asks::Between(a, b) => {
                let (a, b) = (self.bind(*a), self.bind(*b));
                format!("{value} BETWEEN {a}::float8 AND {b}::float8")
            }
            Asks::Yesno(yes) => format!("{value}={}::boolean", self.bind(*yes)),
            Asks::Keys { not, any } => {
                let any = self.bind(any.clone());
                turned(*not, among(value, list, &any, "text"))
            }
            Asks::Ids { not, any } => {
                let any = self.bind(any.clone());
                turned(*not, among(value, list, &any, "uuid"))
            }
            Asks::Days { not, days } => {
                let within = self.within(value, holds == Holds::Moment, *days);
                turned(*not, format!("({within})"))
            }
            Asks::Empty
            | Asks::Filled
            | Asks::Same { .. }
            | Asks::Contains { .. }
            | Asks::Starts(_) => unreachable!("answered before"),
        }
    }
    fn within(&mut self, value: &str, moment: bool, days: Range) -> String {
        let mut bounds = vec![];
        for (sign, day) in [(">=", days.from), ("<", days.to)] {
            let Some(day) = day else { continue };
            let day = self.bind(day);
            bounds.push(match moment {
                false => format!("{value}{sign}{day}::date"),
                true => {
                    let zone = self.bind(self.setup.zone.clone());
                    format!("{value}{sign}({day}::date::timestamp AT TIME ZONE {zone}::text)")
                }
            });
        }
        bounds.join(" AND ")
    }
    fn sorted(&mut self, field: Known<'_>) -> (String, &'static str) {
        let value = self.value(field);
        let place = |list: &str, of: &str| {
            (
                format!("array_position({list}::{of}[],{value})::float8"),
                "float8",
            )
        };
        let name = |what: Points, id: String| {
            let table = match what {
                Points::Person => "actors",
                Points::Company => "companies",
                Points::Contact => "contacts",
                Points::Deal => "deals",
                Points::Project => "projects",
                Points::Pipeline => "crm_pipelines",
                Points::Label | Points::Stage => "labels",
            };
            format!(
                "(SELECT nullif({},'') FROM {table} t WHERE t.workspace_id=$1 AND t.id={id})",
                fold("t.name")
            )
        };
        let text = |sql: String| (format!("({sql}) COLLATE \"C\""), "text");
        match field.holds() {
            Holds::Number | Holds::Money | Holds::Percent => (value, "float8"),
            Holds::Date => (value, "date"),
            Holds::Moment => (value, "timestamptz"),
            Holds::Yesno => (value, "boolean"),
            Holds::Choice | Holds::Choices => {
                let keys: Vec<String> = field.options().into_iter().map(Into::into).collect();
                let keys = self.bind(keys);
                place(&keys, "text")
            }
            Holds::One(Points::Stage) => {
                let ids: Vec<Id> = stages(&self.setup.pipelines).map(|s| s.id).collect();
                let ids = self.bind(ids);
                place(&ids, "uuid")
            }
            Holds::One(what) => text(name(what, value)),
            Holds::Many(what) => {
                let first = name(what, format!("({value})[1]"));
                text(match (self.kind, what) {
                    // Contacts from before there were companies only have what somebody wrote.
                    (CrmKind::Contact, Points::Company) => {
                        format!("coalesce({first},nullif({},''))", fold("k.company"))
                    }
                    _ => first,
                })
            }
            _ => text(fold(&value)),
        }
    }
}
fn among(value: &str, list: bool, any: &str, of: &str) -> String {
    match list {
        true => format!("({value} && {any}::{of}[])"),
        false => format!("({value}=ANY({any}::{of}[]))"),
    }
}
