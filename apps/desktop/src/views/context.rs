use crate::i18n::messages;
use super::*;
use crate::{
    Submitted,
    api::{Edit, Status, Task},
};
use rune::{Key, KeyEvent, PointerPress};
use std::rc::Rc;

type Run = Rc<dyn Fn(&mut State, &mut Tx)>;

pub(super) struct Item {
    id: Option<String>,
    title: String,
    shortcut: Option<String>,
    danger: bool,
    run: Run,
}

impl Item {
    pub fn new(title: impl Into<String>, run: impl Fn(&mut State, &mut Tx) + 'static) -> Self {
        Self {
            id: None,
            title: title.into(),
            shortcut: None,
            danger: false,
            run: Rc::new(run),
        }
    }

    pub fn identified(mut self, id: impl Into<String>) -> Self {
        self.id = Some(id.into());
        self
    }

    fn key(&self) -> &str {
        self.id.as_deref().unwrap_or(&self.title)
    }

    pub fn shortcut(mut self, id: &str) -> Self {
        self.shortcut = Some(crate::keys::hint(id));
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }
}

/// Build the available actions again on activation. A refresh may have removed the
/// object, changed permissions, or started a write since the buttons/menu were drawn.
#[derive(Clone)]
pub(super) struct Actions(Rc<dyn Fn(&State) -> Vec<Item>>);

impl Actions {
    pub fn new(build: impl Fn(&State) -> Vec<Item> + 'static) -> Self {
        Self(Rc::new(build))
    }

    pub fn handler(&self, title: impl Into<String>) -> impl Fn(&mut State, &mut Tx) + 'static {
        let actions = self.clone();
        let title = title.into();
        move |s, tx| {
            if let Some(item) = (actions.0)(s).into_iter().find(|item| item.key() == title) {
                (item.run)(s, tx);
            }
        }
    }

    pub fn menu(&self, element: El) -> El {
        let actions = self.clone();
        with_menu(element, move |s| {
            (actions.0)(s)
                .into_iter()
                .map(|mut item| {
                    item.run = Rc::new(actions.handler(item.key().to_owned()));
                    item
                })
                .collect()
        })
    }

    pub fn available(&self, state: &State, id: &str) -> bool {
        (self.0)(state).iter().any(|i| i.key() == id)
    }

    pub fn button(&self, state: &State, key: &str, title: &str, icon: Option<&'static Icon>) -> El {
        self.named_button(state, key, title, title, icon)
    }

    pub fn named_button(
        &self,
        state: &State,
        key: &str,
        id: &str,
        caption: &str,
        icon: Option<&'static Icon>,
    ) -> El {
        ghost(key, caption, icon, self.handler(id)).disabled(!self.available(state, id))
    }
}

pub struct Context {
    items: Vec<Item>,
    position: PointerPress,
    previous_focus: Option<String>,
    selected: usize,
    typed: String,
    typed_at: f64,
}

pub(super) fn with_menu(element: El, items: impl Fn(&State) -> Vec<Item> + 'static) -> El {
    element.on_secondary_press_local(move |state: &mut State, press, tx| {
        show(state, press.window(), items(state), tx);
    })
}

pub(super) fn with_checked_menu(
    element: El,
    valid: impl Fn(&State) -> bool + 'static,
    items: impl Fn(&State) -> Vec<Item> + 'static,
) -> El {
    let valid = Rc::new(valid);
    with_menu(element, move |state| {
        if !valid(state) {
            return Vec::new();
        }
        items(state)
            .into_iter()
            .map(|mut item| {
                let valid = valid.clone();
                let run = item.run;
                item.run = Rc::new(move |state, tx| {
                    if valid(state) {
                        run(state, tx);
                    }
                });
                item
            })
            .collect()
    })
}

pub(super) fn show(state: &mut State, position: PointerPress, items: Vec<Item>, tx: &mut Tx) {
    if items.is_empty() {
        return;
    }
    state.context = Some(Context {
        items,
        position,
        previous_focus: tx.focused().map(str::to_owned),
        selected: 0,
        typed: String::new(),
        typed_at: 0.0,
    });
    tx.focus("context-0", true);
}

