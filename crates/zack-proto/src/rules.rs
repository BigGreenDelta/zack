//! What the rules of a list mean. [`Plan`] reads them once: every "this week", `me` and text becomes
//! a plain [`Test`] with its values, which `zack_core::crm::query` writes as SQL.
//!
//! - Every rule has to fit.
//! - What is empty fits only `empty`, also when a rule is negative, unless it has `or_empty`.
//! - Texts are compared as [`fold`] writes them: "Müller" is "MULLER".
//! - A field with several values fits if one of them does. A negative rule wants none of them.
//! - Days are those of whoever looks, weeks begin on Monday, both ends belong to a range.
//! - Empty comes last, whichever way a list is sorted, and equal ones stand by their id.
use crate::crm_fields::{self, Holds, Known, Points};
use crate::*;
use chrono::{Datelike, Days, Months, TimeDelta, TimeZone};
use unicode_normalization::UnicodeNormalization;

/// The clock of whoever looks. Every time zone of `chrono` is one, `chrono::Local` too.
pub trait Zone {
    fn day(&self, at: Time) -> Date;
    /// The moment at which a day begins.
    fn start(&self, day: Date) -> Time;
}
impl<Z: TimeZone> Zone for Z {
    fn day(&self, at: Time) -> Date {
        at.with_timezone(self).date_naive()
    }
    fn start(&self, day: Date) -> Time {
        // In a few places the clock jumps at midnight. Then the day begins when it goes on, and
        // where midnight comes twice, with the second one. Postgres sees it the same way.
        (0..4)
            .filter_map(|hour| day.and_hms_opt(hour, 0, 0))
            .find_map(|at| self.from_local_datetime(&at).latest())
            .map_or_else(
                || day.and_time(chrono::NaiveTime::MIN).and_utc(),
                |at| at.with_timezone(&chrono::Utc),
            )
    }
}

/// Whoever looks, when, and at what.
#[derive(Clone, Copy)]
pub struct Seen<'a> {
    pub me: Id,
    pub now: Time,
    pub zone: &'a dyn Zone,
    pub fields: &'a [Field],
}

/// The stage a deal is in. `None` while its pipeline has not arrived.
pub fn stage<'a>(deal: &Deal, pipelines: &'a [Pipeline]) -> Option<&'a DealStage> {
    let pipeline = pipelines.iter().find(|p| p.id == deal.pipeline)?;
    pipeline.stages.iter().find(|s| s.id == deal.stage)
}
/// Whole days since it came to its stage.
pub fn stage_days(deal: &Deal, now: Time) -> i64 {
    (now - deal.stage_since).num_days().max(0)
}
/// An open deal stands still when nothing happened with it for as many days as its stage allows:
/// neither a move nor anything on its timeline.
pub fn stale(deal: &Deal, pipelines: &[Pipeline], now: Time) -> bool {
    let since = deal
        .last
        .map_or(deal.stage_since, |l| l.max(deal.stage_since));
    stage(deal, pipelines).is_some_and(|s| {
        let most = s.stale_days.map(|days| chrono::Duration::days(days.into()));
        s.kind == StageKind::Open && most.is_some_and(|most| now - since >= most)
    })
}
/// The stages in the order of their pipelines.
pub fn stages(pipelines: &[Pipeline]) -> impl Iterator<Item = &DealStage> {
    let mut all: Vec<&Pipeline> = pipelines.iter().collect();
    all.sort_by(|a, b| {
        let first = a.archived.cmp(&b.archived);
        first
            .then(a.position.total_cmp(&b.position))
            .then(a.id.cmp(&b.id))
    });
    all.into_iter().flat_map(|p| &p.stages)
}

/// Letters that no accent makes, with what they are read as. `query` hands them to Postgres.
pub const LETTERS: (&str, &str) = ("łøđħŧıς", "lodhtiσ");
/// A text as it is compared and sorted: small letters without the marks on them. It does not matter
/// either whether an umlaut is one sign or two, as in the names of files on a Mac.
pub fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    let small = text.chars().flat_map(char::to_lowercase);
    let mut out = String::with_capacity(text.len());
    for c in small.nfd().filter(|c| !('\u{300}'..='\u{36f}').contains(c)) {
        match LETTERS.0.chars().position(|l| l == c) {
            _ if c == 'ß' => out.push_str("ss"),
            Some(n) => out.extend(LETTERS.1.chars().nth(n)),
            None => out.push(c),
        }
    }
    out
}

