//! The filters of a list: by the keys and by the pointer, with their words, their count, the way back
//! and a view that is saved of them.
use rune::{Env, Key, KeyEvent, Mods, Runtime};
use serde_json::json;
use zack_app::model::*;
use zack_app::state::crm::CrmAct;
use zack_app::state::crm_lists;
use zack_app::state::crm_rules::{self as filter, Do};
use zack_app::state::{Act, Screen, State};
use zack_app::{keys, views};
use zack_proto::{RuleValue, Rules};

struct Ui(Runtime<State>);
impl Ui {
    fn new(screen: Screen) -> Self {
        Self::sized(screen, (1440.0, 900.0))
    }
    fn sized(screen: Screen, size: (f32, f32)) -> Self {
        let mut rt = Runtime::new(State::mock(), views::view, size, Env::new(true, 1.0));
        rt.hooks.on_key_capture = Some(keys::capture);
        let mut ui = Self(rt);
        ui.settle();
        ui.run(Act::Go(screen));
        ui
    }
    fn settle(&mut self) {
        for _ in 0..240 {
            if !self.0.frame(1.0 / 60.0) {
                break;
            }
        }
    }
    fn s(&self) -> &State {
        &self.0.state
    }
    fn run(&mut self, act: impl Into<Act>) {
        let act = act.into();
        self.0.update(|s, tx| s.run(act, tx));
        self.settle();
    }
    fn key(&mut self, key: Key) {
        let mods = Mods::default();
        self.0.key(KeyEvent { key, mods });
        self.settle();
    }
    fn keys(&mut self, text: &str) {
        let all = text.chars();
        all.for_each(|c| self.key(Key::Text(c.into())));
    }
    fn has(&self, key: &str) -> bool {
        self.0.find(key).is_some()
    }
    /// Everything that is written on screen.
    fn says(&self, text: &str) -> bool {
        let all = self.0.elements();
        all.iter().any(|e| e.text.as_deref() == Some(text))
    }
    fn of(&self) -> CrmKind {
        self.s().screen.kind().unwrap()
    }
    /// What holds, as the server would get it.
    fn holds(&self) -> serde_json::Value {
        json!(filter::now(self.s(), self.of()))
    }
    fn words(&self) -> Vec<String> {
        let of = self.of();
        let all = self.s().rule_groups(of).iter().flat_map(|g| &g.all);
        all.map(|r| self.s().rule_said(of, r).whole()).collect()
    }
    fn hits(&self) -> usize {
        filter::hits(self.s(), self.of()).0
    }
    /// `F`, the field, Enter, the value.
    fn ask(&mut self, field: &str, value: &str) {
        self.keys("f");
        self.keys(field);
        self.key(Key::Enter);
        self.keys(value);
    }
}
fn rules(of: serde_json::Value) -> Rules {
    serde_json::from_value(json!({"any": [{"all": of}]})).unwrap()
}

#[test]
fn a_filter_needs_only_the_keys() {
    let mut ui = Ui::new(Screen::Deals);
    let all = ui.s().db.deals.len();
    assert_eq!((ui.hits(), ui.holds()), (all, json!(null)));
    ui.ask("amou", "");
    // The rule waits for its value, so nothing changed yet.
    assert_eq!((ui.hits(), ui.holds()), (all, json!(null)));
    ui.keys("10,000");
    // It holds while the menu is open.
    assert!(ui.has("rules-menu"));
    let more = json!({"any": [{"all": [{"field": "cents", "is": "more", "value": 1_000_000.0}]}]});
    assert_eq!(ui.holds(), more);
    let rich = ui.s().db.deals.iter().filter(|d| d.cents > Some(1_000_000));
    let rich = rich.count();
    assert!(rich > 0 && rich < all);
    assert_eq!(ui.hits(), rich);
    assert!(ui.says(&format!("{rich} of {all} deals")));
    // The next question with the same number.
    ui.key(Key::Down);
    assert_eq!(ui.words(), ["Amount under 10,000"]);
    ui.key(Key::Enter);
    assert!(!ui.has("rules-menu") && ui.has("rule-chip-0-0"));
    assert!(ui.says("Amount under 10,000"));
    // A second one goes into the same group: both have to fit.
    let before = ui.hits();
    ui.ask("own", "me");
    ui.key(Key::Enter);
    ui.key(Key::Escape);
    assert_eq!(ui.words(), ["Amount under 10,000", "Owner: Me"]);
    assert!(ui.hits() < before);
    // The cross of a chip, then everything at once.
    ui.run(Do::Remove(0, 0));
    assert_eq!(ui.words(), ["Owner: Me"]);
    ui.run(Do::Clear);
    assert_eq!((ui.hits(), ui.has("rules-bar")), (all, false));
}