fn close(state: &mut State, tx: &mut Tx) {
    if let Some(menu) = state.context.take() {
        if let Some(focus) = menu.previous_focus {
            tx.focus(focus, true);
        } else {
            tx.blur();
        }
    }
}

fn pick(state: &mut State, index: usize, tx: &mut Tx) {
    let run = state
        .context
        .as_ref()
        .and_then(|menu| menu.items.get(index))
        .map(|item| item.run.clone());
    close(state, tx);
    if let Some(run) = run {
        run(state, tx);
    }
}

pub fn key(state: &mut State, event: &KeyEvent, tx: &mut Tx) -> bool {
    let Some(menu) = &mut state.context else {
        return false;
    };
    let count = menu.items.len();
    match &event.key {
        Key::Escape => close(state, tx),
        Key::Enter if !tx.key_repeat() => {
            let selected = menu.selected;
            pick(state, selected, tx);
        }
        Key::Up | Key::Down | Key::Tab | Key::Home | Key::End => {
            menu.selected = match event.key {
                Key::Home => 0,
                Key::End => count - 1,
                Key::Up => (menu.selected + count - 1) % count,
                Key::Tab if event.mods.shift => (menu.selected + count - 1) % count,
                _ => (menu.selected + 1) % count,
            };
            tx.focus(format!("context-{}", menu.selected), true);
            tx.scroll_into_view(format!("context-{}", menu.selected));
        }
        Key::Text(text) if !event.mods.ctrl && !event.mods.cmd && !event.mods.alt => {
            let letter = text.to_lowercase();
            if tx.clock() - menu.typed_at > 0.65 {
                menu.typed.clear();
            }
            menu.typed_at = tx.clock();
            menu.typed.push_str(&letter);
            let search = |prefix: &str| {
                (1..=count)
                    .map(|offset| (menu.selected + offset) % count)
                    .find(|&index| menu.items[index].title.to_lowercase().starts_with(prefix))
            };
            if let Some(index) = search(&menu.typed).or_else(|| search(&letter)) {
                if !menu.items[index]
                    .title
                    .to_lowercase()
                    .starts_with(&menu.typed)
                {
                    menu.typed = letter;
                }
                menu.selected = index;
                tx.focus(format!("context-{index}"), true);
                tx.scroll_into_view(format!("context-{index}"));
            }
        }
        _ => {}
    }
    true
}

pub(super) fn view(state: &State, (width, height): (f32, f32)) -> Option<El> {
    let menu = state.context.as_ref()?;
    let width_menu = 240.0_f32.min((width - 16.0).max(0.0));
    let height_menu = (menu.items.len() as f32 * 33.0 + 14.0).min((height - 16.0).max(0.0));
    let x = menu
        .position
        .x
        .clamp(8.0, (width - width_menu - 8.0).max(8.0));
    let y = if menu.position.y + height_menu > height - 8.0 {
        menu.position.y - height_menu
    } else {
        menu.position.y
    }
    .clamp(8.0, (height - height_menu - 8.0).max(8.0));
    let popup = col()
        .key("context-menu")
        .role("menu")
        .label(messages::desktop_task_detail_context_menu())
        .absolute(x, y)
        .size(width_menu, height_menu)
        .padding(7.0)
        .radius(14.0)
        .fill(hex("#171923"))
        .border(1.0, line_strong())
        .shadow(8.0, 24.0, shade(0.65))
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        .children(menu.items.iter().enumerate().map(|(index, item)| {
            row()
                .key(format!("context-{index}"))
                .role("menuitem")
                .label(&item.title)
                .focusable(true)
                .w_full()
                .h(33.0)
                .min_h(33.0)
                .center_y()
                .px(9.0)
                .radius(7.0)
                .hover_fill(fill_2())
                .fill(if menu.selected == index {
                    fill_2()
                } else {
                    Color::TRANSPARENT
                })
                .on_press_tx(move |state, tx| pick(state, index, tx))
                .child(
                    label(
                        &item.title,
                        META_STRONG,
                        if item.danger { glut() } else { text_1() },
                    )
                    .truncate()
                    .grow(1.0),
                )
                .children(
                    item.shortcut
                        .as_ref()
                        .map(|hint| label(hint, META, text_3())),
                )
        }));
    Some(
        el().key("context-layer")
            .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
            .child(
                el().key("context-outside")
                    .w_full()
                    .h_full()
                    .on_press_tx(close)
                    .on_secondary_press_local(|state, _, tx| close(state, tx)),
            )
            .child(popup),
    )
}

