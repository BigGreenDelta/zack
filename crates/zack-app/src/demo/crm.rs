//! The customers of the sample workspace: forty companies, the people in them, one pipeline of deals,
//! and what was said. Everybody is invented, and every address ends in a domain that belongs to nobody.
use super::{issue, key_id, list, s};
use crate::model::*;
use chrono::{DateTime, Local, NaiveDate, NaiveTime, TimeDelta, Utc};
use serde_json::{Value, json};
use std::sync::Arc;
use zack_proto::phrase;

/// The day on which the sample stands still.
pub(super) const TODAY: (i32, u32, u32) = (2026, 12, 27);

/// What the shop makes, as the companies here call it, then where it is, its country and its people.
type Firm = (&'static str, &'static str, &'static str, &'static str, u32);
/// After the five shops of the pilot, which come from its contacts.
const FIRMS: [Firm; 35] = [
    ("Albers Papier", "Stationery", "Hamburg", "DE", 14),
    ("Harbour Lane Bakery", "Bakery", "Bristol", "GB", 22),
    ("Brandner Optik", "Optician", "Graz", "AT", 9),
    ("Northfield Cycles", "Bicycles", "Leeds", "GB", 17),
    ("Weinhaus Seidl", "Wine", "Wien", "AT", 11),
    ("Pinewood Outdoor", "Sports", "Denver", "US", 64),
    ("Möbel Hartwig", "Furniture", "Kassel", "DE", 120),
    ("Clearwater Ceramics", "Ceramics", "Portland", "US", 8),
    ("Buchhandlung Rieger", "Books", "Freiburg", "DE", 12),
    ("Alder & Finch", "Clothing", "Edinburgh", "GB", 31),
    ("Käserei Imhof", "Food", "Luzern", "CH", 26),
    ("Greenhill Garden Centre", "Garden", "Cork", "IE", 45),
    ("Spielwaren Lindner", "Toys", "Nürnberg", "DE", 19),
    ("Maple Street Records", "Music", "Toronto", "CA", 6),
    ("Goldschmiede Arnold", "Jewellery", "Pforzheim", "DE", 5),
    ("Summit Coffee Roasters", "Coffee", "Seattle", "US", 38),
    ("Teehaus Winkler", "Tea", "Bremen", "DE", 7),
    ("Fairview Pharmacy", "Pharmacy", "Dublin", "IE", 28),
    ("Radhaus Steiner", "Bicycles", "Salzburg", "AT", 15),
    ("Lakeside Interiors", "Furniture", "Chicago", "US", 52),
    ("Naturkost Behrens", "Food", "Oldenburg", "DE", 33),
    ("Oakridge Hardware", "Hardware", "Austin", "US", 74),
    ("Schuhhaus Metzler", "Shoes", "Stuttgart", "DE", 41),
    ("Bluebell Florists", "Flowers", "York", "GB", 4),
    ("Uhren Zimmermann", "Watches", "Basel", "CH", 10),
    ("Willow Kids", "Toys", "Boston", "US", 13),
    ("Hofladen Petersen", "Food", "Flensburg", "DE", 8),
    ("Copper Kettle Kitchens", "Kitchens", "Manchester", "GB", 57),
    ("Musikhaus Berger", "Music", "Leipzig", "DE", 21),
    ("Seaview Surf Shop", "Sports", "San Diego", "US", 9),
    ("Stoffe Engel", "Fabrics", "Krefeld", "DE", 16),
    ("Riverside Books", "Books", "Oxford", "GB", 11),
    ("Bäckerei Thoma", "Bakery", "Ulm", "DE", 36),
    ("Fernwood Pets", "Pets", "Vancouver", "CA", 24),
    ("Sanitätshaus Krüger", "Health", "Dortmund", "DE", 48),
];
const FIRST: [&str; 38] = [
    "Katharina",
    "Oliver",
    "Birgit",
    "Daniel",
    "Hannah",
    "Stefan",
    "Emily",
    "Markus",
    "Claire",
    "Tobias",
    "Grace",
    "Andreas",
    "Megan",
    "Florian",
    "Rachel",
    "Ulrike",
    "Simon",
    "Martina",
    "Edward",
    "Sabine",
    "Lucas",
    "Franziska",
    "Henry",
    "Monika",
    "Victoria",
    "Matthias",
    "Alice",
    "Dominik",
    "Laura",
    "Georg",
    "Charlotte",
    "Philipp",
    "Heather",
    "Susanne",
    "Patrick",
    "Julia",
    "Robert",
    "Eva",
];
const LAST: [&str; 41] = [
    "Albrecht", "Bennett", "Dietrich", "Carter", "Ebert", "Fletcher", "Fuchs", "Gibson", "Haas",
    "Harding", "Jansen", "Hughes", "Kaiser", "Lawson", "Kuhn", "Mitchell", "Lorenz", "Osborne",
    "Maurer", "Palmer", "Neumann", "Reynolds", "Pfeiffer", "Sanders", "Reuter", "Turner", "Sauer",
    "Walsh", "Schuster", "Whitaker", "Seidel", "Barnes", "Thiele", "Cooper", "Ulrich", "Ellis",
    "Wagner", "Foster", "Ziegler", "Graham", "Busch",
];
const OWNERS: [&str; 5] = ["mara", "jonas", "leo", "mara", ""];
/// How many of the 45 deals stand in each stage.
const IN_STAGE: [usize; 7] = [9, 8, 7, 5, 4, 8, 4];

