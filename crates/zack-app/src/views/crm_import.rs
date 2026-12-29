//! Everything from another program, once. Two ways in, one page that shows what will happen, one
//! button, and all of it can be taken back.
use super::Room;
use super::overlays::{dialog, foot, leave};
use super::widgets::*;
use crate::icons;
use crate::state::crm_import::{
    Do, HOST, RIGHTS, Sheet, Table, choose, column_key, does, glyph, kind_name, percent,
};
use crate::state::{Act, Screen, State, ToastAct};
use crate::theme::Tokens;
use rune::{El, Tx, col, el, row};
use std::path::PathBuf;
use zack_i18n::worded;
use zack_proto::{
    CrmKind, ImportColumn, ImportKind, ImportRun, ImportSource, ImportState, ImportStep,
};

/// Below this width the two ways stand above each other, and a row of a table takes two lines.
const NARROW: f32 = 640.0;
const WIDTH: f32 = 920.0;
const HUBSPOT: &str = "https://app.hubspot.com/";

/// The button that empty lists, the settings and this page offer.
pub(super) fn offer(s: &State) -> El {
    button(
        &s.t,
        Kind::Secondary,
        Some(&icons::ARROWDOWN),
        t!("crm_bring.offer"),
        "",
        Act::Go(Screen::CrmImport),
    )
}
/// The line in the sidebar while an import goes on, so it is not forgotten.
pub(super) fn going(s: &State) -> Option<El> {
    let t = &s.t;
    let run = s.crm.import.going()?;
    let what = state_name(run.state);
    let far = match s.crm.import.uploading() {
        Some((done, all)) => (all > 0).then(|| (done * 100 / all) as u32),
        // While Zack only reads, nothing is through yet, and "0%" would say that nothing happens.
        None => percent(run).filter(|p| *p > 0 || run.state != ImportState::Reading),
    };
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
        .children(far.map(|p| txt(format!("{p}%"), num(META), t.ink3)))
        .role("button")
        .label(what)
        .on_press(on(Act::Go(Screen::CrmImport)));
    Some(focusable(e, t))
}

pub fn view(s: &State, room: Room) -> El {
    let t = &s.t;
    let width = room.list().min(WIDTH);
    let narrow = width < NARROW;
    let run = s.crm.import.run();
    let mut tools = vec![];
    if run.is_some() {
        let back = button(
            t,
            Kind::Quiet,
            Some(&icons::PLUS),
            t!("crm_bring.another"),
            "",
            does(Do::Start),
        );
        tools.push(back.key("bring-another"));
    }
    let body = match run {
        Some(run) => page(s, run, narrow),
        None => ways(s, narrow),
    };
    let under = run.filter(|r| r.state == ImportState::Ready);
    let under = under.map(|r| go_bar(s, r.id));
    let inner = col()
        .w_full()
        .max_w(WIDTH)
        .px(16.0)
        .pt(16.0)
        .pb(64.0)
        .gap(16.0)
        .children(failed(s))
        .children(body);
    let all = col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, t!("crm_bring.title"), vec![], tools))
        .child(scroll("bring").child(inner))
        .children(under);
    // Files can be dropped anywhere on this page while nothing is chosen yet to happen.
    if run.is_some() {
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
    match s.crm.import.over {
        true => super::adding::drop_here(t, all, &icons::PAGE, t!("crm_bring.drop").into()),
        false => all,
    }
}