pub(super) fn link_items(path: String) -> [Item; 2] {
    let copy_path = path.clone();
    [
        Item::new(messages::desktop_task_detail_copy_link(), move |state, tx| {
            if let Some(origin) = state.origin() {
                tx.copy(format!("{origin}{copy_path}"));
            }
        }),
        Item::new(messages::desktop_task_detail_open_browser(), move |state, tx| {
            if let Some(origin) = state.origin() {
                state.open_url(&format!("{origin}{path}"), tx);
            }
        }),
    ]
}

pub(super) fn references(id: String, path: String) -> [Item; 3] {
    let [copy, open] = link_items(path);
    [
        copy,
        Item::new(messages::desktop_task_detail_copy_id(), move |_, tx| tx.copy(id.clone())),
        open,
    ]
}

fn status(title: &str, task: &Task, next: Status) -> Item {
    let task = task.clone();
    Item::new(title, move |s, tx| s.task_status(task.clone(), next, tx))
}

pub(super) fn task(element: El, task: &Task) -> El {
    let num = task.num;
    task_number(element, num)
}

fn task_by_number(state: &State, num: u32) -> Option<&Task> {
    let data = state.model.data.as_ref()?;
    data.tasks
        .iter()
        .chain(&data.done)
        .chain(&state.model.all_done)
        .chain(
            state
                .lists
                .trash
                .as_ref()
                .and_then(|trash| trash.as_ref().ok())
                .into_iter()
                .flatten(),
        )
        .find(|t| t.num == num)
}

pub(super) fn task_number(element: El, num: u32) -> El {
    with_menu(element, move |state| {
        task_menu(state, num, task_by_number(state, num))
    })
}