/// Why a rule or an order cannot be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Wrong {
    pub field: String,
    pub what: What,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum What {
    /// There is no such field, or nobody can filter or sort by it.
    Field,
    /// Nobody can ask that of this field.
    Is,
    Value,
}

/// One rule with everything in it worked out.
#[derive(Debug, Clone, PartialEq)]
pub struct Test<'a> {
    pub field: Known<'a>,
    /// What is empty fits.
    pub or_empty: bool,
    pub asks: Asks,
}
#[derive(Debug, Clone, PartialEq)]
pub enum Asks {
    Empty,
    Filled,
    /// The whole text is one of these. Texts are folded.
    Same {
        not: bool,
        any: Vec<String>,
    },
    Contains {
        not: bool,
        any: Vec<String>,
    },
    Starts(Vec<String>),
    Number {
        not: bool,
        any: Vec<f64>,
    },
    More(f64),
    Less(f64),
    Between(f64, f64),
    Days {
        not: bool,
        days: Range,
    },
    Yesno(bool),
    /// The keys of options.
    Keys {
        not: bool,
        any: Vec<String>,
    },
    Ids {
        not: bool,
        any: Vec<Id>,
    },
}
/// Days, with the first one that is over it. The moments are where those two begin.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range {
    pub from: Option<Date>,
    pub to: Option<Date>,
    from_at: Option<Time>,
    to_at: Option<Time>,
}

/// The rules of a list and the words of a search, ready for any number of records.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan<'a> {
    pub of: CrmKind,
    /// Every one has to fit.
    pub all: Vec<Test<'a>>,
    /// Each one, folded, stands in one of `searched`.
    pub words: Vec<String>,
    pub searched: Vec<Known<'a>>,
}
impl<'a> Plan<'a> {
    pub fn new(
        of: CrmKind,
        rules: &[Rule],
        search: Option<&str>,
        seen: &Seen<'a>,
    ) -> Result<Self, Wrong> {
        let all: Result<Vec<Test>, Wrong> = rules.iter().map(|r| test(of, r, seen)).collect();
        let words: Vec<String> = search
            .unwrap_or_default()
            .split_whitespace()
            .map(fold)
            .filter(|w| !w.is_empty())
            .collect();
        let searched = match words.is_empty() {
            true => vec![],
            false => {
                let mut all = crm_fields::all(of, seen.fields);
                all.retain(Known::searched);
                all
            }
        };
        Ok(Self {
            of,
            all: all?,
            words,
            searched,
        })
    }
}

