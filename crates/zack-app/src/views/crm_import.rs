//! Everything from another program, once, on one page: files or a key, what comes in and what is
//! unclear, the run, and the way back.
use super::Room;
use super::crm::{callout, copy_it, picker};
use super::widgets::*;
use crate::icons;
use crate::state::crm_import::{
    Do, HOST, RIGHTS, Unclear, choose, column_key, does, field_name, glyph, kind_name, percent,
    person_key, why_not,
};
use crate::state::{Act, Screen, State};
use rune::{El, Tx, col, el, row};
use std::path::PathBuf;
use zack_i18n::{number, worded};
use zack_proto::{
    ImportColumn, ImportCount, ImportKind, ImportPerson, ImportProblem, ImportRun, ImportSource,
    ImportState, ImportStep,
};

const WIDTH: f32 = 680.0;
const HUBSPOT: &str = "https://app.hubspot.com/";

/// The button that an empty list offers.
pub(super) fn offer(s: &State) -> El {
    let to = Act::Go(Screen::CrmImport);
    let icon = Some(&icons::ARROWDOWN);
    button(&s.t, Kind::Secondary, icon, t!("crm_bring.import"), "", to)
}
/// The line in the sidebar while an import goes on, so it is not forgotten.
pub(super) fn going(s: &State) -> Option<El> {
    let t = &s.t;
    let run = s.crm.import.going()?;
    let what = state_name(run.state);
    let e = row()
        .key("crm-going")
        .h(28.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .hover_fill(t.hover)
        .child(ic(&icons::ARROWDOWN, 14.0, t.ink3))
        .child(cut(what, META, t.ink2).grow(1.0))
        .children(far(s, run).map(|p| txt(format!("{p}%"), num(META), t.ink3)))
        .role("button")
        .label(what)
        .on_press(on(Act::Go(Screen::CrmImport)));
    Some(focusable(e, t))
}
/// How far it is. None while Zack only reads: "0%" would say that nothing happens.
fn far(s: &State, run: &ImportRun) -> Option<u32> {
    match s.crm.import.uploading() {
        Some((done, all)) => (all > 0).then(|| (done * 100 / all) as u32),
        None => percent(run).filter(|p| *p > 0 || run.state != ImportState::Reading),
    }
}
fn state_name(state: ImportState) -> &'static str {
    match state {
        ImportState::Reading => t!("crm_bring.reading"),
        ImportState::Ready => t!("crm_bring.ready"),
        ImportState::Writing => t!("crm_bring.importing"),
        ImportState::Done => t!("crm_bring.done"),
        ImportState::Stopped => t!("crm_bring.stopped"),
        ImportState::Failed => t!("crm_bring.stuck"),
        ImportState::Undoing => t!("crm_bring.taking_back"),
        ImportState::Undone => t!("crm_bring.undone"),
    }
}

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let here = &s.crm.import;
    let run = here.run();
    let new = run.map(|_| {
        let words = t!("crm_bring.another");
        ghost(t, words, t.ink2, does(Do::Start)).key("bring-another")
    });
    let body = match run {
        Some(run) => page(s, run),
        None if here.starting() => vec![title(s, t!("crm_bring.reading"), "")],
        None => first(s),
    };
    let failed = here.failed.as_ref().map(|why| {
        let words = t!("mod.try_again");
        let again = button(t, Kind::Secondary, None, words, "", does(Do::Again));
        let again = here.can_retry().then_some(again);
        callout(t, ic(&icons::WARN, 14.0, t.needs.ink), why, again).key("bring-failed")
    });
    let inner = col().w(room.list().min(WIDTH)).px(16.0).py(24.0).gap(20.0);
    let inner = inner.children(failed).children(body);
    let all = col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(
            t,
            t!("crm_bring.import"),
            vec![],
            new.into_iter().collect(),
        ))
        .child(scroll("bring").child(inner))
        .children(run.and_then(|r| below(s, r)));
    // Files can come as long as nothing is written, one after the other as well.
    if here.busy() || run.is_some_and(|r| !more_files(s, r)) {
        return all;
    }
    let all = all
        .on_drop_files(|s: &mut State, files: &[PathBuf], tx| {
            tx.instant();
            s.apply(does(Do::Add(files.to_vec())));
        })
        .on_drop_hover(|s: &mut State, over, tx| {
            tx.instant();
            s.apply(does(Do::Over(over)));
        });
    match here.over {
        true => super::adding::drop_here(t, all, &icons::PAGE, t!("crm_bring.drop").into()),
        false => all,
    }
}
fn more_files(s: &State, run: &ImportRun) -> bool {
    run.state == ImportState::Ready && !s.crm.import.files.is_empty()
}
fn choose_files(s: &State, words: &str) -> El {
    let icon = Some(&icons::PAGE);
    let press = |_: &mut State, tx: &mut Tx| choose(tx);
    button_press(&s.t, Kind::Secondary, icon, words, "", press).key("bring-choose")
}
fn title(s: &State, title: &str, under: &str) -> El {
    let under = (!under.is_empty()).then(|| para(under, BODY, s.t.ink3));
    let title = txt(title, TITLE, s.t.ink).role("heading");
    col().gap(4.0).child(title).children(under)
}