/// The same number for the same place, every time and on every computer.
fn dice(n: usize, sides: usize) -> usize {
    let x = (n as u64)
        .wrapping_add(1)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15);
    ((x ^ (x >> 29)).wrapping_mul(0xBF58_476D_1CE4_E5B9) >> 33) as usize % sides
}
fn id(kind: &str, n: usize) -> String {
    key_id(&format!("{kind}-{n}")).to_string()
}
/// `ß`, umlauts and spaces have no place in an address.
fn plain(name: &str) -> String {
    let mut out = String::new();
    for c in name.to_lowercase().chars() {
        match c {
            'ä' => out.push_str("ae"),
            'ö' => out.push_str("oe"),
            'ü' => out.push_str("ue"),
            'ß' => out.push_str("ss"),
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ if out.ends_with('-') => {}
            _ => out.push('-'),
        }
    }
    out.trim_matches('-').into()
}
fn today() -> NaiveDate {
    let (y, m, d) = TODAY;
    NaiveDate::from_ymd_opt(y, m, d).unwrap_or_default()
}
/// So many days ago at this time. Below zero it is still to come.
fn ago(days: i64, hour: u32, minute: u32) -> DateTime<Utc> {
    let time = NaiveTime::from_hms_opt(hour, minute, 0).unwrap_or_default();
    phrase::local(&Local, today() - TimeDelta::days(days), time)
}

pub(super) fn fill(db: &mut Db) {
    db.crm = true;
    setup(db);
    companies(db);
    people(db);
    deals(db);
    said(db);
    tasks(db);
    last(db);
}

fn row<T: serde::de::DeserializeOwned>(kind: &str, id: &str, data: Value) -> Option<Rec<T>> {
    let me = Some(key_id("leo"));
    read([kind, id, "1"], &data, me, ago(0, 9, 0))
}

