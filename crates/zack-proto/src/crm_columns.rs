//! The columns of other programs and what they are here. The names inside HubSpot and the ones that its
//! exports carry in English and German lead to the same field, so a key and a file are one import.
use crate::ImportKind;

/// One field that an import fills.
pub struct Known {
    pub of: ImportKind,
    /// As in the record. Some exist only on the way in, like `id`, `first_name` and `amount`.
    pub field: &'static str,
    /// Its name inside HubSpot. Empty if it has none there.
    pub inside: &'static str,
    /// Heads of columns, in small letters.
    pub heads: &'static [&'static str],
}
const fn k(
    of: ImportKind,
    field: &'static str,
    inside: &'static str,
    heads: &'static [&'static str],
) -> Known {
    Known {
        of,
        field,
        inside,
        heads,
    }
}
use ImportKind::{Company, Contact, Deal, Note, Task};

#[rustfmt::skip]
pub const KNOWN: &[Known] = &[
    k(Contact, "id", "hs_object_id", &["record id", "datensatz-id", "contact id", "kontakt-id", "vid"]),
    k(Contact, "first_name", "firstname", &["first name", "vorname", "given name"]),
    k(Contact, "last_name", "lastname", &["last name", "nachname", "surname", "family name", "familienname"]),
    k(Contact, "name", "", &["name", "full name", "contact name", "contact", "kontakt", "kontaktname", "vollständiger name", "ansprechpartner"]),
    k(Contact, "email", "email", &["email", "e-mail", "email address", "e-mail-adresse", "mail", "work email"]),
    k(Contact, "emails", "hs_additional_emails", &["additional email addresses", "additional emails", "weitere e-mail-adressen", "zusätzliche e-mail-adressen"]),
    k(Contact, "phone", "phone", &["phone number", "telefonnummer", "phone", "telefon", "tel", "work phone"]),
    k(Contact, "mobile", "mobilephone", &["mobile phone number", "handynummer", "mobile", "mobil", "mobiltelefon", "mobilnummer", "mobiltelefonnummer", "cell phone"]),
    k(Contact, "role", "jobtitle", &["job title", "jobbezeichnung", "position", "title", "role", "rolle", "berufsbezeichnung"]),
    k(Contact, "company", "company", &["company name", "unternehmensname", "company", "firma", "firmenname", "unternehmen", "organisation", "organization"]),
    k(Contact, "website", "website", &["website url", "website-url", "website", "webseite"]),
    k(Contact, "linkedin", "hs_linkedin_url", &["linkedin url", "linkedin-url", "linkedin", "linkedin profile", "linkedin-profil"]),
    k(Contact, "address", "address", &["street address", "straße und hausnummer", "address", "straße", "adresse", "anschrift"]),
    k(Contact, "zip", "zip", &["postal code", "plz", "postleitzahl", "zip", "zip code"]),
    k(Contact, "city", "city", &["city", "stadt", "ort"]),
    k(Contact, "country", "country", &["country/region", "land/region", "country", "land"]),
    k(Contact, "owner", "hubspot_owner_id", &["contact owner", "für kontakt zuständiger mitarbeiter", "owner", "zuständiger mitarbeiter", "zuständig"]),
    k(Contact, "no_mail", "hs_email_optout", &["unsubscribed from all email", "von allen e-mails abgemeldet", "opted out of email", "alle e-mails abbestellt"]),
    k(Contact, "created", "createdate", &["create date", "erstellungsdatum", "erstelldatum", "created", "erstellt am"]),
    k(Contact, "merged", "hs_merged_object_ids", &["merged contact ids", "merged record ids", "ids der zusammengeführten kontakte"]),
    k(Contact, "companies", "associations.companies", &["associated company ids", "associated company id", "zugeordnete unternehmens-ids", "zugeordnete unternehmens-id"]),
    k(Contact, "main_company", "associatedcompanyid", &["primary associated company id", "primary company id"]),

    k(Company, "id", "hs_object_id", &["record id", "datensatz-id", "company id", "unternehmens-id", "firmen-id"]),
    k(Company, "name", "name", &["company name", "unternehmensname", "name", "company", "firma", "firmenname", "unternehmen", "account name"]),
    k(Company, "domain", "domain", &["company domain name", "domain-name des unternehmens", "domain", "domainname"]),
    k(Company, "domains", "hs_additional_domains", &["additional domains", "weitere domains", "zusätzliche domains"]),
    k(Company, "phone", "phone", &["phone number", "telefonnummer", "phone", "telefon"]),
    k(Company, "website", "website", &["website url", "website-url", "website", "webseite"]),
    k(Company, "address", "address", &["street address", "straße", "straße und hausnummer", "address", "adresse", "anschrift"]),
    k(Company, "zip", "zip", &["postal code", "plz", "postleitzahl", "zip", "zip code"]),
    k(Company, "city", "city", &["city", "ort", "stadt"]),
    k(Company, "country", "country", &["country/region", "land/region", "country", "land"]),
    k(Company, "about", "description", &["description", "beschreibung"]),
    k(Company, "owner", "hubspot_owner_id", &["company owner", "zuständiger mitarbeiter", "owner", "für unternehmen zuständiger mitarbeiter", "zuständig"]),
    k(Company, "created", "createdate", &["create date", "erstellungsdatum", "erstelldatum", "created", "erstellt am"]),
    k(Company, "merged", "hs_merged_object_ids", &["merged company ids", "merged record ids", "ids der zusammengeführten unternehmen"]),
    k(Company, "fields.annual_revenue", "annualrevenue", &["annual revenue", "jahresumsatz"]),

    k(Deal, "id", "hs_object_id", &["record id", "datensatz-id", "deal id", "deal-id"]),
    k(Deal, "name", "dealname", &["deal name", "dealname", "name", "deal", "title", "titel"]),
    k(Deal, "amount", "amount", &["amount", "betrag", "value", "wert", "deal value", "dealwert"]),
    k(Deal, "currency", "deal_currency_code", &["currency", "währung"]),
    k(Deal, "pipeline", "pipeline", &["pipeline"]),
    k(Deal, "stage", "dealstage", &["deal stage", "dealphase", "deal-phase", "stage", "phase"]),
    k(Deal, "close_on", "closedate", &["close date", "abschlussdatum", "expected close date"]),
    k(Deal, "owner", "hubspot_owner_id", &["deal owner", "für deal zuständiger mitarbeiter", "owner", "zuständiger mitarbeiter", "zuständig"]),
    k(Deal, "next", "hs_next_step", &["next step", "nächster schritt"]),
    k(Deal, "about", "description", &["deal description", "description", "beschreibung", "dealbeschreibung", "deal-beschreibung"]),
    k(Deal, "lost", "closed_lost_reason", &["closed lost reason", "grund für verlorenen abschluss"]),
    k(Deal, "won", "closed_won_reason", &["closed won reason", "grund für gewonnenen abschluss"]),
    k(Deal, "created", "createdate", &["create date", "erstellungsdatum", "erstelldatum", "created", "erstellt am"]),
    k(Deal, "stage_since", "hs_v2_date_entered_current_stage", &["date entered current stage"]),
    k(Deal, "merged", "hs_merged_object_ids", &["merged deal ids", "merged record ids", "ids der zusammengeführten deals"]),
    k(Deal, "companies", "associations.companies", &["associated company ids", "associated company id", "zugeordnete unternehmens-ids", "zugeordnete unternehmens-id"]),
    k(Deal, "main_company", "", &["primary associated company id", "primary company id"]),
    k(Deal, "company", "", &["associated company", "company", "company name", "firma", "unternehmen", "unternehmensname"]),
    k(Deal, "contacts", "associations.contacts", &["associated contact ids", "associated contact id", "zugeordnete kontakt-ids", "zugeordnete kontakt-id"]),

    k(Note, "id", "hs_object_id", &["record id", "datensatz-id"]),
    k(Note, "kind", "kind", &["kind", "type", "typ", "activity type", "aktivitätstyp"]),
    k(Note, "at", "hs_timestamp", &["activity date", "aktivitätsdatum", "date", "datum", "call date", "create date", "erstellungsdatum"]),
    k(Note, "author", "hubspot_owner_id", &["activity assigned to", "aktivität zugewiesen zu", "owner", "author", "autor", "assigned to", "zugewiesen zu"]),
    k(Note, "title", "title", &["title", "titel", "subject", "betreff", "call title", "titel des anrufs", "meeting name"]),
    k(Note, "text", "text", &["text", "note", "notiz", "body", "note body", "call notes", "anrufnotizen", "meeting description"]),
    k(Note, "outcome", "outcome", &["call outcome", "outcome", "ergebnis", "anrufergebnis", "meeting outcome"]),
    k(Note, "direction", "direction", &["call direction", "direction", "richtung"]),
    k(Note, "minutes", "minutes", &["minutes", "minuten"]),
    k(Note, "milliseconds", "milliseconds", &["call duration (milliseconds)", "call duration"]),
    k(Note, "from", "from", &["from", "von", "sender", "absender"]),
    k(Note, "to", "to", &["to", "an", "receiver", "empfänger"]),
    k(Note, "attendees", "attendees", &["attendees", "teilnehmer"]),
    k(Note, "contacts", "associations.contacts", &["associated contact ids", "associated contact id", "zugeordnete kontakt-ids", "zugeordnete kontakt-id"]),
    k(Note, "companies", "associations.companies", &["associated company ids", "associated company id", "zugeordnete unternehmens-ids", "zugeordnete unternehmens-id"]),
    k(Note, "deals", "associations.deals", &["associated deal ids", "associated deal id", "zugeordnete deal-ids", "zugeordnete deal-id"]),

    k(Task, "id", "hs_object_id", &["record id", "datensatz-id"]),
    k(Task, "title", "hs_task_subject", &["task title", "titel der aufgabe", "title", "titel", "aufgabe", "task", "subject", "betreff"]),
    k(Task, "text", "hs_task_body", &["notes", "notizen", "task notes", "text", "body", "description", "beschreibung"]),
    k(Task, "due", "hs_timestamp", &["due date", "fälligkeitsdatum", "fällig am", "fällig"]),
    k(Task, "status", "hs_task_status", &["task status", "aufgabenstatus", "status"]),
    k(Task, "priority", "hs_task_priority", &["priority", "priorität"]),
    k(Task, "task", "hs_task_type", &["task type", "aufgabentyp", "type", "typ"]),
    k(Task, "owner", "hubspot_owner_id", &["assigned to", "zugewiesen zu", "owner", "zuständig"]),
    k(Task, "created", "hs_createdate", &["create date", "erstellungsdatum", "created at"]),
    k(Task, "contacts", "associations.contacts", &["associated contact ids", "associated contact id", "zugeordnete kontakt-ids", "zugeordnete kontakt-id"]),
    k(Task, "companies", "associations.companies", &["associated company ids", "associated company id", "zugeordnete unternehmens-ids", "zugeordnete unternehmens-id"]),
    k(Task, "deals", "associations.deals", &["associated deal ids", "associated deal id", "zugeordnete deal-ids", "zugeordnete deal-id"]),
];