/// The one button of the preview. It stays in sight however long the page is.
fn go_bar(s: &State, id: zack_proto::Id) -> El {
    let t = &s.t;
    let go = act_button(
        t,
        t!("crm_bring.import"),
        !s.crm.import.busy(),
        does(Do::Step(id, ImportStep::Write)),
    );
    let words = t!("crm_bring.nothing_changed_yet");
    let inner = row()
        .w_full()
        .max_w(WIDTH)
        .px(16.0)
        .py(10.0)
        .gap(12.0)
        .items_center()
        .child(go.key("bring-write"))
        .child(para(words, META, t.ink3).grow(1.0).w(0.0).min_w(0.0));
    col()
        .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
        .child(inner)
}
/// Why the last request did not work, and what can be done about it.
fn failed(s: &State) -> Option<El> {
    let t = &s.t;
    let why = s.crm.import.failed.clone()?;
    let again = (s.crm.import.can_retry()).then(|| {
        button(
            t,
            Kind::Secondary,
            None,
            t!("mod.try_again"),
            "",
            does(Do::Again),
        )
    });
    Some(callout(t, why, again).key("bring-failed"))
}
fn callout(t: &Tokens, words: String, more: Option<El>) -> El {
    row()
        .px(12.0)
        .py(8.0)
        .gap(10.0)
        .items_center()
        .radius(8.0)
        .border(1.0, t.line2)
        .fill(t.field)
        .child(ic(&icons::WARN, 14.0, t.needs.ink))
        .child(para(words, BODY, t.ink).grow(1.0).w(0.0).min_w(0.0))
        .children(more)
        .role("status")
}
/// A button for the one thing to do here. It waits, faded, until it can.
fn act_button(t: &Tokens, label: &str, ready: bool, act: Act) -> El {
    match ready {
        true => button(t, Kind::Primary, None, label, "", act),
        false => row()
            .h(28.0)
            .px(10.0)
            .items_center()
            .radius(6.0)
            .fill(t.accent.solid)
            .opacity(0.45)
            .child(txt(label, MEDIUM, t.on))
            .role("button")
            .label(label)
            .disabled(true),
    }
}
/// One of the two ways.
fn way(t: &Tokens, title: &str, what: &str) -> El {
    col()
        .px(16.0)
        .py(16.0)
        .gap(12.0)
        .radius(10.0)
        .border(1.0, t.line2)
        .child(
            col()
                .gap(2.0)
                .child(txt(title, LEAD, t.ink).role("heading"))
                .child(para(what, META, t.ink3)),
        )
}
/// A numbered thing to do.
fn todo(t: &Tokens, n: u32, words: &str, more: Vec<El>) -> El {
    let mark = el()
        .size(18.0, 18.0)
        .radius(9.0)
        .fill(t.plate)
        .items_center()
        .justify_center()
        .child(txt(n.to_string(), COUNT, t.ink2));
    row().gap(10.0).items_start().child(mark.mt(1.0)).child(
        col()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .gap(6.0)
            .items_start()
            .child(para(words, BODY, t.ink).w_full())
            .children(more),
    )
}
/// Puts the words into the clipboard and says so.
fn copy_it(words: String) -> impl Fn(&mut State, &mut Tx) + 'static {
    move |s, tx| {
        tx.copy(words.clone());
        s.say(t!("crm_bring.copied"), ToastAct::None);
    }
}
/// A word to copy, as it stands in the other program.
fn copy(s: &State, words: &str) -> El {
    let t = &s.t;
    let e = row()
        .key(format!("bring-copy-{words}"))
        .h(24.0)
        .px(8.0)
        .gap(8.0)
        .items_center()
        .radius(6.0)
        .fill(t.plate)
        .hover_fill(t.hover)
        .max_w_full()
        .child(cut(words, MONO, t.ink2))
        .child(ic(&icons::COPY, 12.0, t.ink3))
        .role("button")
        .label(t!("crm_bring.copy", words = words))
        .on_press(copy_it(words.into()));
    focusable(e, t)
}

