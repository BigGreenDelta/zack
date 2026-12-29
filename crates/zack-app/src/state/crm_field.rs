//! What the field of a record says to a person, what typed text means in it, and what there is to
//! choose. Every screen of the customers says amounts, numbers, days and names with it.
use super::*;
use crate::model::{Db, Id, StageKind, wire_id};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, Utc, Weekday};
use zack_i18n::number as count;
use zack_proto::crm_fields::{self, Holds, Known, Points};
use zack_proto::{phrase, when};

/// The name of a field in the language of the person.
pub fn name<'a>(field: &Known<'a>) -> &'a str {
    match field {
        Known::Builtin(b) => word(b.word),
        Known::Own(f) => &f.name,
    }
}
/// The words of a key that is known only while the program runs.
pub fn word(key: &str) -> &'static str {
    match zack_i18n::KEYS.binary_search(&key) {
        Ok(_) => zack_i18n::I18N.text_in(
            zack_i18n::now(),
            zack_i18n::Key::named(zack_i18n::KEYS, key),
        ),
        Err(_) => "",
    }
}
/// "Contact", for one of them.
pub fn kind_name(kind: CrmKind) -> &'static str {
    match kind {
        CrmKind::Contact => t!("contacts.contact_2"),
        CrmKind::Company => t!("crm_rules.company"),
        CrmKind::Deal => t!("crm_app.deal"),
        CrmKind::Task => t!("crm_app.task"),
    }
}
pub fn kind_icon(kind: CrmKind) -> &'static rune::Icon {
    match kind {
        CrmKind::Contact => &icons::USER,
        CrmKind::Company => &icons::COMPANY,
        CrmKind::Deal => &icons::DEAL,
        CrmKind::Task => &icons::TASK,
    }
}
/// How far a deal is in a stage, by its place among the open ones, as a ring that fills up. Or how it
/// ended.
pub fn stage_glyph(db: &Db, stage: &DealStage) -> Glyph {
    match stage.kind {
        StageKind::Open => {
            let mut all = db.pipelines.iter().map(|p| &p.is.stages);
            let all = all.find(|all| all.iter().any(|x| x.id == stage.id));
            let open = all.into_iter().flatten().filter(|x| x.kind == StageKind::Open);
            let ids: Vec<_> = open.map(|x| x.id).collect();
            let at = ids.iter().position(|id| *id == stage.id).unwrap_or(0) + 1;
            Glyph::Far((at * 100 / (ids.len() + 1)) as u8)
        }
        StageKind::Won => Glyph::Stage(Stage::Won),
        StageKind::Lost => Glyph::Stage(Stage::Lost),
    }
}

