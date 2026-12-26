//! What a card in the Inbox offers, as the web's card contract (`apps/web/src/inbox/contract.ts`,
//! `docs/INBOX-CARDS.md`): up to four options, chosen with 1 to 4; at most one option per
//! direction, → the affirmative or recommended one, ← no or not now; an option that cannot be
//! taken back is only armed by an arrow or a swipe. Every card type is drawn from here, in the
//! pile and in the Notiert list, so keys, clicks, swipes and the Notiert rows all choose the
//! same thing. The words are the web's card files' (the webInbox catalogue).

use crate::{
    State,
    api::{InboxAction, InboxItem, InboxKind},
    i18n::messages as m,
    requests::{self, Reply, Side},
};

/// The meaning of a swipe or an arrow key, the same on every card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// → : yes, confirm, the recommended option.
    Right,
    /// ← : no, not now (discard, give back, back to the backlog).
    Left,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tone {
    /// The one chrome button.
    Primary,
    /// Glut: discarding, declining.
    Danger,
    #[default]
    Plain,
}

/// What choosing an option does.
#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    /// A task card's write (`Edit::Inbox`); `Pass` first asks who to hand it to.
    Task(InboxAction),
    /// The request's own answer number `n` (`requests::choices`).
    Request(usize),
    /// Only take note: `inbox.clear` with this action on every row of the card.
    Clear(&'static str),
    /// Take an agent's applied wiki change back: `history.revert` on this event, then clear.
    Revert(String),
    /// A burst: take (`true`) or discard these drafts, by row id, as one undoable step.
    Drafts(bool, Vec<String>),
    /// A step inside a burst card: untick every draft.
    Untick,
    /// Open the card's task, or the list of what stands still; the card stays.
    Open,
    /// Go where the step is taken (connect an agent, check Google); the card stays.
    Go(crate::state::Screen),
    /// A meeting card's answer (`meeting.*`).
    Meeting(MeetingRun),
}

/// What a meeting card can do without its details: answer whether Zack may read the meeting,
/// or discard every open proposal (which publishes nothing). Accepting happens only in the
/// details, next to the full, editable list (`views::meetings::review`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MeetingRun {
    Read,
    Skip,
    DiscardAll,
    /// Nobody could read it: have the model try again (`source.retry`).
    Retry,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CardOption {
    pub label: String,
    /// What it does, in two or three words.
    pub hint: Option<String>,
    pub tone: Tone,
    pub swipe: Option<Dir>,
    /// An arrow or a swipe only arms it; its number or a click does it.
    pub arm: bool,
    /// A step inside the card, not a decision: the card stays.
    pub step: bool,
    pub run: Run,
}

impl CardOption {
    /// Keep 1 for approval even when unticking the last key hides that button.
    pub fn shortcut_number(&self, item: &InboxItem, index: usize) -> usize {
        if self.tone == Tone::Danger && key_card(item).is_some() { 2 } else { index + 1 }
    }

    fn new(label: impl Into<String>, run: Run) -> Self {
        Self { label: label.into(), hint: None, tone: Tone::Plain, swipe: None, arm: false, step: false, run }
    }
    fn hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
    fn primary(mut self) -> Self {
        self.tone = Tone::Primary;
        self
    }
    fn danger(mut self) -> Self {
        self.tone = Tone::Danger;
        self
    }
    fn right(mut self) -> Self {
        self.swipe = Some(Dir::Right);
        self
    }
    fn left(mut self) -> Self {
        self.swipe = Some(Dir::Left);
        self
    }
    fn armed(mut self) -> Self {
        self.arm = true;
        self
    }
    fn stays(mut self) -> Self {
        self.step = true;
        self
    }
}

/// A meeting card (`meeting.card.tsx`): whether to read it at all, or "Alle verwerfen" beside
/// the details where accepting is. A settled meeting is only taken note of.
fn meeting_options(item: &InboxItem) -> Vec<CardOption> {
    let seen = || vec![CardOption::new(m::web_inbox_seen(), Run::Clear("seen")).right()];
    let Some(card) = item.meeting.as_deref() else { return seen() };
    if card.asking() {
        return vec![
            CardOption::new(m::web_inbox_analyse(), Run::Meeting(MeetingRun::Read)).primary().right(),
            CardOption::new(m::web_inbox_discard(), Run::Meeting(MeetingRun::Skip)).hint(m::web_inbox_text_deleted()).danger().left().armed(),
        ];
    }
    let open = card.open();
    if item.unread_meeting() {
        // As `unreadOptions` in `meeting.card.tsx`: the one thing that helps, first.
        let mut options = vec![CardOption::new(m::web_inbox_mark_read(), Run::Clear("seen")).left()];
        if item.action.as_deref() == Some("connect-agent") {
            options.insert(0, CardOption::new(m::web_inbox_connect_agent(), Run::Go(crate::state::Screen::Agents)).primary().right().stays());
        } else if card.source_id().is_some() {
            options.insert(0, CardOption::new(m::web_inbox_try_again(), Run::Meeting(MeetingRun::Retry)).primary().right());
        }
        return options;
    }
    if open == 0 {
        return seen();
    }
    // Discarding needs the proposals' ids, which come with the meeting.
    if card.data.is_none() {
        return Vec::new();
    }
    vec![CardOption::new(m::web_inbox_discard_all(), Run::Meeting(MeetingRun::DiscardAll))
        .hint(m::web_inbox_proposals(open as i64))
        .danger()
        .left()
        .armed()]
}