#[test]
fn days_are_asked_for_in_words() {
    for (typed, words) in [
        ("last 14 days", "Close date in the last 14 days"),
        ("next month", "Close date next month"),
        ("more than 30 days ago", "Close date more than 30 days ago"),
        ("before 1 March", "Close date before Mar 1"),
        ("1 to 15 March", "Close date between Mar 1 and Mar 15"),
        ("quarter", "Close date this quarter"),
    ] {
        let mut ui = Ui::new(Screen::Deals);
        ui.ask("close d", typed);
        ui.key(Key::Enter);
        assert_eq!(ui.words(), [words], "{typed}");
        assert_eq!(ui.words().len(), 1);
        assert!(!ui.has("rules-menu"), "{typed}");
    }
    // Without a word the usual ones are there, and the arrows try them out.
    let mut ui = Ui::new(Screen::Deals);
    ui.ask("close d", "");
    assert_eq!(ui.holds(), json!(null));
    ui.key(Key::Down);
    ui.key(Key::Down);
    assert_eq!(ui.words(), ["Close date in the last 7 days"]);
    // Its menu starts with what it asks, and the arrows go on from there.
    ui.key(Key::Enter);
    ui.run(Do::Edit(0, 0, "rule-chip-0-0".into()));
    assert!(ui.says("in the last 7 days"));
    ui.key(Key::Down);
    assert_eq!(ui.words(), ["Close date today"]);
    // Words that name no days change nothing, and closing drops a rule without a value.
    let mut ui = Ui::new(Screen::Deals);
    ui.ask("close d", "xyz");
    ui.key(Key::Escape);
    assert_eq!(ui.holds(), json!(null));
    assert!(!ui.has("rules-bar"));
}

#[test]
fn several_values_and_what_is_empty() {
    let mut ui = Ui::new(Screen::Companies);
    ui.ask("country", "DE, AT");
    let two = ui.holds()["any"][0]["all"][0].clone();
    assert_eq!(
        two,
        json!({"field": "country", "is": "contains", "value": ["DE", "AT"]})
    );
    assert_eq!(ui.words(), ["Country contains DE or AT"]);
    let fits =
        |c: &&std::sync::Arc<Rec<Company>>| matches!(c.country.as_deref(), Some("DE" | "AT"));
    assert_eq!(ui.hits(), ui.s().db.companies.iter().filter(fits).count());
    ui.key(Key::Enter);
    ui.run(Do::Clear);
    // A choice: two options, then everything but these, then also the empty ones.
    ui.ask("lifecycle", "customer");
    ui.key(Key::Enter);
    let customers = ui.hits();
    assert!(customers > 0);
    ui.run(Do::Not);
    assert_eq!(ui.words(), ["Lifecycle stage: not Customer"]);
    let others = ui.hits();
    ui.run(Do::OrEmpty);
    let all = ui.s().db.companies.len();
    assert_eq!(ui.hits(), all - customers);
    assert!(others <= all - customers);
}

#[test]
fn the_panel_has_groups_and_every_step_goes_back() {
    let mut ui = Ui::new(Screen::Contacts);
    ui.run(Do::Panel);
    assert!(ui.has("rules") && ui.has("rules-add-0"));
    ui.run(Do::Fields(Some(0), "rules-add-0".into()));
    ui.keys("lifecycle");
    ui.key(Key::Enter);
    ui.keys("customer");
    ui.key(Key::Enter);
    ui.key(Key::Escape);
    let one = ui.hits();
    // Another group is another way to fit.
    ui.run(Do::Fields(Some(1), "rules-add-1".into()));
    ui.keys("lifecycle");
    ui.key(Key::Enter);
    ui.keys("opport");
    ui.key(Key::Enter);
    ui.key(Key::Escape);
    let both = ui.hits();
    assert!(both > one, "{both} {one}");
    assert!(ui.has("rules-group-1") && ui.says("or"));
    ui.run(Do::CopyGroup(0));
    assert_eq!(ui.s().rule_groups(CrmKind::Contact).len(), 3);
    assert_eq!(ui.hits(), both);
    ui.run(Do::DropGroup(2));
    assert_eq!(ui.hits(), one);
    ui.run(Do::Back);
    assert_eq!(ui.hits(), both);
    let mut steps = 0;
    while ui.s().rules_back(CrmKind::Contact) {
        ui.run(Do::Back);
        steps += 1;
        assert!(steps < 10);
    }
    assert_eq!(ui.holds(), json!(null));
    // Escape closes the panel and not the list.
    ui.key(Key::Escape);
    assert!(!ui.has("rules"));
    assert_eq!(ui.s().screen, Screen::Contacts);
}

