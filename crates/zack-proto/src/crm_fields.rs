//! What a contact, a company, a deal and a task consist of. One list for the columns of a table, the
//! filters, sorting, editing in place and several at once, the import and the needs of a stage.
//!
//! [`all`] and [`find`] put the own fields of a team beside the built-in ones, as `fields.key`. No
//! other place knows a field by its name. The value of one is read by [`crate::rules::Record`].
use crate::{CrmKind, Field, FieldType, FieldValue, Short};
use std::borrow::Cow;

/// What one record points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Points {
    Person,
    Company,
    Contact,
    Deal,
    Project,
    Label,
    Pipeline,
    Stage,
}
/// What is in a field. A choice is the key of its option, as on the wire.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holds {
    Text,
    Long,
    Mail,
    Phone,
    Link,
    /// Several texts, like the further addresses of a contact.
    Texts,
    Number,
    /// Whole cents.
    Money,
    Percent,
    Date,
    Moment,
    Yesno,
    Choice,
    Choices,
    One(Points),
    /// The first one is the main one, except for labels.
    Many(Points),
}
impl Holds {
    fn own(of: FieldType) -> Self {
        match of {
            FieldType::Text => Self::Text,
            FieldType::Long => Self::Long,
            FieldType::Number => Self::Number,
            FieldType::Money => Self::Money,
            FieldType::Percent => Self::Percent,
            FieldType::Date => Self::Date,
            FieldType::Moment => Self::Moment,
            FieldType::Yesno => Self::Yesno,
            FieldType::Choice => Self::Choice,
            FieldType::Choices => Self::Choices,
            FieldType::Mail => Self::Mail,
            FieldType::Phone => Self::Phone,
            FieldType::Link => Self::Link,
            FieldType::Person => Self::One(Points::Person),
        }
    }
    /// What a rule can ask of it, the usual question first.
    pub fn asks(self) -> &'static [crate::Is] {
        use crate::Is::*;
        match self {
            Self::Text | Self::Mail | Self::Phone | Self::Link => &[
                Contains,
                NotContains,
                Is,
                IsNot,
                AnyOf,
                NoneOf,
                Starts,
                Empty,
                Filled,
            ],
            Self::Long | Self::Texts => &[Contains, NotContains, Empty, Filled],
            Self::Number | Self::Money | Self::Percent => {
                &[Is, IsNot, AnyOf, NoneOf, More, Less, Between, Empty, Filled]
            }
            Self::Date | Self::Moment => &[
                Today,
                ThisWeek,
                LastWeek,
                NextWeek,
                ThisMonth,
                LastMonth,
                NextMonth,
                ThisQuarter,
                LastQuarter,
                NextQuarter,
                ThisYear,
                LastDays,
                NextDays,
                Before,
                After,
                Between,
                Is,
                IsNot,
                Empty,
                Filled,
            ],
            Self::Yesno => &[Is, IsNot, Empty, Filled],
            Self::Choice | Self::Choices | Self::One(_) | Self::Many(_) => {
                &[AnyOf, NoneOf, Is, IsNot, Empty, Filled]
            }
        }
    }
}

const COLUMN: u8 = 1;
const FILTER: u8 = 2;
const SORT: u8 = 4;
const EDIT: u8 = 8;
/// The same value for several records at once.
const BULK: u8 = 16;
/// Read, never written.
const SEEN: u8 = COLUMN | FILTER | SORT;
const ALL: u8 = SEEN | EDIT | BULK;
/// Its own value for each record.
const OWN: u8 = SEEN | EDIT;

#[derive(Debug, PartialEq, Eq)]
pub struct Builtin {
    /// Its name in the record on the wire.
    pub name: &'static str,
    /// Its key in the word files. Each option is `{word}_{option}`.
    pub word: &'static str,
    pub holds: Holds,
    /// The keys of a choice, in their order.
    pub options: &'static [&'static str],
    can: u8,
    /// Not in the record: the server and the app work it out from other records.
    pub computed: bool,
}
const fn f(name: &'static str, word: &'static str, holds: Holds, can: u8) -> Builtin {
    Builtin {
        name,
        word,
        holds,
        options: &[],
        can,
        computed: false,
    }
}
const fn choice(
    name: &'static str,
    word: &'static str,
    options: &'static [&'static str],
    can: u8,
) -> Builtin {
    Builtin {
        options,
        ..f(name, word, Holds::Choice, can)
    }
}
const fn computed(field: Builtin) -> Builtin {
    Builtin {
        computed: true,
        ..field
    }
}

