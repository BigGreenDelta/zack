pub(crate) mod agents;
mod agents_connect;
pub(crate) use agents_connect::{connection_name, connection_name_in};
mod agents_runner;
mod invites;
pub(crate) mod keys;
pub(crate) mod meetings;
pub(crate) mod crm;
mod crm_contact;
pub(crate) mod handoffs;
pub(crate) mod settings;
pub(super) mod areas;
pub(crate) mod projects;
mod project_placement;
pub(crate) mod timeline;
pub(crate) mod graph;
mod inbox;
pub(crate) mod inbox_cards;
mod lists;
pub(crate) mod task_drag;
mod markdown;
pub(crate) mod pages;
pub(crate) mod history;
mod panel;
mod sheets;
mod capture;
pub(crate) mod file_drop;
mod memo;
mod compose_fields;
mod task_detail;
mod list_tools;
mod shell;
mod popup;
mod bar;
mod snooze;
mod peek;
mod pulse;
pub(crate) mod health;
mod wiki;
pub(crate) mod ideas;
mod idea_detail;
mod idea_dialogs;
pub(crate) mod time;
mod time_grid;
mod time_admin;
mod wiki_editor;
mod wiki_memory;
mod wiki_saved;
mod update;
mod frame;
mod desks;
pub(crate) mod room;
pub(crate) mod context;
pub(crate) mod asse;
pub(crate) mod classic;
mod view_panel;
mod asse_detail;
mod asse_connections;
mod asse_routines;
mod asse_wins;
pub use sheets::due_options;

pub use sheets::{palette_entries, pick_options, run_palette};

use crate::i18n::messages;
use crate::{
    State, i18n, icons,
    state::Screen,
    theme::{self, *},
};
use chrono::{Datelike, NaiveDate};
use context::OpenReference;
use rune::{Color, Cx, El, Icon, TextEdit, TextStyle, Transition, Tx, col, el, row, text_input};

/// The height of the band the window controls sit in.
pub const TITLEBAR: f32 = frame::BAR;
/// How wide a column of text and rows is.
pub fn column() -> f32 {
    if theme::is_classic() { 760.0 } else { 828.0 }
}

pub fn icon(glyph: &'static Icon, size: f32, color: Color) -> El {
    rune::icon(glyph, size).color(color)
}

/// What the window can draw on this machine and how much room a page has, once per frame.
#[derive(Clone, Copy)]
pub struct Look {
    /// The glass refracts what is behind it. Without it (the CPU path, *Reduce transparency*,
    /// `ZACK_GLASS=0`) panes are solid, and so is the plain surface.
    pub blur: bool,
    /// The system draws real material behind the window: under Classic's glass only.
    pub vibrancy: bool,
    pub reduced: bool,
    /// What the page's pane is wide.
    pub width: f32,
    /// The window beside Classic's rail, or the whole of it.
    pub work: f32,
    /// How high the desks at the foot stand; 0 without them.
    pub shelf: f32,
    /// The window.
    pub window: f32,
    pub height: f32,
}

impl Look {
    pub fn of(state: &State, cx: &Cx<State>) -> Self {
        let view = state.view();
        let reduced_transparency = cx.system_reduced_transparency();
        state.system_dark.set(cx.system_dark());
        let dark = view.look.is_dark(cx.system_dark());
        let glass = view.shown_surface(dark) == crate::view::Surface::Glass;
        let blur = glass && crate::glass() && !cx.renderer_kind().is_cpu() && !reduced_transparency;
        theme::settle(&view, dark, blur);
        let reduced = cx.is_reduced_motion();
        state.sound_engine.set_reduced_motion(reduced);
        let (window, height) = cx.window_size();
        state.team.window.set((window, height));
        state.team.still.set(reduced);
        let classic = theme::is_classic();
        let work = window - rail_width(state);
        let pile = if beside(state) { frame::pile_width(work) + frame::GAP } else { 0.0 };
        let material = match crate::material() {
            crate::Material::Glass => true,
            // Mica lives only while the window is in front. Wayland blur is surface state:
            // compositors keep blurring an unfocused window.
            crate::Material::Mica => cx.window_backdrop().is_active() && state.focused,
            crate::Material::Blur => cx.window_backdrop() == rune::WindowBackdrop::Blur,
            crate::Material::None => false,
        };
        Self {
            blur,
            vibrancy: classic && glass && material && !reduced_transparency,
            reduced,
            width: (work - if classic { 0.0 } else { 2.0 * frame::MARGIN } - pile).max(0.0),
            work,
            shelf: desks::shelf_height(state, height),
            window,
            height,
        }
    }
}

impl Look {
    /// Without glass or motion, for what is drawn outside a frame's own look.
    pub fn plain(state: &State) -> Self {
        let (window, height) = state.team.window.get();
        Self { blur: false, vibrancy: false, reduced: true, width: window, work: window - rail_width(state), shelf: 0.0, window, height }
    }
}

/// What Classic's rail takes from the window.
pub fn rail_width(state: &State) -> f32 {
    if !state.classic() {
        0.0
    } else if rail_slim(state) {
        classic::SLIM
    } else {
        classic::RAIL
    }
}

