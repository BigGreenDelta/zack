//! What a card in the Inbox offers, as the web's card contract (`apps/web/src/inbox/contract.ts`,
//! `docs/INBOX-CARDS.md`): up to four options, chosen with 1 to 4; at most one option per
//! direction, → the affirmative or recommended one, ← no or not now; an option that cannot be
//! taken back is only armed by an arrow or a swipe. Every card type is drawn from here, in the
//! pile and in the Notiert list, so keys, clicks, swipes and the Notiert rows all choose the
//! same thing. The German text matches the web's card files.

use crate::{
    State,
    api::{InboxAction, InboxItem, InboxKind},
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
    /// A burst: take (`true`) or discard these drafts, by row id, as one undoable step.
    Drafts(bool, Vec<String>),
    /// A step inside a burst card: untick every draft.
    Untick,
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
                return vec![CardOption::new("Erledigt", Run::Clear("done")).right()];
            }
            InboxKind::KeyEnded | InboxKind::AgentConnected | InboxKind::Notice => {
                return vec![CardOption::new("Gelesen", Run::Clear("read")).right()];
            }
            _ => {}
        }
        let Some(task) = item.task.as_ref().filter(|_| item.kind != InboxKind::Unknown) else {
            // A row no card type draws: its title and one way to take note of it.
            return vec![CardOption::new("Gesehen", Run::Clear("seen")).right()];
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
                    CardOption::new("Gesehen", task_run(Accept)).hint("Bleibt, wie es ist")
                } else {
                    CardOption::new("Annehmen", task_run(Accept)).hint("Heute")
                }
                .primary()
                .right(),
                CardOption::new("Backlog", task_run(Later)).hint("für später"),
                CardOption::new("Weitergeben …", task_run(Pass(None))),
                CardOption::new("Zurückgeben", task_run(Drop)).hint("an Absender").left(),
            ],
            InboxKind::Draft => {
                let mut options = vec![
                    if noted {
                        CardOption::new("Festschreiben", task_run(Accept)).hint("Bleibt als Eintrag")
                    } else {
                        CardOption::new("Auf den Plan setzen", task_run(Accept)).hint("Startet nichts")
                    }
                    .primary()
                    .right(),
                    CardOption::new("Verwerfen", task_run(Drop)).danger().left(),
                ];
                if !noted {
                    options.push(CardOption::new("Weitergeben …", task_run(Pass(None))));
                }
                options
            }
            InboxKind::Approval => vec![
                CardOption::new("Abnehmen", task_run(Accept)).hint("Wird erledigt").primary().right(),
                CardOption::new("Zurückgeben", task_run(Drop)).left(),
            ],
            InboxKind::Expiry => vec![
                CardOption::new("Verlängern", task_run(Accept)).hint("7 Tage").primary().right(),
                CardOption::new("Weg damit", task_run(Drop)).danger().left(),
            ],
            InboxKind::Suggestion => vec![
                CardOption::new("Übernehmen", task_run(Accept)).primary().right(),
                CardOption::new("Verwerfen", task_run(Drop)).danger().left(),
            ],
            InboxKind::Mention => vec![
                CardOption::new("Öffnen", task_run(Accept)).primary(),
                CardOption::new("Gelesen", task_run(Drop)).right(),
            ],
            _ => vec![CardOption::new("Gesehen", Run::Clear("seen")).right()],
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
        let drafts = |count: usize| if count == 1 { "1 Entwurf".to_string() } else { format!("{count} Entwürfe") };
        if !chosen.is_empty() && chosen.len() < all.len() {
            let mut untick = CardOption::new("Auswahl aufheben", Run::Untick);
            untick.step = true;
            return vec![
                CardOption::new(format!("{} übernehmen", chosen.len()), Run::Drafts(true, chosen))
                    .hint("Der Rest bleibt hier")
                    .primary()
                    .right(),
                CardOption::new("Rest verwerfen", Run::Drafts(false, rest.clone()))
                    .hint(drafts(rest.len()))
                    .danger()
                    .left()
                    .armed(),
                untick,
            ];
        }
        vec![
            CardOption::new("Alle übernehmen", Run::Drafts(true, all.clone()))
                .hint(if all.len() == 1 { "1 Aufgabe".to_string() } else { format!("{} Aufgaben", all.len()) })
                .primary()
                .right(),
            CardOption::new("Alle verwerfen", Run::Drafts(false, all.clone()))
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

/// "47 Entwürfe von @agent".
pub fn burst_title(item: &InboxItem) -> String {
    format!("{} Entwürfe von @{}", item.rows.len(), item.from.as_deref().unwrap_or("agent"))
}

/// Where a burst came from: its source, or when the agent made it.
pub fn burst_origin(item: &InboxItem) -> String {
    let times: Vec<chrono::DateTime<chrono::Local>> = item
        .rows
        .iter()
        .filter_map(|row| row.created_at.as_deref().and_then(crate::api::parse_time))
        .map(|at| at.with_timezone(&chrono::Local))
        .collect();
    let (Some(first), Some(last)) = (times.first(), times.last()) else {
        return "Vorgeschlagen in einem Zug.".into();
    };
    let day = first.format("%-d.%-m.").to_string();
    let (from, to) = (first.format("%H:%M").to_string(), last.format("%H:%M").to_string());
    if from == to {
        format!("Vorgeschlagen am {day} um {from} Uhr.")
    } else {
        format!("Vorgeschlagen am {day}, {from} bis {to} Uhr.")
    }
}

/// The first drafts of a burst, then how many more.
pub fn burst_preview(item: &InboxItem) -> Vec<String> {
    let mut lines: Vec<String> = item
        .rows
        .iter()
        .take(PREVIEW)
        .map(|row| format!("• {}", row.task.as_ref().map_or("Entwurf", |t| t.title.as_str())))
        .collect();
    if item.rows.len() > PREVIEW {
        lines.push(format!("… und {} weitere", item.rows.len() - PREVIEW));
    }
    lines
}

/// The line under a burst: what to do, or what is ticked.
pub fn burst_ask(state: &State, item: &InboxItem) -> String {
    let chosen = state.burst_ticked(item).len();
    if chosen > 0 && chosen < item.rows.len() {
        format!("{chosen} ausgewählt, {} weitere offen.", item.rows.len() - chosen)
    } else {
        "Alle übernehmen oder erst durchsehen?".into()
    }
}

/// The key request behind a card, when it is one this person decides now.
pub fn key_card(item: &InboxItem) -> Option<(&requests::KeyReview, &requests::KeyCard)> {
    let request = item.request.as_deref().filter(|r| !r.expired())?;
    request.key_review()
}