/// How many drafts a burst card shows before "… und k weitere".
pub const PREVIEW: usize = 3;

impl State {
    /// The options of a card, in the order 1 to 4 choose them.
    pub fn card_options(&self, item: &InboxItem) -> Vec<CardOption> {
        use InboxAction::{Accept, Answer, Drop, Later, Pass};
        if item.is_burst() {
            return self.burst_options(item);
        }
        match item.kind {
            InboxKind::Request => return self.request_options(item),
            InboxKind::MemoryDigest => {
                return vec![CardOption::new(m::web_inbox_done(), Run::Clear("done")).right()];
            }
            InboxKind::Meeting => return meeting_options(item),
            // As `notice.card.tsx`: Google Meet stopped, the step is on the Meetings page.
            InboxKind::Notice if item.google_lost() => {
                return vec![
                    CardOption::new(m::web_inbox_google_check(), Run::Go(crate::state::Screen::Meetings)).primary().right().stays(),
                    CardOption::new(m::web_inbox_mark_read(), Run::Clear("read")).left(),
                ];
            }
            // As `agent.card.tsx`: opening leaves the card, which goes when somebody took the work.
            InboxKind::AgentConnected if item.stands_still() => {
                let mut open = CardOption::new(m::web_inbox_open(), Run::Open).primary();
                open.step = true;
                return vec![open, CardOption::new(m::web_inbox_mark_read(), Run::Clear("read")).right()];
            }
            InboxKind::KeyEnded | InboxKind::AgentConnected | InboxKind::Notice => {
                return vec![CardOption::new(m::web_inbox_mark_read(), Run::Clear("read")).right()];
            }
            // As `doc-change.card.tsx`: "Looks good" keeps the change, "Revert" takes it back.
            InboxKind::DocChange => {
                let event = item.doc_change().and_then(|change| change.event_id);
                let mut options = vec![CardOption::new(if event.is_some() { m::web_inbox_doc_fine() } else { m::web_inbox_mark_read() }, Run::Clear("read")).right()];
                if let Some(event) = event {
                    options.push(CardOption::new(m::web_inbox_doc_revert(), Run::Revert(event)).danger().left());
                }
                return options;
            }
            _ => {}
        }
        // The idea kinds, with the web's options (`task.card.tsx`).
        if item.idea.is_some() {
            let idea = |action| Run::Task(action);
            match item.kind {
                InboxKind::ExperimentDue => {
                    return vec![
                        CardOption::new(m::web_inbox_analyse(), idea(Accept)).primary(),
                        CardOption::new(m::web_inbox_done(), idea(Drop)).right(),
                    ];
                }
                InboxKind::IdeaRevisit => {
                    return vec![
                        CardOption::new(m::web_inbox_reopen(), idea(Accept)).primary().right(),
                        CardOption::new(m::web_inbox_keep_parked(), idea(Drop)).left(),
                    ];
                }
                InboxKind::IdeaDraft => {
                    return vec![
                        CardOption::new(m::web_inbox_accept(), idea(Accept)).hint(m::web_inbox_spark()).primary().right(),
                        CardOption::new(m::web_inbox_discard(), idea(Drop)).danger().left(),
                    ];
                }
                InboxKind::IdeaSuggestion if item.idea.as_ref().is_some_and(|i| i.comment_id.is_some()) => {
                    return vec![
                        CardOption::new(m::web_inbox_accept(), idea(Accept)).primary().right(),
                        CardOption::new(m::web_inbox_discard(), idea(Drop)).danger().left(),
                    ];
                }
                _ => {}
            }
        }
        let Some(task) = item.task.as_ref().filter(|_| item.kind != InboxKind::Unknown) else {
            // A row no card type draws: its title and one way to take note of it.
            return vec![CardOption::new(m::web_inbox_seen(), Run::Clear("seen")).right()];
        };
        let noted = item.is_record();
        let question = matches!(item.kind, InboxKind::Answer | InboxKind::Assigned)
            && task.answer.is_none()
            && task.options.as_ref().is_some_and(|options| !options.is_empty());
        let task_run = |action| Run::Task(action);
        match item.kind {
            _ if question => task
                .options
                .iter()
                .flatten()
                .take(4)
                .enumerate()
                .map(|(index, answer)| CardOption::new(answer, task_run(Answer(index))))
                .collect(),
            InboxKind::Assigned | InboxKind::Answer => vec![
                if noted {
                    CardOption::new(m::web_inbox_seen(), task_run(Accept)).hint(m::web_inbox_option_stays())
                } else {
                    // Its due day while that is ahead: the day it is planned for.
                    let day = task.due_on.as_deref().filter(|due| *due > crate::views::today_date().to_string().as_str())
                        .and_then(crate::views::due_label).map_or_else(|| m::dates_today().into(), |(day, _)| day);
                    CardOption::new(m::web_inbox_option_accept(), task_run(Accept)).hint(day)
                }
                .primary()
                .right(),
                CardOption::new(m::web_inbox_option_backlog(), task_run(Later)).hint(m::web_inbox_option_for_later()),
                CardOption::new(m::web_inbox_option_pass_on(), task_run(Pass(None))),
                CardOption::new(m::web_inbox_hand_back(), task_run(Drop)).hint(m::web_inbox_option_to_sender()).left(),
            ],
            InboxKind::Draft => {
                let mut options = vec![
                    if noted {
                        CardOption::new(m::web_inbox_option_keep(), task_run(Accept)).hint(m::web_inbox_option_stays_entry())
                    } else {
                        CardOption::new(m::web_inbox_option_put_on_plan(), task_run(Accept)).hint(m::web_inbox_option_starts_nothing())
                    }
                    .primary()
                    .right(),
                    CardOption::new(m::web_inbox_discard(), task_run(Drop)).danger().left(),
                ];
                if !noted {
                    options.push(CardOption::new(m::web_inbox_option_pass_on(), task_run(Pass(None))));
                }
                options
            }
            InboxKind::Approval => vec![
                CardOption::new(m::web_inbox_option_sign_off(), task_run(Accept)).hint(m::web_inbox_option_becomes_done()).primary().right(),
                CardOption::new(m::web_inbox_hand_back(), task_run(Drop)).left(),
            ],
            InboxKind::Expiry => vec![
                CardOption::new(m::web_inbox_option_extend(), task_run(Accept)).hint(m::web_inbox_days(7)).primary().right(),
                CardOption::new(m::web_inbox_option_trash(), task_run(Drop)).danger().left(),
            ],
            InboxKind::Suggestion => vec![
                CardOption::new(m::web_inbox_accept(), task_run(Accept)).primary().right(),
                CardOption::new(m::web_inbox_discard(), task_run(Drop)).danger().left(),
            ],
            // The task stands still until this is resolved: opening it does not clear the card.
            InboxKind::Mention if item.blocker_names_you() => {
                let mut open = CardOption::new(m::web_inbox_open(), Run::Open);
                open.step = true;
                vec![
                    CardOption::new(m::web_inbox_option_resolved(), task_run(InboxAction::Resolve)).hint(m::web_inbox_option_resolved_hint()).primary().right(),
                    open,
                    CardOption::new(m::web_inbox_mark_read(), task_run(Drop)),
                ]
            }
            InboxKind::Mention => vec![
                CardOption::new(m::web_inbox_open(), task_run(Accept)).primary(),
                CardOption::new(m::web_inbox_mark_read(), task_run(Drop)).right(),
            ],
            _ => vec![CardOption::new(m::web_inbox_seen(), Run::Clear("seen")).right()],
        }
    }