/// Classic's rail is narrow because somebody wants it so, or because a small window has the
/// question beside the tasks and both need the room.
fn rail_slim(state: &State) -> bool {
    let window = state.team.window.get().0;
    state.view().frame.slim
        || window > 0.0 && window < 1120.0 && matches!(state.model.screen, Screen::Alle | Screen::Today) && beside(state)
}

/// Whether something stands beside the page: the pile, an opened desk or the free one.
fn beside(state: &State) -> bool {
    let pile = state.team.side == crate::team::Side::Pile;
    match state.model.screen {
        Screen::Inbox => !state.model.classic,
        Screen::Alle | Screen::Today => {
            (!pile || state.view().frame.pile) && !state.model.full_width() && !state.heute_routines_shown()
        }
        Screen::Projects | Screen::Project => state.pile_open(),
        _ => false,
    }
}

pub fn label_for(screen: Screen) -> &'static Icon {
    match screen {
        Screen::Today => &icons::TODAY,
        Screen::Pinnwand => &icons::PIN,
        Screen::Inbox => &icons::INBOX,
        Screen::Backlog => &icons::BACKLOG,
        Screen::Project => &icons::FOLDER,
        Screen::Alle => &icons::ALL,
        Screen::Team => &icons::TEAM,
        Screen::Verlauf => &icons::HISTORY,
        Screen::Wiki => &icons::WIKI,
        Screen::Agents => &icons::BOT,
        Screen::Keys => &icons::KEY,
        Screen::Meetings => &icons::CALENDAR,
        Screen::Projects => &icons::FOLDER,
        Screen::Ideen => &icons::BULB,
        Screen::Asse => &icons::ASSE,
        Screen::Zeit => &icons::CLOCK,
    }
}

/// A quiet capsule button: glass fill, a ring on hover, and a press that gives a little.
pub fn ghost(key: &str, caption: &str, glyph: Option<&'static Icon>, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    ghost_frame(key, caption, press)
        .children(glyph.map(|g| icon(g, 14.0, text_2())))
        .child(label(caption, META_STRONG, text_1()))
}

fn ghost_frame(key: &str, caption: &str, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .h(bar::CONTROL)
        .px(13.0)
        .gap(7.0)
        .center_y()
        .radius(999.0)
        .apply(theme::capsule)
        .press_scale(0.965)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(press)
}

/// A round icon-only button with a tooltip.
pub fn round(key: &str, caption: &str, glyph: &'static Icon, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key)
        .role("button")
        .label(caption)
        .help(caption)
        .focusable(true)
        .press_on_return()
        .size(32.0, 32.0)
        .center()
        .radius(999.0)
        .hover_fill(fill_2())
        .press_scale(0.94)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(press)
        .child(icon(glyph, 15.0, text_2()))
}

/// The dictation microphone beside a text field (the web's `DictateButton`): the same size in
/// every state, a red stop square while listening. Absent where the computer has no microphone.
pub fn mic(state: &State, spot: crate::dictate::Spot) -> Option<El> {
    use crate::dictate::Phase;
    if !state.dictation_offered(spot) {
        return None;
    }
    let active = state.dictate.active.as_ref().filter(|d| d.spot == spot);
    let busy = state.dictate.active.is_some() && active.is_none() || state.voice.recording.is_some();
    let (caption, inside, live) = match active.map(|d| &d.phase) {
        Some(Phase::Listening { seconds, level }) => (
            messages::desktop_app_stop_dictation(seconds),
            el().size(10.0, 10.0).radius(2.0).fill(glut()).scale(1.0 + level * 0.25),
            true,
        ),
        Some(Phase::Writing) => (messages::desktop_app_transcribing().to_string(), label("…", META, text_2()), false),
        None => (messages::desktop_app_dictate().to_string(), icon(&icons::MIC, 15.0, text_3()), false),
    };
    let mut button = el().key(spot.key())
        .role("button")
        .label(&caption)
        .help(&caption)
        .focusable(!busy)
        .press_on_return()
        .size(32.0, 32.0)
        .center()
        .radius(999.0)
        .hover_fill(fill_2())
        .press_scale(0.94)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .checked(live)
        // The field keeps focus and its caret: the words go where the person was typing.
        .preserve_focus_on_press(true)
        .on_press_tx(move |s: &mut State, tx| s.dictate(spot, tx))
        .child(inside);
    if live {
        button = button.fill(glut_deep()).border(1.5, glut());
    }
    if busy {
        button = button.opacity(0.45).disabled(true);
    }
    Some(button)
}

/// The chrome primary button: the one action that matters on a surface.
pub fn primary(state: &State, key: &str, caption: &str, width: f32, press: fn(&mut State, &mut Tx)) -> El {
    let height = bar::CONTROL;
    theme::chrome_face(state.art.as_ref(), width, height)
        .key(key)
        .role("button")
        .label(caption)
        .focusable(true)
        .press_on_return()
        .press_scale(0.965)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 3.0, strom().alpha(0.8))
        .on_press_tx(press)
        .child(label(caption, META_STRONG, on_chrome()))
}

pub fn input(value: &TextEdit, key: &str, caption: &str, hint: &str) -> El {
    well(
        text_input(value, BODY)
            .key(key)
            .label(caption)
            .single_line()
            .w_full()
            .h(44.0)
            .px(14.0)
            .py(11.0)
            .radius(12.0)
            .color(text_1()),
    )
    .placeholder(hint, text_3())
}