// ── Files or a key ────────────────────────────────────────────────────────

fn first(s: &State) -> Vec<El> {
    let t = &s.t;
    let here = &s.crm.import;
    let drop = col()
        .key("bring-drop")
        .py(32.0)
        .px(16.0)
        .gap(12.0)
        .items_center()
        .radius(10.0)
        .border(1.0, t.line2)
        .child(para(t!("crm_bring.drop"), BODY, t.ink2).align(rune::Align::Center))
        .child(choose_files(s, t!("crm_bring.choose")));
    let (words, act) = match here.key {
        Some(_) => (t!("crm_bring.look"), Do::Hubspot),
        None => (t!("crm_bring.connect"), Do::How),
    };
    let go = button(t, Kind::Secondary, None, words, "", does(act)).key("bring-hubspot");
    let hubspot = row()
        .gap(12.0)
        .items_center()
        .child(
            para(t!("crm_bring.or_hubspot"), BODY, t.ink2)
                .grow(1.0)
                .w(0.0)
                .min_w(0.0),
        )
        .child(go);
    let how = here.how && here.key.is_none();
    let runs = here.runs.iter().take(12).map(|run| earlier(s, run));
    let earlier = (!here.runs.is_empty()).then(|| {
        let title = table_title(t, t!("crm_bring.earlier")).px(0.0);
        col().child(title).children(runs)
    });
    let mut all = vec![drop, hubspot];
    all.extend(how.then(|| how_to(s)));
    all.extend(earlier);
    all
}
/// How to get a key, in three steps. The page sees by itself when it is there.
fn how_to(s: &State) -> El {
    let t = &s.t;
    let quiet = |words, act| button(t, Kind::Quiet, None, words, "", act);
    let step = |words: &str, more: Vec<El>| {
        let more = row().gap(4.0).flex_wrap().items_center().children(more);
        col().gap(6.0).child(para(words, BODY, t.ink)).child(more)
    };
    let word = |words: &'static str| {
        let e = row()
            .key(format!("bring-copy-{words}"))
            .h(24.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .fill(t.plate)
            .hover_fill(t.hover)
            .child(txt(words, MONO, t.ink2))
            .child(ic(&icons::COPY, 12.0, t.ink3))
            .role("button")
            .label(t!("crm_bring.copy", words = words))
            .on_press(copy_it(words.into()));
        focusable(e, t)
    };
    let to_hubspot = quiet(t!("crm_bring.open_hubspot"), Act::OpenUrl(HUBSPOT.into())).ml(-10.0);
    let to_keys = quiet(t!("crm_bring.open_keys"), Act::AddKey);
    let rights = RIGHTS.into_iter().map(word).collect();
    col()
        .key("bring-how")
        .gap(16.0)
        .child(step(t!("crm_bring.make_key"), vec![to_hubspot]))
        .child(step(t!("crm_bring.give_rights"), rights))
        .child(step(t!("crm_bring.store_key"), vec![word(HOST), to_keys]))
}
/// A line of a list on this page.
fn line(s: &State) -> El {
    let e = row().min_h(40.0).py(6.0).gap(10.0).items_center();
    e.border_sides([0.0, 0.0, 1.0, 0.0], s.t.line)
}
fn earlier(s: &State, run: &ImportRun) -> El {
    let t = &s.t;
    let day = worded(&run.at.format("%b %-d").to_string()).into_owned();
    let name = source_name(s, run);
    let e = line(s)
        .key(format!("bring-run-{}", run.id))
        .hover_fill(t.hover)
        .child(txt(day, num(BODY), t.ink3))
        .child(cut(&name, BODY, t.ink).grow(1.0).min_w(0.0))
        .child(txt(state_name(run.state), META, t.ink2))
        .role("button")
        .label(format!("{name}, {}", state_name(run.state)))
        .on_press(on(does(Do::Show(run.id))));
    focusable(e, t)
}
fn source_name(s: &State, run: &ImportRun) -> String {
    let here = &s.crm.import;
    let mine = here.on == Some(run.id) && !here.files.is_empty();
    let from = match run.source {
        ImportSource::Hubspot => "HubSpot".into(),
        ImportSource::Csv if mine => {
            let all: Vec<&str> = here.files.iter().map(|f| &*f.file).collect();
            return all.join(", ");
        }
        ImportSource::Csv => t!("crm_bring.files").to_owned(),
    };
    match run.account.as_deref().filter(|a| !a.is_empty()) {
        Some(account) => format!("{from} · {account}"),
        None => from,
    }
}

