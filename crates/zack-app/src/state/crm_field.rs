//! What the field of a record says to a person, what typed text means in it, and what there is to
//! choose. The page of a record uses it, and any list that changes a field in place can.
use super::time::money;
use super::*;
use crate::model::{CrmKind, Label, RecordId};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, Utc, Weekday};
use zack_i18n::worded;
use zack_proto::crm_fields::{self, Holds, Known, Points};
use zack_proto::{phrase, when};

/// The name of a field in the language of the person.
pub fn name(field: &Known) -> String {
    match field {
        Known::Builtin(b) => word(b.word).into(),
        Known::Own(f) => f.name.clone(),
    }
}
/// The words of a key that is known only while the program runs.
fn word(key: &str) -> &'static str {
    match zack_i18n::KEYS.binary_search(&key) {
        Ok(_) => zack_i18n::I18N.text_in(
            zack_i18n::now(),
            zack_i18n::Key::named(zack_i18n::KEYS, key),
        ),
        Err(_) => "",
    }
}
/// What the option of a choice is called. One that somebody removed since keeps its key.
pub fn option(field: &Known, key: &str) -> String {
    match field {
        Known::Builtin(b) => word(&format!("{}_{key}", b.word)).into(),
        Known::Own(f) => {
            let all = f.options.iter().flatten();
            let named = all.clone().find(|o| &*o.key == key);
            named.map_or(key.into(), |o| o.name.to_string())
        }
    }
}
/// What is in a field of a record as the protocol has it.
pub fn value<'a>(data: &'a Value, field: &str) -> &'a Value {
    match field.strip_prefix("fields.") {
        Some(key) => &data["fields"][key],
        None => &data[field],
    }
}
/// The change that puts this into a field. `Null` clears it.
pub fn patch(field: &str, value: Value) -> Value {
    match field.strip_prefix("fields.") {
        Some(key) => json!({ "fields": { key: value } }),
        None => json!({ field: value }),
    }
}
/// Nothing is in there.
pub fn is_empty(v: &Value) -> bool {
    match v {
        Value::Null => true,
        Value::String(s) => s.is_empty(),
        Value::Array(all) => all.is_empty(),
        _ => false,
    }
}
/// "42,000 EUR", with cents only where there are some.
pub fn amount(cents: i64, currency: &str) -> String {
    let all = money(cents.abs(), currency);
    let minus = if cents < 0 { "-" } else { "" };
    let whole = cents % 100 == 0;
    let short = whole.then(|| all.replacen(&format!("{}00 ", point()), " ", 1));
    format!("{minus}{}", short.unwrap_or(all))
}
/// What stands before the decimals.
fn point() -> char {
    if zack_i18n::now() == 0 { '.' } else { ',' }
}
/// "1,250.5" or "1.250,5".
fn number(n: f64) -> String {
    let cents = (n * 100.0).round();
    if cents.abs() >= 9e15 {
        return n.to_string();
    }
    let text = amount(cents as i64, "");
    let text = text.trim_end();
    match text.contains(point()) {
        true => text.trim_end_matches('0').into(),
        false => text.into(),
    }
}
fn label_id(l: &Label) -> crate::model::Id {
    crate::model::wire_id(l.remote.as_ref().map_or(&l.id, |r| &r.id))
}
fn known<T: serde::de::DeserializeOwned>(v: &Value) -> Option<T> {
    T::deserialize(v).ok()
}

/// Why typed text is nothing for its field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unfit {
    Number,
    Day,
    Mail,
    Percent,
    Currency,
    /// A record without a name cannot be found again.
    Name,
    Long(usize),
}
impl Unfit {
    pub fn says(self) -> String {
        match self {
            Unfit::Number => t!("crm_app.no_number").into(),
            Unfit::Day => t!("crm_app.no_day").into(),
            Unfit::Mail => t!("crm_app.no_address").into(),
            Unfit::Percent => t!("crm_app.no_percent").into(),
            Unfit::Currency => t!("crm_app.no_currency").into(),
            Unfit::Name => t!("crm_app.no_name").into(),
            Unfit::Long(most) => t!("crm_app.too_long", most = most),
        }
    }
}