pub fn chip(content: El) -> El {
    row()
        .h(30.0)
        .px(11.0)
        .gap(7.0)
        .center_y()
        .radius(999.0)
        .fill(fill_1())
        .border(1.0, line())
        .child(content)
}

pub fn section(title: &str, count: Option<usize>) -> El {
    row()
        .w_full()
        .h(theme::roomy(34.0))
        .px(16.0)
        .gap(8.0)
        .items_end()
        .pb(6.0)
        .child(label(title, META_STRONG, text_2()))
        .children(count.map(|n| label(n.to_string(), META, text_3())))
}

pub fn empty(caption: &str, key: &str) -> El {
    col()
        .key(key)
        .w_full()
        .py(56.0)
        .gap(10.0)
        .items_center()
        .child(label(caption, LEDE, text_2()).wrap().align(rune::Align::Center))
}

pub fn long_date(date: NaiveDate) -> String {
    i18n::messages::desktop_dates_long_date(
        date.day(),
        i18n::month_name(date.month()),
        i18n::full_weekday(date.weekday()),
    )
}

pub fn today_date() -> NaiveDate {
    chrono::Local::now().date_naive()
}

/// Count local calendar days. A negative value means the deadline has passed.
fn expiry_days(at: chrono::DateTime<chrono::Utc>, now: chrono::DateTime<chrono::Local>) -> i64 {
    if at < now { return -1; }
    (at.with_timezone(&chrono::Local).date_naive() - now.date_naive()).num_days()
}

/// The backlog's count names the seven days only while one of its tasks has them.
fn backlog_count(tasks: &[&crate::api::Task]) -> String {
    use crate::i18n::messages as m;
    if tasks.iter().any(|task| task.can_extend()) {
        m::desktop_lists_backlog_count(tasks.len())
    } else {
        m::task_expiry_parked(tasks.len())
    }
}

#[test]
fn the_backlog_names_no_end_where_tasks_never_expire() {
    use crate::i18n::messages as m;
    let mut task = crate::api::Task { expires_at: Some(chrono::Utc::now()), ..Default::default() };
    assert!(task.can_extend());
    assert_eq!(backlog_count(&[&task]), m::desktop_lists_backlog_count(1));
    task.expires_at = None;
    assert!(!task.can_extend());
    assert_eq!(backlog_count(&[&task]), m::task_expiry_parked(1));
}

fn expiry_label(days: i64) -> String {
    use crate::i18n::messages as m;
    match days {
        ..0 => m::desktop_lists_expired().into(),
        0 => m::web_tasks_expiry_today().into(),
        1 => m::web_tasks_expiry_tomorrow().into(),
        n => m::web_tasks_expiry_days(n),
    }
}

#[test]
fn expiry_follows_local_dates_and_the_exact_expiration_time() {
    use chrono::{Local, TimeZone, Utc};
    let now = Local.with_ymd_and_hms(2026, 12, 12, 22, 0, 0).unwrap();
    let at = now.with_timezone(&Utc);
    assert_eq!(expiry_days(at - chrono::TimeDelta::seconds(1), now), -1);
    assert_eq!(expiry_days(at + chrono::TimeDelta::hours(1), now), 0);
    assert_eq!(expiry_days(at + chrono::TimeDelta::hours(3), now), 1);
}

/// "Heute", "Morgen", a weekday within the week, otherwise the date.
pub fn due_label(due: &str) -> Option<(String, bool)> {
    let date = NaiveDate::parse_from_str(due.get(..10)?, "%Y-%m-%d").ok()?;
    let days = (date - today_date()).num_days();
    Some(match days {
        ..0 => (formatted_due_date(date), true),
        0 => (i18n::messages::dates_today().into(), true),
        1 => (i18n::messages::dates_tomorrow().into(), false),
        2..=6 => (i18n::short_weekday(date.weekday().num_days_from_monday() as usize).into(), false),
        _ => (formatted_due_date(date), false),
    })
}

fn formatted_due_date(date: NaiveDate) -> String {
    match i18n::lang() {
        i18n::Lang::En => date.format("%-d/%-m").to_string(),
        i18n::Lang::De => date.format("%-d.%-m.").to_string(),
    }
}

/// "vor 3 Minuten" style ages for comments and cards.
pub fn ago(at: Option<&str>) -> Option<String> {
    let at = crate::api::parse_time(at?)?;
    let minutes = (chrono::Utc::now() - at).num_minutes().max(0);
    Some(match minutes {
        0 => i18n::messages::dates_just_now().into(),
        1..=59 => i18n::messages::desktop_dates_minutes_ago(minutes),
        60..=1439 => i18n::messages::desktop_dates_hours_ago(minutes / 60),
        1440..=2879 => i18n::messages::desktop_dates_yesterday_lower().into(),
        2880..=43_199 => i18n::messages::desktop_dates_days_ago(minutes / 1440),
        43_200..=525_599 => i18n::messages::desktop_dates_months_ago(minutes / 43_200),
        _ => i18n::messages::desktop_dates_years_ago(minutes / 525_600),
    })
}

/// The height a card promises its text in a window (`inbox::Room`), for the test that holds it to it.
#[cfg(test)]
pub fn card_room(window: (f32, f32)) -> f32 {
    inbox::Room::of(window).height
}