const LIFECYCLE: Builtin = choice(
    "lifecycle",
    "crm_rules.lifecycle",
    &[
        "subscriber",
        "lead",
        "marketing_lead",
        "sales_lead",
        "opportunity",
        "customer",
        "evangelist",
        "other",
    ],
    ALL,
);
const LEAD: Builtin = choice(
    "lead",
    "crm_rules.lead",
    &[
        "new",
        "open",
        "in_progress",
        "open_deal",
        "unqualified",
        "attempted",
        "connected",
        "bad_timing",
    ],
    ALL,
);
/// `none` on the wire means that there is none, so it is no option. An issue is cleared with it.
const PRIORITY: Builtin = choice(
    "priority",
    "crm_rules.priority",
    &["urgent", "high", "medium", "low"],
    ALL,
);
const SCOPE: Builtin = choice(
    "scope",
    "crm_rules.scope",
    &["private", "workspace"],
    COLUMN | FILTER | EDIT | BULK,
);
const OWNER: Builtin = f("owner", "crm_rules.owner", Holds::One(Points::Person), ALL);
const CREATOR: Builtin = f(
    "creator",
    "crm_rules.creator",
    Holds::One(Points::Person),
    SEEN,
);
const PROJECT: Builtin = f(
    "project",
    "crm_rules.project",
    Holds::One(Points::Project),
    ALL,
);
const LABELS: Builtin = f(
    "labels",
    "crm_rules.labels",
    Holds::Many(Points::Label),
    COLUMN | FILTER | EDIT | BULK,
);
const PHONE: Builtin = f("phone", "crm_rules.phone", Holds::Phone, OWN);
const WEBSITE: Builtin = f("website", "crm_rules.website", Holds::Link, OWN);
const LINKEDIN: Builtin = f("linkedin", "crm_rules.linkedin", Holds::Link, OWN);
const ADDRESS: Builtin = f("address", "crm_rules.address", Holds::Text, OWN);
const ZIP: Builtin = f("zip", "crm_rules.zip", Holds::Text, OWN);
const CITY: Builtin = f("city", "crm_rules.city", Holds::Text, ALL);
const COUNTRY: Builtin = f("country", "crm_rules.country", Holds::Text, ALL);
const SOURCE: Builtin = f("source", "crm_rules.source", Holds::Text, SEEN);
const LAST: Builtin = f("last", "crm_rules.last", Holds::Moment, SEEN);
const CONTACTED: Builtin = f("contacted", "crm_rules.contacted", Holds::Moment, SEEN);
const CREATED: Builtin = f("created", "crm_rules.created", Holds::Moment, SEEN);
/// The day of the next open task about the record.
const NEXT_TASK: Builtin = computed(f("next_task", "crm_rules.next_task", Holds::Date, SEEN));