/// How many characters the server takes in a built-in field.
fn most(field: &str) -> usize {
    match field {
        "name" | "title" => 180,
        "role" | "industry" | "city" | "country" => 160,
        "zip" => 30,
        "phone" | "mobile" => 60,
        "email" => 254,
        "domain" => 253,
        "address" => 300,
        "website" | "linkedin" | "next_step" => 500,
        "next" | "reason" => 1000,
        _ => 4000,
    }
}
/// "42.000", "42,000.50", "42k" and "1 250". Three digits behind a single dot or comma are thousands.
pub fn read_number(text: &str) -> Option<f64> {
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let (text, times) = match text.strip_suffix(['k', 'K']) {
        Some(less) => (less, 1000.0),
        None => (&*text, 1.0),
    };
    let signs: Vec<(usize, char)> = text.char_indices().filter(|c| ".,".contains(c.1)).collect();
    let parts = |c| text.split(c).skip(1).all(|p| p.len() == 3);
    let point = match signs[..] {
        [] => None,
        [(at, c)] => (text.len() - at != 4 || times > 1.0 || text.starts_with('0')).then_some(c),
        // The last one is the point if it is another sign than the rest.
        [(_, first), .., (_, last)] if first != last => Some(last),
        [(_, c), ..] if parts(c) => None,
        _ => return None,
    };
    let plain: String = text
        .chars()
        .filter(|c| Some(*c) == point || !".,".contains(*c))
        .map(|c| if Some(c) == point { '.' } else { c })
        .collect();
    let sound = plain.starts_with(|c: char| c.is_ascii_digit() || "+-.".contains(c));
    let n: f64 = plain.parse().ok().filter(|_| sound)?;
    Some(n * times)
}
/// An amount in cents, and the currency if somebody wrote one.
fn read_money(text: &str) -> Option<(i64, Option<String>)> {
    let text = text.trim();
    let money = |c: char| c.is_alphabetic() || "€$£".contains(c);
    let tail = text.trim_end_matches(money);
    let (tail, back) = match text[tail.len()..].trim() {
        "k" | "K" => (text, ""),
        back => (tail, back),
    };
    let rest = tail.trim_start_matches(money);
    let front = tail[..tail.len() - rest.len()].trim();
    let named = match (front, back) {
        ("", "") => None,
        (one, "") | ("", one) => Some(match one {
            "€" => "EUR".into(),
            "$" => "USD".into(),
            "£" => "GBP".into(),
            one if one.len() == 3 => one.to_uppercase(),
            one if one.eq_ignore_ascii_case("euro") => "EUR".into(),
            _ => return None,
        }),
        _ => return None,
    };
    let cents = (read_number(rest)? * 100.0).round();
    (cents.abs() < 9e15).then_some((cents as i64, named))
}