fn today(state: &mut State) {
    state.model.show(Screen::Today);
}
fn inbox_scene(state: &mut State) {
    state.model.show(Screen::Inbox);
}
fn backlog(state: &mut State) {
    state.model.show(Screen::Backlog);
}
fn pinnwand(state: &mut State) {
    state.model.show(Screen::Pinnwand);
}
fn project(state: &mut State) {
    state.model.show_project("farnquadrat");
}
fn alle(state: &mut State) {
    state.model.show(Screen::Alle);
    state.assume_presented();
}
fn board(state: &mut State) {
    state.model.show(Screen::Alle);
    state.model.board = true;
}
fn team(state: &mut State) {
    state.show(Screen::Team, &mut Tx::default());
    state.assume_presented();
}
fn verlauf(state: &mut State) {
    state.show(Screen::Verlauf, &mut Tx::default());
}
fn wiki(state: &mut State) {
    state.show(Screen::Wiki, &mut Tx::default());
}
fn composer(state: &mut State) {
    state.composer = true;
}
fn palette(state: &mut State) {
    state.open_palette(&mut Tx::default());
    if let Some(palette) = &mut state.palette {
        palette.query.text = "pilot".into();
    }
    state.search();
}
/// The made-up team of the Inbox scenes (`mock::inbox::fragen`), for screenshots that leave
/// the repository: every name on screen is invented.
fn team_scene(state: &mut State) {
    use crate::api::Api;
    if let Some(mock) = &mut state.mock {
        crate::mock::inbox::fragen(mock);
        if let Ok(snapshot) = mock.snapshot() {
            state.model.replace(snapshot);
        }
    }
}
/// The demo changed for one scene.
fn staged(state: &mut State, change: fn(&mut crate::mock::Mock), screen: Screen) {
    use crate::api::Api;
    if let Some(mock) = &mut state.mock {
        change(mock);
        let snapshot = mock.snapshot();
        state.model.pile_order.clear();
        state.snapshot(snapshot);
    }
    state.show(screen, &mut Tx::default());
}
fn detail(state: &mut State) {
    // The first one planned for today.
    state.model.show(Screen::Today);
    let task = state.model.tasks().first().map(|t| (*t).clone());
    state.model.show(Screen::Alle);
    if let Some(task) = task {
        state.open_panel(task, &mut Tx::default());
    }
}
fn picker(state: &mut State) {
    state.model.show(Screen::Inbox);
    state.assume_presented();
    // The first card that can be handed on, on top.
    let pass = crate::card::Run::Task(crate::api::InboxAction::Pass(None));
    let card = state.model.inbox().into_iter().find(|card| state.card_options(card).iter().any(|o| o.run == pass)).map(|c| c.id.clone());
    if let Some(id) = card {
        state.bring_card(&id);
        state.assume_presented();
    }
    let index = state.card().and_then(|card| state.card_options(card).iter().position(|o| o.run == pass));
    if let Some(index) = index {
        state.inbox_option(index, &mut Tx::default());
    }
}
fn open_num(state: &mut State, num: u32) {
    if let Some(task) = state.model.data.as_ref().and_then(|d| d.tasks.iter().find(|t| t.num == num)).cloned() {
        state.open_panel(task, &mut Tx::default());
    }
}
fn setup(state: &mut State) {
    state.mock = None;
    state.config = None;
    state.model.data = None;
}

fn empty_workspace(state: &mut State) {
    use crate::api::{Api, Snapshot};
    if let Some(mock) = &mut state.mock {
        let data = &mut mock.data;
        let mut me = data.me.clone();
        me.workspace_language = Some("en".into());
        *data = Snapshot { actors: vec![me.clone()], me, ..Snapshot::default() };
        let snapshot = mock.snapshot();
        state.snapshot(snapshot);
    }
}