const CONTACT: &[Builtin] = &[
    f("name", "crm_rules.name", Holds::Text, OWN),
    f("role", "crm_rules.role", Holds::Text, ALL),
    f(
        "companies",
        "crm_rules.company",
        Holds::Many(Points::Company),
        ALL,
    ),
    // The name of the main one, for programs that know no companies, or what somebody wrote there.
    f(
        "company",
        "crm_rules.company_name",
        Holds::Text,
        FILTER | SORT,
    ),
    f("email", "crm_rules.email", Holds::Mail, OWN),
    f(
        "emails",
        "crm_rules.emails",
        Holds::Texts,
        COLUMN | FILTER | EDIT,
    ),
    PHONE,
    f("mobile", "crm_rules.mobile", Holds::Phone, OWN),
    OWNER,
    LIFECYCLE,
    LEAD,
    LAST,
    CONTACTED,
    NEXT_TASK,
    f("next_step", "crm_rules.next_step", Holds::Text, OWN),
    f("next_on", "crm_rules.next_on", Holds::Date, ALL),
    LABELS,
    PROJECT,
    WEBSITE,
    LINKEDIN,
    ADDRESS,
    ZIP,
    CITY,
    COUNTRY,
    f("no_mail", "crm_rules.no_mail", Holds::Yesno, ALL),
    SOURCE,
    CREATED,
    CREATOR,
    SCOPE,
];
const COMPANY: &[Builtin] = &[
    f("name", "crm_rules.name", Holds::Text, OWN),
    f("domain", "crm_rules.domain", Holds::Link, OWN),
    f(
        "domains",
        "crm_rules.domains",
        Holds::Texts,
        COLUMN | FILTER | EDIT,
    ),
    PHONE,
    OWNER,
    LIFECYCLE,
    LEAD,
    f("industry", "crm_rules.industry", Holds::Text, ALL),
    f("size", "crm_rules.size", Holds::Number, ALL),
    LAST,
    CONTACTED,
    NEXT_TASK,
    computed(f(
        "contacts",
        "crm_rules.contact_count",
        Holds::Number,
        SEEN,
    )),
    computed(f("open", "crm_rules.open_amount", Holds::Money, SEEN)),
    computed(f("won", "crm_rules.won_amount", Holds::Money, SEEN)),
    LABELS,
    f(
        "parent",
        "crm_rules.parent",
        Holds::One(Points::Company),
        ALL,
    ),
    WEBSITE,
    LINKEDIN,
    ADDRESS,
    ZIP,
    CITY,
    COUNTRY,
    f("about", "crm_rules.about", Holds::Long, FILTER | EDIT),
    SOURCE,
    CREATED,
    CREATOR,
    SCOPE,
];
const DEAL: &[Builtin] = &[
    f("name", "crm_rules.name", Holds::Text, OWN),
    f("stage", "crm_rules.stage", Holds::One(Points::Stage), ALL),
    f("cents", "crm_rules.amount", Holds::Money, ALL),
    f("currency", "crm_rules.currency", Holds::Text, ALL),
    f("close_on", "crm_rules.close_on", Holds::Date, ALL),
    OWNER,
    f(
        "companies",
        "crm_rules.company",
        Holds::Many(Points::Company),
        ALL,
    ),
    f(
        "contacts",
        "crm_rules.contacts",
        Holds::Many(Points::Contact),
        ALL,
    ),
    f(
        "pipeline",
        "crm_rules.pipeline",
        Holds::One(Points::Pipeline),
        COLUMN | FILTER | EDIT | BULK,
    ),
    computed(choice(
        "state",
        "crm_rules.state",
        &["open", "won", "lost"],
        COLUMN | FILTER,
    )),
    PRIORITY,
    choice("kind", "crm_rules.kind", &["new", "existing"], ALL),
    // Its own one, or else the one of its stage.
    f("probability", "crm_rules.probability", Holds::Percent, ALL),
    computed(f("weighted", "crm_rules.weighted", Holds::Money, SEEN)),
    f("stage_since", "crm_rules.stage_since", Holds::Moment, SEEN),
    computed(f("stage_days", "crm_rules.stage_days", Holds::Number, SEEN)),
    computed(f("stale", "crm_rules.stale", Holds::Yesno, COLUMN | FILTER)),
    f("closed", "crm_rules.closed", Holds::Moment, SEEN),
    LAST,
    CONTACTED,
    NEXT_TASK,
    f("next", "crm_rules.next_step", Holds::Text, OWN),
    f("about", "crm_rules.about", Holds::Long, FILTER | EDIT),
    f("reason", "crm_rules.reason", Holds::Text, ALL),
    LABELS,
    PROJECT,
    SOURCE,
    CREATED,
    CREATOR,
    SCOPE,
    // The order on the board, set by hand.
    f("position", "crm_rules.position", Holds::Number, SORT),
];
/// A task is an issue, so these are the names in `Issue`.
const TASK: &[Builtin] = &[
    f("title", "crm_rules.title", Holds::Text, OWN),
    choice(
        "status",
        "crm_rules.status",
        &[
            "triage",
            "backlog",
            "todo",
            "in_progress",
            "in_review",
            "done",
            "canceled",
        ],
        ALL,
    ),
    choice("task", "crm_rules.task", &["todo", "call", "email"], ALL),
    PRIORITY,
    f("due_on", "crm_rules.due_on", Holds::Date, ALL),
    f(
        "due_time",
        "crm_rules.due_time",
        Holds::Text,
        COLUMN | SORT | EDIT,
    ),
    f("planned_on", "crm_rules.planned_on", Holds::Date, ALL),
    f(
        "assignee",
        "crm_rules.owner",
        Holds::One(Points::Person),
        ALL,
    ),
    f(
        "about.contacts",
        "crm_rules.contacts",
        Holds::Many(Points::Contact),
        ALL,
    ),
    f(
        "about.companies",
        "crm_rules.company",
        Holds::Many(Points::Company),
        ALL,
    ),
    f(
        "about.deals",
        "crm_rules.deals",
        Holds::Many(Points::Deal),
        ALL,
    ),
    PROJECT,
    LABELS,
    f("number", "crm_rules.number", Holds::Number, SEEN),
    f("body", "crm_rules.about", Holds::Long, FILTER | EDIT),
    f("updated_at", "crm_rules.updated", Holds::Moment, SEEN),
    CREATOR,
    SCOPE,
];

