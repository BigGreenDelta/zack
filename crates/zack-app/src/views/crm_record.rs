//! An open customer, in the panel of an issue: its name and facts, what comes next, its people, what
//! happened, and the box to write in.
use super::crm::{LATER, stage_ring};
use super::inspector::{self, chip_in, empty_chip, entry, happened, line, prop_chip, section_with};
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::model::{Company, Contact, CrmKind, Customer, Direction, Note, NoteKind, RecordId, St};
use crate::state::crm_field as field;
use crate::state::crm_lists;
use crate::state::crm_merge;
use crate::state::crm_record::{Adding, Do, Write, field_icon, read_plan, typeable};
use crate::state::{Act, Prop, State};
use rune::{El, TextStyle, col, row, text_input};
use zack_i18n::worded;
use zack_proto::crm_fields::{Holds, Known};

/// So many steps or people are there at once. The rest is one press away.
const FEW: usize = 5;

pub(super) fn view(s: &State) -> Option<El> {
    let t = &s.t;
    let r = s.record()?;
    let c = s.db.customer_at(&r.id)?;
    let more = icon_button(t, &icons::MORE, t!("contacts.more"), Do::Menu.into());
    let more = actions::menu(more.key("record-more"), On::Customers(vec![r.id.clone()]));
    let head = head(t)
        .children(lock(t, s.db.is_private_customer(&r)))
        .child(gap())
        .child(more)
        .child(inspector::close(t));
    let body = scroll(&format!("inspector-{}", r.id))
        .px(24.0)
        .pt(20.0)
        .pb(24.0)
        .child(inspector::title(s))
        .child(chips(s, &c))
        .child(steps(s, &c))
        .child(people(s, &c))
        .child(history(s, &c));
    let x = &s.crm.record;
    let hint = match s.asks_why() {
        true => t!("crm_box.why"),
        false => t!("crm_box.what"),
    };
    // It says what is written down, and most of the time that is a note.
    let kind = row()
        .key("record-write")
        .h(24.0)
        .ml(-6.0)
        .px(6.0)
        .gap(4.0)
        .items_center()
        .radius(4.0)
        .hover_fill(t.hover)
        .child(txt(x.write.name(), BODY, t.ink2))
        .child(ic(&icons::DOWN, 12.0, t.ink3))
        .role("button")
        .label(t!("crm_box.kind", kind = x.write.name()))
        .on_press(on(Do::WriteMenu.into()));
    let foot = inspector::foot(s, Some(focusable(kind, t)), hint, then(s));
    let label = c.name().to_owned();
    Some(inspector::drawer(s, "inspector", label, [head, body, foot]))
}
/// What comes after it. As soon as somebody writes, the line for it is there.
fn then(s: &State) -> Option<El> {
    let (t, x) = (&s.t, &s.crm.record);
    let some = |e: &rune::TextEdit| !e.text.trim().is_empty();
    let shown = some(&s.comment) || some(&x.then) || x.then.focused;
    if !shown && x.write != Write::Unreached {
        return None;
    }
    let input = text_input(&x.then, BODY)
        .key("record-then")
        .label(t!("contacts.next_step"))
        .placeholder(t!("crm_box.then"), t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.record.then)
        .on_submit(on(Act::Comment));
    // What stands here becomes the next step above, and looks like one.
    let e = field_after(t, Some(ring(t, St::Todo)), input, x.then.focused).mt(6.0);
    Some(e.children(planned(s, &x.then.text)))
}
/// The day and the time that were read out of the line.
fn planned(s: &State, text: &str) -> Option<El> {
    let (_, day, time) = read_plan(text, s.today());
    let day = s.say_weekday(day.filter(|_| !text.trim().is_empty())?);
    let time = time.map(|time| time.format(", %H:%M").to_string());
    Some(tag(&s.t, &format!("{day}{}", time.unwrap_or_default())))
}

// ── Facts ──────────────────────────────────────────────────────────────────