pub const SCENES: &[(&str, fn(&mut State))] = &[
    ("today", today),
    ("empty-workspace", empty_workspace),
    ("inbox", inbox_scene),
    ("start-calm", |s| staged(s, crate::mock::desks::calm, Screen::Alle)),
    ("start-crowd", |s| staged(s, crate::mock::desks::crowd, Screen::Alle)),
    ("team-crowd", |s| staged(s, crate::mock::desks::crowd, Screen::Team)),
    ("team-calm", |s| staged(s, crate::mock::desks::calm, Screen::Team)),
    ("person", |s| { s.show(Screen::Alle, &mut Tx::default()); s.open_desk("claude-toni", &mut Tx::default()); }),
    ("connect", |s| s.open_free_desk(&mut Tx::default())),
    ("menu", |s| { s.show(Screen::Alle, &mut Tx::default()); s.shell.menu = true; }),
    ("backlog", backlog),
    ("pinnwand", pinnwand),
    ("project", project),
    ("alle", alle),
    ("board", board),
    ("team", team),
    ("verlauf", verlauf),
    ("wiki", wiki),
    ("composer", composer),
    ("palette", palette),
    ("detail", detail),
    ("detail-short-link", |state| {
        use crate::api::Api;
        if let Some(mock) = &mut state.mock {
            if let Some(task) = mock.data.tasks.iter_mut().find(|task| task.num == 51) {
                task.title = messages::desktop_app_handoff().into();
            }
            if let Ok(snapshot) = mock.snapshot() {
                state.model.replace(snapshot);
            }
        }
        open_num(state, 48);
    }),
    ("picker", picker),
    ("setup", setup),
    ("agents", |s| s.show(Screen::Agents, &mut Tx::default())),
    ("team-invites", |s| { s.show(Screen::Team, &mut Tx::default()); s.team.extra = Some(crate::team::Extra::People); }),
    ("detail-runner", |s| open_num(s, 51)),
    ("detail-waiting", |s| open_num(s, 47)),
    ("settings", |s| s.open_settings(&mut Tx::default())),
    ("projects", |s| s.show(Screen::Projects, &mut Tx::default())),
    ("graph", |s| s.show_alle_graph(&mut Tx::default())),
    ("timeline", |s| {
        let tx = &mut Tx::default();
        s.show_project("farnquadrat", tx);
        s.show_project_tab(projects::Tab::Timeline, tx);
    }),
    ("transcript", capture::scene),
    ("transcript-paste", capture::paste_scene),
    ("table", list_tools::table_scene),
    ("trash", list_tools::trash_scene),
    ("help", shell::help_scene),
    ("update-ready", |s| {
        s.update.version = Some("1.0.0".into());
        s.update.status = crate::update::Status::Ready;
    }),
    ("update-restarting", |s| {
        s.show(Screen::Projects, &mut Tx::default());
        s.update.version = Some("1.0.0".into());
        s.update.status = crate::update::Status::Restarting;
    }),
    ("detail-team", |s| { team_scene(s); detail(s) }),
    ("composer-team", |s| { team_scene(s); composer(s) }),
    ("schluessel", keys::scenes::page),
    ("schluessel-pending", keys::scenes::pending_write),
    ("schluessel-key", keys::scenes::key),
    ("schluessel-sammlung", keys::scenes::bundle),
    ("schluessel-neu", keys::scenes::add),
    ("schluessel-env", keys::scenes::env),
    ("schluessel-viele", keys::scenes::many),
    ("wiki-page", wiki::scenes::page),
    ("wiki-formatting", wiki::scenes::formatting),
    ("wiki-memory-long", wiki::scenes::memory_long),
    ("wiki-edit", wiki::scenes::editing),
    ("wiki-slash", wiki::scenes::slash),
    ("wiki-versions", wiki::scenes::versions),
    ("wiki-conflict", wiki::scenes::conflict),
    ("wiki-empty", wiki::scenes::empty),
    ("ideas", ideas::scenes::wand),
    ("ideas-pipeline", ideas::scenes::pipeline),
    ("ideas-matrix", ideas::scenes::matrix),
    ("ideas-experiments", ideas::scenes::experiments),
    ("ideas-archive", ideas::scenes::archive),
    ("ideas-playbooks", ideas::scenes::playbooks),
    ("ideas-detail", ideas::scenes::detail),
    ("ideas-empty", ideas::scenes::empty),
    ("ideas-error", ideas::scenes::error),
    ("ideas-quick", ideas::scenes::quick),
    ("ideas-decision", ideas::scenes::decision),
    ("ideas-inbox", ideas::scenes::inbox),
    ("ideas-off", ideas::scenes::off),
    ("ideas-start", ideas::scenes::start),
    ("ideas-prototype-start", ideas::scenes::prototype_start),
    ("asse", asse::scene_overview),
    ("asse-produkte", asse::scene_produkte),
    ("asse-kontakte", asse::scene_kontakte),
    ("asse-hebel", asse::scene_hebel),
    ("asse-matrix", asse::scene_matrix),
    ("asse-erfolge", asse::scene_erfolge),
    ("heute-routinen", asse::scene_routinen),
    ("asse-detail", asse::scene_detail),
    ("asse-empty", asse::scene_empty),
    ("asse-error", asse::scene_error),
    ("wiki-memory", wiki::scenes::memory),
    ("wiki-playbook", wiki::scenes::playbook),
    ("wiki-agent-draft", wiki::scenes::agent_draft),
    ("wiki-archive-view", wiki::scenes::archive),
    ("wiki-archived", wiki::scenes::archived),
    ("wiki-import-view", wiki::scenes::import),
    ("wiki-saved", wiki::scenes::saved),
    ("wiki-saved-chat", wiki::scenes::saved_chat),
    ("zeit-day", time::scene_day),
    ("zeit-week", time::scene_week),
    ("zeit-calendar", time::scene_calendar),
    ("zeit-report", time::scene_report),
    ("zeit-team", time::scene_team),
    ("zeit-billing", time::scene_billing),
    ("zeit-settings", time::scene_settings),
    ("zeit-timer", time::scene_timer),
    ("zeit-empty", time::scene_empty),
    ("zeit-error", time::scene_error),
    ("zeit-member", time::scene_member),
    ("zeit-inbox", time::scene_inbox),
    ("zeit-off", time::scene_off),
    ("inbox-fragen", inbox_cards::scenes::question),
    ("inbox-shared-handoff", inbox_cards::scenes::shared_handoff),
    ("inbox-open", inbox_cards::scenes::opened),
    ("inbox-antwort", inbox_cards::scenes::answered),
    ("inbox-notiert", inbox_cards::scenes::notiert),
    ("inbox-klaeren", inbox_cards::scenes::clarify),
    ("inbox-unvollstaendig", inbox_cards::scenes::incomplete),
    ("inbox-zugang", inbox_cards::scenes::credential),
    ("inbox-absender", inbox_cards::scenes::senders),
    ("inbox-stapel", inbox_cards::scenes::stapel),
    ("inbox-burst", inbox_cards::scenes::burst),
    ("inbox-schluessel", inbox_cards::scenes::keys),
    ("inbox-digest", inbox_cards::scenes::digest),
    ("inbox-stapel-notiert", inbox_cards::scenes::stapel_notiert),
    ("inbox-morgen", inbox_cards::scenes::morgen),
    ("inbox-morgen-notiert", inbox_cards::scenes::morgen_notiert),
    ("inbox-annahme", inbox_cards::scenes::annahme),
    ("inbox-annahme-notiert", inbox_cards::scenes::annahme_notiert),
    ("inbox-annahme-link", inbox_cards::scenes::annahme_link),
    ("inbox-annahme-erledigt", inbox_cards::scenes::annahme_settled),
    ("inbox-annahme-schluessel", inbox_cards::scenes::annahme_key_link),
    ("inbox-annahme-offen", inbox_cards::scenes::annahme_unloaded),
    ("inbox-annahme-abgelaufen", inbox_cards::scenes::annahme_expired),
    ("inbox-annahme-fremd", inbox_cards::scenes::annahme_read_only),
    ("meetings", meetings::scenes::list),
    ("meeting", meetings::scenes::one),
    ("meeting-fragen", meetings::scenes::asking),
    ("inbox-meeting", meetings::scenes::card),
    ("inbox-meeting-offen", meetings::scenes::card_opened),
    ("inbox-meeting-fragen", meetings::scenes::card_asking),
    ("inbox-meeting-ungelesen", |s| meetings::scenes::card_unread(s, "connect-agent")),
    ("inbox-meeting-nochmal", |s| meetings::scenes::card_unread(s, "retry")),
    ("inbox-google", meetings::scenes::card_google),
    ("settings-meetings", meetings::scenes::settings),
    ("transcript-meeting", meetings::scenes::transcript),
    ("agents-uebergaben", meetings::scenes::handoffs),
    ("inbox-snooze", snooze::scene),
    ("alle-peek", peek::scene),
    ("project-health", health::scene),
    ("today-pulse", |s| { today(s); s.pulse.open = true; }),
    ("crm", crm::scenes::list),
    ("crm-kontakt", crm::scenes::contact),
    ("crm-eintrag", crm::scenes::log),
    ("crm-archiv", crm::scenes::archived),
    ("crm-neu", crm::scenes::new),
    ("crm-leer", crm::scenes::empty),
    ("crm-fehler", crm::scenes::error),
    ("crm-laden", crm::scenes::loading),
];