#[test]
fn a_view_puts_its_rules_in_and_a_new_one_is_saved() {
    let mut ui = Ui::new(Screen::Companies);
    let german = rules(json!([{"field": "country", "is": "is", "value": "DE"}]));
    ui.0.update(|s, _| filter::show(s, CrmKind::Company, None, Some(&german)));
    ui.settle();
    // What a view says is no change, and it can be changed like any other.
    assert_eq!(ui.words(), ["Country is DE"]);
    assert!(!filter::strayed(ui.s(), CrmKind::Company) && !ui.has("rules-save"));
    let turn = filter::turn(ui.s());
    ui.ask("employ", "20");
    ui.key(Key::Enter);
    assert!(filter::turn(ui.s()) > turn);
    assert!(ui.has("rules-save") && ui.has("rules-reset"));
    ui.run(Do::Reset);
    assert_eq!(ui.words(), ["Country is DE"]);
    ui.run(Do::Back);
    assert_eq!(ui.words(), ["Country is DE", "Employees over 20"]);

    let views = ui.s().db.crm_views.len();
    ui.run(Do::Save);
    assert_eq!(
        ui.s().crm.rules.name.text,
        "Country is DE, Employees over 20"
    );
    ui.run(Do::Private(false));
    ui.key(Key::Enter);
    let db = &ui.s().db;
    assert_eq!(db.crm_views.len(), views + 1);
    let view = db.crm_views.iter().last().unwrap();
    assert_eq!(view.name, "Country is DE, Employees over 20");
    assert_eq!(json!(view.visibility), json!("workspace"));
    assert_eq!(json!(view.is.rules), ui.holds());
    assert!(!filter::strayed(ui.s(), CrmKind::Company));
    // It is the view on screen now, so a change can go into it.
    let id = view.id.clone();
    ui.run(Do::Remove(0, 1));
    assert!(ui.has("rules-update"));
    ui.run(Do::Update);
    let view = ui.s().db.crm_views.iter().find(|v| v.id == id).unwrap();
    assert_eq!(view.is.rules.as_ref().unwrap().any[0].all.len(), 1);
    assert!(!ui.has("rules-update"));
}

/// A company that only some people see is no part of a view for everybody: not its ID, not its name.
#[test]
fn a_view_for_everybody_names_nothing_private() {
    let mut ui = Ui::new(Screen::Deals);
    let company = ui.s().db.companies[0].clone();
    let name = company.name.clone();
    ui.0.update(|s, _| {
        let hide = json!({"scope": "private"});
        let r = RecordId::new(CrmKind::Company, &*company.id);
        s.save_record("Hidden", &r, hide, None);
    });
    let both = rules(json!([
        {"field": "companies", "is": "any_of", "value": [company.id]},
        {"field": "cents", "is": "more", "value": 100_000},
    ]));
    ui.0.update(|s, _| filter::put(s, CrmKind::Deal, both));
    ui.settle();
    ui.run(Do::Save);
    let title = |ui: &Ui| ui.s().crm.rules.name.text.clone();
    assert!(title(&ui).contains(&name));
    ui.run(Do::Private(false));
    assert_eq!(title(&ui), "Amount over 1,000");
    assert!(ui.has("rules-kept-back"), "it says what stays here");
    ui.run(Do::Private(true));
    assert!(title(&ui).contains(&name) && !ui.has("rules-kept-back"));
    ui.run(Do::Private(false));
    ui.key(Key::Enter);
    let view = ui.s().db.crm_views.iter().last().unwrap().clone();
    assert_eq!(view.name, "Amount over 1,000");
    let said = json!(view.is).to_string();
    assert!(
        !said.contains(&company.id) && !said.contains(&name),
        "{said}"
    );
    assert_eq!(ui.words(), ["Amount over 1,000"], "the list shows the view");

    // An own title stays, and the view that is shared already does not get it later.
    let one = json!([{"field": "companies", "is": "any_of", "value": [company.id]}]);
    ui.0.update(|s, _| filter::put(s, CrmKind::Deal, rules(one)));
    ui.run(Do::Update);
    let now = ui.s().db.crm_views.iter().last().unwrap();
    assert_eq!(json!(now.is), json!(view.is));
    assert!(filter::strayed(ui.s(), CrmKind::Deal), "it is still here");
    ui.run(Do::Save);
    ui.0.update(|s, _| s.crm.rules.name = rune::TextEdit::new("Mine"));
    ui.run(Do::Private(false));
    assert_eq!(title(&ui), "Mine");
    ui.run(Do::Private(true));
    ui.key(Key::Enter);
    let own = ui.s().db.crm_views.iter().last().unwrap().clone();
    assert!(json!(own.is).to_string().contains(&company.id));

    // The same when a view that was private is shared.
    let lists = |ui: &mut Ui, act| ui.run(Act::Crm(CrmAct::Lists(act)));
    lists(&mut ui, crm_lists::Do::NameView(own.id.clone()));
    lists(&mut ui, crm_lists::Do::ViewPrivate(false));
    lists(&mut ui, crm_lists::Do::ViewNamed);
    let own = ui.s().db.crm_views.iter().find(|v| v.id == own.id).unwrap();
    assert_eq!(json!(own.visibility), json!("workspace"));
    assert!(!json!(own.is).to_string().contains(&company.id));
}