/// A built-in field, or one of the team.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Known<'a> {
    Builtin(&'static Builtin),
    Own(&'a Field),
}
impl<'a> Known<'a> {
    /// As a rule, a view, `needs` and an import name it.
    pub fn name(&self) -> Cow<'static, str> {
        match self {
            Self::Builtin(b) => b.name.into(),
            Self::Own(f) => format!("fields.{}", f.key).into(),
        }
    }
    pub fn holds(&self) -> Holds {
        match self {
            Self::Builtin(b) => b.holds,
            Self::Own(f) => Holds::own(f.r#type),
        }
    }
    /// The keys of a choice, in their order.
    pub fn options(&self) -> Vec<&'a str> {
        match self {
            Self::Builtin(b) => b.options.to_vec(),
            Self::Own(f) => f.options.iter().flatten().map(|o| &*o.key).collect(),
        }
    }
    pub fn computed(&self) -> bool {
        matches!(self, Self::Builtin(b) if b.computed)
    }
    fn can(&self, what: u8) -> bool {
        match self {
            Self::Builtin(b) => b.can & what != 0,
            Self::Own(f) => match f.r#type {
                FieldType::Long | FieldType::Choices => what != SORT,
                _ => true,
            },
        }
    }
    /// Whether the words of a search look in here. Everything that came from an import has the same
    /// source, and nobody looks for EUR.
    pub fn searched(&self) -> bool {
        use Holds::*;
        let text = matches!(self.holds(), Text | Long | Mail | Phone | Link | Texts);
        text && !matches!(self, Self::Builtin(b) if matches!(b.name, "source" | "currency" | "due_time"))
    }
    pub fn column(&self) -> bool {
        self.can(COLUMN)
    }
    pub fn filters(&self) -> bool {
        self.can(FILTER)
    }
    pub fn sorts(&self) -> bool {
        self.can(SORT)
    }
    /// In place. What an import can fill and what a stage can need as well.
    pub fn edits(&self) -> bool {
        self.can(EDIT)
    }
    pub fn bulk(&self) -> bool {
        self.can(BULK)
    }
}