pub(super) fn task_menu(state: &State, num: u32, task: Option<&Task>) -> Vec<Item> {
    let mut items = vec![Item::new(messages::desktop_task_detail_open_task(), move |s, tx| {
        s.open_task(num, tx)
    })];
    let mut destructive = None;
    if let Some(task) = task.filter(|_| state.pending.is_none()) {
        if let Some(side) = super::projects::task_move_target(state, task) {
            let caption = if side == "sales" {
                crate::i18n::messages::project_task_side_move_sales()
            } else {
                crate::i18n::messages::project_task_side_move_product()
            };
            items.push(Item::new(caption, move |s, tx| {
                s.move_project_task(num, side, true, tx);
            }));
        }
        match task.status {
            Status::Draft => {
                items.push(status(messages::desktop_task_detail_approve(), task, Status::Todo));
                destructive = Some(status(messages::desktop_task_detail_discard_draft(), task, Status::Done).danger());
            }
            Status::Trash => {
                let task = task.clone();
                items.push(Item::new(messages::desktop_task_detail_restore(), move |s, tx| {
                    s.lists.trash_open = true;
                    s.lists.restore = Some((task.clone(), TextEdit::default()));
                    tx.focus("restore-reason", true);
                }));
            }
            Status::Done => items.push(status(messages::desktop_task_detail_reopen(), task, Status::Todo)),
            _ => {
                items.push(status(
                    if task.status == Status::Review {
                        messages::desktop_task_detail_approve()
                    } else {
                        messages::desktop_task_detail_complete_task()
                    },
                    task,
                    Status::Done,
                ));
                if task.status == Status::Doing {
                    items.push(status(messages::desktop_task_detail_pause(), task, Status::Todo));
                } else if task.status == Status::Backlog {
                    items.push(status(messages::desktop_task_detail_move_to_today(), task, Status::Todo));
                    if task.due_on.is_none() {
                        items.push(Item::new(messages::desktop_task_detail_extend_seven_days(), move |s, tx| {
                            if let Some(task) = task_by_number(s, num).cloned() {
                                s.extend_task(task, tx);
                            }
                        }));
                    }
                } else {
                    items.push(status(messages::desktop_task_detail_start(), task, Status::Doing));
                    items.push(status(messages::desktop_task_detail_move_to_backlog(), task, Status::Backlog));
                }
                if crate::plan::plannable(task) {
                    let (caption, day) = crate::plan::quick(super::today_date());
                    if task.planned_on.as_deref() != Some(day.as_str()) {
                        let planned = task.clone();
                        items.push(Item::new(caption, move |s, tx| s.plan_task(planned.clone(), Some(day.clone()), tx)));
                    }
                    let picked = task.clone();
                    items.push(Item::new(messages::desktop_task_detail_plan_day_menu(), move |s, _| s.open_plan_picker(picked.clone())));
                }
                if task.assignee.is_none() && task.assignee_id.is_none() {
                    let task = task.clone();
                    items.push(Item::new(messages::desktop_task_detail_claim(), move |s, tx| {
                        s.submit(Edit::Claim(task.clone()), Submitted::None, tx)
                    }));
                }
                destructive = Some(status(messages::desktop_task_detail_move_to_trash(), task, Status::Trash).danger());
            }
        }
    }
    items.extend(references(format!("Z-{num}"), format!("/alle?t={num}")));
    items.extend(destructive);
    if let Some(task) = task {
        // A status-sensitive action must still belong to the same live task and state.
        let id = Rc::new(task.id.clone());
        let status = task.status;
        for item in &mut items {
            let id = id.clone();
            let run = item.run.clone();
            item.run = Rc::new(move |state, tx| {
                if task_by_number(state, num)
                    .is_some_and(|task| task.id == *id && task.status == status)
                {
                    run(state, tx);
                }
            });
        }
    }
    items
}

#[cfg(test)]
#[test]
fn inbox_menu_action_survives_front_card_refresh_without_acting_on_the_new_card() {
    use crate::{api::Api, mock::Mock, state::Screen};
    let mut state = State::new();
    let mut mock = Mock::new();
    state.model.data = mock.snapshot().ok();
    state.mock = Some(mock);
    state.model.show(Screen::Inbox);
    let id = state.card().unwrap().id.clone();
    let items = super::inbox::context_items(&state, &id);
    // The card's first option, drawn for this card only.
    let first = state.card_options(state.card().unwrap())[0].label.clone();
    let later = items.iter().position(|item| item.title == first).unwrap();
    let mut tx = Tx::default();
    show(&mut state, PointerPress { x: 0.0, y: 0.0 }, items, &mut tx);
    let position = state
        .model
        .data
        .as_ref()
        .unwrap()
        .inbox
        .iter()
        .position(|card| card.id == id)
        .unwrap();
    state.model.data.as_mut().unwrap().inbox.remove(position);
    let replacement = state.card().unwrap().id.clone();
    assert_ne!(replacement, id);
    pick(&mut state, later, &mut tx);
    assert_eq!(state.card().unwrap().id, replacement);
    assert!(state.model.skipped.is_empty());
    assert!(state.undo.is_none());
}