/// Back to a view without a filter: the number beside it is the one of the whole list.
#[test]
fn the_count_goes_back_with_the_filter() {
    let mut s = State::mock();
    let all = s.db.companies.len();
    let german = rules(json!([{"field": "country", "is": "is", "value": "DE"}]));
    filter::show(&mut s, CrmKind::Company, None, Some(&german));
    let (few, turn) = (filter::hits(&s, CrmKind::Company).0, filter::turn(&s));
    assert!(few < all);
    filter::show(&mut s, CrmKind::Company, None, None);
    assert_eq!(filter::hits(&s, CrmKind::Company), (all, all));
    assert!(filter::turn(&s) > turn);
}

/// The stages of the pipeline stand in their order, and typing finds one.
#[test]
fn a_deal_is_found_by_its_stage() {
    let mut ui = Ui::new(Screen::Deals);
    let stages = ui.s().db.pipelines[0].is.stages.clone();
    assert!(stages.len() > 3);
    ui.ask("stage", "");
    let sheet = filter::Sheet::Rule {
        group: 0,
        rule: 0,
        anchor: String::new(),
    };
    let rows = ui.s().rule_rows(&sheet);
    let names: Vec<&str> = rows.iter().map(|r| &*r.text).collect();
    let all: Vec<&str> = stages.iter().map(|x| &*x.name).collect();
    assert_eq!(names[..all.len()], all);
    ui.keys(&stages[2].name.to_lowercase());
    ui.key(Key::Enter);
    let there = ui
        .s()
        .db
        .deals
        .iter()
        .filter(|d| d.is.stage == stages[2].id);
    assert_eq!(ui.hits(), there.count());
}

/// The way back to a rule: its menu knows what it says.
#[test]
fn a_chip_opens_its_rule_again() {
    let mut ui = Ui::new(Screen::Deals);
    ui.ask("amount", "1,000 to 50,000");
    ui.key(Key::Enter);
    assert_eq!(ui.words(), ["Amount between 1,000 and 50,000"]);
    ui.run(Do::Edit(0, 0, "rule-chip-0-0".into()));
    assert_eq!(ui.s().crm.rules.text.text, "1,000 – 50,000");
    ui.key(Key::Escape);
    assert_eq!(ui.words(), ["Amount between 1,000 and 50,000"]);
}