/// The time of day in a line, as "14:30", and the line without it: "14:30", "9 Uhr", "2pm", "um 9".
pub fn read_time(text: &str) -> (String, Option<NaiveTime>) {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    let clock = |w: &str| {
        let (h, m) = w.split_once(':')?;
        NaiveTime::from_hms_opt(h.parse().ok()?, m.parse().ok()?, 0)
    };
    let half = |w: &str| {
        let low = w.to_lowercase();
        let (n, add) = match (low.strip_suffix("am"), low.strip_suffix("pm")) {
            (Some(n), _) => (n, 0),
            (_, Some(n)) => (n, 12),
            _ => return None,
        };
        let (h, m) = n.split_once(':').unwrap_or((n, "0"));
        let h: u32 = h.parse().ok().filter(|h| (1..=12).contains(h))?;
        NaiveTime::from_hms_opt(h % 12 + add, m.parse().ok()?, 0)
    };
    for n in 0..words.len() {
        let next = words.get(n + 1).map(|w| w.to_lowercase());
        let hour = next.as_deref() == Some("uhr");
        let whole = || NaiveTime::from_hms_opt(words[n].parse().ok()?, 0, 0);
        let time = clock(words[n])
            .or_else(|| half(words[n]))
            .or_else(|| whole().filter(|_| hour));
        let Some(time) = time else { continue };
        words.drain(n..=n + usize::from(hour));
        let led = |w: &&str| matches!(&*w.to_lowercase(), "um" | "at" | "ab");
        if n > 0 && words.get(n - 1).is_some_and(led) {
            words.remove(n - 1);
        }
        return (words.join(" "), Some(time));
    }
    (words.join(" "), None)
}
fn weekday(word: &str) -> Option<Weekday> {
    let word = word.to_lowercase();
    let german = [
        ("montag", Weekday::Mon),
        ("dienstag", Weekday::Tue),
        ("mittwoch", Weekday::Wed),
        ("donnerstag", Weekday::Thu),
        ("freitag", Weekday::Fri),
        ("samstag", Weekday::Sat),
        ("sonntag", Weekday::Sun),
    ];
    let named = german.into_iter().find(|d| d.0 == word).map(|d| d.1);
    named.or_else(|| word.parse().ok())
}
/// When something happened: "yesterday 14:00", "Friday" for the last one, "12.3." for the past one.
/// `ahead`: it may still be to come, as a meeting that is planned.
pub fn read_moment(text: &str, now: DateTime<Utc>, ahead: bool) -> Option<DateTime<Utc>> {
    let today = now.with_timezone(&Local).date_naive();
    let (words, time) = read_time(text);
    let back = |n: u64| today.checked_sub_days(Days::new(n));
    let day = match &*words.to_lowercase() {
        "" | "today" | "heute" | "now" | "jetzt" => Some(today),
        "yesterday" | "gestern" => back(1),
        "vorgestern" => back(2),
        one if !ahead && weekday(one).is_some() => {
            let of = weekday(one)?.num_days_from_monday();
            let ago = (7 + today.weekday().num_days_from_monday() - of) % 7;
            back(if ago == 0 { 7 } else { ago.into() })
        }
        _ => {
            let day = when::day(&words, today).or_else(|| contacts::day(&words, today))?;
            let year = words.contains(&day.year().to_string());
            match day > today && !ahead && !year {
                true => day.with_year(day.year() - 1),
                false => Some(day),
            }
        }
    }?;
    let at = match time {
        Some(time) => phrase::local(&Local, day, time),
        None if day == today => return Some(now),
        None => phrase::local(&Local, day, NaiveTime::from_hms_opt(12, 0, 0)?),
    };
    (ahead || at <= now).then_some(at)
}