pub fn builtin(of: CrmKind) -> &'static [Builtin] {
    match of {
        CrmKind::Contact => CONTACT,
        CrmKind::Company => COMPANY,
        CrmKind::Deal => DEAL,
        CrmKind::Task => TASK,
    }
}
/// Every field to choose from, in the order in which people look for them. Own ones that are switched
/// off are left out.
pub fn all(of: CrmKind, fields: &[Field]) -> Vec<Known<'_>> {
    let mut own: Vec<&Field> = fields
        .iter()
        .filter(|f| f.of == of && !f.archived)
        .collect();
    own.sort_by(|a, b| a.position.total_cmp(&b.position).then(a.id.cmp(&b.id)));
    let builtin = builtin(of).iter().map(Known::Builtin);
    builtin.chain(own.into_iter().map(Known::Own)).collect()
}
/// The field with this name. An own one is found after it was switched off as well: its values are
/// still there, and so are the views that ask for them.
pub fn find<'a>(of: CrmKind, name: &str, fields: &'a [Field]) -> Option<Known<'a>> {
    match name.strip_prefix("fields.") {
        Some(key) => fields
            .iter()
            .find(|f| f.of == of && f.key == key)
            .map(Known::Own),
        None => builtin(of)
            .iter()
            .find(|b| b.name == name)
            .map(Known::Builtin),
    }
}
/// The columns of a view that names none.
pub fn columns(of: CrmKind) -> &'static [&'static str] {
    match of {
        CrmKind::Contact => &[
            "name",
            "companies",
            "email",
            "phone",
            "owner",
            "lead",
            "last",
        ],
        CrmKind::Company => &[
            "name", "domain", "owner", "city", "industry", "open", "last",
        ],
        CrmKind::Deal => &[
            "name",
            "stage",
            "cents",
            "close_on",
            "companies",
            "owner",
            "last",
        ],
        CrmKind::Task => &[
            "title",
            "task",
            "due_on",
            "about.contacts",
            "about.companies",
            "priority",
            "assignee",
        ],
    }
}
/// The order of a view that names none.
pub fn order(of: CrmKind) -> &'static str {
    match of {
        CrmKind::Contact | CrmKind::Company => "name",
        CrmKind::Deal => "close_on",
        CrmKind::Task => "due_on",
    }
}