fn setup(db: &mut Db) {
    let stage = |n: usize, name: &str, kind: &str, probability: u8| {
        let mut stage =
            json!({"id": id("stage", n), "name": name, "kind": kind, "probability": probability});
        // What a stage does not say is left out. Nobody reads a null there.
        match kind {
            "open" => stage["stale_days"] = json!(21),
            "lost" => stage["needs"] = json!(["reason"]),
            _ => {}
        }
        stage
    };
    let stages = [
        stage(0, t!("crm_app.sample_appointment"), "open", 20),
        stage(1, t!("crm_app.sample_qualified"), "open", 40),
        stage(2, t!("crm_app.sample_presentation"), "open", 60),
        stage(3, t!("crm_app.sample_decision"), "open", 80),
        stage(4, t!("crm_app.sample_contract"), "open", 90),
        stage(5, t!("crm_app.sample_won"), "won", 100),
        stage(6, t!("crm_app.sample_lost"), "lost", 0),
    ];
    let goal = |who: &str, cents: i64| json!({"person": key_id(who), "money": {"currency": "EUR", "cents": cents}});
    db.pipelines.extend(row(
        "crm_pipeline",
        &id("pipeline", 0),
        json!({"name": t!("crm_app.sample_pipeline"), "position": 1.0, "stages": stages,
            "goals": [goal("mara", 2_500_000), goal("jonas", 2_000_000)]}),
    ));
    let option = |key: &str, name: &str| json!({"key": key, "name": name});
    let fields = [
        json!({"of": "company", "key": "till", "name": t!("crm_app.sample_till"), "type": "choice",
            "options": [option("counter", t!("crm_app.sample_till_counter")),
                option("tablet", t!("crm_app.sample_till_tablet")),
                option("none", t!("crm_app.sample_till_none"))]}),
        json!({"of": "company", "key": "shops", "name": t!("crm_app.sample_shops"), "type": "number"}),
        json!({"of": "contact", "key": "birthday", "name": t!("crm_app.sample_birthday"), "type": "date"}),
        json!({"of": "contact", "key": "newsletter", "name": t!("crm_app.sample_newsletter"), "type": "yesno"}),
        json!({"of": "deal", "key": "terminals", "name": t!("crm_app.sample_terminals"), "type": "number"}),
        json!({"of": "deal", "key": "contract_until", "name": t!("crm_app.sample_contract_until"), "type": "date"}),
    ];
    for (n, mut field) in fields.into_iter().enumerate() {
        field["position"] = json!(n as f64 + 1.0);
        db.fields.extend(row("crm_field", &id("field", n), field));
    }
    let views = [
        json!({"of": "contact", "name": t!("crm_app.sample_view_customers"), "layout": "list",
            "rules": {"any": [{"all": [{"field": "lifecycle", "is": "is", "value": "customer"}]}]},
            "columns": ["name", "companies", "email", "phone", "last"]}),
        json!({"of": "company", "name": t!("crm_app.sample_view_germany"), "layout": "list",
            "rules": {"any": [{"all": [{"field": "country", "is": "is", "value": "DE"}]}]},
            "columns": ["name", "city", "fields.till", "owner", "last"]}),
        json!({"of": "deal", "name": t!("crm_app.sample_view_big"), "layout": "board",
            "rules": {"any": [{"all": [{"field": "cents", "is": "more", "value": 1_000_000}]}]},
            "pipeline": id("pipeline", 0)}),
    ];
    for (n, mut view) in views.into_iter().enumerate() {
        view["position"] = json!(n as f64 + 1.0);
        db.crm_views
            .extend(row("crm_view", &id("crm-view", n), view));
    }
    let settings = json!({"currency": "EUR", "company_by_mail": true});
    let of = key_id("workspace").to_string();
    db.crm_settings.extend(row("crm_settings", &of, settings));
}