fn listed(value: &RuleValue) -> &[RuleValue] {
    match value {
        RuleValue::Many(all) => all,
        one => std::slice::from_ref(one),
    }
}
fn test<'a>(of: CrmKind, rule: &Rule, seen: &Seen<'a>) -> Result<Test<'a>, Wrong> {
    let wrong = |what| Wrong {
        field: rule.field.to_string(),
        what,
    };
    let field = crm_fields::find(of, &rule.field, seen.fields).filter(Known::filters);
    let field = field.ok_or(wrong(What::Field))?;
    if !field.holds().asks().contains(&rule.is) {
        return Err(wrong(What::Is));
    }
    let asks = match rule.is {
        Is::Empty => Some(Asks::Empty),
        Is::Filled => Some(Asks::Filled),
        is => asks(field, is, rule.value.as_ref(), seen),
    };
    Ok(Test {
        field,
        or_empty: rule.or_empty == Some(true),
        asks: asks.ok_or(wrong(What::Value))?,
    })
}
/// A rule with this question says everything without a value.
pub fn takes_nothing(is: Is) -> bool {
    use crate::Is::*;
    matches!(
        is,
        Empty
            | Filled
            | Today
            | ThisWeek
            | LastWeek
            | NextWeek
            | ThisMonth
            | LastMonth
            | NextMonth
            | ThisQuarter
            | LastQuarter
            | NextQuarter
            | ThisYear
    )
}
/// `None` if the value is not one for this field.
fn asks(field: Known<'_>, is: Is, value: Option<&RuleValue>, seen: &Seen<'_>) -> Option<Asks> {
    let given = value.map(listed).unwrap_or_default();
    let many = matches!(
        is,
        Is::AnyOf | Is::NoneOf | Is::Contains | Is::NotContains | Is::Starts
    );
    let count = match is {
        is if takes_nothing(is) => 0,
        Is::Between => 2,
        _ => 1,
    };
    if given.len() != count && !(many && !given.is_empty()) {
        return None;
    }
    let not = matches!(is, Is::IsNot | Is::NoneOf | Is::NotContains);
    let number = |v: &RuleValue| match v {
        RuleValue::Number(n) if n.is_finite() => Some(*n),
        _ => None,
    };
    let word = |v: &RuleValue| match v {
        RuleValue::Text(t) => Some(t.to_string()).filter(|t| !t.is_empty()),
        _ => None,
    };
    match field.holds() {
        Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link | Holds::Texts => {
            let folded = |v| word(v).map(|t| fold(&t)).filter(|t| !t.is_empty());
            let any = given.iter().map(folded).collect::<Option<Vec<_>>>()?;
            Some(match is {
                Is::Contains | Is::NotContains => Asks::Contains { not, any },
                Is::Starts => Asks::Starts(any),
                _ => Asks::Same { not, any },
            })
        }
        Holds::Number | Holds::Money | Holds::Percent => {
            let any = given.iter().map(number).collect::<Option<Vec<_>>>()?;
            Some(match is {
                Is::More => Asks::More(any[0]),
                Is::Less => Asks::Less(any[0]),
                Is::Between => Asks::Between(any[0].min(any[1]), any[0].max(any[1])),
                _ => Asks::Number { not, any },
            })
        }
        Holds::Yesno => match given {
            [RuleValue::Yesno(b)] => Some(Asks::Yesno(*b != not)),
            _ => None,
        },
        Holds::Choice | Holds::Choices => {
            let any = given.iter().map(word).collect::<Option<Vec<_>>>()?;
            // An option of the team can be gone while a view still asks for it.
            let known = |k: &String| field.options().contains(&k.as_str());
            let fixed = matches!(field, Known::Builtin(_));
            (!fixed || any.iter().all(known)).then_some(Asks::Keys { not, any })
        }
        Holds::One(what) | Holds::Many(what) => {
            let one = |v| match word(v)?.as_str() {
                "me" if what == Points::Person => Some(seen.me),
                id => id.parse().ok(),
            };
            let any = given.iter().map(one).collect::<Option<Vec<_>>>()?;
            Some(Asks::Ids { not, any })
        }
        Holds::Date | Holds::Moment => {
            let days = days(is, given, seen)?;
            Some(Asks::Days { not, days })
        }
    }
}
fn days(is: Is, given: &[RuleValue], seen: &Seen<'_>) -> Option<Range> {
    let today = seen.zone.day(seen.now);
    let day = |n: usize| match given.get(n)? {
        RuleValue::Text(t) if **t == *"today" => Some(today),
        RuleValue::Text(t) => crm_fields::day(t),
        _ => None,
    };
    let count = || match given.first()? {
        RuleValue::Number(n) if n.fract() == 0.0 && (0.0..=36500.0).contains(n) => {
            Some(Days::new(*n as u64))
        }
        _ => None,
    };
    let next = |d: Date| d.checked_add_days(Days::new(1));
    // So many months from the first of this one, and `long` of them.
    let months = |first: u32, by: i32, long: u32| {
        let first = Date::from_ymd_opt(today.year(), first, 1)?;
        let first = match by {
            by if by < 0 => first.checked_sub_months(Months::new(by.unsigned_abs()))?,
            by => first.checked_add_months(Months::new(by.unsigned_abs()))?,
        };
        let end = first.checked_add_months(Months::new(long))?;
        Some((Some(first), Some(end)))
    };
    let week = |by: i64| {
        let monday = today - TimeDelta::days(today.weekday().num_days_from_monday().into());
        let monday = monday.checked_add_signed(TimeDelta::days(7 * by))?;
        Some((Some(monday), Some(monday.checked_add_days(Days::new(7))?)))
    };
    let quarter = today.month0() / 3 * 3 + 1;
    let number = matches!(given.first(), Some(RuleValue::Number(_)));
    let (from, to) = match is {
        Is::Is | Is::IsNot => (Some(day(0)?), Some(next(day(0)?)?)),
        // A number counts from today: more than so many days ago, or ahead.
        Is::Before if number => (None, Some(today.checked_sub_days(count()?)?)),
        Is::After if number => (Some(next(today.checked_add_days(count()?)?)?), None),
        Is::Before => (None, Some(day(0)?)),
        Is::After => (Some(next(day(0)?)?), None),
        Is::Between => {
            let (a, b) = (day(0)?, day(1)?);
            (Some(a.min(b)), Some(next(a.max(b))?))
        }
        // Today counts too: seven days ago is in the last seven days, in seven days in the next.
        Is::LastDays => (Some(today.checked_sub_days(count()?)?), Some(next(today)?)),
        Is::NextDays => (Some(today), Some(next(today.checked_add_days(count()?)?)?)),
        Is::Today => (Some(today), Some(next(today)?)),
        Is::ThisWeek => week(0)?,
        Is::LastWeek => week(-1)?,
        Is::NextWeek => week(1)?,
        Is::ThisMonth => months(today.month(), 0, 1)?,
        Is::LastMonth => months(today.month(), -1, 1)?,
        Is::NextMonth => months(today.month(), 1, 1)?,
        Is::ThisQuarter => months(quarter, 0, 3)?,
        Is::LastQuarter => months(quarter, -3, 3)?,
        Is::NextQuarter => months(quarter, 3, 3)?,
        Is::ThisYear => months(1, 0, 12)?,
        _ => return None,
    };
    let start = |d: Option<Date>| d.map(|d| seen.zone.start(d));
    Some(Range {
        from,
        to,
        from_at: start(from),
        to_at: start(to),
    })
}
/// How a list is sorted: by each field in turn, then by id.
#[derive(Debug, Clone, PartialEq)]
pub struct Order<'a> {
    pub by: Vec<(Known<'a>, bool)>,
}
impl<'a> Order<'a> {
    /// Choices and stages stand in their own order, people and companies by name. Without a field it is the usual order of the kind.
    pub fn new(of: CrmKind, sort: Option<&[Sort]>, fields: &'a [Field]) -> Result<Self, Wrong> {
        let one = |name: &str, down| {
            let field = crm_fields::find(of, name, fields).filter(Known::sorts);
            field.map(|f| (f, down)).ok_or_else(|| Wrong {
                field: name.into(),
                what: What::Field,
            })
        };
        let by = match sort.unwrap_or_default() {
            [] => vec![one(crm_fields::order(of), false)?],
            all => {
                let all = all.iter().map(|s| one(&s.field, s.down == Some(true)));
                all.collect::<Result<_, _>>()?
            }
        };
        Ok(Self { by })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;
    use serde_json::{Value as Json, json};

    const ME: &str = "00000000-0000-4000-8000-000000000001";
    /// A Tuesday, late in the evening in London and already Wednesday in Berlin.
    fn seen(zone: &dyn Zone) -> Seen<'_> {
        Seen {
            me: ME.parse().unwrap(),
            now: "2026-12-29T23:30:00Z".parse().unwrap(),
            zone,
            fields: &[],
        }
    }
    #[test]
    fn days_are_those_of_whoever_looks() {
        let berlin = FixedOffset::east_opt(3600).unwrap();
        let range = |zone: &dyn Zone, is: Is, value: Json| {
            let given: Option<RuleValue> = serde_json::from_value(value).unwrap();
            let given = given.as_ref().map(listed).unwrap_or_default();
            let days = days(is, given, &seen(zone)).unwrap();
            let text = |d: Option<Date>| d.map_or("-".into(), |d| d.to_string());
            (text(days.from), text(days.to))
        };
        for (is, value, from, to) in [
            (Is::Today, json!(null), "2026-12-30", "2026-12-31"),
            (Is::ThisWeek, json!(null), "2026-12-28", "2027-01-04"),
            (Is::ThisMonth, json!(null), "2026-12-01", "2027-01-01"),
            (Is::ThisQuarter, json!(null), "2026-10-01", "2027-01-01"),
            (Is::ThisYear, json!(null), "2026-01-01", "2027-01-01"),
            (Is::LastWeek, json!(null), "2026-12-21", "2026-12-28"),
            (Is::NextWeek, json!(null), "2027-01-04", "2027-01-11"),
            (Is::LastMonth, json!(null), "2026-11-01", "2026-12-01"),
            (Is::NextMonth, json!(null), "2027-01-01", "2027-02-01"),
            (Is::LastQuarter, json!(null), "2026-07-01", "2026-10-01"),
            (Is::NextQuarter, json!(null), "2027-01-01", "2027-04-01"),
            (Is::Before, json!(30), "-", "2026-11-30"),
            (Is::After, json!(30), "2027-01-30", "-"),
            (Is::LastDays, json!(7), "2026-12-23", "2026-12-31"),
            (Is::NextDays, json!(7), "2026-12-30", "2027-01-07"),
            (Is::Before, json!("today"), "-", "2026-12-30"),
            (Is::After, json!("today"), "2026-12-31", "-"),
            (
                Is::Between,
                json!(["2026-12-05", "2026-12-01"]),
                "2026-12-01",
                "2026-12-06",
            ),
            (Is::Is, json!("2028-02-29"), "2028-02-29", "2028-03-01"),
        ] {
            assert_eq!(
                range(&berlin, is, value),
                (from.into(), to.into()),
                "{is:?}"
            );
        }
        assert_eq!(range(&chrono::Utc, Is::Today, json!(null)).0, "2026-12-29");
    }