/// The window's ground: the brand's liquid chrome, and right above it the copy every pane of
/// glass refracts. Plain white or black without the glass.
pub fn window(state: &State, look: Look, root: El) -> El {
    if theme::is_classic() {
        return classic::window(state, look, root);
    }
    let root = root.fill(ink()).children(theme::backdrop(state.art.as_ref()));
    if look.blur {
        root.child(layer().effect(crate::gfx::SOURCE).effect_backdrop(true).inert())
    } else {
        root
    }
}

pub fn root(state: &State, cx: &mut Cx<State>) -> El {
    let look = Look::of(state, cx);
    let insets = cx.chrome_insets();
    if state.onboarding() {
        return file_drop::Place::Refuse.target(sheets::sign_in(state, look, insets)).children(
            update::notice(state).map(|notice| notice.pin(None, Some(56.0), Some(18.0), None).max_w(320.0)),
        ).children(state.error.as_deref().map(|message| toast(message, look)));
    }
    let screen = state.model.screen;
    let page = if state.model.data.is_none() {
        let status = match state.sync_error.as_ref() {
            Some(error) if error.code == "invalid_response" => {
                messages::desktop_app_snapshot_unreadable()
            }
            Some(_) => messages::desktop_app_connection_failed(),
            None => messages::desktop_app_connecting(),
        };
        col().key("connecting").grow(1.0).w_full().center().child(label(status, LEDE, text_2()))
    } else {
        match screen {
            Screen::Inbox if state.model.classic => classic::inbox::view(state, look),
            Screen::Team if state.model.classic => classic::team::view(state, look),
            Screen::Team => el(),
            Screen::Verlauf => history::verlauf(state, look),
            Screen::Wiki => wiki::view(state, look, cx),
            Screen::Agents => agents::view(state, look),
            Screen::Keys => keys::view(state, look),
            Screen::Meetings => meetings::view(state, look, cx.window_size()),
            Screen::Projects => projects::index(state, look),
            Screen::Project => projects::view(state, look),
            Screen::Ideen => ideas::view(state, look),
            Screen::Asse => asse::view(state, look),
            Screen::Zeit => time::view(state, look),
            _ => lists::view(state, look),
        }
    };
    // Both designs put the page in the same place in the tree (`frame`, `work`, `body`, `main`,
    // `page`): a switch keeps its scroll position, its focus and what is being written.
    let classic = theme::is_classic();
    let mut body = row().key("body").w_full().grow(1.0).min_h(0.0).gap(frame::GAP);
    if !classic {
        body = body.px(frame::MARGIN).pb(4.0);
    }
    if state.in_room() && state.model.data.is_some() {
        body = col().key("body").w_full().grow(1.0).min_h(0.0).child(room::view(state, look));
    } else {
        let page = match screen {
            Screen::Today | Screen::Alle | Screen::Inbox | Screen::Meetings if state.model.data.is_some() => file_drop::Place::Transcript.target(page),
            Screen::Keys if state.model.data.is_some() => file_drop::Place::Keys.target(page),
            _ => page,
        };
        let mut inside = col().key("page").w_full().grow(1.0).min_h(0.0).child(page);
        if !classic {
            inside = inside.clip_rounded(frame::PANE);
        }
        if (state.model.lists_tasks() || state.classic_team())
            && state.panel.is_none()
            && !state.lists.selection.ids.is_empty()
            && !state.heute_routines_shown()
            && !state.graph_active()
            && (screen != Screen::Project || state.projects.tab == projects::Tab::Tasks)
        {
            inside = inside.children(context::selection_bar(state));
        }
        let main = col().key("main").grow(1.0).w(0.0).min_w(0.0).h_full();
        body = body.child(if classic { main.child(inside) } else { theme::pane(main, Glass::Pane, frame::PANE, look.blur, [inside]) });
        if state.model.data.is_some() && beside(state) {
            let width = frame::pile_width(look.work);
            let mut column = col().key("beside").w(width).min_w(width).h_full().min_h(0.0).child(desks::beside(state, look));
            if classic {
                column = column.mr(20.0).pt(6.0).pb(if look.shelf > 0.0 { 4.0 } else { 20.0 });
            }
            body = body.child(column);
        }
    }
    let mut work = col().key("work").grow(1.0).w_full().min_w(0.0).min_h(0.0);
    if classic {
        work = classic::work(state, look, insets, work);
    }
    let work = work.child(body).children((look.shelf > 0.0).then(|| desks::shelf(state, look)));
    let frame = if classic {
        row().key("frame").w_full().h_full().child(classic::rail(state, look, insets, look.height)).child(work.w(0.0).h_full())
    } else {
        col().key("frame").w_full().h_full().child(frame::bar(state, look, insets)).child(work)
    };
    let mut root = window(state, look, el().key("zack").w_full().h_full()).child(frame);
    root = root.children(frame::shelf_for_held(state, look));
    // These cover the window: the last one carries the notices, so they stay in reach.
    let mut overlays = Vec::new();
    overlays.extend(frame::menu(state, look));
    if state.model.screen == Screen::Wiki && state.model.data.is_some() {
        let (beside, covers) = wiki::overlays(state, look, cx);
        root = root.children(beside);
        overlays.extend(covers);
    }
    if state.model.data.is_some() {
        overlays.extend(asse::overlays(state, look, cx));
    }
    overlays.extend(crm_contact::overlays(state, look, insets, cx.window_size().0));
    if let Some(panel) = &state.panel {
        overlays.push(panel::view(state, panel, look, insets, cx.window_size().0));
        overlays.extend(panel::discard_dialog(panel, look));
    }
    overlays.extend(snooze::menu(state));
    overlays.extend(health::menu(state));
    overlays.extend(peek::view(state, cx.window_size()));
    if state.composer {
        overlays.push(sheets::composer(state, look));
    }
    if let Some(form) = state.capture.form.as_ref().filter(|_| state.capture.visible) {
        overlays.push(capture::dialog(state, form, look, cx));
    }
    if state.model.data.is_some() {
        overlays.extend(asse::modal_overlays(state, look));
    }
    if let Some(picker) = &state.picker {
        overlays.push(sheets::picker(state, picker, look));
    }
    if let Some(settings) = &state.settings {
        overlays.push(settings::view(state, settings, look, cx.window_size().1));
    }
    overlays.extend(projects::editor(state, look));
    overlays.extend(history::revert_dialog(state, look));
    overlays.extend(graph::editor(state, look));
    overlays.extend(idea_dialogs::overlays(state, look, cx.window_size()));
    overlays.extend(time::overlays(state, look));
    overlays.extend(keys::overlays(state, look));
    if state.shell.help {
        overlays.push(shell::help(state, look, cx.window_size()));
    }
    if let Some(palette) = &state.palette {
        overlays.push(sheets::palette(state, palette, look, cx.window_size().0));
    }
    let top_toasts = col().key("capture-toasts").transition(Transition::none()).pin(None, Some(frame::BAR + 8.0), Some(28.0), None)
        .items_end().gap(6.0).children(memo::created(state)).child(capture::toasts(state));
    let sync_error = state.sync_error.as_ref().map(crate::api::ApiError::one_line);
    let error = state.error.as_ref().or(sync_error.as_ref());
    let error = if state.wiki_exit_waiting_for_uploads() {
        Some(error_toast(messages::desktop_app_adding_file_links(), look, true))
    } else {
        error.map(|message| toast(message, look))
    };
    // It floats over everything and blocks nothing: whatever is open under it goes on.
    let view = state.shell.view.then(|| view_panel::view(state, look));
    let toasts = [view, Some(top_toasts), activity_toast(state, cx, look, !overlays.is_empty()), error]
        .into_iter().flatten();
    if let Some(top) = overlays.last_mut().filter(|top| top.key_ref().is_none()) {
        top.set_key("context-modal-scope");
    }
    let scope = overlays.last().and_then(El::key_ref);
    *state.menu_scope.borrow_mut() = scope.map(str::to_owned);
    let menu = context::view(state, cx, scope);
    if let Some(top) = overlays.pop() {
        root = root.children(overlays).child(top.children(toasts));
    } else {
        root = root.children(toasts);
    }
    file_drop::Place::Refuse.target(root)
        .on_escape(State::page_escape)
        .children(file_drop::hint(state, look))
        .children(menu)
}