fn companies(db: &mut Db) {
    let pilot = [
        (t!("demo.vogt_flowers"), "Flowers", "Berlin", 6),
        (t!("demo.keller_coffee_gmbh"), "Coffee", "München", 18),
        (t!("demo.marin_books"), "Books", "Köln", 9),
        (t!("demo.ott_bikes"), "Bicycles", "Münster", 12),
        (t!("demo.roth_sons"), "Wine", "Mainz", 27),
    ];
    let pilot = pilot.map(|(name, does, city, size)| (name, does, city, "DE", size));
    for (n, (name, does, city, country, size)) in pilot.into_iter().chain(FIRMS).enumerate() {
        let domain = format!("{}.example.com", plain(name));
        let owner = OWNERS[dice(n, OWNERS.len())];
        let till = ["counter", "tablet", "none"][dice(n + 70, 3)];
        let life = match n {
            3 => "customer",
            _ => ["lead", "sales_lead", "opportunity", "customer"][dice(n + 7, 4)],
        };
        let data = json!({"name": name, "domain": domain, "website": format!("https://{domain}"),
            "industry": does, "city": city, "country": country, "size": size,
            "phone": format!("+49 30 5550 {:03}", 200 + n),
            "owner": (!owner.is_empty()).then(|| key_id(owner)), "lifecycle": life,
            // One firm with two shops of its own.
            "parent": (n == 23).then(|| id("company", 8)),
            "fields": {"till": till, "shops": 1 + dice(n + 30, 6)},
            "source": (n % 3 == 1).then_some("import"),
            "created": ago(30 + 11 * n as i64, 10, 5)});
        db.companies
            .extend(row("company", &id("company", n), data).map(Arc::new));
    }
}

fn people(db: &mut Db) {
    let first = ["lena", "tom", "sofia", "paul", "nina"];
    for (n, of) in first.into_iter().enumerate() {
        if let Some(c) = db.contact_mut(of) {
            c.companies = vec![id("company", n)];
            c.lifecycle = Some(match of {
                "paul" => Lifecycle::Customer,
                _ => Lifecycle::Opportunity,
            });
            c.created = Some(ago(60 + n as i64, 11, 0));
        }
    }
    let roles = [
        t!("crm_app.sample_owner"),
        t!("crm_app.sample_buyer"),
        t!("crm_app.sample_bookkeeper"),
        t!("crm_app.sample_shop_manager"),
        "",
    ];
    for n in 0..114 {
        let name = format!(
            "{} {}",
            FIRST[n % FIRST.len()],
            LAST[(n * 7 + 3) % LAST.len()]
        );
        // Every ninth stands alone. The others go around, so each company has two or three.
        let at = (n % 9 != 8).then_some(n % 40);
        let firm = at.and_then(|at| db.companies.get(at));
        let (company, domain) = firm.map_or_else(Default::default, |c| {
            (c.name.clone(), c.domain.clone().unwrap_or_default())
        });
        let domain = if domain.is_empty() {
            s("example.com")
        } else {
            domain
        };
        let owner = OWNERS[dice(n + 11, OWNERS.len())];
        let day = |d: NaiveDate| {
            FieldValue::Text(zack_proto::Short::new(&d.to_string()).unwrap_or_default())
        };
        let mut fields = FieldValues::new();
        if n % 4 == 0 {
            let born =
                NaiveDate::from_yo_opt(1962 + dice(n, 38) as i32, 1 + dice(n + 5, 365) as u32);
            fields.extend(born.map(|d| (s("birthday"), day(d))));
        }
        if n % 5 == 0 {
            fields.insert(s("newsletter"), FieldValue::Yesno(n % 10 == 0));
        }
        let c = Contact {
            email: format!("{}@{domain}", plain(&name).replace('-', ".")),
            company,
            companies: at.map(|at| id("company", at)).into_iter().collect(),
            phone: match n % 3 {
                0 => format!("+49 30 5550 {:03}", 300 + n),
                _ => String::new(),
            },
            mobile: match n % 5 {
                1 => format!("+49 151 5550 {:04}", 1000 + n),
                _ => String::new(),
            },
            role: s(roles[dice(n + 3, roles.len())]),
            city: s(firm.and_then(|c| c.city.as_deref()).unwrap_or_default()),
            owner: s(owner),
            creator: s("leo"),
            lifecycle: Some(match dice(n + 23, 6) {
                0 => Lifecycle::Subscriber,
                1 | 2 => Lifecycle::Lead,
                3 => Lifecycle::SalesLead,
                4 => Lifecycle::Opportunity,
                _ => Lifecycle::Customer,
            }),
            lead: (n % 4 == 1).then_some(LeadStatus::Open),
            no_mail: n % 29 == 7,
            fields,
            source: s(if n % 3 == 0 { "import" } else { "" }),
            created: Some(ago(5 + 4 * n as i64, 9, 30)),
            remote: None,
            ..Contact::new(&id("contact", n), &name)
        };
        db.contacts.push(Arc::new(c));
    }
}

