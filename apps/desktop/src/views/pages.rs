use super::*;
use crate::api::{Actor, Status, Task};
use rune::ScrollSpec;

pub(super) fn page(key: &str, max: f32, content: El) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(28.0)
        .items_center()
        .child(col().w_full().max_w(max).grow(1.0).min_h(0.0).child(content))
}

pub(super) fn scroller(key: &str) -> El {
    col()
        .key(key)
        .w_full()
        .grow(1.0)
        .shrink()
        .min_h(0.0)
        .pb(96.0)
        .scroll(ScrollSpec { stick_bottom: false })
}

pub fn team(state: &State, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let doing = data.tasks.iter().filter(|t| t.status == Status::Doing).count();
    let review = data.tasks.iter().filter(|t| t.status == Status::Review).count();
    let free = data.tasks.iter().filter(|t| matches!(t.status, Status::Todo | Status::Doing | Status::Review)
        && t.assignee.is_none() && t.assignee_id.is_none()).count();
    let lede = format!("{doing} in Arbeit · {review} warten auf Freigabe · {free} ohne Zuständige");
    let people: Vec<&Actor> = data
        .actors
        .iter()
        .filter(|a| !a.agent() && a.disabled_at.is_none())
        .collect();
    let mut left = col().grow(1.0).w(0.0).min_w(0.0).gap(16.0);
    let mut right = col().grow(1.0).w(0.0).min_w(0.0).gap(16.0);
    for (index, person) in people.iter().enumerate() {
        let card = person_card(state, person, look);
        if index % 2 == 0 {
            left = left.child(card);
        } else {
            right = right.child(card);
        }
    }
    page(
        "team",
        1100.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header("Team", Some(lede), Some(browser_button())))
            .child(scroller("team-grid").gap(14.0)
                .children(super::task_detail::run_section(state, state.active_runs.as_ref(), true))
                .child(row().w_full().px(8.0).gap(16.0).items_start().child(left).child(right))),
    )
}

fn mine<'a>(tasks: &'a [Task], actor: &Actor) -> impl Iterator<Item = &'a Task> {
    tasks.iter().filter(move |t| {
        t.assignee_id.as_deref() == Some(actor.id.as_str()) || t.assignee.as_deref() == Some(actor.handle.as_str())
    })
}

fn task_line(state: &State, task: &Task, note: Option<(&str, Color)>) -> El {
    let data = state.model.data.as_ref();
    let opened = task.clone();
    let mut title = row().gap(8.0).center_y().min_w(0.0).grow(1.0);
    if task.priority == crate::api::Priority::High {
        title = title.child(el().size(3.0, 16.0).radius(2.0).fill(glut()).shadow(0.0, 8.0, glut().alpha(0.6)));
    }
    title = title.child(label(&task.title, STRONG, text_1()).truncate().min_w(0.0));
    let mut line = col()
        .key(format!("team-{}", task.id))
        .role("button")
        .label(&task.title)
        .focusable(true)
        .press_on_return()
        .w_full()
        .py(6.0)
        .px(8.0)
        .gap(2.0)
        .radius(10.0)
        .hover_fill(fill_1())
        .on_press_tx(move |s: &mut State, tx| s.open_panel(opened.clone(), tx))
        .child(
            row()
                .w_full()
                .gap(10.0)
                .center_y()
                .child(title)
                .children(data.and_then(|d| d.project(task)).map(|p| {
                    row()
                        .gap(6.0)
                        .center_y()
                        .child(bead(project_hue(data, p), 6.0))
                        .child(label(&p.name, META, text_2()))
                })),
        );
    if let Some((note, color)) = note {
        line = line.child(label(note, META, color).truncate());
    }
    line
}