fn chips(s: &State, c: &Customer) -> El {
    let t = &s.t;
    let main = c.main();
    let ids = vec![main.id.clone()];
    let menu = |p: Prop, name: &str, g: El, l: &str| {
        let key = format!("prop-{p:?}");
        let (name, act) = (format!("{name}: {l}"), Act::PropMenu(p, ids.clone()));
        match l.is_empty() {
            true => empty_chip(s, key, name.clone(), g, t!("crm_box.owner"), act),
            false => prop_chip(s, key, name, g, l, act),
        }
    };
    let stage = c.stage.map_or(t!("crm_table.without"), |x| &x.name);
    let ring = stage_ring(s, c.stage);
    let owner = c.owner(&s.db);
    let who = match owner.is_empty() {
        true => ic(&icons::USER, 14.0, t.ink3),
        false => badge(s, &owner),
    };
    let mut e = row()
        .flex_wrap()
        .gap(6.0)
        .child(menu(Prop::Status, t!("crm_rules.stage"), ring, stage))
        .child(menu(Prop::Who, t!("crm_box.owner"), who, s.db.name(&owner)));
    if let Some(p) = s.db.project(&c.project(&s.db)) {
        let name = t!("actions.project");
        e = e.child(menu(Prop::Project, name, bead(t, p.bead), &p.name));
    }
    // What is known of a person stands with the person.
    let firm = c.firm.map(|f| RecordId::new(CrmKind::Company, &*f.id));
    let deal = c.deal.map(|_| main.clone());
    let on = deal.into_iter().chain(firm);
    let mut all: Vec<(u8, El)> = on.flat_map(|on| facts(s, &on)).collect();
    let labels: Vec<_> = s.labels_of(c).iter().map(|l| &*l.name).collect();
    if !labels.is_empty() {
        let act = crm_lists::Do::Ask("labels", ids.clone()).into();
        let g = ic(&icons::TAG, 14.0, t.ink3);
        let name = format!("{}: {}", t!("linear-edit.labels"), labels.join(", "));
        let labels = labels.join(", ");
        all.push((2, prop_chip(s, "prop-Labels".into(), name, g, &labels, act)));
    }
    all.sort_by_key(|x| x.0);
    let fixed = all.iter().take_while(|x| x.0 == 0).count();
    let more = rest(s, Adding::Fact, all.len() - fixed);
    all.truncate(fixed + few(s, Adding::Fact, all.len() - fixed));
    e = e.children(all.into_iter().map(|x| x.1)).children(more);
    e = e.children(adding(
        s,
        Adding::Fact,
        t!("crm_field.new"),
        t!("crm_field.hint"),
    ));
    let plus = icon_button(t, &icons::PLUS, t!("linear-edit.all_properties"), {
        Do::Plus(main).into()
    });
    let e = e.child(plus.size(26.0, 26.0).key("prop-more")).key("props");
    col().mt(14.0).child(e)
}
/// Each with its place: the amount and what somebody types in, the team's own fields, the others, and
/// last what seldom changes what one does.
fn facts(s: &State, r: &RecordId) -> Vec<(u8, El)> {
    let t = &s.t;
    let data = s.record_data(r).unwrap_or_default();
    let own = s.record_fields(r.kind);
    let typing = s.crm.record.typing(r);
    let mut all = vec![];
    for f in s.facts(r, &own, true) {
        let key = f.name();
        // The number of a firm stands with its people.
        if key == "phone" {
            continue;
        }
        if typing == Some(&*key) {
            all.push((0, typed(s, &f)));
            continue;
        }
        let place = match &*key {
            "cents" => 0,
            "close_on" => 3,
            key if key.starts_with("fields.") => 1,
            _ => 2,
        };
        let said = s.fact_said(&f, &data);
        // Money, a page and an address say themselves what they are.
        let plain = matches!(&*key, "cents" | "website" | "domain" | "address");
        let label = format!("{}: {said}", field::name(&f));
        let said = cut(said.trim_start_matches("https://"), META_M, t.ink2);
        let name = (!plain).then(|| txt(field::name(&f), META_M, t.ink3));
        let said = row().gap(5.0).min_w(0.0).children(name).child(said);
        let act = Do::Edit(r.clone(), key.clone().into_owned()).into();
        let key_ = format!("field-{key}");
        // The team's own have no picture of their own.
        let mark = (place != 1).then(|| ic(field_icon(&key), 14.0, t.ink3));
        let chip = chip_in(s, key_, label, mark, said, act);
        all.push((place, chip.max_w(280.0)));
    }
    // One that says nothing yet stands there as soon as somebody types in it.
    let new = s.facts(r, &own, false);
    let new = new.iter().find(|f| typing == Some(&*f.name()));
    all.extend(
        new.filter(|f| f.name() != "phone")
            .map(|f| (0, typed(s, f))),
    );
    all
}
/// The chip somebody types in.
fn typed(s: &State, f: &Known) -> El {
    let t = &s.t;
    row()
        .key("field-typed")
        .h(26.0)
        .min_w(180.0)
        .px(9.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.accent.mark)
        .child(input(s, f, META_M).grow(1.0).min_w(0.0))
}
/// The one field that is open at a time.
fn input(s: &State, f: &Known, style: TextStyle) -> El {
    let of = f.name().into_owned();
    text_input(&s.crm.record.text, style)
        .key("record-field")
        .label(field::name(f))
        .placeholder(field::name(f), s.t.ink3)
        .color(s.t.ink)
        .on_edit(|s: &mut State| &mut s.crm.record.text)
        .on_submit(|s: &mut State, tx| {
            tx.instant();
            s.run(Do::Typed.into(), tx);
            if s.crm.record.open_field().is_none() {
                tx.blur();
            }
        })
        .on_focus_change(move |s: &mut State, there, _| {
            // The caret may be in the next field already.
            if !there && s.crm.record.open_field() == Some(&*of) {
                s.commit_inspector();
            }
        })
}