fn deals(db: &mut Db) {
    let about = [
        t!("crm_app.sample_deal_terminals"),
        t!("crm_app.sample_deal_online"),
        t!("crm_app.sample_deal_yearly"),
        t!("crm_app.sample_deal_second"),
        t!("crm_app.sample_deal_move"),
        t!("crm_app.sample_deal_training"),
    ];
    let reasons = [
        t!("crm_app.sample_lost_price"),
        t!("crm_app.sample_lost_later"),
        t!("crm_app.sample_lost_other"),
    ];
    let stages = IN_STAGE.iter().enumerate();
    let stages = stages.flat_map(|(stage, n)| std::iter::repeat_n(stage, *n));
    for (n, stage) in stages.enumerate() {
        let at = (n * 11 + 2) % 40;
        let company = id("company", at);
        let Some(firm) = db
            .company(&company)
            .map(|c| (c.name.clone(), c.country.clone()))
        else {
            continue;
        };
        let who = db.people_of(&company).first().map(|c| wire_id(&c.id));
        let (won, lost) = (stage == 5, stage == 6);
        let closed = won || lost;
        let dollars = matches!(firm.1.as_deref(), Some("US" | "CA"));
        let since = match closed {
            true => 1 + 6 * dice(n + 3, 15) as i64,
            false => 2 + dice(n + 41, 34) as i64,
        };
        let close = match closed {
            true => today() - TimeDelta::days(since),
            false => today() + TimeDelta::days(dice(n + 17, 90) as i64 - 9),
        };
        let owner = ["mara", "jonas", "leo"][dice(n + 2, 3)];
        let data = json!({"name": format!("{}, {}", firm.0, about[dice(n + 9, about.len())]),
            // One has no amount yet.
            "cents": (n != 4).then(|| 90_000 + 45_000 * dice(n + 77, 60) as i64),
            "currency": if dollars { "USD" } else { "EUR" },
            "pipeline": id("pipeline", 0), "stage": id("stage", stage), "close_on": close,
            "owner": key_id(owner), "companies": [company], "contacts": who.map(|w| [w]),
            "kind": if n % 4 == 0 { "existing" } else { "new" },
            "fields": {"terminals": 1 + dice(n + 13, 12)},
            "reason": lost.then(|| reasons[n % reasons.len()]),
            "position": n as f64 + 1.0, "stage_since": ago(since, 11, 0),
            "closed": closed.then(|| ago(since, 11, 0)),
            "created": ago(since + 12 + dice(n, 40) as i64, 14, 0)});
        db.deals
            .extend(row("deal", &id("deal", n), data).map(Arc::new));
    }
}