impl State {
    /// Every field there is for records of this kind, the own ones of the team behind the others.
    pub fn record_fields(&self, of: CrmKind) -> Vec<crate::model::Field> {
        self.db.own_fields(of).map(|f| f.is.clone()).collect()
    }
    /// "Jan 9", with the year if it is another one.
    pub fn day_words(&self, day: NaiveDate) -> String {
        let shape = match day.year() == self.today().year() {
            true => "%b %-d",
            false => "%b %-d, %Y",
        };
        worded(&day.format(shape).to_string()).into_owned()
    }
    /// The same with the time of day.
    pub fn moment_said(&self, at: DateTime<Utc>) -> String {
        let at = at.with_timezone(&Local);
        format!(
            "{}, {}",
            self.day_words(at.date_naive()),
            at.format("%H:%M")
        )
    }
    /// What a field says in a line of text. Empty for nothing.
    pub fn field_said(&self, field: &Known, v: &Value, data: &Value) -> String {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        if is_empty(v) {
            return String::new();
        }
        match field.holds() {
            Holds::Text | Holds::Long | Holds::Mail | Holds::Phone | Holds::Link => text(v),
            Holds::Texts => {
                let all: Vec<String> = v.as_array().into_iter().flatten().map(text).collect();
                all.join(", ")
            }
            Holds::Number => v.as_f64().map_or(String::new(), number),
            Holds::Percent => v
                .as_f64()
                .map_or(String::new(), |n| format!("{} %", number(n))),
            Holds::Money => {
                let own = matches!(field, Known::Own(_));
                let currency = data["currency"].as_str().filter(|_| !own);
                let cents = v.as_f64().map(|n| n.round() as i64);
                cents.map_or(String::new(), |c| {
                    amount(c, currency.unwrap_or(self.db.currency()))
                })
            }
            Holds::Date => known(v).map_or(text(v), |d| self.day_words(d)),
            Holds::Moment => known(v).map_or(text(v), |at| self.moment_said(at)),
            Holds::Yesno => match v == true {
                true => t!("crm_app.yes").into(),
                false => t!("crm_app.no").into(),
            },
            Holds::Choice => option(field, &text(v)),
            Holds::Choices => {
                let all = v.as_array().into_iter().flatten();
                let all: Vec<String> = all.map(|k| option(field, &text(k))).collect();
                all.join(", ")
            }
            Holds::One(to) => self.pointed(to, v),
            Holds::Many(to) => {
                let all = v.as_array().into_iter().flatten();
                let all: Vec<String> = all.map(|id| self.pointed(to, id)).collect();
                all.join(", ")
            }
        }
    }
    /// The name of what an ID stands for. What this person cannot see says so.
    fn pointed(&self, to: Points, id: &Value) -> String {
        let of = |kind| {
            let r = RecordId::new(kind, id.as_str().unwrap_or_default());
            self.db.record_name(&r).map(String::from)
        };
        let named = match to {
            Points::Person => {
                let who = self.db.person_called(id);
                self.db.person(&who).map(|w| w.name.clone())
            }
            Points::Project => {
                let project = self.db.project_called(id);
                self.db.project(&project).map(|p| p.name.clone())
            }
            Points::Company => of(CrmKind::Company),
            Points::Contact => of(CrmKind::Contact),
            Points::Deal => of(CrmKind::Deal),
            Points::Label => {
                let mut all = self.db.labels.iter();
                let found = all.find(|l| json!(label_id(l)) == *id);
                found.map(|l| l.name.clone())
            }
            Points::Pipeline => {
                let id = known(id).and_then(|id| self.db.pipeline(&id));
                id.map(|p| p.is.name.clone())
            }
            Points::Stage => {
                let all = self.db.pipelines.iter().flat_map(|p| &p.is.stages);
                let mut all = all.filter(|s| json!(s.id) == *id);
                all.next().map(|s| s.name.to_string())
            }
        };
        named.unwrap_or_else(|| t!("crm_app.not_here").into())
    }
    /// The text somebody starts with when they change a field.
    pub fn field_typed(&self, field: &Known, v: &Value, data: &Value) -> String {
        if is_empty(v) {
            return String::new();
        }
        match field.holds() {
            Holds::Number | Holds::Percent => v.as_f64().map_or(String::new(), number),
            Holds::Date => match known::<NaiveDate>(v) {
                Some(day) if zack_i18n::now() != 0 => day.format("%-d.%-m.%Y").to_string(),
                _ => v.as_str().unwrap_or_default().into(),
            },
            Holds::Moment => match known::<DateTime<Utc>>(v) {
                Some(at) => {
                    let at = at.with_timezone(&Local);
                    let shape = match zack_i18n::now() {
                        0 => "%Y-%m-%d %H:%M",
                        _ => "%-d.%-m.%Y %H:%M",
                    };
                    at.format(shape).to_string()
                }
                None => String::new(),
            },
            _ => self.field_said(field, v, data),
        }
    }
    /// The change that typed text makes. Nothing clears the field.
    pub fn field_read(&self, field: &Known, typed: &str) -> Result<Value, Unfit> {
        let (name, text) = (field.name(), typed.trim());
        let long = |most: usize| match text.chars().count() > most {
            true => Err(Unfit::Long(most)),
            false => Ok(()),
        };
        if text.is_empty() {
            return match &*name {
                "name" | "title" => Err(Unfit::Name),
                "currency" => Err(Unfit::Currency),
                "emails" | "domains" => Ok(patch(&name, json!([]))),
                _ => Ok(patch(&name, Value::Null)),
            };
        }
        let day = |text: &str| {
            let of = when::day(text, self.today()).or_else(|| contacts::day(text, self.today()));
            of.ok_or(Unfit::Day)
        };
        let new = match field.holds() {
            Holds::Money => {
                let (cents, currency) = read_money(text).ok_or(Unfit::Number)?;
                let mut new = patch(&name, json!(cents));
                if let Some(currency) = currency.filter(|_| name == "cents") {
                    new["currency"] = json!(currency);
                }
                return Ok(new);
            }
            Holds::Number => {
                let n = read_number(text).ok_or(Unfit::Number)?;
                match n.fract() == 0.0 && (0.0..4e9).contains(&n) {
                    true => json!(n as u64),
                    false if name == "size" => return Err(Unfit::Number),
                    false => json!(n),
                }
            }
            Holds::Percent => {
                let n = read_number(text.trim_end_matches('%')).ok_or(Unfit::Percent)?;
                match name == "probability" {
                    true if (0.0..=100.0).contains(&n) => json!(n.round() as u8),
                    true => return Err(Unfit::Percent),
                    false => json!(n),
                }
            }
            Holds::Date => json!(day(text)?),
            Holds::Moment => {
                let (words, time) = read_time(text);
                let day = match &*words {
                    "" => self.today(),
                    words => day(words)?,
                };
                let time = time.unwrap_or_default();
                json!(phrase::local(&Local, day, time))
            }
            Holds::Mail if !contacts::is_email(text) => return Err(Unfit::Mail),
            Holds::Texts => {
                let all = text.split([',', ';', ' ', '\n']).map(str::trim);
                let all: Vec<&str> = all.filter(|t| !t.is_empty()).collect();
                if name == "emails" && !all.iter().all(|m| contacts::is_email(m)) {
                    return Err(Unfit::Mail);
                }
                json!(all)
            }
            _ if name == "currency" => {
                let whole = text.len() == 3 && text.chars().all(|c| c.is_ascii_alphabetic());
                match whole {
                    true => json!(text.to_uppercase()),
                    false => return Err(Unfit::Currency),
                }
            }
            _ => {
                long(most(&name))?;
                json!(text)
            }
        };
        Ok(patch(&name, new))
    }
    /// What there is to choose, each with the value that it puts there. `Null` clears the field. For a
    /// field that holds several, a value is one of them.
    pub fn field_choices(&self, field: &Known, v: &Value, private: bool) -> Vec<Choice> {
        let has = |value: &Value| match v {
            Value::Array(all) => all.contains(value),
            one => one == value,
        };
        let one = |glyph, text: String, value: Value| Choice {
            on: has(&value),
            glyph,
            text,
            value,
        };
        let clears = match &*field.name() {
            "scope" | "stage" | "pipeline" => false,
            _ => !is_empty(v) && !v.is_array(),
        };
        let mut all: Vec<Choice> = match field.holds() {
            Holds::Choice | Holds::Choices => {
                let keys = field.options().into_iter();
                keys.map(|key| {
                    let glyph = match (&*field.name(), key) {
                        ("priority", "urgent") => Glyph::Prio(4),
                        ("priority", "high") => Glyph::Prio(3),
                        ("priority", "medium") => Glyph::Prio(2),
                        ("priority", "low") => Glyph::Prio(1),
                        _ => Glyph::None,
                    };
                    one(glyph, option(field, key), json!(key))
                })
                .collect()
            }
            Holds::One(Points::Person) => {
                let who = self.db.who.iter();
                let who = who.filter(|w| !w.gone && w.human);
                // Nobody looks after something that is hidden from them.
                let who = who.filter(|w| !private || self.db.is_mine(&w.id));
                let id = |w: &Who| crate::model::wire_id(&self.db.lasting_person(&w.id));
                who.map(|w| one(Glyph::Badge(w.id.clone()), w.name.clone(), json!(id(w))))
                    .collect()
            }
            Holds::One(Points::Project) => {
                let id = |p: &Project| crate::model::wire_id(&self.db.lasting_project(&p.id));
                let all = self.db.projects.iter();
                all.map(|p| one(Glyph::Bead(p.bead), p.name.clone(), json!(id(p))))
                    .collect()
            }
            Holds::One(Points::Pipeline) => {
                let all = self.db.open_pipelines();
                all.map(|p| one(Glyph::None, p.is.name.clone(), json!(p.is.id)))
                    .collect()
            }
            Holds::Many(Points::Label) => {
                let icon = || Glyph::Icon(&icons::TAG);
                let all = self.db.labels.iter();
                all.map(|l| one(icon(), l.name.clone(), json!(label_id(l))))
                    .collect()
            }
            _ => vec![],
        };
        if clears {
            let nothing = one(
                Glyph::Icon(&icons::X),
                t!("crm_app.nothing").into(),
                Value::Null,
            );
            all.push(nothing);
        }
        all
    }
}
/// One thing to choose in a field.
#[derive(Clone, Debug)]
pub struct Choice {
    pub glyph: Glyph,
    pub text: String,
    pub on: bool,
    pub value: Value,
}

