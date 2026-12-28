//! Every word a person reads, in English and German, from `locales/all/<id>.json`.
//!
//! [`t!`] and [`tn!`] read the language of [`now`]. In the desktop app that is the one [`follow`]
//! set. A server answers many people at once: it says with [`ASKED`] who is being answered.
//! What agents read never comes from here.
use chrono::{Datelike, NaiveDate};
use rune_i18n::{DateSkeleton, LocaleFormats, TimeZone};
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

pub use rune_i18n::{self, Key, PluralKey};

include!(concat!(env!("OUT_DIR"), "/i18n.rs"));

pub static I18N: rune_i18n::I18n = rune_i18n::I18n::new(&CATALOG);
/// The language of the request at hand, on a server.
pub static ASKED: OnceLock<fn() -> Option<usize>> = OnceLock::new();
static FORMATS: LazyLock<Vec<LocaleFormats>> = LazyLock::new(|| {
    let all = I18N.locales().iter();
    all.map(|l| LocaleFormats::new(l.tag())).collect()
});

/// The index of the language to speak right now. English is 0.
pub fn now() -> usize {
    let asked = ASKED.get().and_then(|asked| asked());
    asked.unwrap_or_else(|| I18N.locale())
}
/// The language as a page or a system names it.
pub fn tag() -> &'static str {
    I18N.locales()[now()].tag()
}

/// The words for an English text that is in the catalog, and any other text as it is. For texts that
/// sit in a `const` or come from `zack-proto`: they stay English there and are worded where they are
/// drawn. Where one English word has two German ones, use its key.
pub fn worded(en: &str) -> &str {
    static ENGLISH: LazyLock<HashMap<&str, Key>> = LazyLock::new(|| {
        let keys = KEYS.iter().map(|k| Key::named(KEYS, k));
        let mut all = HashMap::new();
        keys.for_each(|k| _ = all.entry(I18N.text_in(0, k)).or_insert(k));
        all
    });
    match now() {
        0 => en,
        other => ENGLISH.get(en).map_or(en, |k| I18N.text_in(other, *k)),
    }
}

fn dated(d: NaiveDate, shape: DateSkeleton) -> String {
    let days = d.num_days_from_ce() - NaiveDate::default().num_days_from_ce();
    FORMATS[now()].date(i64::from(days) * 86_400_000, shape, TimeZone::Utc)
}
/// "Dec 27", "27. Dez."
pub fn day(d: NaiveDate) -> String {
    dated(d, DateSkeleton::MMMd)
}
/// "Dec 27, 2026", "27. Dez. 2026"
pub fn date(d: NaiveDate) -> String {
    dated(d, DateSkeleton::YMMMd)
}
/// "Sun, Dec 27", "So., 27. Dez."
pub fn weekday(d: NaiveDate) -> String {
    dated(d, DateSkeleton::MMMEd)
}

/// What the person picked. `System` follows the machine.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Choice {
    #[default]
    System,
    English,
    German,
}

impl Choice {
    pub fn id(self) -> &'static str {
        match self {
            Self::System => "",
            Self::English => "en",
            Self::German => "de",
        }
    }
    pub fn parse(id: &str) -> Self {
        let own = [Self::English, Self::German];
        own.into_iter().find(|c| c.id() == id).unwrap_or_default()
    }
}

/// The catalog index for a choice. English wherever neither language is asked for.
pub fn locale_of(choice: Choice, system: &[String]) -> usize {
    match choice {
        Choice::System => I18N.negotiate(system.iter().map(String::as_str)),
        c => I18N.find_locale(c.id()).unwrap_or(0),
    }
}

/// Switch the desktop app.
pub fn follow(choice: Choice) {
    I18N.set_locale(locale_of(choice, &rune_i18n::system_languages()));
}

/// The catalog index a browser asks for, by the order and weights of `Accept-Language`.
pub fn for_accept_language(header: &str) -> usize {
    let mut wanted: Vec<(f32, &str)> = header
        .split(',')
        .filter_map(|part| {
            let mut bits = part.split(';');
            let tag = bits.next()?.trim();
            let q = bits
                .find_map(|b| b.trim().strip_prefix("q="))
                .map_or(Some(1.0), |v| v.parse::<f32>().ok())?;
            (!tag.is_empty() && q > 0.0).then_some((q, tag))
        })
        .collect();
    // Stable, so equal weights keep the browser's order.
    wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
    I18N.negotiate(wanted.into_iter().map(|w| w.1))
}

