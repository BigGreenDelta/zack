//! The peek's sheet (`crate::peek`) over the list, in the middle of the window.
use super::*;
use crate::{
    api::{Comment, Status, Task},
    peek::{self, SHEET},
    task_detail::stand_fields,
};
use rune::ScrollSpec;

/// The latest comments shown, as on the web.
const COMMENTS: usize = 3;

pub(super) fn view(state: &State, (width, height): (f32, f32)) -> Option<El> {
    let (open, task) = (state.peek.as_ref()?, state.peeked()?);
    let detail = open.detail.as_ref();
    let full = detail.map(|(task, _)| task);
    let comments = detail.map_or(&[][..], |(_, comments)| comments);
    let mut body = col()
        .key("peek-body")
        .w_full()
        .min_h(0.0)
        .shrink()
        .px(20.0)
        .pt(10.0)
        .pb(18.0)
        .gap(14.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .scroll_edge_fade(20.0)
        .children(full.and_then(|full| full.blocker.as_ref()).or(task.blocker.as_ref()).map(|reason| blocker(reason)))
        .children(full.and_then(stand));
    if let Some(text) = full.or(Some(task)).and_then(|task| task.body.as_deref()).map(str::trim).filter(|text| !text.is_empty()) {
        body = body.child(
            col()
                .key("peek-description")
                .w_full()
                .max_h(144.0)
                .scroll(ScrollSpec { stick_bottom: false })
                .scroll_edge_fade(16.0)
                .child(label(text, BODY, text_2()).w_full().wrap_anywhere()),
        );
    }
    body = body.children(thread(state, comments));
    let sheet = overlay_sheet(
        col()
            .key(SHEET)
            .role("dialog")
            .label(&task.title)
            .focusable(true)
            .w((width - 24.0).clamp(0.0, 560.0))
            .max_h(height * 0.8)
            .min_h(0.0)
            .radius(22.0),
    )
    .child(head(state, task))
    .child(label(&task.title, PANEL, text_1()).w_full().wrap().max_lines(3).px(20.0).pt(10.0).pb(4.0))
    .child(body)
    .child(foot(task));
    Some(sheets::dismissible_scrim("peek-overlay", State::close_peek).child(
        col().pin(Some(12.0), Some(12.0), Some(12.0), Some(12.0)).center().child(sheet),
    ))
}

fn head(state: &State, task: &Task) -> El {
    let data = state.model.data.as_ref();
    let mut line = row()
        .grow(1.0)
        .min_w(0.0)
        .gap(10.0)
        .center_y()
        .flex_wrap()
        .child(label(task.reference(), MONO, text_3()))
        .child(panel::status_capsule(task, false));
    if let Some(project) = data.and_then(|data| data.project(task)) {
        line = line.child(row().gap(7.0).center_y().min_w(0.0).child(bead(project_hue(data, project), 7.0)).child(label(&project.name, META, text_2()).truncate()));
    }
    if let Some(actor) = data.and_then(|data| data.actor(task.assignee_id.as_deref(), task.assignee.as_deref())) {
        line = line.child(row().gap(7.0).center_y().min_w(0.0).child(avatar(Some(actor), 20.0)).child(label(actor.display(), META, text_2()).truncate()));
    }
    let open = !matches!(task.status, Status::Done | Status::Trash);
    let overdue = open && task.due_on.as_deref().is_some_and(|due| due < crate::api::today().as_str());
    let when = match (&task.due_on, &task.planned_on) {
        (Some(due), _) => due_label(due).map(|(day, _)| (&icons::CALENDAR, messages::web_tasks_due_on_short(day))),
        (None, Some(day)) if open => due_label(day).map(|(day, _)| (&icons::TODAY, day)),
        _ => None,
    };
    if let Some((glyph, when)) = when {
        let ink = if overdue { glut_ink() } else { text_2() };
        line = line.child(row().gap(6.0).center_y().child(icon(glyph, 13.0, ink)).child(label(when, META, ink)));
    }
    row()
        .w_full()
        .pl(20.0)
        .pr(12.0)
        .pt(14.0)
        .gap(8.0)
        .items_start()
        .child(line.min_h(32.0))
        .child(round("peek-close", messages::common_close(), &icons::CLOSE, State::close_peek))
}

fn blocker(reason: &str) -> El {
    row()
        .w_full()
        .px(14.0)
        .py(10.0)
        .gap(9.0)
        .radius(14.0)
        .fill(bernstein().alpha(0.1))
        .border(1.0, bernstein().alpha(0.4))
        .child(icon(&icons::BLOCK, 15.0, bernstein()).mt(3.0))
        .child(label(format!("{}{reason}", messages::web_views_blocked_prefix()), BODY, text_1()).wrap_anywhere().grow(1.0).min_w(0.0))
}

/// Only the hand-off lines that say where to carry on.
fn stand(task: &Task) -> Option<El> {
    let stand = task.stand.as_ref()?;
    let value = |key: &str| match key {
        "next" => stand.next.as_str(),
        "where" => stand.where_.as_str(),
        "open" => stand.open.as_str(),
        _ => "",
    };
    let lines: Vec<El> = stand_fields()
        .into_iter()
        .filter(|(key, ..)| !value(key).trim().is_empty())
        .map(|(key, caption, _)| {
            row()
                .w_full()
                .gap(12.0)
                .items_start()
                .child(label(caption, META, text_3()).w(120.0).min_w(120.0))
                .child(label(value(key), META, text_1()).wrap_anywhere().max_lines(2).grow(1.0).min_w(0.0))
        })
        .collect();
    (!lines.is_empty()).then(|| {
        tile(col().key("peek-stand").w_full().px(14.0).py(12.0).gap(6.0).radius(16.0))
            .child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .child(label(messages::web_tasks_stand_heading(), META_STRONG, text_1()).grow(1.0))
                    .children(ago(stand.at.as_deref()).map(|age| label(age, META, text_3()))),
            )
            .children(lines)
    })
}