/// What happened: with every deal something, and with some people nothing at all.
fn said(db: &mut Db) {
    let words = [
        (
            NoteKind::Call,
            t!("crm_app.sample_call_prices"),
            "connected",
        ),
        (NoteKind::Email, t!("crm_app.sample_mail_offer"), ""),
        (NoteKind::Note, t!("crm_app.sample_note_counter"), ""),
        (NoteKind::Call, "", "no_answer"),
        (NoteKind::Meeting, t!("crm_app.sample_meeting_show"), "done"),
        (NoteKind::Email, t!("crm_app.sample_mail_terms"), ""),
        (NoteKind::Note, t!("crm_app.sample_note_spring"), ""),
        (NoteKind::Call, t!("crm_app.sample_call_later"), "connected"),
    ];
    let mut made: Vec<Arc<Note>> = vec![];
    for (n, d) in db.deals.iter().enumerate() {
        let person = d.contacts.iter().flatten().next();
        let person = person.and_then(|id| db.contact(&id.to_string()));
        let company = d.companies.iter().flatten().next();
        let mut about = vec![];
        about.extend(person.map(|c| RecordId::new(CrmKind::Contact, &*c.id)));
        about.extend(company.map(|id| RecordId::new(CrmKind::Company, id.to_string())));
        about.push(RecordId::new(CrmKind::Deal, &*d.id));
        for k in 0..1 + dice(n + 51, 5) {
            let (kind, text, outcome) = words[(n + k * 3) % words.len()];
            let mail = kind == NoteKind::Email;
            let out = (n + k) % 3 != 0;
            let who = db.person_called(&json!(d.owner));
            let theirs = person.map_or("", |c| &c.email);
            let ours = format!("{who}@example.com");
            let day = 1 + (k * 6 + dice(n * 5 + k, 6)) as i64;
            let at = ago(
                day,
                9 + dice(n + k, 8) as u32,
                5 * dice(n * 3 + k, 12) as u32,
            );
            made.push(Arc::new(Note {
                kind,
                title: match mail {
                    true => s(t!("crm_app.sample_mail_title")),
                    false => String::new(),
                },
                text: s(text),
                outcome: s(outcome),
                direction: (mail || kind == NoteKind::Call).then_some(match out {
                    true => Direction::Out,
                    false => Direction::In,
                }),
                minutes: match kind {
                    NoteKind::Call if outcome == "connected" => Some(4 + dice(n + k, 20) as u32),
                    NoteKind::Meeting => Some(45),
                    _ => None,
                },
                from: match mail {
                    true if out => ours.clone(),
                    true => s(theirs),
                    false => String::new(),
                },
                to: match mail {
                    true if out => vec![s(theirs)],
                    true => vec![ours],
                    false => vec![],
                },
                with: match (kind, person) {
                    (NoteKind::Meeting, Some(c)) => list(&[&c.name, db.name(&who)]),
                    _ => vec![],
                },
                pinned: n == 11 && k == 0,
                who,
                about: about.clone(),
                ..Note::blank(&id("said", n * 10 + k), at)
            }));
        }
    }
    db.notes.extend(made);
}

fn tasks(db: &mut Db) {
    // The day from today, the time, what kind, and its title before the name.
    let all = [
        (-3, "", TaskKind::Call, t!("crm_app.sample_task_call")),
        (
            -1,
            "10:00",
            TaskKind::Email,
            t!("crm_app.sample_task_offer"),
        ),
        (0, "16:30", TaskKind::Call, t!("crm_app.sample_task_call")),
        (0, "", TaskKind::Todo, t!("crm_app.sample_task_terminal")),
        (0, "", TaskKind::Email, t!("crm_app.sample_task_answer")),
        (1, "09:00", TaskKind::Call, t!("crm_app.sample_task_call")),
        (1, "", TaskKind::Todo, t!("crm_app.sample_task_contract")),
        (2, "14:00", TaskKind::Call, t!("crm_app.sample_task_call")),
        (3, "", TaskKind::Email, t!("crm_app.sample_task_offer")),
        (5, "", TaskKind::Todo, t!("crm_app.sample_task_terminal")),
        (9, "", TaskKind::Email, t!("crm_app.sample_task_answer")),
        (14, "11:15", TaskKind::Call, t!("crm_app.sample_task_call")),
    ];
    let mut made = vec![];
    for (n, (days, time, task, title)) in all.into_iter().enumerate() {
        // The open deals come first.
        let Some(d) = db.deals.get(n * 5 % 33) else {
            continue;
        };
        let person = d.contacts.iter().flatten().next();
        let person = person.and_then(|id| db.contact(&id.to_string()));
        let mut about = vec![RecordId::new(CrmKind::Deal, &*d.id)];
        about.extend(person.map(|c| RecordId::new(CrmKind::Contact, &*c.id)));
        about.sort();
        let title = match person {
            Some(c) => format!("{title}: {}", c.name),
            None => format!("{title}: {}", d.name),
        };
        let day = today() + TimeDelta::days(days);
        let who = ["leo", "mara", "leo", "jonas"][n % 4];
        made.push(Arc::new(Issue {
            about,
            task: Some(task),
            due: Some(Due {
                label: day.format("%b %-d").to_string(),
                day: (day - db.timeline.start).num_days() as i32,
            }),
            due_time: s(time),
            creator: s("leo"),
            ..issue(
                &format!("Z-{}", n + 1),
                &title,
                Stored::Todo,
                "",
                0,
                who,
                "2d",
                "",
            )
        }));
    }
    db.issues.extend(made);
}