/// What the option of a choice is called. One that somebody removed since keeps its key.
pub fn option(field: &Known, key: &str) -> String {
    match field {
        Known::Builtin(b) => word(&format!("{}_{key}", b.word)).into(),
        Known::Own(f) => {
            let mut all = f.options.iter().flatten();
            let named = all.find(|o| &*o.key == key);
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

// ── Amounts and numbers ────────────────────────────────────────────────────

/// What stands before the decimals.
fn point() -> char {
    if zack_i18n::now() == 0 { '.' } else { ',' }
}
/// "1,250.5" or "1.250,5", with two decimals at most.
pub fn number(n: f64) -> String {
    let all = (n * 100.0).round();
    if all.abs() >= 9e15 {
        return n.to_string();
    }
    let (all, minus) = (all.abs() as i64, if all < 0.0 { "-" } else { "" });
    let rest = match all % 100 {
        0 => String::new(),
        rest if rest % 10 == 0 => format!("{}{}", point(), rest / 10),
        rest => format!("{}{rest:02}", point()),
    };
    format!("{minus}{}{rest}", count(all / 100))
}
/// "€4,200" or "€4,200.50", in German "4.200 €".
pub fn cash(cents: i64, currency: &str) -> String {
    let rest = match cents.unsigned_abs() % 100 {
        0 => String::new(),
        rest => format!("{}{rest:02}", point()),
    };
    let minus = if cents < 0 { "-" } else { "" };
    let whole = count(cents.unsigned_abs() / 100);
    with_sign(&format!("{minus}{whole}{rest}"), currency)
}
/// The same where there is little room: "€42k", "42k €".
pub fn brief_cash(cents: i64, currency: &str) -> String {
    with_sign(&brief(cents), currency)
}
/// "42k", "1.5M", in German "42k", "1,5 Mio.".
pub fn brief(cents: i64) -> String {
    let units = (cents / 100) as f64;
    let (n, unit) = match units.abs() {
        n if n >= 999_500.0 => (units / 1e6, t!("crm_table.million")),
        n if n >= 1000.0 => (units / 1e3, "k"),
        _ => return number(units),
    };
    // One digit behind the point, as long as it says something.
    let n = match n.abs() < 9.95 {
        true => (n * 10.0).round() / 10.0,
        false => n.round(),
    };
    number(n) + unit
}
/// "€" for "EUR". One without a sign stands as it is.
pub fn sign(currency: &str) -> &str {
    match currency {
        "EUR" => "€",
        "USD" => "$",
        "GBP" => "£",
        other => other,
    }
}
fn with_sign(number: &str, currency: &str) -> String {
    let sign = sign(currency);
    match zack_i18n::now() {
        0 if sign.chars().count() == 1 => match number.strip_prefix('-') {
            Some(number) => format!("-{sign}{number}"),
            None => format!("{sign}{number}"),
        },
        0 => format!("{sign} {number}"),
        _ => format!("{number} {sign}"),
    }
}
/// "42.000", "42,000.50", "42k", "1,5 Mio." and "1 250", whatever the language. Three digits behind
/// a single dot or comma are thousands.
pub fn read_number(text: &str) -> Option<f64> {
    const UNITS: [(&str, f64); 5] = [
        ("TSD.", 1e3),
        ("TSD", 1e3),
        ("K", 1e3),
        ("MIO.", 1e6),
        ("MIO", 1e6),
    ];
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    let text = text.to_uppercase();
    let unit = UNITS.iter().find(|(unit, _)| text.ends_with(unit));
    let (text, times) = match unit {
        Some((unit, by)) => (&text[..text.len() - unit.len()], *by),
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
/// "4200", "4.2k", "€ 12 000" and "300 chf" in cents, and the currency if somebody wrote one.
pub fn read_cash(text: &str) -> Option<(i64, Option<String>)> {
    const SIGNS: [(&str, &str); 4] = [("€", "EUR"), ("EURO", "EUR"), ("$", "USD"), ("£", "GBP")];
    let mut rest = text.trim().to_uppercase();
    let mut said = vec![];
    for (sign, code) in SIGNS
        .into_iter()
        .filter(|x| text.to_uppercase().contains(x.0))
    {
        rest = rest.replacen(sign, " ", 1);
        said.push(code.to_owned());
    }
    let is_code = |w: &str| w.len() == 3 && w != "TSD" && w != "MIO" && zack_proto::is_currency(w);
    let code = rest.split_whitespace().find(|w| is_code(w));
    if let Some(code) = code.map(str::to_owned) {
        rest = rest.replacen(&code, "", 1);
        said.push(code);
    }
    // "4.2M" is an amount. As a number it could be metres.
    if rest.trim_end().ends_with('M') {
        rest = rest.trim_end().to_owned() + "IO";
    }
    let cents = (read_number(&rest)? * 100.0).round();
    // Two currencies in one amount are none.
    (cents.abs() < 9e15 && said.len() < 2).then(|| (cents as i64, said.pop()))
}
/// A whole number goes as one, or an amount in cents does not fit.
pub fn exact(n: f64) -> Value {
    match n.fract() == 0.0 && n.abs() < 9e15 {
        true => json!(n as i64),
        false => json!(n),
    }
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
    /// Nothing of what was offered was picked.
    Pick,
    /// The stage of a deal asks for it.
    Needed,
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
            Unfit::Pick => t!("crm_table.pick_one").into(),
            Unfit::Needed => t!("crm_table.is_needed").into(),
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
/// The time of day in a line, and the line without it: "14:30", "14 Uhr", "14.30 Uhr", "2pm", "9:15 am".
pub fn read_time(text: &str) -> (String, Option<NaiveTime>) {
    // Which day it is says nothing about whether a word is one.
    let is_day = |w: &str| when::day(w, NaiveDate::default()).is_some();
    let words: Vec<&str> = text.split_whitespace().collect();
    let clock = |w: &str| -> Option<(u32, u32)> {
        let (h, m) = w.split_once([':', '.']).unwrap_or((w, "00"));
        let digits =
            |x: &str| x.len() <= 2 && !x.is_empty() && x.bytes().all(|b| b.is_ascii_digit());
        let (h, m) = (digits(h) && digits(m) && m.len() == 2).then_some((h, m))?;
        Some((h.parse().ok()?, m.parse().ok()?))
    };
    for (n, word) in words.iter().enumerate() {
        let bare = word.trim_end_matches([',', ';', '!']).to_lowercase();
        let half = ["am", "pm"].into_iter().find(|h| bare.ends_with(h));
        let number = half.map_or(&*bare, |h| bare.trim_end_matches(h));
        let Some((mut h, m)) = clock(number) else {
            continue;
        };
        let after = words
            .get(n + 1)
            .map(|w| w.trim_end_matches([',', ';', '!']).to_lowercase());
        // "Um 10 am Freitag" is no morning.
        let day_next = words.get(n + 2).is_some_and(|w| is_day(w));
        let unit = after.as_deref().filter(|a| match *a {
            "uhr" | "pm" => true,
            "am" => !day_next,
            _ => false,
        });
        let half = half.or(unit.filter(|_| half.is_none()).filter(|u| *u != "uhr"));
        // Without a unit only "14:30" is a time, and "um 10" where a day or nothing follows.
        let before = n.checked_sub(1).map(|n| words[n].to_lowercase());
        let to = matches!(before.as_deref(), Some("at" | "um" | "gegen" | "ab"));
        let ends = match after.as_deref() {
            Some("am" | "on") => day_next,
            Some(next) => is_day(next),
            None => true,
        };
        if half.is_none() && unit.is_none() && !number.contains(':') && !(to && ends) {
            continue;
        }
        match half {
            Some(_) if !(1..=12).contains(&h) => continue,
            Some("pm") if h < 12 => h += 12,
            Some("am") if h == 12 => h = 0,
            _ => {}
        }
        let Some(time) = NaiveTime::from_hms_opt(h, m, 0) else {
            continue;
        };
        let mut left = words[..n].to_vec();
        if let Some("at" | "um" | "gegen" | "ab" | "@") =
            left.last().map(|w| w.to_lowercase()).as_deref()
        {
            left.pop();
        }
        left.extend(&words[n + 1 + usize::from(unit.is_some())..]);
        return (left.join(" "), Some(time));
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
/// "tomorrow", "Friday", "3.12." or "Dec 3": the day that a text means.
pub fn read_day(text: &str, today: NaiveDate) -> Option<NaiveDate> {
    when::day(text, today).or_else(|| contacts::day(text, today))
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
            let day = read_day(&words, today)?;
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
    /// "Jan 9", with the year if that is far away.
    pub fn day_words(&self, day: NaiveDate) -> String {
        self.say_day(day)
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
        let own = matches!(field, Known::Own(_));
        let currency = data["currency"].as_str().filter(|_| !own);
        self.said_with(field, v, currency.unwrap_or(self.db.currency()))
    }
    /// The same with the currency of its amount.
    pub fn said_with(&self, field: &Known, v: &Value, currency: &str) -> String {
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
                let cents = v.as_f64().map(|n| n.round() as i64);
                cents.map_or(String::new(), |c| cash(c, currency))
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
        let named = known(id).and_then(|id| points_at(&self.db, to, id));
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
        let day = |text: &str| read_day(text, self.today()).ok_or(Unfit::Day);
        let new = match field.holds() {
            Holds::Money => {
                let (cents, currency) = read_cash(text).ok_or(Unfit::Number)?;
                let mut new = patch(&name, json!(cents));
                if let Some(currency) = currency.filter(|_| name == "cents") {
                    new["currency"] = json!(currency);
                }
                return Ok(new);
            }
            Holds::Number => {
                let n = read_number(text).ok_or(Unfit::Number)?;
                match name == "size" && (n.fract() != 0.0 || !(0.0..4e9).contains(&n)) {
                    true => return Err(Unfit::Number),
                    false => exact(n),
                }
            }
            Holds::Percent => {
                let n = read_number(text.trim_end_matches('%')).ok_or(Unfit::Percent)?;
                match name == "probability" {
                    true if (0.0..=100.0).contains(&n) => json!(n.round() as u8),
                    true => return Err(Unfit::Percent),
                    false => exact(n),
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
                let code = text.to_uppercase();
                match zack_proto::is_currency(&code) {
                    true => json!(code),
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
            new: false,
        };
        let clears = match &*field.name() {
            "scope" | "stage" | "pipeline" => false,
            _ if field.holds() == Holds::Yesno => false,
            _ => !is_empty(v) && !v.is_array(),
        };
        let mut all: Vec<Choice> = match field.holds() {
            Holds::Yesno => vec![
                one(Glyph::None, t!("crm_app.yes").into(), json!(true)),
                one(Glyph::None, t!("crm_app.no").into(), json!(false)),
            ],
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
            Holds::One(Points::Person) | Holds::Many(Points::Person) => {
                let who = self.db.who.iter();
                let who = who.filter(|w| !w.gone && w.human);
                // Nobody looks after something that is hidden from them.
                let who = who.filter(|w| !private || self.db.is_mine(&w.id));
                let id = |w: &Who| wire_id(&self.db.lasting_person(&w.id));
                who.map(|w| one(Glyph::Badge(w.id.clone()), w.name.clone(), json!(id(w))))
                    .collect()
            }
            Holds::One(Points::Project) | Holds::Many(Points::Project) => {
                let id = |p: &Project| wire_id(&self.db.lasting_project(&p.id));
                let all = self.db.projects.iter();
                all.map(|p| one(Glyph::Bead(p.bead), p.name.clone(), json!(id(p))))
                    .collect()
            }
            Holds::One(Points::Pipeline) => {
                let all = self.db.open_pipelines();
                all.map(|p| one(Glyph::None, p.is.name.clone(), json!(p.is.id)))
                    .collect()
            }
            Holds::One(Points::Stage) => {
                let lines: Vec<_> = self.db.open_pipelines().collect();
                let named = |p: &Pipeline, stage: &str| match lines.len() {
                    1 => stage.to_owned(),
                    _ => format!("{}: {stage}", p.name),
                };
                let all = lines
                    .iter()
                    .flat_map(|p| p.is.stages.iter().map(move |x| (p, x)));
                all.map(|(p, x)| {
                    one(
                        stage_glyph(&self.db, x),
                        named(&p.is, &x.name),
                        json!(x.id),
                    )
                })
                .collect()
            }
            Holds::One(Points::Label) | Holds::Many(Points::Label) => {
                let icon = || Glyph::Icon(&icons::TAG);
                let all = self.db.labels.iter();
                all.map(|l| one(icon(), l.name.clone(), json!(wire_id(&l.id))))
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
    /// Null takes away what is there.
    pub value: Value,
    /// Does not exist yet and is made when it is picked.
    pub new: bool,
}
/// The name of what a field points at.
pub fn points_at(db: &Db, what: Points, id: Id) -> Option<String> {
    let text = id.to_string();
    Some(match what {
        Points::Person => {
            let who = db.person_of(Some(id));
            db.person(&who)?.name.clone()
        }
        Points::Company => db.company(&text)?.name.clone(),
        Points::Contact => db.contact(&text)?.name.clone(),
        Points::Deal => db.deal(&text)?.name.clone(),
        Points::Project => {
            let name = db.project_called(&json!(text));
            db.project(&name)?.name.clone()
        }
        Points::Label => {
            let mut all = db.labels.iter();
            all.find(|l| wire_id(&l.id) == id)?.name.clone()
        }
        Points::Pipeline => db.pipeline(&id)?.name.clone(),
        Points::Stage => {
            let mut all = db.pipelines.iter().flat_map(|p| &p.is.stages);
            all.find(|s| s.id == id)?.name.to_string()
        }
    })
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
        for (text, cents, code) in [
            ("42.000 €", 4_200_000, Some("EUR")),
            ("$1,250.50", 125_050, Some("USD")),
            ("900 chf", 90_000, Some("CHF")),
            ("12 Euro", 1_200, Some("EUR")),
            ("42k", 4_200_000, None),
            ("4200", 420_000, None),
            ("1.234.567", 123_456_700, None),
            ("12 000 €", 1_200_000, Some("EUR")),
            ("1,5 Mio.", 150_000_000, None),
            ("€1.2M", 120_000_000, Some("EUR")),
            ("-20", -2000, None),
        ] {
            let read = Some((cents, code.map(String::from)));
            assert_eq!(read_cash(text), read, "{text}");
        }
        for text in [
            "",
            "twelve",
            "€ 12 USD",
            "3 Terminals",
            "1.2.3x",
            "€",
            "12-13",
        ] {
            assert_eq!(read_cash(text), None, "{text}");
        }
    }

    #[test]
    fn an_amount_has_its_sign_and_cents_only_if_there_are_some() {
        assert_eq!(cash(4_200_000, "EUR"), "€42,000");
        assert_eq!(cash(125_050, "USD"), "$1,250.50");
        assert_eq!(cash(-1_234_500, "CHF"), "CHF -12,345");
        let numbers = [1250.5, 3.0, 100.0, -0.25, 4012.0].map(number);
        assert_eq!(numbers, ["1,250.5", "3", "100", "-0.25", "4,012"]);
        let brief = |units: i64| brief_cash(units * 100, "EUR");
        assert_eq!(
            [0, 950, 4200, 42_000, 999_400, 1_250_000].map(brief),
            ["€0", "€950", "€4.2k", "€42k", "€999k", "€1.3M"]
        );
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
