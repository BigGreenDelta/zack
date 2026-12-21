//! Inbox snooze (H), as the web's `inbox/Snooze.tsx`: the top card leaves the pile and comes
//! back at a time picked with one key or typed in plain words, or earlier when something on it
//! changes (the server wakes it). Undo wakes it at once.
use crate::{
    State, Submitted,
    api::{self, DateMatch, Edit, InboxItem, Loaded, Page},
    i18n::{self, Lang, messages},
    state::Screen,
};
use chrono::{DateTime, Datelike, Days, Local, NaiveDateTime, NaiveTime, TimeDelta, TimeZone, Utc};
use rune::{Key, KeyEvent, TextEdit, Tx};
use serde_json::{Value, json};

pub const FIELD: &str = "snooze-text";
/// The keys of the menu's entries, in the order the arrows walk them.
const STOPS: [&str; 4] = ["snooze-1", "snooze-2", "snooze-3", FIELD];

/// What the typed words mean so far.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reading {
    /// The server has not answered for these words yet.
    Asking,
    Unknown,
    Past,
    At(DateTime<Local>),
}

/// The open menu: the card it was opened for and what is typed.
pub struct Menu {
    pub card: String,
    /// Measured once, when it opened.
    pub presets: [(&'static str, DateTime<Local>); 3],
    pub text: TextEdit,
    pub reading: Reading,
    /// The words on their way to the server.
    asked: Option<String>,
    /// The words `reading` is for.
    read: String,
    /// Enter was pressed before the answer came: it counts once these words are read.
    enter: Option<String>,
}

/// The three one-click times, measured from `now`.
pub fn presets(now: DateTime<Local>) -> [(&'static str, DateTime<Local>); 3] {
    let nine = |days: u32| {
        let day = now.date_naive() + Days::new(days.into());
        local(day.and_time(nine_o_clock()))
    };
    // Next Monday, a week ahead when today is Monday.
    let to_monday = 7 - now.weekday().num_days_from_monday();
    [
        (messages::web_inbox_snooze_hour(), now + TimeDelta::hours(1)),
        (messages::web_inbox_snooze_tomorrow(), nine(1)),
        (messages::web_inbox_snooze_monday(), nine(to_monday)),
    ]
}

fn nine_o_clock() -> NaiveTime {
    NaiveTime::from_hms_opt(9, 0, 0).unwrap_or_default()
}

/// A wall-clock time on this device; one the clocks skip moves an hour on.
fn local(at: NaiveDateTime) -> DateTime<Local> {
    Local.from_local_datetime(&at).earliest()
        .or_else(|| Local.from_local_datetime(&(at + TimeDelta::hours(1))).earliest())
        .unwrap_or_else(|| Local.from_utc_datetime(&at))
}

/// What `time.parse` reads: the words, and the clock they are meant on (this device's).
pub fn words(text: &str, language: Lang) -> Value {
    json!({ "text": text, "locale": language.code(), "tz": Local::now().format("%:z").to_string() })
}

/// The time the server read in the words. A day without a time means 9:00.
fn read(found: Option<&DateMatch>, now: DateTime<Local>) -> Reading {
    let Some(day) = found.and_then(|found| found.date.as_deref()?.parse().ok()) else { return Reading::Unknown };
    let time = found.and_then(|found| NaiveTime::parse_from_str(found.time.as_deref()?, "%H:%M").ok());
    let at = local(NaiveDateTime::new(day, time.unwrap_or_else(nine_o_clock)));
    if at <= now { Reading::Past } else { Reading::At(at) }
}

/// The one write behind snoozing (`until`) and waking (`None`): the whole card at once.
pub fn payload(item: &InboxItem, until: Option<DateTime<Utc>>) -> Value {
    let rows = item.row_ids();
    let mut body = json!({
        "id": rows.first(),
        "snoozeUntil": until.map(|at| at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
    });
    if rows.len() > 1 {
        body["ids"] = json!(rows[1..]);
    }
    body
}

/// "Di., 22. Dez."
pub fn day(at: DateTime<Local>) -> String {
    messages::desktop_snooze_day(at.day(), i18n::short_month(at.month()), i18n::short_weekday(at.weekday().num_days_from_monday() as usize))
}

pub fn clock(at: DateTime<Local>) -> String {
    at.format("%H:%M").to_string()
}

/// "Di., 22. Dez., 09:00"
pub fn moment(at: DateTime<Local>) -> String {
    messages::desktop_snooze_at(day(at), clock(at))
}

impl State {
    /// Whether `item` can be put away: a card of the person's own Inbox rows. One a link opened
    /// from outside the list has none.
    pub fn snoozable(&self, item: &InboxItem) -> bool {
        self.model.data.as_ref().is_some_and(|data| data.inbox.iter().any(|card| card.id == item.id))
    }

    /// `keyboard`: opened with H, so the first choice shows that Enter takes it.
    pub fn open_snooze(&mut self, keyboard: bool, tx: &mut Tx) -> bool {
        if self.pending.is_some() {
            return false;
        }
        let Some(card) = self.answerable().filter(|card| self.snoozable(card)).map(|card| card.id.clone()) else { return false };
        self.snooze = Some(Menu {
            card,
            presets: presets(Local::now()),
            text: TextEdit::default(),
            reading: Reading::Unknown,
            asked: None,
            read: String::new(),
            enter: None,
        });
        tx.focus_when_shown(STOPS[0], keyboard);
        true
    }

    pub fn close_snooze(&mut self, tx: &mut Tx) {
        self.snooze = None;
        tx.blur();
    }

    /// The card goes at once, with every row it stands for.
    pub fn snooze_until(&mut self, at: DateTime<Local>, tx: &mut Tx) {
        let Some(menu) = self.snooze.take() else { return };
        tx.blur();
        let Some(item) = self.model.inbox().into_iter().find(|card| card.id == menu.card).cloned() else { return };
        self.inbox_ui.leave_card();
        self.submit(Edit::Snooze(item, at.with_timezone(&Utc)), Submitted::Inbox, tx);
    }

    /// Enter in the field: the time it names, as soon as it is read.
    pub fn snooze_enter(&mut self, tx: &mut Tx) {
        let Some(menu) = &mut self.snooze else { return };
        let words = menu.text.text.trim();
        if words.is_empty() {
            return;
        }
        if menu.read != words {
            menu.enter = Some(words.into());
        } else if let Reading::At(at) = menu.reading {
            self.snooze_until(at, tx);
        }
    }

    /// The menu's keys: 1 to 3 pick, the arrows walk, any other letter starts typing. The
    /// page's keys rest while it is open, so none of them decides the card behind it.
    pub fn snooze_key(&mut self, event: &KeyEvent, tx: &mut Tx) -> bool {
        let Some(menu) = &self.snooze else { return false };
        if event.key == Key::Up || event.key == Key::Down {
            let at = STOPS.iter().position(|stop| tx.focused() == Some(stop)).unwrap_or(0);
            let next = if event.key == Key::Up { at.saturating_sub(1) } else { (at + 1).min(STOPS.len() - 1) };
            tx.focus(STOPS[next], true);
            return true;
        }
        let Key::Text(text) = &event.key else { return false };
        if tx.text_focused() || event.mods.ctrl || event.mods.cmd || event.mods.logo || event.mods.alt {
            return false;
        }
        if let Some(index) = ["1", "2", "3"].iter().position(|digit| digit == text) {
            let at = menu.presets[index].1;
            if !tx.key_repeat() {
                self.snooze_until(at, tx);
            }
        } else if let Some(menu) = self.snooze.as_mut().filter(|_| !text.trim().is_empty()) {
            menu.text.insert(text);
            tx.focus(FIELD, true);
        }
        true
    }

    /// Asks for the words as they are typed, one question at a time, and lets go of the menu
    /// when its card left the pile.
    pub fn poll_snooze(&mut self, tx: &mut Tx) -> bool {
        let Some(menu) = &self.snooze else { return false };
        let shown = self.model.screen == Screen::Inbox && !self.inbox_ui.notiert && self.on_card(&menu.card);
        if !shown || self.covers_inbox() {
            self.snooze = None;
            return true;
        }
        let Some(menu) = &mut self.snooze else { return false };
        let words = menu.text.text.trim().to_string();
        let mut changed = false;
        if menu.read != words {
            changed = menu.reading != Reading::Asking;
            menu.reading = if words.is_empty() { Reading::Unknown } else { Reading::Asking };
            if words.is_empty() || words.chars().count() > crate::plan::DATE_WORDS {
                menu.reading = Reading::Unknown;
                menu.read = words;
            } else if menu.asked.is_none() {
                menu.asked = Some(words.clone());
                self.load(Page::Moment(words));
            }
        }
        if let Some(menu) = &mut self.snooze
            && menu.enter.as_ref().is_some_and(|enter| *enter != menu.text.text.trim() || *enter == menu.read)
        {
            let meant = menu.enter.take().is_some_and(|enter| enter == menu.read);
            if let (true, Reading::At(at)) = (meant, menu.reading) {
                self.snooze_until(at, tx);
            }
            changed = true;
        }
        changed
    }

    /// The server's reading of `text`; the field may have moved on, then `poll_snooze` asks again.
    pub fn snooze_read(&mut self, text: String, result: api::Result<Loaded>) {
        let Some(menu) = self.snooze.as_mut().filter(|menu| menu.asked.as_ref() == Some(&text)) else { return };
        menu.asked = None;
        if menu.text.text.trim() != text {
            return;
        }
        menu.reading = match &result {
            Ok(Loaded::DateWords(found)) => read(found.as_ref(), Local::now()),
            _ => Reading::Unknown,
        };
        menu.read = text;
        if let Err(error) = result {
            self.error = Some(error.one_line());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Api, mock::Mock};

    fn at(day: u32, hour: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(2026, 12, day, hour, 30, 0).unwrap()
    }

    fn state() -> (State, Tx) {
        let mut state = State::new();
        let mut mock = Mock::new();
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.model.show(Screen::Inbox);
        state.assume_presented();
        (state, Tx::default())
    }

    fn key(text: &str) -> KeyEvent {
        KeyEvent { key: Key::Text(text.into()), mods: Default::default() }
    }

    #[test]
    fn the_presets_are_an_hour_tomorrow_and_the_next_monday_at_nine() {
        let monday = presets(at(21, 23)).map(|(_, at)| at.format("%m-%d %H:%M").to_string());
        assert_eq!(monday, ["12-22 00:30", "12-22 09:00", "12-28 09:00"]);
        let sunday = presets(at(27, 8)).map(|(_, at)| at.format("%m-%d %H:%M").to_string());
        assert_eq!(sunday, ["12-27 09:30", "12-28 09:00", "12-28 09:00"]);
        assert_eq!(moment(at(22, 9)), "Di., 22. Dez., 09:30");
    }

    #[test]
    fn typed_words_are_a_time_ahead_nine_on_a_bare_day_or_neither() {
        let found = |date: Option<&str>, time: Option<&str>| DateMatch { date: date.map(Into::into), time: time.map(Into::into), ..Default::default() };
        let now = at(21, 12);
        let shown = |reading| match reading { Reading::At(at) => moment(at), other => format!("{other:?}") };
        assert_eq!(shown(read(Some(&found(Some("2026-12-25"), Some("14:00"))), now)), "Fr., 25. Dez., 14:00");
        assert_eq!(shown(read(Some(&found(Some("2026-12-22"), None)), now)), "Di., 22. Dez., 09:00");
        assert_eq!(read(Some(&found(Some("2026-12-21"), None)), now), Reading::Past);
        // A range or a repetition names no day.
        assert_eq!(read(Some(&found(None, Some("14:00"))), now), Reading::Unknown);
        assert_eq!(read(None, now), Reading::Unknown);
    }

    #[test]
    fn one_request_names_every_row_of_the_card_and_waking_sends_null() {
        let row = |id: &str| InboxItem { id: id.into(), ..Default::default() };
        let until = "2026-12-22T08:00:00Z".parse::<DateTime<Utc>>().unwrap();
        assert_eq!(payload(&row("a"), Some(until)), json!({ "id": "a", "snoozeUntil": "2026-12-22T08:00:00.000Z" }));
        let mut card = row("a");
        card.also = vec![("b".into(), api::InboxKind::Answer), ("c".into(), api::InboxKind::Expiry)];
        assert_eq!(payload(&card, None), json!({ "id": "a", "ids": ["b", "c"], "snoozeUntil": null }));
        // A burst's own id is its card key; only its rows are named.
        let burst = InboxItem { id: "burst:x".into(), card: "burst:x".into(), rows: vec![row("d"), row("e")], ..Default::default() };
        assert_eq!(payload(&burst, None), json!({ "id": "d", "ids": ["e"], "snoozeUntil": null }));
    }

    #[test]
    fn h_puts_the_whole_card_away_and_undo_brings_it_back_on_top() {
        let (mut state, mut tx) = state();
        // The card three inbox rows share.
        assert!(state.bring_card("inbox-42-answer") || state.bring_card("inbox-42"));
        state.assume_presented();
        let card = state.card().cloned().unwrap();
        assert_eq!(card.row_ids().len(), 3);
        let waiting = state.model.waiting();
        assert!(crate::capture(&mut state, &key("h"), &mut tx));
        assert_eq!(state.snooze.as_ref().map(|menu| menu.card.as_str()), Some(card.id.as_str()));
        // 1 to 3 belong to the menu, not to the card's own answers.
        assert!(crate::capture(&mut state, &key("2"), &mut tx));
        assert!(state.snooze.is_none());
        assert_eq!(state.model.waiting(), waiting - 1);
        assert!(state.model.inbox().iter().all(|other| other.id != card.id));
        state.undo_last(&mut tx);
        assert_eq!(state.model.waiting(), waiting);
        assert_eq!(state.card().map(|top| top.row_ids()), Some(card.row_ids()));
    }

    #[test]
    fn a_typed_time_waits_for_its_reading_and_a_letter_starts_typing() {
        let (mut state, mut tx) = state();
        let card = state.card().unwrap().id.clone();
        assert!(state.open_snooze(true, &mut tx));
        assert!(state.snooze_key(&key("f"), &mut tx));
        assert_eq!(state.snooze.as_ref().unwrap().text.text, "f");
        state.poll_snooze(&mut tx);
        assert_eq!(state.snooze.as_ref().unwrap().reading, Reading::Unknown);
        state.snooze.as_mut().unwrap().text.replace_text("Freitag 14 Uhr");
        // Enter comes before the words were read.
        state.snooze_enter(&mut tx);
        assert!(state.snooze.is_some());
        state.poll_snooze(&mut tx);
        assert!(state.snooze.is_none());
        assert!(state.model.inbox().iter().all(|other| other.id != card));
    }
}