// ── A run ─────────────────────────────────────────────────────────────────

fn page(s: &State, run: &ImportRun) -> Vec<El> {
    use ImportState::*;
    let t = &s.t;
    let name = source_name(s, run);
    let head = match run.state {
        Reading => title(s, t!("crm_bring.reading"), &name),
        Ready => title(s, t!("crm_bring.preview_title"), &name),
        Writing => title(s, t!("crm_bring.importing"), t!("crm_bring.go_on_working")),
        Undoing => title(
            s,
            t!("crm_bring.taking_back"),
            t!("crm_bring.go_on_working"),
        ),
        Done => title(s, t!("crm_bring.done"), &name),
        Stopped => title(s, t!("crm_bring.stopped"), &name),
        Failed => title(s, t!("crm_bring.stuck"), &name),
        Undone => title(s, t!("crm_bring.undone"), t!("crm_bring.undone_text")),
    };
    let mut all = vec![head];
    all.extend(matches!(run.state, Reading | Writing | Undoing).then(|| {
        let done = far(s, run).unwrap_or(0).min(100);
        let part = |n: u32| el().h(4.0).grow(n as f32).w(0.0).min_w(0.0);
        let bar = row().h(4.0).fill(t.plate).clip_rounded(2.0);
        let bar = bar
            .child(part(done).fill(t.accent.solid))
            .child(part(100 - done));
        bar.role("progressbar").label(format!("{done}%"))
    }));
    let waits = run.waits_for.as_ref();
    let waits = waits.map(|w| why_not(s, ImportKind::Contact, w.why, w.with.as_deref()));
    all.extend(waits.map(|words| {
        let icon = ic(&icons::WARN, 14.0, t.needs.ink);
        callout(t, icon, &words, None).key("bring-waits")
    }));
    if run.state != Undone {
        let mut kinds: Vec<_> = run.counts.iter().filter(|c| c.all > 0).collect();
        kinds.sort_by_key(|c| c.of);
        let kinds = kinds.into_iter().map(|c| count(s, run.state, c));
        all.push(col().key("bring-counts").children(kinds));
    }
    if run.state == Ready {
        all.extend(unclear(s, run));
    }
    all.extend(problems(s, run));
    all
}
/// What there is to do with a run. It stays in sight however long the page is.
fn below(s: &State, run: &ImportRun) -> Option<El> {
    use ImportState::*;
    let t = &s.t;
    let step = |kind, words: &str, what| {
        let act = does(Do::Step(run.id, what));
        button(t, kind, None, words, "", act).key(format!("bring-{what:?}"))
    };
    let stop = || step(Kind::Secondary, t!("crm_bring.stop"), ImportStep::Stop);
    let back = || step(Kind::Secondary, t!("crm_bring.take_back"), ImportStep::Undo);
    let go = |words| step(Kind::Primary, words, ImportStep::Write);
    let (buttons, words) = match run.state {
        Reading => (vec![stop()], t!("crm_bring.nothing_changed_yet")),
        Ready => {
            let more = more_files(s, run).then(|| choose_files(s, t!("crm_bring.more_files")));
            let all = std::iter::once(go(t!("crm_bring.import"))).chain(more);
            (all.collect(), t!("crm_bring.undo_later"))
        }
        Writing | Undoing => (vec![stop()], ""),
        Done => {
            let to = Act::Go(Screen::Customers);
            let see = button(t, Kind::Primary, None, t!("crm_bring.see_them"), "", to);
            (vec![see, back()], t!("crm_bring.take_back_text"))
        }
        Stopped | Failed => (vec![go(t!("crm_bring.go_on")), back()], ""),
        Undone => return None,
    };
    let inner = row().w_full().max_w(WIDTH).px(16.0).py(10.0).gap(8.0);
    let words = para(words, META, t.ink3).grow(1.0).w(0.0).min_w(0.0);
    let inner = inner.items_center().children(buttons).child(words);
    let bar = col()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(inner);
    Some(bar.key("bring-foot"))
}
/// One kind of record, and what becomes of it.
fn count(s: &State, state: ImportState, c: &ImportCount) -> El {
    use ImportState::*;
    let t = &s.t;
    let words = match state {
        Reading => number(c.all),
        Ready | Done => {
            let all = [
                (c.new, t!("crm_bring.new", n = number(c.new))),
                (c.changed, t!("crm_bring.changed", n = number(c.changed))),
                (c.same, t!("crm_bring.same", n = number(c.same))),
                (c.left_out, t!("crm_bring.left_out", n = number(c.left_out))),
            ];
            let all: Vec<String> = all.into_iter().filter(|x| x.0 > 0).map(|x| x.1).collect();
            all.join(" · ")
        }
        _ => t!(
            "crm_bring.through",
            done = number(c.done),
            all = number(c.all)
        ),
    };
    line(s)
        .child(ic(glyph(c.of), 14.0, t.ink3))
        .child(cut(kind_name(c.of), BODY, t.ink).grow(1.0))
        .child(para(words, num(BODY), t.ink2).align(rune::Align::End))
}
/// Somebody or something from there, with some of it, and what it is here.
fn is_here(s: &State, name: &str, under: Vec<String>, more: Option<El>) -> El {
    let t = &s.t;
    let under = para(under.join(" · "), META, t.ink3);
    let all = col().grow(1.0).w(0.0).min_w(0.0);
    let all = all.child(cut(name, BODY, t.ink).help_when_truncated(name.to_owned()));
    let more = more.map(|e| row().max_w(260.0).child(e));
    line(s).child(all.child(under)).children(more)
}
/// What Zack does not know for sure: who somebody is, and where a column goes. The rest is a press
/// away.
fn unclear(s: &State, run: &ImportRun) -> Option<El> {
    let t = &s.t;
    let here = &s.crm.import;
    let open = |of| here.all.contains(&of);
    let shown = |of, unclear, key: &str| unclear || open(of) || here.said.contains(key);
    let person = |p: &ImportPerson| {
        let key = person_key(&p.outside);
        shown(Unclear::Owners, p.is.is_none(), &key).then(|| {
            let is = p.is.map(|id| s.db.person_of(Some(id)));
            let is = is.and_then(|id| s.db.person(&id).map(|w| w.name.clone()));
            let is = is.unwrap_or_else(|| t!("crm_bring.nobody").into());
            let label = t!("crm_bring.person_is", name = p.name, here = is);
            let act = does(Do::PickPerson(p.outside.clone()));
            let under = p.email.iter().cloned();
            let under = under.chain([tn!("crm_bring.records", p.records as usize)]);
            let pick = picker(t, key, None, &is, act).label(label);
            is_here(s, &p.name, under.collect(), Some(pick))
        })
    };
    let column = |c: &ImportColumn| {
        let key = column_key(c.of, &c.column);
        shown(Unclear::Fields, c.guessed == Some(true), &key).then(|| {
            let to = field_name(s, c.of, &c.field);
            let label = t!("crm_bring.goes_to", column = c.column, field = to);
            let act = does(Do::PickColumn(c.of, c.column.clone()));
            let some = c.samples.iter().flatten().filter(|v| !v.is_empty());
            let under = std::iter::once(kind_name(c.of).to_owned()).chain(some.cloned());
            let pick = picker(t, key, None, &to, act).label(label);
            is_here(s, &c.column, under.collect(), Some(pick))
        })
    };
    let people: Vec<El> = run.people.iter().filter_map(person).collect();
    let columns: Vec<El> = run.columns.iter().filter_map(column).collect();
    let title = match people.is_empty() && columns.is_empty() {
        true => t!("crm_bring.all_clear"),
        false => t!("crm_bring.unclear"),
    };
    let group = |of, name: &str, all: usize, lines: Vec<El>| {
        let more = (all > lines.len() || open(of)).then(|| {
            let words = match open(of) {
                true => t!("crm_bring.fewer").to_owned(),
                false if of == Unclear::Owners => {
                    tn!("crm_box.more_people", all - lines.len())
                }
                false => tn!("crm_box.more", all - lines.len()),
            };
            ghost(t, &words, t.ink2, does(Do::All(of))).key(format!("bring-all-{of:?}"))
        });
        let head = row()
            .min_h(32.0)
            .items_center()
            .child(txt(name, META_M, t.ink3).role("heading"));
        let head = head.child(gap()).children(more);
        (all > 0).then(|| col().child(head).children(lines))
    };
    let owners = group(
        Unclear::Owners,
        t!("crm_bring.owners"),
        run.people.len(),
        people,
    );
    let fields = group(
        Unclear::Fields,
        t!("crm_bring.fields"),
        run.columns.len(),
        columns,
    );
    let any = owners.is_some() || fields.is_some();
    any.then(|| {
        let title = table_title(t, title).px(0.0);
        let all = col().key("bring-unclear").child(title).children(owners);
        all.children(fields.map(|e| e.mt(12.0)))
    })
}
/// What did not work, by name.
fn problems(s: &State, run: &ImportRun) -> Option<El> {
    let t = &s.t;
    let one = |p: &ImportProblem| {
        // Without a name it is told by its kind and its number over there.
        let mut number = p
            .outside
            .iter()
            .map(|n| format!("{} · {n}", kind_name(p.of)));
        let name = p.name.clone().or(number.next_back());
        let name = name.unwrap_or_else(|| kind_name(p.of).into());
        let why = p.why.map(|why| why_not(s, p.of, why, p.with.as_deref()));
        is_here(s, &name, vec![why.unwrap_or_else(|| p.says.clone())], None)
    };
    let count = run.problems_count.max(run.problems.len() as u32) as usize;
    let more = (count > run.problems.len()).then(|| {
        let words = tn!("crm_box.more", count - run.problems.len());
        para(words, META, t.ink3).pt(8.0)
    });
    let title = table_title(t, &tn!("crm_bring.problems", count)).px(0.0);
    let all = col().key("bring-problems").child(title);
    (count > 0).then(|| all.children(run.problems.iter().map(one)).children(more))
}