/// When something happened last, as the server works it out.
fn last(db: &mut Db) {
    let now = ago(0, 15, 20);
    let of = |db: &Db, id: &str| {
        let notes = db.notes_of(id);
        let past = || notes.iter().filter(|n| n.at <= now);
        let spoken = past().find(|n| n.kind != NoteKind::Note);
        (past().next().map(|n| n.at), spoken.map(|n| n.at))
    };
    let contacts: Vec<_> = db.contacts.iter().map(|c| of(db, &c.id)).collect();
    let companies: Vec<_> = db.companies.iter().map(|c| of(db, &c.id)).collect();
    let deals: Vec<_> = db.deals.iter().map(|d| of(db, &d.id)).collect();
    for (c, at) in db.contacts.iter_mut().zip(contacts) {
        let c = Arc::make_mut(c);
        (c.last, c.contacted) = at;
    }
    for (c, at) in db.companies.iter_mut().zip(companies) {
        let c = &mut Arc::make_mut(c).is;
        (c.last, c.contacted) = at;
    }
    for (d, at) in db.deals.iter_mut().zip(deals) {
        let d = &mut Arc::make_mut(d).is;
        (d.last, d.contacted) = at;
    }
}

/// What was said with the contacts of the pilot. Their list comes with their project.
pub(super) fn pilot() -> Vec<Note> {
    let one = |on: &str, who: &str, days, meeting: bool, with: &[&str], text: &str| Note {
        kind: if meeting {
            NoteKind::Meeting
        } else {
            NoteKind::Note
        },
        text: s(text),
        with: list(with),
        who: s(who),
        about: vec![RecordId::new(CrmKind::Contact, on)],
        ..Note::blank(
            &format!(
                "{who} {}",
                (today() - TimeDelta::days(days)).format("%b %-d")
            ),
            ago(days, 11, 0),
        )
    };
    let (lena, tom) = (t!("demo.lena_vogt"), t!("demo.tom_keller"));
    vec![
        one(
            "lena",
            "claude-mara",
            5,
            true,
            &[lena, t!("demo.mara")],
            t!("demo.takes_cards_at_the_counter"),
        ),
        one(
            "lena",
            "mara",
            18,
            false,
            &[],
            t!("demo.found_us_through_the_trade"),
        ),
        one(
            "tom",
            "jonas",
            9,
            true,
            &[tom, t!("demo.jonas")],
            t!("demo.asked_for_yearly_prices_the"),
        ),
        one(
            "paul",
            "leo",
            20,
            false,
            &[],
            t!("demo.signed_for_the_pilot"),
        ),
        one(
            "nina",
            "mara",
            31,
            false,
            &[],
            t!("demo.stays_with_the_old_terminal"),
        ),
    ]
}