/// The message for a key; a key the catalog lacks does not compile. With `name = value` pairs it fills
/// the `{{name}}` places and returns a `String`.
#[macro_export]
macro_rules! t {
    ($key:literal) => {{
        const K: $crate::Key = $crate::Key::named($crate::KEYS, $key);
        $crate::I18N.text_in($crate::now(), K)
    }};
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::rune_i18n::render(
            $crate::t!($key),
            &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+],
        )
    };
}
/// The message for a count, `base.one` or `base.other`, with `{{count}}` and the named places filled.
#[macro_export]
macro_rules! tn {
    ($key:literal, $count:expr $(, $name:ident = $value:expr)* $(,)?) => {{
        const K: $crate::PluralKey = $crate::PluralKey::named($crate::PLURALS, $key);
        $crate::plural(K, $count as u64, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),*])
    }};
}
/// What [`tn!`] calls.
pub fn plural(key: PluralKey, count: u64, more: &[(&str, &dyn std::fmt::Display)]) -> String {
    let at = now();
    let text = I18N.plural_form_in(at, key, FORMATS[at].plural(count));
    let mut args = vec![("count", &count as &dyn std::fmt::Display)];
    args.extend(more);
    rune_i18n::render(text, &args)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_gets_its_language_by_weight() {
        let (en, de) = (0, I18N.find_locale("de").expect("German catalog"));
        assert_eq!(for_accept_language("de-AT,de;q=0.9,en;q=0.8"), de);
        assert_eq!(for_accept_language("en;q=0.5,de;q=0.9"), de);
        assert_eq!(for_accept_language("fr-FR,fr;q=0.9"), en);
        assert_eq!(for_accept_language("de;q=0,en"), en);
        assert_eq!(for_accept_language(""), en);
    }

    #[test]
    fn a_choice_beats_the_system() {
        let german = [String::from("de-DE")];
        assert_eq!(locale_of(Choice::System, &german), 1);
        assert_eq!(locale_of(Choice::English, &german), 0);
        assert_eq!(locale_of(Choice::German, &[]), 1);
    }

    #[test]
    fn a_date_is_said_as_people_say_it() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 27).expect("a day");
        assert_eq!(day(d), "Dec 27");
        assert_eq!(date(d), "Dec 27, 2026");
        assert_eq!(weekday(d), "Sun, Dec 27");
        let german = |shape| FORMATS[1].date(1_798_329_600_000, shape, TimeZone::Utc);
        assert_eq!(german(DateSkeleton::MMMd), "27. Dez.");
        assert_eq!(german(DateSkeleton::YMMMd), "27. Dez. 2026");
    }

    /// Both catalogs hold the same keys, each with the same `{{places}}`.
    #[test]
    fn no_message_is_missing_or_loses_a_place() {
        let places = |s: &str| {
            let mut p: Vec<&str> = s
                .split("{{")
                .skip(1)
                .filter_map(|x| x.split_once("}}").map(|x| x.0))
                .collect();
            p.sort_unstable();
            p.dedup();
            p.join(",")
        };
        let read = |text: &str| {
            text.lines()
                .filter_map(|l| {
                    let (k, v) = l.trim().trim_end_matches(',').split_once("\": \"")?;
                    Some((
                        k.trim_start_matches('"').to_owned(),
                        v.trim_end_matches('"').to_owned(),
                    ))
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let en = read(include_str!("../locales/all/en.json"));
        let de = read(include_str!("../locales/all/de.json"));
        assert_eq!(en.len(), KEYS.len(), "one message per line in en.json");
        for key in en.keys().chain(de.keys()) {
            let (Some(a), Some(b)) = (en.get(key), de.get(key)) else {
                panic!("{key} is missing in one language");
            };
            assert!(!a.is_empty() && !b.is_empty(), "{key} is empty");
            assert_eq!(places(a), places(b), "{key}");
        }
    }
}
