//! Whether two customers are the same one: domains, mail providers, and names without a legal form.
//! The server asks it before it makes a second one, and a window can ask while somebody types.
use std::{collections::HashSet, sync::LazyLock};
use unicode_normalization::{UnicodeNormalization, char::is_combining_mark};

/// The host of a website, a domain or the end of a mail address: small letters, without `www.`,
/// port and path. `None` for what is none.
// normalize_domain in backend/common/duplicate_detection.py of Django-CRM.
pub fn domain(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    let rest = text.split_once("://").map_or(&*text, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.rsplit('@').next()?.split(':').next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    let host = host.trim_end_matches('.');
    let label = |l: &str| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.chars().all(|c| c.is_alphanumeric() || c == '-')
    };
    let last = host.rsplit('.').next()?;
    (host.contains('.')
        && host.len() <= 253
        && host.split('.').all(label)
        && !last.chars().all(|c| c.is_ascii_digit()))
    .then(|| host.to_owned())
}
/// The domain of a mail address that belongs to a company, not to a mail provider.
pub fn mail_domain(address: &str) -> Option<String> {
    let (before, after) = address.trim().rsplit_once('@')?;
    let domain = domain(after).filter(|_| !before.trim().is_empty())?;
    (!is_mail_provider(&domain)).then_some(domain)
}
/// Whether anybody can have an address there, so that it says nothing about where they work.
pub fn is_mail_provider(domain: &str) -> bool {
    static ALL: LazyLock<HashSet<&str>> =
        LazyLock::new(|| include_str!("same/free_mail.txt").lines().collect());
    ALL.contains(domain)
}
/// What a company is called of which only the domain is known: `Acme` for `mail.acme.co.uk`.
pub fn name_of(domain: &str) -> String {
    let mut labels: Vec<&str> = domain.split('.').collect();
    labels.pop();
    let second = ["co", "com", "org", "net", "ac", "gov", "gv", "or", "edu"];
    if labels.len() > 1 && labels.last().is_some_and(|l| second.contains(l)) {
        labels.pop();
    }
    let name = labels.pop().unwrap_or(domain);
    let mut chars = name.chars();
    let first = chars.next().into_iter().flat_map(char::to_uppercase);
    first.chain(chars).collect()
}

/// Small letters without accents and dots, as the legal forms are written in their list.
// remove_accents and strip_punct in cleanco/clean.py of cleanco.
fn plain(word: &str) -> String {
    let folded = word.to_lowercase().replace('ß', "ss");
    let folded = folded.nfkd().filter(|c| !is_combining_mark(*c));
    folded
        .filter(|c| !matches!(c, '.' | ',' | '-'))
        .map(|c| match c {
            'ø' => 'o',
            'ł' => 'l',
            'đ' => 'd',
            'ı' => 'i',
            c => c,
        })
        .collect()
}
/// What stays of a company name to compare it: without its legal form, case, accents and dots. Two
/// companies with the same core are most likely one. `The Acme Co., Ltd.` and `ACME` both say
/// `acme`. A name that is nothing but a legal form stays.
// custom_basename in cleanco/clean.py of cleanco, and account_name_core of Django-CRM for "The".
pub fn core(name: &str) -> String {
    static FORMS: LazyLock<(HashSet<&str>, usize)> = LazyLock::new(|| {
        let all: HashSet<&str> = include_str!("same/legal_forms.txt").lines().collect();
        let most = all.iter().map(|f| f.split(' ').count()).max();
        (all, most.unwrap_or(0))
    });
    let (forms, most) = &*FORMS;
    let words: Vec<String> = name
        .split_whitespace()
        .map(plain)
        .filter(|w| !w.is_empty())
        .collect();
    let mut left = &words[..];
    if left.len() > 1 && left[0] == "the" {
        left = &left[1..];
    }
    // The longest form first, so that nothing stays of `GmbH & Co. KG`.
    while let Some(n) = (1..=*most.min(&left.len().saturating_sub(1)))
        .rev()
        .find(|n| forms.contains(&*left[left.len() - n..].join(" ")))
    {
        left = &left[..left.len() - n];
    }
    let mark = |w: &String| !w.chars().any(char::is_alphanumeric);
    while left.len() > 1 && left.last().is_some_and(mark) {
        left = &left[..left.len() - 1];
    }
    left.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_domain_is_found_in_what_people_paste() {
        for text in [
            "acme.com",
            " WWW.Acme.com ",
            "https://www.acme.com/about?x=1#y",
            "http://acme.com:8080",
            "acme.com.",
            "anna@acme.com",
        ] {
            assert_eq!(domain(text).as_deref(), Some("acme.com"), "{text}");
        }
        assert_eq!(domain("müller.de").as_deref(), Some("müller.de"));
        for text in [
            "",
            "acme",
            "acme .com",
            "a..b",
            "-a.com",
            "10.0.0.1",
            "%.com",
        ] {
            assert_eq!(domain(text), None, "{text}");
        }
    }
    #[test]
    fn a_mail_provider_is_no_company() {
        assert_eq!(mail_domain("a@Acme.de").as_deref(), Some("acme.de"));
        assert_eq!(
            mail_domain("a@mail.acme.de").as_deref(),
            Some("mail.acme.de")
        );
        for free in [
            "gmail.com",
            "gmx.de",
            "web.de",
            "t-online.de",
            "outlook.com",
            "icloud.com",
            "proton.me",
            "posteo.de",
            "mailbox.org",
            "bluewin.ch",
        ] {
            assert_eq!(mail_domain(&format!("a@{free}")), None, "{free}");
        }
        for none in ["", "acme.de", "@acme.de", "a@acme"] {
            assert_eq!(mail_domain(none), None, "{none}");
        }
    }
    #[test]
    fn a_domain_gives_a_name() {
        for (from, name) in [
            ("acme.com", "Acme"),
            ("mail.acme.co.uk", "Acme"),
            ("müller-bau.de", "Müller-bau"),
            ("co.de", "Co"),
        ] {
            assert_eq!(name_of(from), name);
        }
    }
    /// The first eight are cases of tests/test_cleanname.py of cleanco.
    #[test]
    fn a_name_is_compared_without_its_legal_form() {
        for (name, left) in [
            ("Hello World Oy", "hello world"),
            ("Hello World, ltd.", "hello world"),
            ("Hello    World ltd", "hello world"),
            (" Hello World ltd. ", "hello world"),
            ("Hello World sro", "hello world"),
            ("Hello World Ab Oy", "hello world"),
            ("Hello, World, ltd.", "hello world"),
            ("Hello. World, Oy", "hello world"),
            ("The Acme Co., Ltd.", "acme"),
            ("ACME", "acme"),
            ("Acme GmbH & Co. KG", "acme"),
            ("Acme UG (haftungsbeschränkt)", "acme"),
            ("Müller & Söhne G.m.b.H.", "muller & sohne"),
            ("Straßenbau e.K.", "strassenbau"),
            ("Acme SE & Co. KGaA", "acme"),
            ("Acme, Inc.", "acme"),
            ("AG", "ag"),
            ("The", "the"),
            ("", ""),
        ] {
            assert_eq!(core(name), left, "{name}");
        }
    }
}
