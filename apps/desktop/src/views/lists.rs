use super::*;
use crate::api::{Priority, Status, Task};
use chrono::Utc;
use rune::ScrollSpec;

pub fn view(state: &State) -> El {
    let is_backlog = state.model.screen == Screen::Backlog;
    let tasks = state.model.tasks();
    let draft_selected = tasks
        .get(state.model.selected)
        .is_some_and(|task| task.status == Status::Draft);
    let mut list = col()
        .key(if is_backlog {
            "backlog-list"
        } else {
            "today-list"
        })
        .role("list")
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .scroll(ScrollSpec {
            stick_bottom: false,
        });
    if tasks.is_empty() {
        list = list.child(label("Alles erledigt.", BODY, muted()).py(16.0));
    }
    for (index, task) in tasks.into_iter().enumerate() {
        list = list.child(task_row(task, index, state, is_backlog));
    }
    let keys = if is_backlog {
        row()
            .gap(18.0)
            .child(shortcut("T", "Heute"))
            .child(shortcut("Entf", "Weg damit"))
    } else if draft_selected {
        row()
            .gap(18.0)
            .child(shortcut("A", "Freigeben"))
            .child(shortcut("X", "Verwerfen"))
    } else {
        row()
            .gap(12.0)
            .child(shortcut("X", "Erledigt"))
            .child(shortcut("S", "Starten"))
            .child(shortcut("B", "Backlog"))
    };
    col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .gap(12.0)
        .child(list)
        .child(
            row()
                .w_full()
                .h(35.0)
                .center_y()
                .justify_between()
                .child(
                    row()
                        .gap(16.0)
                        .child(shortcut("↑ ↓", "Auswählen"))
                        .child(shortcut("Enter", "Öffnen")),
                )
                .child(keys),
        )
}

fn task_row(task: &Task, index: usize, state: &State, backlog: bool) -> El {
    let selected = state.model.selected == index;
    let draft = task.status == Status::Draft;
    let doing = task.status == Status::Doing;
    let blocked = task.blocker.is_some();
    let mut item = row()
        .key(task.row_key())
        .role("listitem")
        .label(&task.title)
        .a11y_selected(selected)
        .min_h(60.0)
        .h(60.0)
        .w_full()
        .px(16.0)
        .center_y()
        .gap(12.0)
        .radius(8.0)
        .fill(if selected { surface() } else { bg() })
        .hover_fill(surface())
        .border(
            1.0,
            if selected || draft {
                strong()
            } else {
                Color::TRANSPARENT
            },
        );
    if draft {
        item = item.border_dash(3.0, 4.0);
    }
    if blocked || task.priority == Priority::High {
        let mut marker = el().absolute(2.0, 12.0).size(3.0, 36.0).radius(1.5);
        marker = if blocked {
            marker.fill(tone("#f5b84a"))
        } else {
            marker.gradient(tone("#fff0bd"), tone("#c69342"))
        };
        item = item.child(marker);
    }
    let marker_task = task.clone();
    let mut check = el()
        .key(format!("check-{}", task.id))
        .size(18.0, 18.0)
        .radius(999.0)
        .center()
        .border(
            1.0,
            if doing {
                tone("#8294ab")
            } else {
                tone("#616a77")
            },
        );
    if doing {
        check = check.child(el().size(7.0, 7.0).radius(999.0).fill(tone("#8294ab")));
    }
    if !backlog && !draft {
        check = check
            .role("button")
            .label("Erledigen")
            .focusable(true)
            .press_on_return()
            .hover_fill(tone("#1e352c"))
            .on_press_tx(move |state: &mut State, tx| {
                state.task_status(marker_task.clone(), Status::Done, tx)
            });
    }
    item = item.child(check);
    let mut titles = col().gap(2.0).grow(1.0).min_w(0.0).child(
        actor_label(
            &task.title,
            TITLE,
            if draft { muted() } else { ink() },
            task.creator_kind.as_deref() == Some("agent"),
        )
        .w_full(),
    );
    if let Some(body) = task
        .blocker
        .as_ref()
        .or(task.preview.as_ref())
        .or(task.body.as_ref())
        .filter(|body| !body.trim().is_empty())
    {
        titles = titles.child(
            label(
                body.lines().next().unwrap_or_default(),
                META,
                if blocked { tone("#f5b84a") } else { muted() },
            )
            .w_full()
            .truncate(),
        );
    }
    item = item.child(titles);
    if let Some(side) = &task.side {
        let color = if side == "sales" {
            tone("#c58e82")
        } else {
            tone("#74879d")
        };
        item = item.child(el().size(6.0, 6.0).radius(999.0).gradient(
            if side == "sales" {
                tone("#f2c5b7")
            } else {
                tone("#b1bbc8")
            },
            color,
        ));
    }
    if draft {
        item = item.child(
            el().h(22.0)
                .px(8.0)
                .radius(999.0)
                .fill(surface())
                .center()
                .child(label("Entwurf", META, muted())),
        );
    }
    if backlog {
        if let Some(expiry) = task.expires_at {
            let hours = (expiry - Utc::now()).num_seconds().max(0);
            let days = (hours + 86_399) / 86_400;
            let caption = match days {
                0 => "Abgelaufen".into(),
                1 => "Läuft heute ab".into(),
                n => format!("Läuft in {n} Tagen ab"),
            };
            item = item.child(label(
                caption,
                META,
                if days <= 1 { danger() } else { muted() },
            ));
        } else if let Some(due_on) = &task.due_on {
            item = item.child(label(format!("Fällig am {due_on}"), META, muted()));
        }
    }
    let opened = task.clone();
    item.on_press_tx(move |state: &mut State, tx| {
        if let Some(current) = state
            .model
            .tasks()
            .iter()
            .position(|task| task.id == opened.id)
        {
            state.model.selected = current;
        }
        state.open_panel(opened.clone(), tx);
    })
}