    /// A request card's answers, from the request itself.
    fn request_options(&self, item: &InboxItem) -> Vec<CardOption> {
        let (choices, _) = self.request_choices(item);
        choices
            .into_iter()
            .enumerate()
            .take(4)
            .map(|(index, choice)| CardOption {
                hint: choice.hint_text.clone().or_else(|| choice.hint.map(str::to_string)),
                tone: if choice.danger {
                    Tone::Danger
                } else if choice.recommended || (choice.side == Some(Side::Right) && !matches!(choice.reply, Reply::Seen)) {
                    Tone::Primary
                } else {
                    Tone::Plain
                },
                swipe: match choice.side {
                    Some(Side::Right) => Some(Dir::Right),
                    Some(Side::Down) => Some(Dir::Left),
                    None => None,
                },
                arm: choice.arm,
                step: choice.step,
                label: choice.label,
                run: Run::Request(index),
            })
            .collect()
    }

    /// The drafts of a burst the person ticked, by row id; none ticked is "all".
    pub fn burst_ticked(&self, item: &InboxItem) -> Vec<String> {
        let ticked = self.inbox_ui.ticked.get(&item.id).map_or(&[][..], Vec::as_slice);
        item.rows.iter().map(|row| row.id.clone()).filter(|id| ticked.contains(id)).collect()
    }

    /// Take all, discard all; with some ticked: take those, discard the rest, or untick.
    fn burst_options(&self, item: &InboxItem) -> Vec<CardOption> {
        let all: Vec<String> = item.rows.iter().map(|row| row.id.clone()).collect();
        let chosen = self.burst_ticked(item);
        let rest: Vec<String> = all.iter().filter(|id| !chosen.contains(id)).cloned().collect();
        let drafts = |count: usize| m::web_inbox_drafts(count as i64);
        // One sender's tasks: all are accepted in one step, a ticked one can be handed back.
        if item.is_assignments() {
            if chosen.is_empty() {
                return vec![
                    CardOption::new(m::web_inbox_assignments_accept_all(), Run::Drafts(true, all.clone()))
                        .hint(m::web_inbox_tasks(all.len() as i64))
                        .primary()
                        .right(),
                ];
            }
            let today = crate::views::today_date().to_string();
            let later = item.rows.iter().filter(|row| chosen.contains(&row.id))
                .any(|row| row.task.as_ref().and_then(|task| task.due_on.as_ref()).is_some_and(|due| *due > today));
            let mut untick = CardOption::new(m::web_inbox_clear_selection(), Run::Untick);
            untick.step = true;
            return vec![
                CardOption {
                    // Work due later goes on its own day.
                    hint: if rest.is_empty() { (!later).then(|| m::dates_today().into()) } else { Some(m::web_inbox_rest_stays().into()) },
                    ..CardOption::new(m::web_inbox_assignments_accept(chosen.len()), Run::Drafts(true, chosen.clone()))
                }
                    .primary()
                    .right(),
                CardOption::new(m::web_inbox_assignments_hand_back(chosen.len()), Run::Drafts(false, chosen))
                    .hint(m::web_inbox_option_to_sender())
                    .left()
                    .armed(),
                untick,
            ];
        }
        if !chosen.is_empty() && chosen.len() < all.len() {
            let mut untick = CardOption::new(m::web_inbox_clear_selection(), Run::Untick);
            untick.step = true;
            return vec![
                CardOption::new(m::web_inbox_accept_count(chosen.len()), Run::Drafts(true, chosen))
                    .hint(m::web_inbox_rest_stays())
                    .primary()
                    .right(),
                CardOption::new(m::web_inbox_discard_rest(), Run::Drafts(false, rest.clone()))
                    .hint(drafts(rest.len()))
                    .danger()
                    .left()
                    .armed(),
                untick,
            ];
        }
        vec![
            CardOption::new(m::inbox_adopt_all(), Run::Drafts(true, all.clone()))
                .hint(m::web_inbox_tasks(all.len() as i64))
                .primary()
                .right(),
            CardOption::new(m::web_inbox_discard_all(), Run::Drafts(false, all.clone()))
                .hint(drafts(all.len()))
                .danger()
                .left()
                .armed(),
        ]
    }