fn thread(state: &State, comments: &[Comment]) -> Option<El> {
    let shown: Vec<&Comment> = comments.iter().filter(|comment| !comment.suggestion()).collect();
    let latest = &shown[shown.len().saturating_sub(COMMENTS)..];
    let data = state.model.data.as_ref();
    (!latest.is_empty()).then(|| {
        col().key("peek-comments").w_full().gap(10.0).child(label(messages::web_tasks_comments_heading(), META_STRONG, text_2())).children(latest.iter().map(|comment| {
            let author = data.and_then(|data| data.actor(comment.author_id.as_deref(), comment.author.as_deref()));
            let name = author.map_or(comment.author.as_deref().unwrap_or_default(), |actor| actor.display());
            row().w_full().gap(10.0).items_start().child(avatar(author, 20.0)).child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(1.0)
                    .child(
                        row()
                            .gap(8.0)
                            .center_y()
                            .child(label(name, META_STRONG, text_1()))
                            .children(ago(comment.created_at.as_deref()).map(|age| label(age, META, text_3()))),
                    )
                    .child(label(&comment.body, META, text_2()).w_full().wrap_anywhere().max_lines(2)),
            )
        }))
    })
}

fn foot(task: &Task) -> El {
    let act = |key: &str, caption: &str, glyph, id: &str| (key.to_string(), caption.to_string(), glyph, crate::keys::hint(id));
    let mut foot = row().w_full().px(16.0).py(12.0).gap(8.0).center_y().flex_wrap();
    for status in peek::actions(task) {
        let (key, caption, glyph, hint) = match status {
            Status::Done => act("peek-done", messages::labels_status_done(), &icons::CHECK, "task.done"),
            Status::Backlog => act("peek-backlog", messages::nav_backlog(), &icons::BACKLOG, "task.backlog"),
            _ => act("peek-today", messages::nav_today(), &icons::TODAY, "task.today"),
        };
        foot = foot.child(
            ghost_frame(&key, &caption, move |state, tx| state.peek_act(status, tx))
                .child(icon(glyph, 14.0, text_2()))
                .child(label(&caption, META_STRONG, text_1()))
                .child(keycap(&hint)),
        );
    }
    foot = foot.child(el().grow(1.0)).child(
        ghost_frame("peek-panel", messages::web_keyboard_open(), State::peek_open)
            .fill(strom().alpha(0.16))
            .border(1.0, strom().alpha(0.5))
            .child(icon(&icons::FORWARD, 14.0, text_1()))
            .child(label(messages::web_keyboard_open(), META_STRONG, text_1()))
            .child(keycap(&crate::keys::hint("list.open"))),
    );
    col().w_full().child(el().w_full().h(1.0).fill(line())).child(foot)
}

/// A list with the peek open on its most urgent task, handed over with a Stand.
pub fn scene(state: &mut State) {
    if let Some(mock) = &mut state.mock {
        mock.hand_over(48);
    }
    state.model.show(Screen::Alle);
    if let Some(task) = state.model.tasks().into_iter().find(|task| task.num == 48).cloned() {
        state.model.selected = state.model.tasks().iter().position(|row| row.num == task.num).unwrap_or_default();
        state.open_peek(task, &mut Tx::default());
    }
}