fn person_card(state: &State, person: &Actor, look: Look) -> El {
    let Some(data) = state.model.data.as_ref() else { return el() };
    let tasks: Vec<&Task> = mine(&data.tasks, person).collect();
    let open = tasks.iter().filter(|t| t.status != Status::Backlog).count();
    let backlog = tasks.len() - open;
    let mut card = tile(col().w_full().padding(18.0).gap(6.0).radius(22.0)).child(
        row()
            .w_full()
            .gap(12.0)
            .center_y()
            .pb(6.0)
            .child(avatar(Some(person), 40.0))
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .child(label(&person.name, TITLE, text_1()))
                    .child(label(format!("@{}", person.handle), META, text_3())),
            )
            .child(chip(
                row()
                    .gap(4.0)
                    .child(label(format!("{open} offen"), META_STRONG, text_1()))
                    .child(label(format!("· {backlog} im Backlog"), META, text_2())),
            )),
    );
    let group = |title: &str, color: Color, list: Vec<&Task>, limit: usize, card: El| -> El {
        if list.is_empty() {
            return card;
        }
        let mut card = card.child(label(title, EYEBROW, color).pl(8.0).pt(8.0));
        for task in list.iter().take(limit) {
            let note = task.blocker.as_deref().map(|b| (b, bernstein()));
            card = card.child(task_line(state, task, note));
        }
        if list.len() > limit {
            card = card.child(label(format!("{} weitere", list.len() - limit), META, text_3()).pl(8.0));
        }
        card
    };
    let now: Vec<_> = tasks.iter().copied().filter(|t| t.status == Status::Doing && t.blocker.is_none()).collect();
    let next: Vec<_> = tasks.iter().copied().filter(|t| t.status == Status::Todo && t.blocker.is_none()).collect();
    let blocked: Vec<_> = tasks.iter().copied().filter(|t| t.blocker.is_some()).collect();
    let review: Vec<_> = tasks.iter().copied().filter(|t| t.status == Status::Review).collect();
    card = group("Jetzt", text_2(), now, 4, card);
    card = group("Als Nächstes", text_2(), next, 3, card);
    card = group("Blockiert", bernstein(), blocked, 3, card);
    card = group("Wartet auf Freigabe", glut(), review, 3, card);
    if tasks.is_empty() {
        card = card.child(label("Gerade nichts offen.", META, text_3()).pl(8.0));
    }
    for agent in data.actors.iter().filter(|a| a.agent() && a.owner_id.as_deref() == Some(person.id.as_str())) {
        let work: Vec<&Task> = mine(&data.tasks, agent).collect();
        let current = work.iter().find(|t| t.status == Status::Doing);
        let mut nested = col()
            .w_full()
            .mt(10.0)
            .padding(12.0)
            .gap(6.0)
            .radius(16.0)
            .fill(shade(0.25))
            .border_sides([0.0, 0.0, 0.0, 2.0], hex(SCHIMMER[1]))
            .child(
                row()
                    .w_full()
                    .gap(10.0)
                    .center_y()
                    .child(avatar(Some(agent), 24.0))
                    .child(label(&agent.handle, MONO.lh(18.0), text_1()).grow(1.0))
                    .child(chip(label(format!("{} offen", work.len()), META_STRONG, text_1()))),
            );
        nested = match current {
            Some(task) => nested.child(task_line(state, task, None)),
            None => nested.child(label("Wartet auf Arbeit.", META, text_2()).pl(34.0)),
        };
        card = card.child(nested);
    }
    let _ = look;
    card
}

pub fn wiki(state: &State, look: Look) -> El {
    let mut tree = col()
        .key("wiki-tree")
        .w(230.0)
        .min_w(230.0)
        .h_full()
        .gap(2.0)
        .pt(8.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(label("Seiten", EYEBROW, text_3()).pl(10.0).pb(6.0));
    let current = match &state.doc {
        Some(Ok(doc)) => Some(doc.slug.as_str()),
        _ => None,
    };
    match &state.docs {
        None => tree = tree.child(label("Wird geladen …", META, text_3()).pl(10.0)),
        Some(Err(error)) => tree = tree.child(label(error.one_line(), META, hex("#ffb59e")).wrap().pl(10.0)),
        Some(Ok(docs)) => {
            let roots = docs.iter().filter(|d| {
                d.parent_id.as_ref().is_none_or(|p| !docs.iter().any(|q| &q.id == p))
            });
            for doc in roots {
                tree = tree.child(doc_item(doc, current, false));
                for child in docs.iter().filter(|d| !doc.id.is_empty() && d.parent_id.as_deref() == Some(doc.id.as_str())) {
                    tree = tree.child(doc_item(child, current, true));
                }
            }
        }
    }
    let page_view = match &state.doc {
        None => col().child(label("Seite wird geladen …", BODY, text_3())),
        Some(Err(error)) => col().child(label(error.one_line(), BODY, hex("#ffb59e"))),
        Some(Ok(doc)) => {
            let mut meta = row().gap(8.0).center_y().pb(8.0);
            if let Some(age) = ago(doc.updated_at.as_deref()) {
                meta = meta.child(label(format!("Zuletzt bearbeitet {age}"), META, text_3()));
            }
            super::markdown::render(state, &doc.body_md, &doc.title).child(meta)
        }
    };
    let reading = col()
        .key("wiki-page")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .px(28.0)
        .pb(96.0)
        .scroll(ScrollSpec { stick_bottom: false })
        .child(col().w_full().max_w(700.0).child(page_view));
    let _ = look;
    page(
        "wiki",
        1100.0,
        col()
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(header("Wiki", Some("Was das Team weiß, an einem Ort.".into()), Some(browser_button())))
            .child(row().w_full().grow(1.0).min_h(0.0).gap(8.0).child(tree).child(reading)),
    )
}

fn doc_item(doc: &crate::api::DocSummary, current: Option<&str>, child: bool) -> El {
    let active = current == Some(doc.slug.as_str());
    let slug = doc.slug.clone();
    let mut item = row()
        .key(format!("doc-{}", doc.slug))
        .role("button")
        .label(&doc.title)
        .a11y_selected(active)
        .focusable(true)
        .press_on_return()
        .w_full()
        .h(32.0)
        .pl(if child { 26.0 } else { 10.0 })
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(10.0)
        .hover_fill(fill_1())
        .on_press_tx(move |s: &mut State, _| s.open_doc(&slug))
        .child(icon(&icons::WIKI, 14.0, text_3()))
        .child(label(&doc.title, BODY, if active { text_1() } else { text_2() }).truncate());
    if active {
        item = lit(item.fill(Color::WHITE.alpha(0.06)));
    }
    item
}