/// Every field of every kind: its menu opens, says something, and what it makes is a rule that the
/// server takes.
#[test]
fn every_field_can_be_asked() {
    let screens = [
        Screen::Contacts,
        Screen::Companies,
        Screen::Deals,
        Screen::Tasks,
    ];
    for screen in screens {
        let mut s = State::mock();
        s.apply(Act::Go(screen));
        let of = screen.kind().unwrap();
        let menu = || Act::from(Do::Fields(None, filter::BUTTON.into()));
        s.apply(menu());
        let sheet = filter::Sheet::Field {
            group: None,
            anchor: filter::BUTTON.into(),
        };
        let fields: Vec<String> = s.rule_rows(&sheet).into_iter().map(|r| r.text).collect();
        assert!(fields.len() > 10, "{of:?}");
        for (n, name) in fields.iter().enumerate() {
            s.apply(Do::Clear.into());
            s.apply(menu());
            s.apply(Do::Row(n).into());
            assert_eq!(s.rule_edited(), Some((0, 0)), "{name}");
            let sheet = filter::Sheet::Rule {
                group: 0,
                rule: 0,
                anchor: String::new(),
            };
            let rows = s.rule_rows(&sheet);
            assert!(!rows.is_empty(), "{of:?} {name}");
            for at in 0..rows.len().min(6) {
                s.apply(menu());
                s.apply(Do::Clear.into());
                s.apply(menu());
                s.apply(Do::Row(n).into());
                s.apply(Do::Row(at).into());
                let now = filter::now(&s, of);
                let found = s.db.found(of, now, None, None, s.now());
                assert!(found.is_ok(), "{of:?} {name} {at}: {found:?}");
                for g in s.rule_groups(of) {
                    let said = s.rule_said(of, &g.all[0]);
                    assert!(!said.field.is_empty() && !said.rest.is_empty(), "{name}");
                    assert!(!said.whole().contains("no longer"), "{name}: {said:?}");
                }
            }
        }
    }
}

#[test]
fn a_rule_about_something_that_is_gone_shows_nothing_and_can_go() {
    let mut ui = Ui::new(Screen::Deals);
    let old = rules(json!([{"field": "fields.gone", "is": "is", "value": "x"}]));
    ui.0.update(|s, _| filter::show(s, CrmKind::Deal, None, Some(&old)));
    ui.run(Do::Panel);
    assert_eq!(ui.hits(), 0);
    assert_eq!(ui.words(), ["fields.gone: no longer there"]);
    ui.run(Do::Remove(0, 0));
    assert_eq!(ui.hits(), ui.s().db.deals.len());
}

/// The panel stands where the page of a record beside the list stands, and one of them is there.
#[test]
fn the_panel_and_an_open_record_take_turns() {
    let mut ui = Ui::new(Screen::Companies);
    ui.run(Do::Panel);
    let on = RecordId::new(CrmKind::Company, &*ui.s().db.companies[0].id);
    ui.run(Act::Crm(CrmAct::Peek(on)));
    assert!(ui.has("record") && !ui.has("rules"));
    ui.key(Key::Escape);
    assert!(!ui.has("record") && ui.has("rules"));
    // In a narrow window it takes the whole width.
    let mut ui = Ui::sized(Screen::Companies, (390.0, 844.0));
    ui.run(Do::Panel);
    let all = ui.0.elements();
    let panel = all.iter().find(|e| e.path.ends_with("rules")).unwrap();
    let [x, _, w, _] = panel.rect;
    assert!(x >= 0.0 && x + w <= 390.0, "{x} {w}");
}

/// Typing in a menu asks every record once for each letter, and drawing asks none.
#[test]
fn a_long_list_is_asked_once_for_each_change() {
    let mut s = State::mock();
    let one = s.db.contacts[0].clone();
    let many = (0..10_000).map(|n| {
        let mut c = (*one).clone();
        c.id = uuid::Uuid::from_u128(n + 1).to_string();
        c.name = format!("Person {n}");
        c.city = ["Bonn", "Köln", "Ulm"][n as usize % 3].into();
        std::sync::Arc::new(c)
    });
    s.db.contacts.extend(many);
    s.apply(Act::Go(Screen::Contacts));
    let koeln = rules(json!([{"field": "city", "is": "is", "value": "koln"}]));
    filter::show(&mut s, CrmKind::Contact, None, Some(&koeln));
    let first = std::time::Instant::now();
    assert!(filter::hits(&s, CrmKind::Contact).0 >= 3333);
    let first = first.elapsed();
    let again = std::time::Instant::now();
    for _ in 0..1000 {
        filter::hits(&s, CrmKind::Contact);
    }
    let again = again.elapsed() / 1000;
    println!("first {first:?}, again {again:?}");
    assert!(again * 50 < first, "first {first:?}, again {again:?}");
    let value = RuleValue::Yesno(true);
    assert_eq!(json!(value), json!(true));
}