    /// The option a Notiert row's main button runs: the card's right-hand one, or its only one
    /// (the web's `keepOf`).
    pub fn keep_of(&self, item: &InboxItem) -> Option<CardOption> {
        let options = self.card_options(item);
        options
            .iter()
            .find(|option| option.swipe == Some(Dir::Right))
            .cloned()
            .or_else(|| (options.len() == 1).then(|| options[0].clone()))
    }

    /// The option a Notiert row's second button runs: the card's left-hand one.
    pub fn drop_of(&self, item: &InboxItem) -> Option<CardOption> {
        self.card_options(item).into_iter().find(|option| option.swipe == Some(Dir::Left))
    }
}

/// The conversation the drafts were taken from, else "47 drafts from @agent".
pub fn burst_title(item: &InboxItem) -> String {
    if item.is_assignments() {
        return m::web_inbox_assignments(item.rows.len() as i64, format!("@{}", item.from.as_deref().unwrap_or_default()));
    }
    item.source_title.clone().unwrap_or_else(|| draft_bundle(item))
}

fn draft_bundle(item: &InboxItem) -> String {
    m::inbox_draft_bundle(item.from.as_deref().unwrap_or("agent"), item.rows.len() as i64)
}

/// Where a burst came from: who took it from the conversation, or when the agent made it.
pub fn burst_origin(item: &InboxItem) -> String {
    if item.source_title.is_some() {
        return draft_bundle(item);
    }
    let times: Vec<chrono::DateTime<chrono::Local>> = item
        .rows
        .iter()
        .filter_map(|row| row.created_at.as_deref().and_then(crate::api::parse_time))
        .map(|at| at.with_timezone(&chrono::Local))
        .collect();
    let (Some(first), Some(last)) = (times.first(), times.last()) else {
        return m::desktop_inbox_proposed_in_one_go().into();
    };
    let day = first.format(m::desktop_inbox_day_month_format()).to_string();
    let (from, to) = (first.format("%H:%M").to_string(), last.format("%H:%M").to_string());
    if from == to {
        m::web_inbox_proposed_at(&day, &from)
    } else {
        m::web_inbox_proposed_between(&day, &from, &to)
    }
}

/// The first drafts of a burst, then how many more.
pub fn burst_preview(item: &InboxItem) -> Vec<String> {
    let mut lines: Vec<String> = item
        .rows
        .iter()
        .take(PREVIEW)
        .map(|row| format!("• {}", row.task.as_ref().map_or(m::web_inbox_eyebrow_draft(), |t| t.title.as_str())))
        .collect();
    if item.rows.len() > PREVIEW {
        lines.push(m::web_inbox_and_more(item.rows.len() - PREVIEW));
    }
    lines
}

/// The line under a burst: what to do, or what is ticked.
pub fn burst_ask(state: &State, item: &InboxItem) -> String {
    let chosen = state.burst_ticked(item).len();
    if chosen > 0 && (item.is_assignments() || chosen < item.rows.len()) {
        m::web_inbox_burst_picked(chosen, item.rows.len() - chosen)
    } else if item.is_assignments() {
        m::web_inbox_ask_assignments().into()
    } else {
        m::web_inbox_burst_ask().into()
    }
}