/// What HubSpot counts and derives by itself. Nobody typed it, so it is no field of a customer. Whoever
/// wants one of these names an own field for it.
const NOISE: &[&str] = &[
    // The stage of a customer is its deal.
    "lifecycle",
    "lead status",
    "leadstatus",
    "lead-status",
    // Its names inside.
    "hs_",
    "num_",
    "notes_",
    "recent_",
    "first_conversion",
    "engagements_",
    "ip_",
    "days_to_close",
    // What the heads of an export in English begin with.
    "last ",
    "first ",
    "recent ",
    "latest ",
    "original ",
    "number of ",
    "became a ",
    "time ",
    "date entered ",
    "date exited ",
    "cumulative ",
    "currently in ",
    "days to ",
    "ip ",
    "marketing ",
    "sends since ",
    "average ",
    "total ",
    "likelihood ",
    "hubspot ",
    "record source",
    "created by ",
    "updated by ",
    "merged ",
    "all ",
    "event ",
    "next activity",
    "associated ",
    "primary ",
    "is ",
    "membership ",
    "user ids ",
    "conversations ",
    "email address quarantine",
    "email hard bounce",
    "invalid email",
    "opted out of email:",
    "legal basis",
    "weighted amount",
    "forecast ",
    "deal probability",
    "deal score",
    "closed amount",
    "amount in company currency",
    "annual contract value",
    "annual recurring revenue",
    "monthly recurring revenue",
    "target account",
    "ideal customer",
    // The same in German.
    "letzte",
    "erste",
    "neueste",
    "ursprüngliche",
    "anzahl der ",
    "datum des ",
    "datum der ",
    "eintrittsdatum",
    "austrittsdatum",
    "durchschnittliche",
    "gesamt",
    "tage bis ",
    "marketing",
    "datensatzquelle",
    "erstellt von",
    "aktualisiert von",
    "zusammengeführte",
    "alle ",
    "nächste aktivität",
    "zugeordnete",
    "primäre",
    "wahrscheinlichkeit",
    "prognose",
    "gewichteter",
];