fn toast(message: &str, look: Look) -> El {
    error_toast(message, look, false)
}

fn error_toast(message: &str, look: Look, upload_exit: bool) -> El {
    let mut toast = floating_overlay(
        row()
            .key("error")
            .role("status")
            .max_w(560.0)
            .min_h(40.0)
            .px(16.0)
            .py(10.0)
            .gap(10.0)
            .center_y()
            .radius(16.0),
    )
    .child(bead(glut(), 8.0))
    .child(label(message, META, text_1()).wrap().min_w(0.0).shrink())
    .children(upload_exit.then(|| ghost(
        "wiki-exit-without-links", messages::desktop_app_continue_without_links(), None, State::wiki_allow_exit_without_uploads,
    )));
    if !look.reduced {
        toast = sheets::overlay_motion(toast, look, Transition::offset(0.0, 10.0));
    }
    overlay_fade(row())
        .pin(Some(0.0), None, Some(0.0), Some(look.shelf.max(16.0) + 8.0))
        .justify_center()
        .child(toast)
}

/// The header every page shares: its name, a line of facts under it and what sits on the right.
/// The bar already says which place this is, so the name is no headline.
pub fn header(title: &str, lede: Option<String>, right: Option<El>) -> El {
    header_with(title, lede.map(|lede| label(lede, bar::fact_style(), text_2()).w_full().wrap()), right)
}