/// The two ways into Zack, and the imports of before.
fn ways(s: &State, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let (key, files) = (by_key(s), by_files(s));
    let both = match narrow {
        true => col().gap(12.0).child(key).child(files),
        false => row()
            .gap(12.0)
            .items_start()
            .child(key.grow(1.0).w(0.0).min_w(0.0))
            .child(files.grow(1.0).w(0.0).min_w(0.0)),
    };
    let mut all = vec![both];
    let runs = &s.crm.import.runs;
    if !runs.is_empty() {
        let rows = runs.iter().take(12).map(|run| earlier(s, run, narrow));
        all.push(
            col()
                .child(table_title(t, t!("crm_bring.earlier")))
                .children(rows),
        );
    }
    all
}
fn by_key(s: &State) -> El {
    let t = &s.t;
    let here = &s.crm.import;
    let rights = RIGHTS
        .iter()
        .filter(|r| !here.without_mails || **r != "sales-email-read");
    let rights: Vec<El> = rights.map(|r| copy(s, r)).collect();
    let mails = {
        let e = row()
            .key("bring-mails")
            .h(24.0)
            .gap(8.0)
            .items_center()
            .child(checkbox(t, !here.without_mails))
            .child(txt(t!("crm_bring.mails_too"), BODY, t.ink))
            .role("checkbox")
            .label(t!("crm_bring.mails_too"))
            .checked(!here.without_mails)
            .on_press(on(does(Do::Mails)));
        focusable(e, t)
    };
    let open_hubspot = button(
        t,
        Kind::Secondary,
        None,
        t!("crm_bring.open_hubspot"),
        "",
        Act::OpenUrl(HUBSPOT.into()),
    );
    let open_keys = button(
        t,
        Kind::Secondary,
        Some(&icons::LOCK),
        t!("crm_bring.open_keys"),
        "",
        Act::AddKey,
    );
    let chosen = match (&here.key, &here.keys) {
        (Some(key), _) => {
            let name = key.r#ref.to_string();
            let e = row()
                .key("bring-key")
                .h(28.0)
                .px(8.0)
                .gap(8.0)
                .items_center()
                .radius(6.0)
                .border(1.0, t.line2)
                .hover_fill(t.hover)
                .max_w_full()
                .child(ic(&icons::TICK, 12.0, t.done.glyph))
                .child(cut(&name, MEDIUM, t.ink))
                .child(ic(&icons::DOWN, 12.0, t.ink3))
                .role("button")
                .label(t!("crm_bring.key_is", name = name))
                .on_press(on(does(Do::PickKey)));
            focusable(e, t)
        }
        (None, keys) => {
            let any = keys.as_ref().is_some_and(|k| !k.is_empty());
            let again = ghost(t, t!("crm_bring.look_again"), t.ink2, does(Do::Keys));
            let other = any.then(|| {
                ghost(t, t!("crm_bring.another_key"), t.ink2, does(Do::PickKey)).key("bring-key")
            });
            row()
                .gap(4.0)
                .items_center()
                .flex_wrap()
                .child(txt(t!("crm_bring.no_key"), META, t.ink3))
                .child(again)
                .children(other)
        }
    };
    let ready = here.key.is_some() && !here.busy();
    let go = act_button(
        t,
        t!("crm_bring.look"),
        ready,
        does(Do::Look(ImportSource::Hubspot)),
    );
    way(t, t!("crm_bring.with_key"), t!("crm_bring.with_key_text"))
        .key("bring-by-key")
        .child(todo(t, 1, t!("crm_bring.make_key"), vec![open_hubspot]))
        .child(todo(
            t,
            2,
            t!("crm_bring.give_rights"),
            rights.into_iter().chain([mails]).collect(),
        ))
        .child(todo(
            t,
            3,
            t!("crm_bring.store_key"),
            vec![copy(s, HOST), open_keys, chosen],
        ))
        .child(row().child(go.key("bring-look-key")))
        .child(para(t!("crm_bring.key_stays"), META, t.ink3))
}
fn by_files(s: &State) -> El {
    let t = &s.t;
    let here = &s.crm.import;
    let pick = motion::press(row())
        .key("bring-choose")
        .h(28.0)
        .px(10.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .fill(t.control)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .child(ic(&icons::PAGE, 14.0, t.ink2))
        .child(txt(t!("crm_bring.choose"), MEDIUM, t.ink))
        .role("button")
        .label(t!("crm_bring.choose"))
        .on_press(|_: &mut State, tx: &mut Tx| choose(tx));
    let zone = col()
        .key("bring-drop")
        .py(16.0)
        .px(12.0)
        .gap(8.0)
        .items_center()
        .radius(10.0)
        .border(1.0, t.line2)
        .child(para(t!("crm_bring.drop"), BODY, t.ink2).align(rune::Align::Center))
        .child(focusable(pick, t));
    let files = here.files.iter().enumerate().map(|(n, f)| file(s, n, f));
    let unknown = here.files.iter().any(|f| f.of.is_none());
    let ready = !here.files.is_empty() && !unknown && !here.busy();
    let go = act_button(
        t,
        t!("crm_bring.look"),
        ready,
        does(Do::Look(ImportSource::Csv)),
    );
    let sending = here.uploading().map(|(done, all)| {
        let words = t!("crm_bring.sending", done = done, all = all);
        txt(words, num(META), t.ink3)
    });
    way(
        t,
        t!("crm_bring.with_files"),
        t!("crm_bring.with_files_text"),
    )
    .key("bring-by-files")
    .child(para(t!("crm_bring.export_how"), BODY, t.ink))
    .child(zone)
    .children((!here.files.is_empty()).then(|| col().children(files)))
    .child(
        row()
            .gap(10.0)
            .items_center()
            .child(go.key("bring-look-files"))
            .children(sending),
    )
}
fn file(s: &State, n: usize, f: &Table) -> El {
    let t = &s.t;
    let lines = tn!("crm_bring.lines", f.rows.len());
    let (icon, what) = match f.of {
        Some(of) => (glyph(of), kind_name(of)),
        None => (&icons::WARN, t!("crm_bring.what_is_in_it")),
    };
    let what = {
        let e = row()
            .key(format!("bring-kind-{n}"))
            .h(24.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .border(1.0, t.line2)
            .hover_fill(t.hover)
            .child(ic(icon, 12.0, t.ink2))
            .child(txt(what, META_M, t.ink))
            .child(ic(&icons::DOWN, 12.0, t.ink3))
            .role("button")
            .label(what)
            .on_press(on(does(Do::PickKind(n))));
        focusable(e, t)
    };
    let name = col()
        .grow(1.0)
        .w(0.0)
        .min_w(0.0)
        .child(cut(&f.file, MEDIUM, t.ink).help_when_truncated(f.file.clone()))
        .child(txt(lines, META, t.ink3));
    let away = t!("crm_bring.leave_out", name = f.file);
    row()
        .py(6.0)
        .gap(8.0)
        .items_center()
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .child(name)
        .child(what)
        .child(icon_button(t, &icons::X, &away, does(Do::Remove(n))))
}

fn source_name(run: &ImportRun) -> String {
    let from = match run.source {
        ImportSource::Hubspot => "HubSpot".into(),
        ImportSource::Csv => t!("crm_bring.files").to_owned(),
    };
    match run.account.as_deref().filter(|a| !a.is_empty()) {
        Some(account) => format!("{from} · {account}"),
        None => from,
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
/// What a run holds, in a few words: "120 contacts, 30 companies".
fn holds(run: &ImportRun) -> String {
    let of = |c: &zack_proto::ImportCount| format!("{} {}", c.all, kind_name(c.of));
    let records = |c: &&zack_proto::ImportCount| {
        c.all > 0 && !matches!(c.of, ImportKind::Field | ImportKind::Pipeline)
    };
    let words: Vec<String> = run.counts.iter().filter(records).map(of).collect();
    words.join(", ")
}
fn earlier(s: &State, run: &ImportRun, narrow: bool) -> El {
    let t = &s.t;
    let day = worded(&run.at.format("%b %-d").to_string()).into_owned();
    let name = source_name(run);
    let top = row()
        .gap(8.0)
        .items_center()
        .child(txt(day, num(BODY), t.ink3).w(56.0))
        .child(cut(&name, MEDIUM, t.ink))
        .child(gap());
    let state = txt(state_name(run.state), META, t.ink2);
    let e = match narrow {
        true => col()
            .py(6.0)
            .child(top.child(state))
            .child(cut(holds(run), META, t.ink3).pl(64.0)),
        false => col().h(36.0).justify_center().child(
            top.child(cut(holds(run), META, t.ink3))
                .child(state.w(120.0)),
        ),
    };
    let e = e
        .key(format!("bring-run-{}", run.id))
        .px(8.0)
        .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
        .hover_fill(t.hover)
        .held(t.pressed)
        .role("button")
        .label(format!("{name}, {}", state_name(run.state)))
        .on_press(on(does(Do::Show(run.id))));
    focusable(e, t)
}

fn heading(t: &Tokens, title: &str, under: &str) -> El {
    col()
        .gap(2.0)
        .child(txt(title, TITLE, t.ink).role("heading"))
        .child(para(under, BODY, t.ink3))
}
fn bar(t: &Tokens, far: Option<u32>) -> El {
    let done = far.unwrap_or(0).min(100);
    let part = |n: u32| el().h(6.0).grow(n as f32).w(0.0).min_w(0.0);
    let mut e = row()
        .h(6.0)
        .radius(3.0)
        .fill(t.plate)
        .clip_rounded(3.0)
        .role("progressbar")
        .label(format!("{done}%"));
    if done > 0 {
        e = e.child(part(done).fill(t.accent.solid));
    }
    if done < 100 {
        e = e.child(part(100 - done));
    }
    e
}

/// The page of one run, by where it stands.
fn page(s: &State, run: &ImportRun, narrow: bool) -> Vec<El> {
    let t = &s.t;
    let id = run.id;
    let step = |label: &str, kind, what| {
        button(t, kind, None, label, "", does(Do::Step(id, what))).key(format!("bring-{what:?}"))
    };
    let back = || {
        button(
            t,
            Kind::Secondary,
            None,
            t!("crm_bring.take_back"),
            "",
            does(Do::AskUndo(id)),
        )
        .key("bring-undo")
    };
    let waits = run
        .waits
        .clone()
        .map(|w| callout(t, w, None).key("bring-waits"));
    let bottom = |all: Vec<El>| row().gap(8.0).items_center().flex_wrap().children(all);
    let under = source_name(run);
    let mut all = vec![];
    match run.state {
        ImportState::Reading => {
            let (title, far) = match s.crm.import.uploading() {
                Some((done, lines)) => (
                    t!("crm_bring.sending", done = done, all = lines),
                    (lines > 0).then(|| (done * 100 / lines) as u32),
                ),
                None => (t!("crm_bring.reading_title").to_owned(), percent(run)),
            };
            all.push(heading(t, &title, t!("crm_bring.nothing_changed_yet")));
            all.push(bar(t, far));
            all.extend(waits);
            all.extend(counts(s, run, Shows::Read, narrow));
            all.push(bottom(vec![step(
                t!("crm_bring.stop"),
                Kind::Secondary,
                ImportStep::Stop,
            )]));
        }
        ImportState::Ready => {
            all.push(heading(t, t!("crm_bring.preview_title"), &under));
            all.extend(waits);
            all.extend(counts(s, run, Shows::Preview, narrow));
            all.extend(people(s, run, narrow));
            all.extend(columns(s, run, narrow));
            all.push(para(stays_there(run), BODY, t.ink3).key("bring-stays"));
            all.extend(problems(s, run));
        }
        ImportState::Writing | ImportState::Undoing => {
            let undo = run.state == ImportState::Undoing;
            let title = match undo {
                true => t!("crm_bring.taking_back"),
                false => t!("crm_bring.importing"),
            };
            all.push(heading(t, title, t!("crm_bring.go_on_working")));
            all.push(bar(t, percent(run)));
            all.extend(waits);
            all.extend(counts(s, run, Shows::Progress, narrow));
            all.extend(problems(s, run));
            if !undo {
                all.push(bottom(vec![step(
                    t!("crm_bring.stop"),
                    Kind::Secondary,
                    ImportStep::Stop,
                )]));
            }
        }
        ImportState::Done => {
            all.push(heading(t, t!("crm_bring.done_title"), &under));
            all.extend(counts(s, run, Shows::Written, narrow));
            let open = |label: &str, to| button(t, Kind::Primary, None, label, "", Act::Go(to));
            let has = |of| {
                run.counts
                    .iter()
                    .any(|c| c.of == of && c.new + c.changed > 0)
            };
            let first = if has(ImportKind::Contact) || !has(ImportKind::Deal) {
                open(
                    t!("crm_bring.see_contacts"),
                    Screen::list_of(CrmKind::Contact),
                )
            } else {
                open(t!("crm_bring.see_deals"), Screen::list_of(CrmKind::Deal))
            };
            all.push(bottom(vec![first, back()]));
            all.extend(problems(s, run));
        }
        ImportState::Stopped | ImportState::Failed => {
            let title = match run.state {
                ImportState::Stopped => t!("crm_bring.stopped_title"),
                _ => t!("crm_bring.stuck_title"),
            };
            all.push(heading(t, title, &under));
            all.extend(waits);
            all.extend(counts(s, run, Shows::Progress, narrow));
            let go = step(t!("crm_bring.go_on"), Kind::Primary, ImportStep::Write);
            all.push(bottom(vec![go, back()]));
            all.extend(problems(s, run));
        }
        ImportState::Undone => {
            all.push(heading(
                t,
                t!("crm_bring.undone_title"),
                t!("crm_bring.undone_text"),
            ));
            all.extend(problems(s, run));
        }
    }
    all
}

#[derive(Clone, Copy, PartialEq)]
enum Shows {
    Read,
    Preview,
    Progress,
    Written,
}
/// One line per kind of record.
fn counts(s: &State, run: &ImportRun, shows: Shows, narrow: bool) -> Option<El> {
    let t = &s.t;
    let mut list: Vec<_> = run.counts.iter().filter(|c| c.all > 0).collect();
    if list.is_empty() {
        return None;
    }
    list.sort_by_key(|c| order(c.of));
    let cols: &[&str] = match shows {
        Shows::Read => &[t!("crm_bring.found")],
        Shows::Preview => &[
            t!("crm_bring.new"),
            t!("crm_bring.changed"),
            t!("crm_bring.same"),
            t!("crm_bring.left_out"),
        ],
        Shows::Progress => &[t!("crm_bring.through"), t!("crm_bring.all")],
        Shows::Written => &[
            t!("crm_bring.new"),
            t!("crm_bring.changed"),
            t!("crm_bring.left_out"),
        ],
    };
    let values = |c: &zack_proto::ImportCount| match shows {
        Shows::Read => vec![c.all],
        Shows::Preview => vec![c.new, c.changed, c.same, c.left_out],
        Shows::Progress => vec![c.done, c.all],
        Shows::Written => vec![c.new, c.changed, c.left_out],
    };
    let wide = 96.0;
    let mut table = col().key("bring-counts");
    if !narrow {
        let mut head = vec![("", 0.0)];
        head.extend(cols.iter().map(|c| (*c, wide)));
        table = table.child(table_head(t, &head));
    }
    for c in list {
        let name = row()
            .gap(8.0)
            .items_center()
            .child(ic(glyph(c.of), 14.0, t.ink3))
            .child(cut(kind_name(c.of), MEDIUM, t.ink));
        let ink = |n: u32| if n == 0 { t.ink3 } else { t.ink };
        let line = match narrow {
            true => {
                let words = values(c).into_iter().zip(cols);
                let words: Vec<String> = words
                    .filter(|(n, _)| *n > 0 || matches!(shows, Shows::Progress))
                    .map(|(n, c)| format!("{c}: {n}"))
                    .collect();
                col()
                    .py(8.0)
                    .px(8.0)
                    .gap(2.0)
                    .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                    .child(name)
                    .child(para(words.join(" · "), num(META), t.ink2).pl(22.0))
            }
            false => {
                let cells = values(c).into_iter().enumerate();
                let last = cols.len() - 1;
                table_row(t)
                    .h(36.0)
                    .child(cell(0.0, name))
                    .children(cells.map(|(i, n)| {
                        let e = cell(wide, row().child(txt(n.to_string(), num(BODY), ink(n))));
                        match i == last {
                            true => e.pr(0.0).justify_end(),
                            false => e,
                        }
                    }))
            }
        };
        table = table.child(line);
    }
    Some(table)
}
fn order(of: ImportKind) -> u8 {
    match of {
        ImportKind::Contact => 0,
        ImportKind::Company => 1,
        ImportKind::Deal => 2,
        ImportKind::Note => 3,
        ImportKind::Task => 4,
        ImportKind::Pipeline => 5,
        ImportKind::Field => 6,
    }
}

/// A button that says what is chosen and opens the other choices.
fn picker(t: &Tokens, key: String, words: &str, label: String, act: Act) -> El {
    let e = row()
        .key(key)
        .h(26.0)
        .px(8.0)
        .gap(6.0)
        .items_center()
        .radius(6.0)
        .border(1.0, t.line2)
        .hover_fill(t.hover)
        .max_w_full()
        .child(cut(words, META_M, t.ink))
        .child(ic(&icons::DOWN, 12.0, t.ink3))
        .role("button")
        .label(label)
        .on_press(on(act));
    focusable(e, t)
}
/// Who the people of the other program are here.
fn people(s: &State, run: &ImportRun, narrow: bool) -> Option<El> {
    let t = &s.t;
    if run.people.is_empty() {
        return None;
    }
    let lines = run.people.iter().map(|p| {
        let here = p.is.map(|id| s.db.person_of(Some(id)));
        let here = here.and_then(|id| s.db.person(&id).map(|w| w.name.clone()));
        let words = here.unwrap_or_else(|| t!("crm_bring.nobody").into());
        let label = t!("crm_bring.person_is", name = p.name, here = words);
        let key = format!("bring-person-{}", p.outside);
        let pick = picker(
            t,
            key,
            &words,
            label,
            does(Do::PickPerson(p.outside.clone())),
        );
        let mail = p.email.clone().unwrap_or_default();
        let owns = tn!("crm_bring.records", p.records as usize);
        let under = match (mail.is_empty(), narrow) {
            (true, _) => vec![owns],
            (false, true) => vec![mail, owns],
            (false, false) => vec![format!("{mail} · {owns}")],
        };
        let who = col()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .py(4.0)
            .child(cut(&p.name, MEDIUM, t.ink))
            .children(under.into_iter().map(|words| cut(words, META, t.ink3)));
        let line = row()
            .min_h(44.0)
            .px(8.0)
            .gap(10.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(who);
        match narrow {
            true => line.child(pick.max_w(160.0)),
            false => line.child(row().w(240.0).justify_end().child(pick)),
        }
    });
    Some(
        col()
            .key("bring-people")
            .child(table_title(t, t!("crm_bring.people")))
            .children(lines),
    )
}

/// Columns and own fields: where each goes, with some of what is in it.
fn columns(s: &State, run: &ImportRun, narrow: bool) -> Option<El> {
    let t = &s.t;
    if run.columns.is_empty() {
        return None;
    }
    let all = s.crm.import.all_columns;
    // What Zack is sure of by its name needs no look.
    let asks = |c: &&ImportColumn| {
        c.guessed == Some(true) || c.field.starts_with("fields.") || c.field == "-"
    };
    let shown: Vec<&ImportColumn> = run.columns.iter().filter(|c| all || asks(c)).collect();
    let more = (run.columns.len() > run.columns.iter().filter(asks).count()).then(|| {
        let words = match all {
            true => t!("crm_bring.fewer_columns").to_owned(),
            false => t!("crm_bring.all_columns", n = run.columns.len()),
        };
        ghost(t, &words, t.ink2, does(Do::AllColumns)).key("bring-all-columns")
    });
    let mut table = col().key("bring-columns").child(
        table_title(t, t!("crm_bring.columns"))
            .flex_wrap()
            .child(gap())
            .children(more),
    );
    let mut kinds: Vec<ImportKind> = shown.iter().map(|c| c.of).collect();
    kinds.sort_by_key(|k| order(*k));
    kinds.dedup();
    if kinds.is_empty() {
        let words = t!("crm_bring.columns_known");
        table = table.child(para(words, BODY, t.ink3).px(8.0));
    }
    for of in kinds {
        table = table.child(
            row()
                .min_h(28.0)
                .px(8.0)
                .items_end()
                .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
                .child(txt(kind_name(of), META, t.ink3).pb(4.0)),
        );
        for c in shown.iter().filter(|c| c.of == of) {
            table = table.child(column(s, c, narrow));
        }
    }
    Some(table)
}
fn column(s: &State, c: &ImportColumn, narrow: bool) -> El {
    let t = &s.t;
    let to = crate::state::crm_import::field_name(s, c.of, &c.field);
    let samples = c.samples.iter().flatten().filter(|v| !v.is_empty());
    let samples = samples.cloned().collect::<Vec<_>>().join(" · ");
    let guessed = (c.guessed == Some(true)).then(|| tag(t, t!("crm_bring.guessed")));
    let label = t!("crm_bring.goes_to", column = c.column, field = to);
    let pick = picker(
        t,
        column_key(c.of, &c.column),
        &to,
        label,
        does(Do::PickColumn(c.of, c.column.clone())),
    );
    let name = cut(&c.column, MEDIUM, t.ink).help_when_truncated(c.column.clone());
    let samples = cut(samples, META, t.ink3);
    let line = match narrow {
        true => col()
            .py(8.0)
            .gap(4.0)
            .child(
                row()
                    .gap(8.0)
                    .items_center()
                    .child(name.grow(1.0).w(0.0).min_w(0.0))
                    .children(guessed),
            )
            .child(samples)
            .child(row().child(pick)),
        false => row()
            .min_h(40.0)
            .gap(12.0)
            .items_center()
            .child(col().w(220.0).child(name))
            .child(col().grow(1.0).w(0.0).min_w(0.0).child(samples))
            .children(guessed)
            .child(row().w(240.0).justify_end().child(pick)),
    };
    line.px(8.0).border_sides([0.0, 0.0, 1.0, 0.0], t.line)
}
/// What does not come over, in one sentence.
fn stays_there(run: &ImportRun) -> &'static str {
    match run.source {
        ImportSource::Hubspot => t!("crm_bring.stays_key"),
        ImportSource::Csv => t!("crm_bring.stays_files"),
    }
}
/// What did not work, by name.
fn problems(s: &State, run: &ImportRun) -> Option<El> {
    let t = &s.t;
    if run.problems.is_empty() {
        return None;
    }
    let lines = run.problems.iter().map(|p| {
        // Without a name it is told by its kind and its number over there.
        let name = p.name.clone().unwrap_or_else(|| match &p.outside {
            Some(n) => format!("{} · {n}", kind_name(p.of)),
            None => kind_name(p.of).into(),
        });
        row()
            .py(6.0)
            .px(8.0)
            .gap(8.0)
            .items_start()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(ic(glyph(p.of), 14.0, t.ink3).mt(3.0))
            .child(
                col()
                    .grow(1.0)
                    .w(0.0)
                    .min_w(0.0)
                    .child(cut(name, MEDIUM, t.ink))
                    .child(para(worded(&p.says).into_owned(), META, t.ink2)),
            )
    });
    let count = run.problems_count.max(run.problems.len() as u32);
    let more = count as usize - run.problems.len();
    let more = (more > 0).then(|| {
        let words = tn!("crm_bring.more_problems", more);
        para(words, META, t.ink3).px(8.0).pt(6.0)
    });
    let title = tn!("crm_bring.problems", count as usize);
    Some(
        col()
            .key("bring-problems")
            .child(table_title(t, &title))
            .children(lines)
            .children(more),
    )
}

/// "Take everything back?" once more, since a lot goes away.
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    let t = &s.t;
    let &Sheet::Undo(id) = sheet;
    let title = t!("crm_bring.take_back_title");
    let body = col()
        .px(20.0)
        .py(20.0)
        .gap(8.0)
        .child(txt(title, TITLE, t.ink).role("heading"))
        .child(para(t!("crm_bring.take_back_text"), BODY, t.ink2));
    let yes = button(
        t,
        Kind::Primary,
        None,
        t!("crm_bring.take_back"),
        "cmd ret",
        does(Do::Step(id, ImportStep::Undo)),
    );
    let all = col()
        .child(body)
        .child(foot(s).child(yes.key("bring-undo-yes")))
        .child(leave(t));
    dialog(s, size, title, 440.0, all)
}