/// The field with this name, also one of the team.
pub fn find<'a>(of: CrmKind, name: &str, own: &'a [crate::model::Field]) -> Option<Known<'a>> {
    crm_fields::find(of, name, own)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_amount_reads_as_people_write_it() {
        for (text, n) in [
            ("42000", Some(42_000.0)),
            ("42.000", Some(42_000.0)),
            ("42,000", Some(42_000.0)),
            ("42.000,50", Some(42_000.5)),
            ("42,000.50", Some(42_000.5)),
            ("1.250.000", Some(1_250_000.0)),
            ("99,5", Some(99.5)),
            ("0.125", Some(0.125)),
            ("42k", Some(42_000.0)),
            ("1.5k", Some(1_500.0)),
            ("-3", Some(-3.0)),
            ("1.2.3", None),
            ("many", None),
            ("inf", None),
            ("", None),
        ] {
            assert_eq!(read_number(text), n, "{text}");
        }
        for (text, money) in [
            ("42.000 €", Some((4_200_000, Some("EUR")))),
            ("$1,250.50", Some((125_050, Some("USD")))),
            ("900 chf", Some((90_000, Some("CHF")))),
            ("42k", Some((4_200_000, None))),
            ("12", Some((1_200, None))),
            ("twelve", None),
            ("€ 12 USD", None),
        ] {
            let money = money.map(|(n, c)| (n, c.map(String::from)));
            assert_eq!(read_money(text), money, "{text}");
        }
        assert_eq!(amount(4_200_000, "EUR"), "42,000 EUR");
        assert_eq!(amount(125_050, "USD"), "1,250.50 USD");
        assert_eq!(
            (number(1250.5), number(3.0)),
            ("1,250.5".into(), "3".into())
        );
        assert_eq!(number(100.0), "100");
    }

    #[test]
    fn a_time_is_taken_out_of_a_line() {
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0);
        for (text, rest, time) in [
            ("Call Tom 14:30", "Call Tom", at(14, 30)),
            (
                "Anrufen am Freitag um 9 Uhr",
                "Anrufen am Freitag",
                at(9, 0),
            ),
            ("2pm", "", at(14, 0)),
            ("12am tomorrow", "tomorrow", at(0, 0)),
            ("Send 9 offers", "Send 9 offers", None),
            ("Ratio 25:70", "Ratio 25:70", None),
        ] {
            assert_eq!(read_time(text), (rest.into(), time), "{text}");
        }
    }

    #[test]
    fn what_happened_lies_behind_and_a_plan_may_lie_ahead() {
        // A Sunday.
        let day = |m, d| NaiveDate::from_ymd_opt(2026, m, d).unwrap();
        let noon = NaiveTime::from_hms_opt(12, 0, 0).unwrap();
        let now = phrase::local(
            &Local,
            day(12, 27),
            NaiveTime::from_hms_opt(15, 20, 0).unwrap(),
        );
        let read = |text: &str, ahead| {
            let at = read_moment(text, now, ahead)?.with_timezone(&Local);
            Some((at.date_naive(), at.time()))
        };
        let at = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
        assert_eq!(read_moment("", now, false), Some(now));
        assert_eq!(read("yesterday", false), Some((day(12, 26), noon)));
        assert_eq!(read("gestern 14:00", false), Some((day(12, 26), at(14, 0))));
        assert_eq!(read("9:30", false), Some((day(12, 27), at(9, 30))));
        assert_eq!(read("Friday", false), Some((day(12, 25), noon)));
        assert_eq!(read("3.12.", false), Some((day(12, 3), noon)));
        // It cannot have happened yet, unless it is a plan.
        assert_eq!(read("18:00", false), None);
        assert_eq!(read("18:00", true), Some((day(12, 27), at(18, 0))));
        let friday = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        assert_eq!(read("Freitag 10 Uhr", true), Some((friday, at(10, 0))));
        assert_eq!(read("one day", true), None);
    }
}