/// The names of what an id stands for beside it, and labels, which an import does not set.
const BESIDE: &[&str] = &[
    "labels",
    "contacts",
    "associated contact",
    "associated contacts",
];
/// What a company has there and nowhere in Zack, whoever filled it in. The whole head has to be it.
const NOT_OURS: &[&str] = &[
    "industry",
    "industrie",
    "branche",
    "employees",
    "numberofemployees",
    "mitarbeiter",
    "mitarbeiterzahl",
    "linkedin",
    "linkedin_company_page",
    "linkedin company page",
    "linkedin-unternehmensseite",
    "parent company",
    "parent company id",
    "übergeordnetes unternehmen",
];

/// Where a column goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Goes {
    To(&'static str),
    /// Nobody typed it.
    Nowhere,
    /// Into an own field with this key.
    Own(String),
}
/// The field for the name of a column, as far as the name says it.
pub fn goes(of: ImportKind, column: &str) -> Goes {
    let head = head(column);
    let known = KNOWN.iter().filter(|k| k.of == of);
    // The name inside first: `name` of a company there is no other column here.
    for by in [
        (|k: &Known, head: &str| k.inside == head) as fn(&Known, &str) -> bool,
        |k, head| k.heads.contains(&head),
    ] {
        if let Some(k) = known.clone().find(|k| by(k, &head)) {
            return Goes::To(k.field);
        }
    }
    let noise = NOISE.iter().any(|n| head.starts_with(n))
        || BESIDE.contains(&head.as_str())
        || of == Company && NOT_OURS.contains(&head.as_str());
    match key(&head) {
        Some(key) if !noise => Goes::Own(key),
        _ => Goes::Nowhere,
    }
}
/// Which place the name of a column has among those for this field. The best one is 0.
pub fn rank(of: ImportKind, field: &str, column: &str) -> usize {
    let head = head(column);
    let known = KNOWN.iter().find(|k| k.of == of && k.field == field);
    let place = known.and_then(|k| k.heads.iter().position(|h| *h == head));
    place.unwrap_or(usize::MAX)
}
/// In small letters with single blanks, as `heads` has them.
fn head(column: &str) -> String {
    let words: Vec<&str> = column.split_whitespace().collect();
    words.join(" ").to_lowercase()
}
/// The key of an own field made from its name. None if nothing in it can be one.
pub fn key(name: &str) -> Option<String> {
    let mut key = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'ä' => key.push_str("ae"),
            'ö' => key.push_str("oe"),
            'ü' => key.push_str("ue"),
            'ß' => key.push_str("ss"),
            c if c.is_ascii_alphanumeric() => key.push(c),
            _ if key.is_empty() || key.ends_with('_') => {}
            _ => key.push('_'),
        }
    }
    let key = key.trim_matches('_');
    let first = key.chars().next()?;
    let mut key = match first.is_ascii_digit() {
        true => format!("f_{key}"),
        false => key.to_owned(),
    };
    key.truncate(80);
    Some(key.trim_end_matches('_').to_owned())
}
/// Which records a file holds, by the heads of its columns. None if they fit nothing.
pub fn kind(columns: &[String]) -> Option<ImportKind> {
    let heads: Vec<String> = columns.iter().map(|c| head(c)).collect();
    let has = |names: &[&str]| heads.iter().any(|h| names.contains(&h.as_str()));
    // What only one kind has. Everything else, like a name or a phone number, is in several.
    let only: [(ImportKind, &[&str]); 5] = [
        (
            Deal,
            &[
                "deal name",
                "dealname",
                "deal stage",
                "dealphase",
                "deal-phase",
                "dealstage",
                "deal owner",
            ],
        ),
        (
            Task,
            &[
                "task title",
                "task status",
                "titel der aufgabe",
                "aufgabenstatus",
                "hs_task_subject",
            ],
        ),
        (
            Note,
            &[
                "call notes",
                "call outcome",
                "note body",
                "anrufnotizen",
                "activity type",
                "aktivitätstyp",
            ],
        ),
        (
            Contact,
            &[
                "first name",
                "last name",
                "firstname",
                "lastname",
                "vorname",
                "nachname",
                "contact owner",
                "job title",
                "jobbezeichnung",
                "email",
                "e-mail",
                "e-mail-adresse",
                "full name",
            ],
        ),
        (
            Company,
            &[
                "company domain name",
                "domain-name des unternehmens",
                "domain",
                "company owner",
                "company name",
                "unternehmensname",
                "firma",
                "firmenname",
                "number of employees",
                "industry",
                "branche",
            ],
        ),
    ];
    let fits = only.iter().find(|(_, names)| has(names));
    fits.map(|(of, _)| *of)
        .or(has(&["name"]).then_some(Contact))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to(of: ImportKind, column: &str) -> &'static str {
        match goes(of, column) {
            Goes::To(field) => field,
            other => panic!("{column}: {other:?}"),
        }
    }
    #[test]
    fn both_languages_and_the_name_inside_lead_to_the_same_field() {
        for (of, field, names) in [
            (
                Contact,
                "first_name",
                ["firstname", "First Name", "Vorname"],
            ),
            (
                Contact,
                "owner",
                [
                    "hubspot_owner_id",
                    "Contact owner",
                    "Für Kontakt zuständiger  Mitarbeiter",
                ],
            ),
            (
                Contact,
                "no_mail",
                [
                    "hs_email_optout",
                    "Unsubscribed from all email",
                    "Von allen E-Mails abgemeldet",
                ],
            ),
            (
                Company,
                "domain",
                [
                    "domain",
                    "Company Domain Name",
                    "Domain-Name des Unternehmens",
                ],
            ),
            (Company, "city", ["city", "CITY", "Ort"]),
            (
                Deal,
                "close_on",
                ["closedate", "Close Date", "Abschlussdatum"],
            ),
            (Deal, "stage", ["dealstage", "Deal Stage", "Dealphase"]),
            (
                Task,
                "due",
                ["hs_timestamp", "Due date", "Fälligkeitsdatum"],
            ),
        ] {
            for name in names {
                assert_eq!(to(of, name), field, "{name}");
            }
        }
        // A company has none of these here. What only sounds like one is a column like any other.
        for name in [
            "Industry",
            "Number of Employees",
            "LinkedIn Company Page",
            "Parent Company ID",
        ] {
            assert_eq!(goes(Company, name), Goes::Nowhere, "{name}");
        }
        assert_eq!(
            goes(Company, "Branche intern"),
            Goes::Own("branche_intern".into())
        );
        // The same word is something else on another record.
        assert_eq!(to(Contact, "Unternehmensname"), "company");
        assert_eq!(to(Company, "Unternehmensname"), "name");
    }
    #[test]
    fn what_nobody_typed_goes_nowhere_and_the_rest_becomes_a_field() {
        for noise in [
            "hs_analytics_source",
            "Number of Pageviews",
            "Letztes Änderungsdatum",
            "Recent Conversion",
            "lifecyclestage",
            "hs_lead_status",
            "Lifecycle-Phase",
            "Leadstatus",
            "…",
        ] {
            assert_eq!(goes(Contact, noise), Goes::Nowhere, "{noise}");
        }
        for (name, key) in [
            ("Kundennummer (alt)", "kundennummer_alt"),
            ("Größe", "groesse"),
            ("2. Wahl", "f_2_wahl"),
        ] {
            assert_eq!(goes(Contact, name), Goes::Own(key.into()));
            assert!(crate::is_field_key(key));
        }
        assert!(crate::is_field_key(&key(&"ä".repeat(200)).unwrap()));
    }
    #[test]
    fn every_field_is_there_once() {
        for (n, a) in KNOWN.iter().enumerate() {
            for b in &KNOWN[n + 1..] {
                let twice = a.of == b.of
                    && (a.field == b.field || !a.inside.is_empty() && a.inside == b.inside);
                assert!(!twice, "{} and {}", a.field, b.field);
            }
            assert!(a.heads.iter().all(|h| *h == head(h)), "{}", a.field);
        }
    }
    #[test]
    fn a_file_says_what_is_in_it() {
        let of = |heads: &[&str]| kind(&heads.iter().map(|h| (*h).to_owned()).collect::<Vec<_>>());
        assert_eq!(
            of(&["Record ID", "First Name", "Company name"]),
            Some(Contact)
        );
        assert_eq!(
            of(&["Datensatz-ID", "Unternehmensname", "Ort"]),
            Some(Company)
        );
        assert_eq!(of(&["Datensatz-ID", "Dealname", "Betrag"]), Some(Deal));
        assert_eq!(of(&["Record ID", "Task title", "Due date"]), Some(Task));
        assert_eq!(of(&["Name", "Telefon"]), Some(Contact));
        assert_eq!(of(&["a", "b"]), None);
    }
}