/// The key request behind a card, when it is one this person decides now.
pub fn key_card(item: &InboxItem) -> Option<(&requests::KeyReview, &requests::KeyCard)> {
    let request = item.request.as_deref().filter(|r| !r.expired())?;
    request.key_review()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{api::Api, mock::Mock, requests::Field, state::Screen};
    use rune::Tx;

    /// The full pile on the mock: one agent's 25 and 20 drafts, a second agent's three, a
    /// single draft, two questions, a key request, the day's digest.
    fn stapel() -> (State, Tx) {
        let mut state = State::new();
        let mut mock = Mock::new();
        crate::mock::inbox::stapel(&mut mock);
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.model.show(Screen::Inbox);
        state.assume_presented();
        (state, Tx::default())
    }

    fn burst(state: &State, size: usize) -> InboxItem {
        state.model.inbox().into_iter().find(|c| c.is_burst() && c.rows.len() == size).cloned().unwrap()
    }

    fn on_top(state: &mut State, id: &str) {
        state.bring_card(id);
        state.assume_presented();
        assert_eq!(state.card().unwrap().id, id);
    }

    /// One sender's tasks beside a blocker that names the person, as the server stamps them.
    fn from_a_colleague() -> State {
        let row = |num: u32, kind: InboxKind, card: &str| InboxItem {
            id: format!("row-{num}"),
            kind,
            card: card.into(),
            from: Some("toni".into()),
            from_kind: Some("human".into()),
            created_at: Some(format!("2026-12-01T0{num}:00:00Z")),
            task: Some(crate::api::Task { id: format!("t{num}"), num, title: format!("Aufgabe {num}"), ..Default::default() }),
            ..Default::default()
        };
        let mut blocked = row(9, InboxKind::Mention, "mention:c9");
        blocked.comment_id = Some("c9".into());
        blocked.comment_kind = Some("blocker".into());
        blocked.blocker = Some("@me muss freigeben".into());
        let mut read = row(1, InboxKind::Mention, "mention:c1");
        read.comment_kind = Some("comment".into());
        let mut data = crate::api::Snapshot::default();
        data.inbox = crate::api::cards(vec![
            read,
            row(2, InboxKind::Assigned, "assigned:toni"),
            row(3, InboxKind::Assigned, "assigned:toni"),
            row(4, InboxKind::Assigned, "task:t4"),
            blocked,
        ]);
        let mut state = State::new();
        state.model.replace(data);
        state.model.show(Screen::Inbox);
        state
    }

    #[test]
    fn one_senders_tasks_are_one_card_accepted_together_or_handed_back_alone() {
        let mut state = from_a_colleague();
        assert_eq!(state.model.waiting(), 4);
        let card = state.model.inbox().into_iter().find(|c| c.is_assignments()).cloned().unwrap();
        assert_eq!(burst_title(&card), m::web_inbox_assignments(2, "@toni"));
        let options = state.card_options(&card);
        assert_eq!(options.len(), 1);
        assert_eq!(options[0].run, Run::Drafts(true, vec!["row-2".into(), "row-3".into()]));
        // One ticked: that one is taken or goes back, the other stays.
        state.tick_draft(&card.id, "row-3");
        let options = state.card_options(&card);
        assert_eq!(options.iter().map(|o| o.run.clone()).collect::<Vec<_>>(), [
            Run::Drafts(true, vec!["row-3".into()]),
            Run::Drafts(false, vec!["row-3".into()]),
            Run::Untick,
        ]);
        // Handing back trashes nothing; accepting only moves a task out of the backlog.
        let task = |status| crate::api::Task { status, ..Default::default() };
        use crate::api::Status::{Backlog, Todo};
        assert_eq!(card.bundle_status(&task(Todo), false), None);
        assert_eq!(card.bundle_status(&task(Todo), true), None);
        assert_eq!(card.bundle_status(&task(Backlog), true), Some(Todo));
        // A single assignment is the card it always was.
        let single = state.model.inbox().into_iter().find(|c| c.card == "task:t4").cloned().unwrap();
        assert_eq!(state.card_options(&single).len(), 4);
    }

    #[test]
    fn a_blocker_that_names_the_person_comes_first_and_is_resolved_on_the_card() {
        let state = from_a_colleague();
        let pile = state.model.inbox();
        assert_eq!(pile[0].card, "mention:c9");
        assert!(requests::waiting(pile[0]));
        let options = state.card_options(pile[0]);
        assert_eq!(options.iter().map(|o| o.run.clone()).collect::<Vec<_>>(), [
            Run::Task(InboxAction::Resolve), Run::Open, Run::Task(InboxAction::Drop),
        ]);
        // Opening the task leaves the card; an ordinary mention stays as it was.
        assert!(options[1].step);
        let mention = pile.into_iter().find(|c| c.card == "mention:c1").unwrap();
        assert!(!requests::waiting(mention));
        assert_eq!(state.card_options(mention).len(), 2);
    }

    #[test]
    fn work_that_stands_still_opens_where_it_can_be_handed_on() {
        let standing = |tasks: serde_json::Value, agent: bool| InboxItem {
            id: "off".into(),
            kind: InboxKind::AgentConnected,
            card: "agent_connected:off".into(),
            role: crate::api::Role::Blocker,
            action: Some("reassign".into()),
            title: Some("@helper wurde abgeschaltet.".into()),
            patch: Some(serde_json::json!({ "kind": "off", "handle": "helper", "agent": agent, "tasks": tasks, "routines": [] })),
            ..Default::default()
        };
        let two = serde_json::json!([{ "num": 1 }, { "num": 2 }]);
        let mut tx = Tx::default();
        for (item, screen) in [(standing(two.clone(), true), Screen::Pinnwand), (standing(two, false), Screen::Alle)] {
            let mut data = crate::api::Snapshot::default();
            data.inbox = crate::api::cards(vec![item.clone()]);
            let mut state = State::new();
            state.model.replace(data);
            state.model.show(Screen::Inbox);
            assert_eq!(state.model.waiting(), 1);
            let options = state.card_options(&item);
            assert_eq!(options.iter().map(|o| o.run.clone()).collect::<Vec<_>>(), [Run::Open, Run::Clear("read")]);
            assert!(options[0].step);
            assert!(state.open_card_task(&mut tx));
            assert_eq!(state.model.screen, screen);
            assert_eq!(state.model.filter.person.as_deref(), (screen == Screen::Alle).then_some("helper"));
        }
    }

    #[test]
    fn fifty_four_rows_are_eight_cards_and_the_count_says_eight() {
        let (state, _) = stapel();
        let pile = state.model.inbox();
        let sizes: Vec<usize> = pile.iter().filter(|c| c.is_burst()).map(|c| c.rows.len()).collect();
        assert_eq!(sizes.len(), 3, "{sizes:?}");
        for size in [25, 20, 3] {
            assert!(sizes.contains(&size), "{sizes:?}");
        }
        assert_eq!(pile.len(), 8, "{:?}", pile.iter().map(|c| &c.card).collect::<Vec<_>>());
        assert_eq!(state.model.waiting(), 8);
        let first = burst(&state, 25);
        assert_eq!(burst_title(&first), "25 Vorschläge von @codex-mara");
        assert_eq!(first.id, first.card);
        assert!(first.card.starts_with("burst:codex-mara:"));
    }

    /// The card on top of a scene, with the labels of its options.
    fn scene_card(scene: impl FnOnce(&mut State)) -> (State, InboxItem, Vec<String>) {
        let mut state = State::new();
        state.mock = Some(Mock::new());
        scene(&mut state);
        let item = state.card().cloned().unwrap();
        let labels = state.card_options(&item).into_iter().map(|o| o.label).collect();
        (state, item, labels)
    }

    #[test]
    fn what_nobody_could_read_and_a_lost_google_wait_with_the_one_step_that_helps() {
        use crate::views::meetings::scenes::{card_google, card_unread};
        let first = |state: &mut State, item: &InboxItem| {
            let option = state.card_options(item).remove(0);
            state.run_option(item.clone(), option, &mut Tx::default())
        };
        let (mut state, item, labels) = scene_card(|s| card_unread(s, "connect-agent"));
        assert!(!item.is_record());
        assert_eq!(labels, [m::web_inbox_connect_agent(), m::web_inbox_mark_read()]);
        // Going there is a step: the card stays until an agent has read the meeting.
        assert!(!first(&mut state, &item));
        assert_eq!(state.model.screen, Screen::Agents);

        let (_, item, labels) = scene_card(|s| card_unread(s, "retry"));
        assert_eq!(labels, [m::web_inbox_try_again(), m::web_inbox_mark_read()]);
        assert_eq!(state.card_options(&item)[0].run, Run::Meeting(MeetingRun::Retry));

        let (mut state, item, labels) = scene_card(card_google);
        assert!(!item.is_record());
        assert_eq!(labels, [m::web_inbox_google_check(), m::web_inbox_mark_read()]);
        assert!(!first(&mut state, &item));
        assert_eq!(state.model.screen, Screen::Meetings);
    }

    #[test]
    fn a_meeting_zack_asks_about_says_why_once_it_is_read() {
        use crate::api::meetings::{Meeting, MeetingCard};
        let ask = |meeting: Option<serde_json::Value>| {
            let item = InboxItem {
                kind: InboxKind::Meeting,
                meeting: Some(Box::new(MeetingCard {
                    state: Some("asking".into()),
                    data: meeting.map(|m| Box::new(serde_json::from_value::<Meeting>(m).unwrap())),
                    ..Default::default()
                })),
                ..Default::default()
            };
            crate::views::inbox_cards::ask_line(&State::new(), &item)
        };
        assert_eq!(ask(None), None);
        assert_eq!(ask(Some(serde_json::json!({ "noCalendarEntry": true }))).as_deref(), Some(m::web_inbox_meeting_ask_no_calendar()));
        assert_eq!(ask(Some(serde_json::json!({ "external": true }))).as_deref(), Some(m::web_inbox_meeting_ask_external()));
        assert_eq!(ask(Some(serde_json::json!({}))).as_deref(), Some(m::web_inbox_meeting_ask_private()));
    }

    #[test]
    fn an_assignment_from_ones_own_agent_is_a_record_not_a_card() {
        let (state, _) = stapel();
        assert!(state.model.inbox().iter().all(|c| c.id != "in-380"));
        let noted = state.model.records();
        let assigned = noted.iter().find(|c| c.id == "in-380").unwrap();
        assert_eq!(state.keep_of(assigned).unwrap().label, "Gesehen");
        // So are an ended key grant and a withdrawn question, each with its own button.
        assert_eq!(state.keep_of(noted.iter().find(|c| c.id == "in-e1").unwrap()).unwrap().label, "Gelesen");
        assert_eq!(state.keep_of(noted.iter().find(|c| c.id == "in-w1").unwrap()).unwrap().label, "Gesehen");
    }

    #[test]
    fn some_of_a_burst_are_taken_in_one_step_undone_in_one_step_and_the_rest_discarded() {
        let (mut state, mut tx) = stapel();
        let card = burst(&state, 25);
        on_top(&mut state, &card.id);
        let waiting = state.model.waiting();
        let labels = |state: &State| state.card_options(state.card().unwrap()).into_iter().map(|o| o.label).collect::<Vec<_>>();
        assert_eq!(labels(&state), ["Alle übernehmen", "Alle verwerfen"]);
        for row in card.rows.iter().take(3) {
            state.tick_draft(&card.id, &row.id);
        }
        assert_eq!(labels(&state), ["3 übernehmen", "Rest verwerfen", "Auswahl aufheben"]);
        // Taking three keeps the card, with the same key, where it was.
        assert!(!state.inbox_option(0, &mut tx));
        let left = state.card().unwrap().clone();
        assert_eq!((left.id.as_str(), left.rows.len()), (card.id.as_str(), 22));
        assert_eq!(state.model.waiting(), waiting);
        let todo = |state: &State, n: usize| state.model.data.as_ref().unwrap().tasks.iter()
            .filter(|t| card.rows.iter().take(n).any(|r| r.task.as_ref().is_some_and(|rt| rt.id == t.id)))
            .all(|t| t.status == crate::api::Status::Todo);
        assert!(todo(&state, 3));
        // One undo brings all three back, into the same card.
        state.undo_last(&mut tx);
        let back = state.model.inbox().into_iter().find(|c| c.id == card.id).cloned().unwrap();
        assert_eq!(back.rows.len(), 25);
        assert!(state.undo.is_none());
        // Discarding the rest: armed by ←, done by a second ←, one write for all of them.
        on_top(&mut state, &card.id);
        for row in card.rows.iter().take(3) {
            state.tick_draft(&card.id, &row.id);
        }
        assert!(!state.inbox_direct(Dir::Left, &mut tx), "the first ← only arms");
        assert_eq!(state.card().unwrap().rows.len(), 25);
        assert!(!state.inbox_direct(Dir::Left, &mut tx));
        assert_eq!(state.card().unwrap().rows.len(), 3);
        // Then the three are taken: the card leaves the pile, the count drops by one.
        assert!(state.inbox_direct(Dir::Right, &mut tx));
        assert!(state.model.inbox().iter().all(|c| c.id != card.id));
        assert_eq!(state.model.waiting(), waiting - 1);
    }

    #[test]
    fn a_new_draft_joins_its_open_burst_without_the_card_moving() {
        let (mut state, _) = stapel();
        let card = burst(&state, 20);
        let order: Vec<String> = state.model.inbox().iter().map(|c| c.id.clone()).collect();
        // The server lists one more draft of the same go: same card key, one more row.
        let mut snapshot = state.mock.as_mut().unwrap().snapshot().unwrap();
        let at = snapshot.inbox.iter().position(|c| c.id == card.id).unwrap();
        let mut extra = snapshot.inbox[at].rows[0].clone();
        extra.id = "in-399".into();
        extra.created_at = Some((chrono::Utc::now() - chrono::TimeDelta::minutes(35)).to_rfc3339());
        let mut rows = snapshot.inbox[at].rows.clone();
        rows.push(extra);
        snapshot.inbox.remove(at);
        let mut regrouped = crate::api::cards(rows);
        snapshot.inbox.insert(at, regrouped.remove(0));
        state.model.replace(snapshot);
        assert_eq!(state.model.inbox().iter().map(|c| c.id.clone()).collect::<Vec<_>>(), order);
        assert_eq!(burst(&state, 21).id, card.id);
    }

    #[test]
    fn clearing_the_last_key_does_not_move_decline_to_one() {
        let (mut state, mut tx) = stapel();
        on_top(&mut state, "in-k1");
        state.tick_key("k1", "lantern-webhooks/LANTERN_WEBHOOK_SECRET");
        state.tick_key("k1", "lantern-test/LANTERN_TEST_TOKEN");
        assert!(!state.inbox_option(0, &mut tx));
        assert_eq!(state.card().unwrap().id, "in-k1");
        assert!(state.inbox_option(1, &mut tx));
        assert!(state.model.inbox().iter().all(|c| c.id != "in-k1"));
    }

    #[test]
    fn a_key_request_is_approved_in_part_or_declined_with_a_message() {
        let (mut state, mut tx) = stapel();
        on_top(&mut state, "in-k1");
        let card = state.card().unwrap().clone();
        let (_, key) = key_card(&card).unwrap();
        // Every name with its collection, and when it applies.
        let parts: Vec<(&str, Option<&str>)> = key.items.iter().map(|p| (p.bundle.as_str(), p.next.as_ref().map(|n| n.handle.as_str()))).collect();
        assert_eq!(parts, [("lantern-test", None), ("lantern-webhooks", Some("jonas"))]);
        let labels = |state: &State| state.card_options(state.card().unwrap()).into_iter().map(|o| o.label).collect::<Vec<_>>();
        assert_eq!(labels(&state), ["Alle freigeben", "Ablehnen"]);
        // The boxes carry what the server offered (collection/NAME) and go back as they came.
        state.tick_key("k1", "lantern-webhooks/LANTERN_WEBHOOK_SECRET");
        assert_eq!(labels(&state), ["1 von 2 freigeben", "Ablehnen"]);
        // Only the immediate grant is still selected. Jonas has nothing to decide.
        assert_eq!(state.card_options(&card)[0].hint, Some(requests::minutes_text(key.minutes)));
        let (choices, fields) = state.request_choices(&card);
        assert!(matches!(&choices[0].reply, requests::Reply::Keys(keys) if keys == &["lantern-test/LANTERN_TEST_TOKEN".to_string()]));
        assert_eq!(fields, [Field::Decline]);
        // Declined with a message instead: the note goes with it.
        assert!(state.request_field(Some(Field::Decline), &mut tx));
        state.inbox_ui.decline.replace_text("Bitte erst nächste Woche");
        state.request_send(Field::Decline, &mut tx);
        assert!(state.model.inbox().iter().all(|c| c.id != "in-k1"));
        assert!(state.inbox_ui.decline.text.is_empty());
        let receipt = state.inbox_ui.receipt.as_ref().unwrap();
        assert_eq!(receipt.text, "Anfrage von @scout-toni abgelehnt");
    }

    #[test]
    fn a_digest_line_is_settled_in_place_and_the_card_leaves_when_all_are() {
        let (mut state, mut tx) = stapel();
        let digest = state.model.inbox().into_iter().find(|c| c.kind == InboxKind::MemoryDigest).cloned().unwrap();
        let lines = digest.digest.clone().unwrap().lines;
        assert_eq!(digest.digest.as_ref().unwrap().open(), 5, "hints, dormant projects and the overflow line do not wait");
        let settle = |state: &mut State, tx: &mut Tx, id: &str| {
            let line = lines.iter().find(|l| l.id == id).cloned().unwrap();
            state.submit(crate::api::Edit::DigestLine { row: digest.id.clone(), line }, crate::Submitted::None, tx);
        };
        settle(&mut state, &mut tx, "d-3");
        let now = state.model.inbox().into_iter().find(|c| c.id == digest.id).cloned().unwrap();
        assert_eq!(now.digest.as_ref().unwrap().open(), 4);
        assert!(now.digest.as_ref().unwrap().lines.iter().any(|l| l.id == "d-3" && l.resolved));
        // The corrections, the suggestion and the draft; hints and dormant projects never need settling.
        for id in ["d-0", "d-8", "d-1", "d-2"] {
            settle(&mut state, &mut tx, id);
        }
        assert!(state.model.inbox().iter().all(|c| c.id != digest.id));
        assert!(state.model.records().iter().any(|c| c.id == digest.id));
    }

    #[test]
    fn keys_choose_options_by_number_and_direction_and_move_through_the_pile() {
        let (mut state, mut tx) = stapel();
        let order: Vec<String> = state.model.inbox().iter().map(|c| c.id.clone()).collect();
        // ↓ puts the top card behind the others; ↑ brings the last one back to the front.
        assert!(state.inbox_move(1));
        assert_eq!(state.card().unwrap().id, order[1]);
        assert_eq!(state.model.inbox().last().unwrap().id, order[0]);
        state.assume_presented();
        assert!(state.inbox_move(-1));
        assert_eq!(state.card().unwrap().id, order[0]);
        // ← on a card without a "no" (the digest only has "Erledigt") skips it.
        let digest = state.model.inbox().into_iter().find(|c| c.kind == InboxKind::MemoryDigest).map(|c| c.id.clone()).unwrap();
        on_top(&mut state, &digest);
        assert!(state.inbox_direct(Dir::Left, &mut tx));
        assert_eq!(state.model.inbox().last().unwrap().id, digest);
        assert_eq!(state.model.waiting(), 8);
        // 2 on the second question chooses its second option.
        on_top(&mut state, "in-r6");
        assert!(state.inbox_option(1, &mut tx));
        assert!(state.inbox_ui.receipt.as_ref().unwrap().text.contains("An das ganze Team"));
        // A number past the options does nothing.
        state.assume_presented();
        let top = state.card().unwrap().id.clone();
        assert!(!state.inbox_option(3, &mut tx));
        assert_eq!(state.card().unwrap().id, top);
    }
    #[test]
    fn an_agents_change_is_kept_with_passt_or_taken_back() {
        let (state, _) = stapel();
        let mut change = state.model.records().into_iter().find(|c| c.kind == InboxKind::DocChange).cloned().unwrap();
        let labels = |options: Vec<CardOption>| options.into_iter().map(|o| (o.label, o.run, o.swipe)).collect::<Vec<_>>();
        assert_eq!(
            labels(state.card_options(&change)),
            vec![
                ("Passt".to_string(), Run::Clear("read"), Some(Dir::Right)),
                ("Zurücknehmen".to_string(), Run::Revert("ev-change-1".into()), Some(Dir::Left)),
            ]
        );
        // Without an event there is nothing to take back: it is only read.
        change.patch = Some(serde_json::json!({ "doc": "workshop-ablauf" }));
        assert_eq!(labels(state.card_options(&change)), vec![("Gelesen".to_string(), Run::Clear("read"), Some(Dir::Right))]);
    }

    #[test]
    fn morning_mix_is_three_cards_with_own_agent_drafts_and_clean_merges_in_notiert() {
        let mut state = State::new();
        let mut mock = Mock::new();
        crate::mock::inbox::morgen(&mut mock);
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        state.model.show(Screen::Inbox);
        // Mara's task, Jonas's mention and the 3 promises Toni's own agent took from one
        // conversation wait; its 57 other drafts are one line under Notiert (`ownAgentDraft`).
        assert_eq!(state.model.waiting(), 3);
        assert_eq!(state.model.inbox().len(), 3);
        assert_eq!(burst(&state, 3).card, "burst:source:meeting-import");
        let harvests: Vec<(String, usize)> =
            state.model.harvests().into_iter().map(|(agent, rows)| (agent, rows.len())).collect();
        assert_eq!(harvests, vec![("claude-toni".to_string(), 57)]);
        assert_eq!(
            state.model.data.as_ref().and_then(|d| d.area_review.as_deref()),
            Some("m-areas")
        );
        assert_eq!(state.model.records().len(), 3);
    }

    #[test]
    fn settled_digest_with_hints_keeps_readable_title_and_localized_areas_copy() {
        let (mut state, mut tx) = stapel();
        let digest = state.model.inbox().into_iter().find(|c| c.kind == InboxKind::MemoryDigest).cloned().unwrap();
        let lines = digest.digest.clone().unwrap().lines;
        for id in ["d-3", "d-0", "d-8", "d-1", "d-2"] {
            let line = lines.iter().find(|l| l.id == id).cloned().unwrap();
            state.submit(crate::api::Edit::DigestLine { row: digest.id.clone(), line }, crate::Submitted::None, &mut tx);
        }
        let noted = state.model.records().into_iter().find(|c| c.id == digest.id).cloned().unwrap();
        assert!(crate::views::inbox_cards::title(&noted).contains("Hinweis"));
        assert_eq!(
            crate::i18n::messages::memory_upkeep_areas_title_in(crate::i18n::Lang::En),
            "Review areas"
        );
        assert_eq!(
            crate::i18n::messages::memory_upkeep_areas_title_in(crate::i18n::Lang::De),
            "Bereiche prüfen"
        );
    }
}
