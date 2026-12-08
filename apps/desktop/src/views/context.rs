use super::*;
use crate::{
    Submitted,
    api::{Edit, Status, Task},
};
use rune::{Key, KeyEvent, PointerPress};
use std::rc::Rc;

type Run = Rc<dyn Fn(&mut State, &mut Tx)>;

pub(super) struct Item {
    title: String,
    danger: bool,
    run: Run,
}

impl Item {
    pub fn new(title: impl Into<String>, run: impl Fn(&mut State, &mut Tx) + 'static) -> Self {
        Self {
            title: title.into(),
            danger: false,
            run: Rc::new(run),
        }
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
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
        .label("Kontextmenü")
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
                    .truncate(),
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

pub(super) fn references(id: String, path: String) -> [Item; 3] {
    let copy_path = path.clone();
    [
        Item::new("Link kopieren", move |state, tx| {
            if let Some(origin) = state.origin() {
                tx.copy(format!("{origin}{copy_path}"));
            }
        }),
        Item::new("ID kopieren", move |_, tx| tx.copy(id.clone())),
        Item::new("Im Browser öffnen", move |state, tx| {
            if let Some(origin) = state.origin() {
                state.open_url(&format!("{origin}{path}"), tx);
            }
        }),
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

pub(super) fn task_number(element: El, num: u32) -> El {
    with_menu(element, move |state| {
        let task = state.model.data.as_ref().and_then(|data| {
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
        });
        task_menu(state, num, task)
    })
}

pub(super) fn task_menu(state: &State, num: u32, task: Option<&Task>) -> Vec<Item> {
    let mut items = vec![Item::new("Aufgabe öffnen", move |s, tx| {
        s.open_task(num, tx)
    })];
    let mut destructive = None;
    if let Some(task) = task.filter(|_| state.pending.is_none()) {
        match task.status {
            Status::Draft => {
                items.push(status("Freigeben", task, Status::Todo));
                destructive = Some(status("Entwurf verwerfen", task, Status::Done).danger());
            }
            Status::Trash => {
                let task = task.clone();
                items.push(Item::new("Zurückholen …", move |s, tx| {
                    s.lists.trash_open = true;
                    s.lists.restore = Some((task.clone(), TextEdit::default()));
                    tx.focus("restore-reason", true);
                }));
            }
            Status::Done => items.push(status("Wieder öffnen", task, Status::Todo)),
            _ => {
                items.push(status(
                    if task.status == Status::Review {
                        "Freigeben"
                    } else {
                        "Erledigen"
                    },
                    task,
                    Status::Done,
                ));
                if task.status == Status::Doing {
                    items.push(status("Pausieren", task, Status::Todo));
                } else if task.status == Status::Backlog {
                    items.push(status("In Heute holen", task, Status::Todo));
                    let task = task.clone();
                    items.push(Item::new("Um 14 Tage verlängern", move |s, tx| {
                        s.submit(Edit::Extend(task.clone()), Submitted::None, tx);
                    }));
                } else {
                    items.push(status("Starten", task, Status::Doing));
                    items.push(status("In den Backlog", task, Status::Backlog));
                }
                if task.assignee.is_none() && task.assignee_id.is_none() {
                    let task = task.clone();
                    items.push(Item::new("Nehme ich", move |s, tx| {
                        s.submit(Edit::Claim(task.clone()), Submitted::None, tx)
                    }));
                }
                destructive = Some(status("In den Papierkorb", task, Status::Trash).danger());
            }
        }
    }
    items.extend(references(format!("Z-{num}"), format!("/alle?t={num}")));
    items.extend(destructive);
    items
}