// ── What comes next, and who is there ──────────────────────────────────────

fn plus(s: &State, what: Adding, name: &str) -> El {
    let e = icon_button(&s.t, &icons::PLUS, name, Do::New(what).into());
    e.key(format!("add-{what:?}")).size(24.0, 24.0).mr(-5.0)
}
/// The line at the end of a section, while somebody adds to it.
fn adding(s: &State, what: Adding, name: &str, hint: &str) -> Option<El> {
    let (t, x) = (&s.t, &s.crm.record);
    let input = text_input(&x.line, BODY)
        .key("record-line")
        .label(name)
        .placeholder(hint, t.ink3)
        .color(t.ink)
        .on_edit(|s: &mut State| &mut s.crm.record.line)
        .on_submit(on(Do::Added.into()))
        .on_focus_change(move |s: &mut State, on, _| {
            let x = &mut s.crm.record;
            // Left empty, it goes. Typed text stays.
            if !on && x.adding == Some(what) && x.line.text.trim().is_empty() {
                x.adding = None;
            }
        });
    let e = field(t, input, x.line.focused).key("record-adding").mt(4.0);
    let day = (what == Adding::Step).then(|| planned(s, &x.line.text));
    (x.adding == Some(what)).then(|| e.children(day.flatten()))
}
/// Says how many more there are, and shows them.
fn rest(s: &State, what: Adding, all: usize) -> Option<El> {
    let t = &s.t;
    let shown = s.crm.record.all.contains(&what);
    let most = most(what);
    let words = match shown {
        true => t!("crm_app.less").to_string(),
        false if what == Adding::Person => tn!("crm_box.more_people", all.checked_sub(most)?),
        false => tn!("crm_box.more", all.checked_sub(most)?),
    };
    let e = ghost(t, &words, t.ink3, Do::All(what).into());
    let e = e.key(format!("all-{what:?}"));
    let e = if what == Adding::Fact { e } else { e.ml(-8.0) };
    (all > most).then(|| row().min_h(26.0).items_center().child(e))
}
/// Of the facts only the stage, the person in charge, the project and the amount are there at once.
fn most(what: Adding) -> usize {
    if what == Adding::Fact { 0 } else { FEW }
}
fn few(s: &State, what: Adding, all: usize) -> usize {
    match s.crm.record.all.contains(&what) {
        true => all,
        false => most(what).min(all),
    }
}
fn count(n: usize) -> String {
    if n > FEW {
        n.to_string()
    } else {
        String::new()
    }
}
fn steps(s: &State, c: &Customer) -> El {
    let t = &s.t;
    let all = c.steps(&s.db);
    let (what, name) = (Adding::Step, t!("crm_app.new_task"));
    let rows = all.iter().take(few(s, what, all.len())).map(|i| {
        line(s, &i.id)
            .key(format!("step-{}", i.id))
            .child(issue_ring(t, i))
            .child(cut(&i.title, BODY, t.ink))
            .child(gap())
            .children(i.due.as_ref().map(|d| due_text(s, d, META)))
            .children((!i.who.is_empty()).then(|| badge(s, &i.who)))
    });
    let none = all.is_empty() && s.crm.record.adding != Some(what);
    let none = none.then(|| txt(t!("crm_table.no_next_step"), BODY, t.ink3));
    let title = t!("crm_box.steps");
    section_with(s, title, &count(all.len()), Some(plus(s, what, name)))
        .children(rows)
        .children(none)
        .children(rest(s, what, all.len()))
        .children(adding(s, what, name, t!("crm_box.step_hint")))
}
fn people(s: &State, c: &Customer) -> El {
    let (what, name) = (Adding::Person, t!("crm_box.new_person"));
    let n = c.people.len();
    let rows = c.people.iter().take(few(s, what, n));
    let rows = rows.flat_map(|p| person(s, p));
    // Somebody alone who is no deal has nobody beside them.
    let may = c.firm.is_some() || c.deal.is_some();
    let plus = may.then(|| plus(s, what, name));
    section_with(s, t!("crm_box.people"), &count(n), plus)
        .children(rows)
        .children(c.firm.and_then(|f| main_line(s, f)))
        .children(rest(s, what, n))
        .children(adding(s, what, name, t!("crm_box.person_hint")))
}
/// One press calls the number.
fn call(s: &State, id: &str, name: &str, number: &str) -> El {
    let digits = number.chars().filter(|c| c.is_ascii_digit() || *c == '+');
    let act = Act::OpenUrl(format!("tel:{}", digits.collect::<String>()));
    let say = t!("crm_box.call", name = name);
    icon_button(&s.t, &icons::PHONE, &say, act).key(format!("call-{id}"))
}
/// What stands below the people: the number of the firm itself.
fn main_line(s: &State, firm: &Company) -> Option<El> {
    let t = &s.t;
    let id = firm.id.to_string();
    let r = RecordId::new(CrmKind::Company, &*id);
    if s.crm.record.typing(&r) == Some("phone") {
        let f = field::find(CrmKind::Company, "phone", &[])?;
        return Some(row().h(32.0).child(typed(s, &f)));
    }
    let number = firm.phone.as_deref().filter(|x| !x.is_empty())?;
    let name = row()
        .h(32.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(txt(t!("crm_box.main_line"), BODY, t.ink3))
        .child(gap())
        .child(txt(number, num(META), t.ink3))
        .role("button")
        .label(format!("{}: {number}", t!("crm_box.main_line")))
        .on_press(on(Do::Edit(r, "phone".into()).into()));
    let e = person_row(s, "main").child(focusable(name.key("main-line"), t));
    Some(e.child(call(s, &id, &firm.name, number)))
}
fn person_row(s: &State, id: &str) -> El {
    row()
        .key(format!("person-row-{id}"))
        .mx(-8.0)
        .pl(8.0)
        .pr(3.0)
        .gap(4.0)
        .items_center()
        .radius(6.0)
        .hover_fill(s.t.hover)
}
/// Somebody, with one press to call and to write. A press on the name shows everything there is.
fn person(s: &State, p: &Contact) -> Vec<El> {
    let t = &s.t;
    let open = s.crm.record.who.as_ref() == Some(&p.id);
    let phone = [&p.phone, &p.mobile].into_iter().find(|x| !x.is_empty());
    let call = phone.map(|x| call(s, &p.id, &p.name, x));
    let mail = (!p.email.is_empty()).then(|| {
        let say = t!("crm_box.write", name = p.name);
        let act = Act::OpenUrl(format!("mailto:{}", p.email));
        icon_button(t, &icons::MAIL, &say, act).key(format!("mail-{}", p.id))
    });
    let name = row()
        .key(format!("person-{}", p.id))
        .h(32.0)
        .grow(1.0)
        .min_w(0.0)
        .gap(8.0)
        .items_center()
        .child(cut(&p.name, BODY, t.ink))
        .children(lock(t, p.private))
        .child(cut(&p.role, BODY, t.ink3).shrink_by(LATER))
        .child(gap())
        .children(phone.map(|x| txt(x, num(META), t.ink3)))
        .role("button")
        .label(&*p.name)
        .expanded(open)
        .on_press(on(Do::Who(p.id.clone()).into()));
    let e = person_row(s, &p.id)
        .child(focusable(name, t))
        .children(call)
        .children(mail);
    let more = open.then(|| about(s, p));
    std::iter::once(e).chain(more).collect()
}
/// Everything about a person, each in a line. A press changes it where it stands.
fn about(s: &State, p: &Contact) -> El {
    let t = &s.t;
    let r = RecordId::new(CrmKind::Contact, &*p.id);
    let data = s.record_data(&r).unwrap_or_default();
    let own = s.record_fields(CrmKind::Contact);
    let typing = s.crm.record.typing(&r);
    let name = field::find(CrmKind::Contact, "name", &own);
    let mut all: Vec<Known> = name.into_iter().collect();
    all.extend(s.facts(&r, &own, true));
    let new = s.facts(&r, &own, false).into_iter();
    all.extend(new.filter(|f| typing == Some(&*f.name())));
    let lines = all.into_iter().map(|f| {
        let (key, label) = (f.name().into_owned(), field::name(&f));
        let e = row().min_h(28.0).gap(8.0).items_center();
        let e = e.child(cut(label, META, t.ink3).w(92.0).min_w(92.0));
        if typing == Some(&*key) {
            let e_ = field(t, input(s, &f, BODY), s.crm.record.text.focused);
            return e.child(e_.min_h(28.0).px(7.0).grow(1.0).min_w(0.0));
        }
        let said = match f.holds() {
            Holds::Yesno => t!("crm_app.yes").to_string(),
            _ => s.fact_said(&f, &data),
        };
        let words = match said.is_empty() {
            true => txt(t!("contacts.empty"), BODY, t.ink3),
            false if typeable(&f) => cut(&*said, num(BODY), t.ink),
            false => para(&*said, BODY, t.ink),
        };
        let act = Do::Edit(r.clone(), key.clone()).into();
        let press = row()
            .key(format!("field-{key}"))
            .min_h(28.0)
            .px(8.0)
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .child(words.min_w(0.0))
            .role("button")
            .label(format!("{label}: {said}"))
            .on_press(on(act));
        e.child(focusable(press, t))
    });
    let plus = icon_button(t, &icons::PLUS, t!("linear-edit.all_properties"), {
        Do::Plus(r.clone()).into()
    });
    let away = Do::Away(p.id.clone()).into();
    let away = ghost(t, t!("contacts.remove"), t.ink3, away).key("person-away");
    let same = crm_merge::does(crm_merge::Do::With(r.clone()));
    let same = ghost(t, t!("crm_bring.merge_with_row"), t.ink3, same).key("person-merge");
    let end = row().ml(-6.0).items_center().child(plus.key("person-more"));
    let e = col().key(format!("about-{}", p.id)).pl(12.0).mb(6.0);
    let e = e.border_sides([0.0, 0.0, 0.0, 1.0], t.line);
    e.children(lines)
        .child(end.child(gap()).child(same).child(away))
}

// ── What happened ──────────────────────────────────────────────────────────

/// What somebody wrote down and what happened to the deal, newest first.
fn history(s: &State, c: &Customer) -> El {
    let t = &s.t;
    let notes = s.timeline(c);
    let (shown, more) = s.past_shown(notes.len());
    let said: Vec<String> = notes.iter().map(|n| n.at.to_rfc3339()).collect();
    let words = notes.iter().take(shown).map(|n| (Some(n.at), note(s, n)));
    let time = |at: &str| at.parse::<chrono::DateTime<chrono::Utc>>().ok();
    let past = s.past_lines(&said).into_iter();
    let past = past.map(|l| (time(&l.at), happened(s, l)));
    let mut all: Vec<_> = words.chain(past).collect();
    // Without the lines of a server it is at least known since when the deal stands where it does.
    if s.past.events.is_empty()
        && let Some((d, x)) = c.deal.zip(c.stage)
    {
        let words = txt(
            t!("crm_box.in_stage", stage = x.name.to_string()),
            BODY,
            t.ink2,
        );
        let at = d.stage_since;
        let e = entry(s, stage_ring(s, Some(x)), words, None, &s.since(Some(at)));
        all.push((Some(at), e));
    }
    all.sort_by_key(|x| (x.0.is_some(), std::cmp::Reverse(x.0)));
    let more = (more || s.past.more).then(|| {
        let e = ghost(t, t!("linear-edit.show_earlier"), t.ink2, Do::Older.into());
        row().ml(-8.0).pt(6.0).child(e.key("past-earlier"))
    });
    let failed = s.past.failed || s.crm.record.failed();
    let failed = failed.then(|| {
        let words = t!("linear-edit.what_happened_before_cannot_be_loaded");
        para(words, BODY, t.ink3).py(6.0)
    });
    section_with(s, t!("inspector.activity"), "", None)
        .children(all.into_iter().map(|x| x.1))
        .children(failed)
        .children(more)
}
fn note(s: &State, n: &Note) -> El {
    let t = &s.t;
    let unreached = ["no_answer", "busy", "voicemail", "wrong_number"];
    let kind = match n.kind {
        NoteKind::Note => "",
        NoteKind::Call if unreached.contains(&&*n.outcome) => Write::Unreached.name(),
        NoteKind::Call => Write::Call.name(),
        NoteKind::Email => t!("crm_app.mail"),
        NoteKind::Meeting => Write::Meeting.name(),
    };
    let theirs = n.kind == NoteKind::Email && n.direction == Some(Direction::In);
    let from = theirs.then(|| {
        let all = &s.db.contacts;
        let known = all.iter().find(|c| c.email.eq_ignore_ascii_case(&n.from));
        known.map_or(n.from.clone(), |c| c.name.clone())
    });
    let who = from.filter(|f| !f.is_empty());
    let mark = match who {
        Some(_) => ic(&icons::MAIL, 14.0, t.ink3),
        None => badge(s, &n.who),
    };
    let name = who.unwrap_or_else(|| s.db.name(&n.who).into());
    let top = row()
        .gap(8.0)
        .items_center()
        .child(cut(name, MEDIUM, t.ink))
        .child(txt(kind, META, t.ink3));
    let mut words = col().child(top);
    // A call without words has its kind as the title, which stands there already.
    if !n.title.is_empty() && n.title != kind && !(n.text.is_empty() && !kind.is_empty()) {
        words = words.child(para(&n.title, BODY, t.ink));
    }
    let x = &s.crm.record;
    if x.fix.as_ref() == Some(&n.id) {
        let input = text_input(&x.words, BODY)
            .key("record-fix")
            .label(t!("contacts.text_of_the_note"))
            .color(t.ink)
            .on_edit(|s: &mut State| &mut s.crm.record.words)
            .on_submit(|s: &mut State, tx| {
                s.commit_inspector();
                tx.blur();
            });
        let input = field(t, lines(input, 280.0), x.words.focused).py(7.0);
        words = words.child(input.mt(4.0).children(caps(t, "cmd ret", false)));
    } else if !n.text.is_empty() {
        words = words.child(super::files::said(s, &n.text));
    }
    let more = s.db.notes.by_id(&n.id).is_some().then(|| {
        let act = Do::More(n.id.clone()).into();
        icon_button(t, &icons::MORE, t!("crm_app.entry_menu"), act)
            .size(20.0, 20.0)
            .group_opacity(0.0, 1.0)
            .key(format!("entry-more-{}", n.id))
    });
    let at = s.since(Some(n.at));
    let label = format!("{kind} {}", worded(&at));
    let e = entry(s, mark, words, more, &at).hover_group();
    e.key(format!("entry-{}", n.id))
        .role("article")
        .label(label)
}