/// [`header`] with a line under the title that holds more than words (`bar::meta`). What sits on
/// the right stands beside the title, so neither pushes the line under it around.
fn header_with(title: &str, under: Option<El>, right: Option<El>) -> El {
    // Classic stands under a large title.
    let (top, foot, gap, style) = if theme::is_classic() { (0.0, 18.0, 6.0, theme::classic::PAGE) } else { (16.0, 14.0, 3.0, PAGE) };
    col()
        .w_full()
        .px(16.0)
        .pt(top)
        .pb(theme::roomy(foot))
        .gap(gap)
        .child(row().w_full().gap(16.0).center_y()
            .child(label(title, style, text_1()).wrap().max_lines(2).grow(1.0).w(0.0).min_w(0.0))
            .children(right))
        .children(under)
}

/// What a place in the bar has at its top instead of a header: the bar says its name already, so
/// there is one line of facts and what can be done. Classic has no bar and says it here.
pub fn place_head(title: &str, facts: Option<String>, right: Option<El>) -> El {
    if theme::is_classic() {
        return header(title, facts, right);
    }
    row().w_full().min_h(34.0).px(16.0).mt(12.0).mb(8.0).gap(16.0).center_y()
        .child(label(facts.unwrap_or_default(), META, text_2()).wrap().grow(1.0).w(0.0).min_w(0.0))
        .children(right)
}

/// Action feedback stands at the lower left, over the desks and clear of the pile's keys. Every
/// sheet has its buttons at the right, so it stays there over one, beside the sheet.
fn activity_toast(state: &State, cx: &Cx<State>, look: Look, sheet: bool) -> Option<El> {
    let (caption, undo) = state.activity.notice.as_ref()?;
    // The pile says the same above its next card, whose foot takes it back.
    let told = state.inbox_ui.receipt.as_ref().is_some_and(|receipt| !receipt.sending && receipt.text == *caption);
    if told && !sheet && state.pile_open() && !state.in_room() && !state.model.inbox().is_empty() {
        return None;
    }
    let mut width = 440.0_f32;
    if sheet {
        for side in ["task-panel", "asse-detail-sheet", "crm-contact"] {
            if let Some(left) = cx.layout_with(side, |[x, _, _, _]| x) {
                width = width.min((left - 26.0).max(160.0));
            }
        }
    }
    let rail = rail_width(state);
    let (left, mut bottom) = if sheet {
        (18.0, 18.0)
    } else if state.in_room() {
        // The room's own cards stand at the left: beside them.
        (room::left_width(look.window) + 24.0, 28.0)
    } else {
        (if rail > 0.0 { rail + 20.0 } else { 34.0 }, look.shelf.max(20.0) + 8.0)
    };
    if !sheet && let Some([bar, top]) = cx.layout_with("selection-bar", |[x, y, _, _]| [x, y]) {
        width = width.min((bar - left - 8.0).max(0.0));
        if width < 220.0 {
            width = 440.0;
            bottom = f32::max(bottom, look.height - top + 8.0);
        }
    }
    Some(
        row()
            .pin(Some(left), None, None, Some(bottom))
            .child(floating_overlay(
                row().key("activity-toast").role("status").max_w(width)
                    .padding(6.0).pl(16.0).pr(if *undo { 6.0 } else { 16.0 }).min_h(46.0).gap(10.0).center_y().radius(16.0)
                    .child(label(caption, META_STRONG, text_1()).wrap())
                    .children((*undo).then(|| ghost("activity-undo", messages::desktop_app_undo(), None, State::undo_last))),
            )),
    )
}