/// A value that is not one of its field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Unfit;
/// The value as it is stored in `fields`, or `None` where an empty one clears it. `Err` if it does
/// not fit the type. Days, moments and ids get one way of writing, so that text compares as they do.
pub fn accept(field: &Field, value: &FieldValue) -> Result<Option<FieldValue>, Unfit> {
    use FieldValue::*;
    let text = |t: String| Short::new(&t).map(|t| Some(Text(t))).ok_or(Unfit);
    let option = |key: &str| field.options.iter().flatten().any(|o| &*o.key == key);
    match (Holds::own(field.r#type), value) {
        (_, Text(t)) if t.is_empty() => Ok(None),
        (Holds::Choices, Many(all)) => {
            let mut once: Vec<Short<180>> = vec![];
            for key in all {
                if !option(key) {
                    return Err(Unfit);
                }
                if !once.contains(key) {
                    once.push(key.clone());
                }
            }
            Ok((!once.is_empty()).then_some(Many(once)))
        }
        (Holds::Yesno, Yesno(_)) => Ok(Some(value.clone())),
        (Holds::Money, Number(n)) if n.fract() == 0.0 && n.abs() < 9e15 => Ok(Some(value.clone())),
        (Holds::Number | Holds::Percent, Number(n)) if n.is_finite() => Ok(Some(value.clone())),
        (Holds::Date, Text(t)) => day(t).map(|_| Some(value.clone())).ok_or(Unfit),
        (Holds::Moment, Text(t)) => {
            let at = chrono::DateTime::parse_from_rfc3339(t).map_err(|_| Unfit)?;
            // Whole seconds, and no leap one.
            let at = crate::Time::from_timestamp(at.timestamp(), 0).ok_or(Unfit)?;
            text(at.format("%Y-%m-%dT%H:%M:%SZ").to_string()).and_then(|v| {
                moment(v.as_ref().and_then(written).unwrap_or_default())
                    .map(|_| v)
                    .ok_or(Unfit)
            })
        }
        (Holds::Choice, Text(t)) if option(t) => Ok(Some(value.clone())),
        (Holds::One(_), Text(t)) => text(t.parse::<crate::Id>().map_err(|_| Unfit)?.to_string()),
        (Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link, Text(_)) => {
            Ok(Some(value.clone()))
        }
        _ => Err(Unfit),
    }
}
fn written(value: &FieldValue) -> Option<&str> {
    match value {
        FieldValue::Text(t) => Some(t),
        _ => None,
    }
}
fn shaped(text: &str, shape: &str) -> bool {
    text.len() == shape.len()
        && text.bytes().zip(shape.bytes()).all(|(t, s)| match s {
            b'0' => t.is_ascii_digit(),
            s => t == s,
        })
}
/// The day that is written like `2026-12-29`, and in no other way.
pub(crate) fn day(text: &str) -> Option<crate::Date> {
    let there = shaped(text, "0000-00-00") && !text.starts_with("0000");
    there.then(|| text.parse().ok()).flatten()
}
/// The moment of an own field, like `2026-12-29T14:00:00Z`.
pub(crate) fn moment(text: &str) -> Option<crate::Time> {
    let there = shaped(text, "0000-00-00T00:00:00Z") && !text.starts_with("0000");
    let at: crate::Time = there.then(|| text.parse().ok()).flatten()?;
    (!text.ends_with(":60Z")).then_some(at)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// What is in a record and in no field, each for a reason.
    const NOT: &[&str] = &[
        "contact.id contact.rev contact.archived contact.fields",
        // Of the first contacts, for older programs. The new screens have the lifecycle and tasks.
        "contact.stage contact.next",
        "company.id company.rev company.archived company.fields",
        "deal.id deal.rev deal.archived deal.fields",
        // Only an answer has it.
        "deal.kept",
        "task.id task.rev task.archived task.about task.position",
        // The work inside a project, which has lists of its own.
        "task.side task.parent task.milestone task.cycle task.stand task.expires_at task.blocked task.ready",
    ];

    fn schema(of: CrmKind) -> BTreeSet<String> {
        let schema = match of {
            CrmKind::Contact => schemars::schema_for!(crate::Contact),
            CrmKind::Company => schemars::schema_for!(crate::Company),
            CrmKind::Deal => schemars::schema_for!(crate::Deal),
            CrmKind::Task => schemars::schema_for!(crate::Issue),
        };
        let all = schema.get("properties").unwrap().as_object().unwrap();
        all.keys().cloned().collect()
    }
    fn wire<T: serde::Serialize>(all: &[T]) -> Vec<String> {
        let word = |v| {
            serde_json::to_value(v)
                .unwrap()
                .as_str()
                .unwrap()
                .to_owned()
        };
        all.iter().map(word).collect()
    }

    #[test]
    fn every_field_of_a_record_is_in_the_list_or_left_out_by_name() {
        for &of in CrmKind::ALL {
            let kind = wire(&[of]).remove(0);
            let mut known: BTreeSet<String> = builtin(of)
                .iter()
                .filter(|b| !b.computed && !b.name.contains('.'))
                .map(|b| b.name.to_owned())
                .collect();
            for name in NOT.iter().flat_map(|n| n.split(' ')) {
                if let Some(name) = name.strip_prefix(&format!("{kind}.")) {
                    assert!(known.insert(name.to_owned()), "{kind}.{name} is in both");
                }
            }
            assert_eq!(known, schema(of), "{kind}");
        }
    }

    #[test]
    fn options_are_the_words_of_the_wire() {
        let is = |of, name: &str, all: Vec<String>| {
            assert_eq!(find(of, name, &[]).unwrap().options(), all, "{name}")
        };
        is(CrmKind::Contact, "lifecycle", wire(crate::Lifecycle::ALL));
        is(CrmKind::Company, "lead", wire(crate::LeadStatus::ALL));
        is(CrmKind::Deal, "state", wire(crate::StageKind::ALL));
        is(CrmKind::Deal, "kind", wire(crate::DealKind::ALL));
        is(CrmKind::Task, "task", wire(crate::TaskKind::ALL));
        use crate::{Priority as P, Scope, Status as S};
        let urgent = [P::Urgent, P::High, P::Medium, P::Low];
        is(CrmKind::Task, "priority", wire(&urgent));
        is(
            CrmKind::Deal,
            "scope",
            wire(&[Scope::Private, Scope::Workspace]),
        );
        let all = [
            S::Triage,
            S::Backlog,
            S::Todo,
            S::InProgress,
            S::InReview,
            S::Done,
            S::Canceled,
        ];
        is(CrmKind::Task, "status", wire(&all));
    }

    #[test]
    fn names_are_there_once_and_defaults_exist() {
        for &of in CrmKind::ALL {
            let names: BTreeSet<_> = builtin(of).iter().map(|b| b.name).collect();
            assert_eq!(names.len(), builtin(of).len());
            for name in columns(of) {
                assert!(find(of, name, &[]).unwrap().column(), "{name}");
            }
            assert!(find(of, order(of), &[]).unwrap().sorts());
            for b in builtin(of) {
                assert!(!b.computed || b.can & (EDIT | BULK) == 0, "{}", b.name);
                assert!(b.can & BULK == 0 || b.can & EDIT != 0, "{}", b.name);
                assert_eq!(b.holds == Holds::Choice, !b.options.is_empty());
            }
        }
    }

    /// The words are in another crate that does not know this one.
    #[test]
    fn every_field_and_option_has_its_word() {
        let en = include_str!("../../zack-i18n/locales/all/en.json");
        let has = |key: &str| assert!(en.contains(&format!("\n  \"{key}\": ")), "{key}");
        for &of in CrmKind::ALL {
            for b in builtin(of) {
                has(b.word);
                b.options
                    .iter()
                    .for_each(|o| has(&format!("{}_{o}", b.word)));
            }
        }
    }

    fn own(r#type: FieldType) -> Field {
        let option = |key: &str| crate::FieldOption {
            key: Short::new(key).unwrap(),
            name: Short::new(key).unwrap(),
        };
        Field {
            id: crate::Id::nil(),
            rev: 1.into(),
            of: CrmKind::Deal,
            key: "x".into(),
            name: "X".into(),
            r#type,
            options: Some(vec![option("a"), option("b")]),
            group: None,
            required: None,
            position: 0.0,
            archived: false,
        }
    }

    #[test]
    fn a_value_is_stored_in_one_way_of_writing() {
        let text = |t: &str| FieldValue::Text(Short::new(t).unwrap());
        let many =
            |all: &[&str]| FieldValue::Many(all.iter().map(|t| Short::new(t).unwrap()).collect());
        use FieldType::*;
        for (of, given, kept) in [
            (Date, "2026-12-29", "2026-12-29"),
            (
                Moment,
                "2026-12-29T15:00:00.25+01:00",
                "2026-12-29T14:00:00Z",
            ),
            (Choice, "a", "a"),
            (Text, " Hi ", "Hi"),
            (
                Person,
                "00000000-0000-4000-8000-00000000000A",
                "00000000-0000-4000-8000-00000000000a",
            ),
        ] {
            assert_eq!(accept(&own(of), &text(given)), Ok(Some(text(kept))));
        }
        assert_eq!(accept(&own(Date), &text("")), Ok(None));
        assert_eq!(
            accept(&own(Choices), &many(&["b", "a", "b"])),
            Ok(Some(many(&["b", "a"])))
        );
        assert_eq!(accept(&own(Choices), &many(&[])), Ok(None));
        for (of, wrong) in [
            (Date, text("2026-02-30")),
            (Date, FieldValue::Number(3.0)),
            (Moment, text("2026-12-29")),
            (Choice, text("c")),
            (Choices, many(&["a", "c"])),
            (Person, text("Ada")),
            (Money, FieldValue::Number(1.5)),
            (Number, text("1")),
            (Yesno, text("true")),
            (Text, FieldValue::Yesno(true)),
        ] {
            assert_eq!(accept(&own(of), &wrong), Err(Unfit), "{of:?} {wrong:?}");
        }
    }
}