#[test]
fn object_menus_follow_the_focused_object_and_keep_delete_last() {
    use crate::api::Api;
    type Scene = fn(&mut State);
    let cases: [(Scene, &str, Vec<&str>); 2] = [
        (
            super::meetings::scenes::list,
            "meeting-row-m-weekly",
            vec![
                messages::capture_open(),
                messages::desktop_meetings_delete(),
            ],
        ),
        (
            super::meetings::scenes::list,
            "meeting-row-m-verwaist",
            vec![messages::desktop_meetings_delete()],
        ),
    ];
    for (scene, target, expected) in cases {
        let mut state = State::new();
        let mut mock = crate::mock::Mock::new();
        state.model.replace(mock.snapshot().unwrap());
        state.mock = Some(mock);
        scene(&mut state);
        let mut rt =
            rune::Runtime::new(state, super::root, (1280., 1800.), rune::Env::new(true, 1.));
        rt.frame(0.);
        rt.update(|_, tx| tx.focus(target, true));
        rt.frame(0.);
        rt.key(KeyEvent {
            key: Key::ContextMenu,
            mods: Default::default(),
        });
        rt.frame(0.);
        let menu = rt
            .state
            .context
            .as_ref()
            .unwrap_or_else(|| panic!("{target}"));
        let titles: Vec<_> = menu.items.iter().map(|item| item.title.as_str()).collect();
        for title in expected {
            assert!(titles.contains(&title), "{target}: {titles:?}");
        }
        assert!(menu.items.iter().rev().skip(1).all(|item| !item.danger));
        if target.ends_with("verwaist") {
            assert_eq!(titles.len(), 1);
        }
        rt.update(|s, tx| {
            assert!(key(
                s,
                &KeyEvent {
                    key: Key::Escape,
                    mods: Default::default()
                },
                tx
            ));
        });
        rt.frame(0.);
        assert!(rt.state.context.is_none());
        rt.update(|_, tx| assert_eq!(tx.focused(), Some(target)));
    }
}


#[test]
fn routine_history_button_and_menu_invoke_the_same_live_action() {
    use crate::{api::Api, mock::Mock};
    let mut state = State::new();
    let mut mock = Mock::new();
    state.model.replace(mock.snapshot().unwrap());
    state.mock = Some(mock);
    super::asse::scene_routinen(&mut state);
    let mut rt = rune::Runtime::new(state, super::root, (1280., 1800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.update(|_, tx| tx.focus("asse-routine-runs-r-1", true));
    rt.frame(0.);
    rt.key(KeyEvent {
        key: Key::Enter,
        mods: Default::default(),
    });
    assert!(rt.state.asse.expanded_runs.contains("r-1"));
    rt.frame(0.);
    rt.update(|_, tx| tx.focus("asse-routine-r-1", true));
    rt.frame(0.);
    rt.key(KeyEvent {
        key: Key::ContextMenu,
        mods: Default::default(),
    });
    rt.update(|s, tx| {
        let index = s
            .context
            .as_ref()
            .unwrap()
            .items
            .iter()
            .position(|i| i.title == messages::desktop_asse_all_runs())
            .unwrap();
        pick(s, index, tx);
    });
    assert!(!rt.state.asse.expanded_runs.contains("r-1"));
}

#[test]
fn removed_meeting_task_cannot_be_opened_from_a_stale_menu() {
    use crate::{api::Api, mock::Mock};
    let mut state = State::new();
    let mut mock = Mock::new();
    state.model.replace(mock.snapshot().unwrap());
    state.mock = Some(mock);
    super::meetings::scenes::one(&mut state);
    let task = state.meetings.one.as_ref().unwrap().as_ref().unwrap().tasks[0].num;
    let mut rt = rune::Runtime::new(state, super::root, (1280., 1800.), rune::Env::new(true, 1.));
    rt.frame(0.);
    rt.update(|_, tx| tx.focus(format!("meeting-task-{task}"), true));
    rt.frame(0.);
    rt.key(KeyEvent {
        key: Key::ContextMenu,
        mods: Default::default(),
    });
    assert!(rt.state.context.is_some());
    rt.update(|s, tx| {
        let m = s.meetings.one.as_mut().unwrap().as_mut().unwrap();
        m.tasks.clear();
        m.mentioned.clear();
        m.follow_ups = None;
        pick(s, 0, tx);
    });
    assert!(rt.state.panel.is_none());
}