    #[test]
    fn texts_are_read_without_accents_and_capitals() {
        assert_eq!(fold("ẞtraße İstanbul ΟΔΟΣ"), "sstrasse istanbul οδοσ");
        assert_eq!(fold("Łódź, ẾÊ, ёй, Tromsø"), "lodz, ee, еи, tromso");
        let (from, to) = LETTERS;
        assert_eq!(from.chars().count(), to.chars().count());
    }

    #[test]
    fn what_cannot_be_read_is_named() {
        for (rule, what) in [
            (json!({"field":"nothing","is":"filled"}), What::Field),
            (json!({"field":"fields.gone","is":"filled"}), What::Field),
            (json!({"field":"due_time","is":"filled"}), What::Field),
            (json!({"field":"name","is":"more","value":1}), What::Is),
            (json!({"field":"cents","is":"more"}), What::Value),
            (
                json!({"field":"cents","is":"more","value":"1"}),
                What::Value,
            ),
            (
                json!({"field":"cents","is":"between","value":[1]}),
                What::Value,
            ),
            (
                json!({"field":"owner","is":"is","value":"Ada"}),
                What::Value,
            ),
            (
                json!({"field":"state","is":"is","value":"huge"}),
                What::Value,
            ),
            (
                json!({"field":"close_on","is":"is","value":"2026-2-1"}),
                What::Value,
            ),
            (
                json!({"field":"close_on","is":"last_days","value":-1}),
                What::Value,
            ),
            (
                json!({"field":"name","is":"contains","value":""}),
                What::Value,
            ),
        ] {
            let rules: Vec<Rule> = serde_json::from_value(json!([rule])).unwrap();
            let plan = Plan::new(CrmKind::Deal, &rules, None, &seen(&chrono::Utc));
            assert_eq!(plan.map_err(|w| w.what), Err(what), "{rule}");
        }
        assert!(Plan::new(CrmKind::Deal, &[], None, &seen(&chrono::Utc)).is_ok());
    }
}
