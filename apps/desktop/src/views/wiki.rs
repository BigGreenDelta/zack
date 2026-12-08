//! The wiki, as the web's `WikiLayout`, `WikiHome`, `DocTree`, `DocPage` and `History`: the
//! document tree (a drawer on narrow windows), the home with recently changed documents, and a
//! page that is read and edited in place, with versions.

use super::*;
use crate::wiki::{Drop, Dragged, Page, Status, Zone, edit, model};
use rune::{Align, DragPayload, KeyEvent, ScrollSpec, Side, TextStyle, auto_grow};

/// Below this window width the tree becomes a drawer (the web's 1024 px breakpoint).
const WIDE: f32 = 1024.0;
/// From this window width the editor shows the text and the result side by side.
const SPLIT: f32 = 1480.0;
const TREE: f32 = 264.0;
const ROW: f32 = 32.0;
/// The Markdown field: monospaced, so the source reads as written (no ligatures).
const SOURCE: TextStyle = TextStyle::new(14.0, 450.0).lh(22.0).mono();

static MORE: Icon = Icon { name: "zack-more", view: 16.0, body: r#"<g fill="currentColor"><circle cx="3.6" cy="8" r="1.2"/><circle cx="8" cy="8" r="1.2"/><circle cx="12.4" cy="8" r="1.2"/></g>"# };
static PEN: Icon = Icon { name: "zack-pen", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M10.6 2.8a1.6 1.6 0 0 1 2.3 2.3L5.4 12.6l-3 .8.8-3z"/><path d="m9.4 4 2.3 2.3"/></g>"# };
static BOLD: Icon = Icon { name: "zack-wiki-bold", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4.6 2.8h3.9a2.5 2.5 0 0 1 0 5H4.6zM4.6 7.8h4.6a2.7 2.7 0 0 1 0 5.4H4.6z"/></g>"# };
static ITALIC: Icon = Icon { name: "zack-wiki-italic", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M12 2.8H7.2M8.8 13.2H4M9.8 2.8 6.2 13.2"/></g>"# };
static TEXT: Icon = Icon { name: "zack-wiki-text", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M3.2 4.2V3h9.6v1.2M8 3v10M6 13h4"/></g>"# };
static H1: Icon = Icon { name: "zack-wiki-h1", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.2 3.4v9.2M7.8 3.4v9.2M2.2 8h5.6M10.6 7.4l2-1.4v6.6"/></g>"# };
static H2: Icon = Icon { name: "zack-wiki-h2", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.2 3.4v9.2M7.8 3.4v9.2M2.2 8h5.6M10.4 7.2a1.6 1.6 0 0 1 3.1.6c0 1.6-3.1 2.6-3.1 4.8h3.2"/></g>"# };
static H3: Icon = Icon { name: "zack-wiki-h3", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.2 3.4v9.2M7.8 3.4v9.2M2.2 8h5.6M10.4 6.6a1.5 1.5 0 0 1 2.9.6c0 .8-.7 1.5-1.6 1.5 1 0 1.8.7 1.8 1.7a1.6 1.6 0 0 1-3.2.5"/></g>"# };
static NUMBERS: Icon = Icon { name: "zack-wiki-numbers", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M6.8 4h7.2M6.8 8h7.2M6.8 12h7.2M2.4 2.8l1-.6v3.6M2.4 9.8a1 1 0 0 1 1.9.4c0 .8-1.9 1.3-1.9 2.4h2"/></g>"# };
static CHECKS: Icon = Icon { name: "zack-wiki-checks", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="m2 4.6 1.3 1.3L6 3.2M2 11l1.3 1.3L6 9.6M8.6 4.4h5.4M8.6 10.8h5.4"/></g>"# };
static TABLE: Icon = Icon { name: "zack-wiki-table", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.8"/><path d="M2.2 6.4h11.6M2.2 9.8h11.6M8 6.4v6.8"/></g>"# };
static CODE: Icon = Icon { name: "zack-wiki-code", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="m5.4 4.4-3.6 3.6 3.6 3.6M10.6 4.4l3.6 3.6-3.6 3.6"/></g>"# };
static QUOTE: Icon = Icon { name: "zack-wiki-quote", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2.6 3v10M5.6 4.4h7.8M5.6 8h7.8M5.6 11.6h5"/></g>"# };
static RULE: Icon = Icon { name: "zack-wiki-rule", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="M2 8h12M5.4 4.4 8 2.4l2.6 2M5.4 11.6 8 13.6l2.6-2"/></g>"# };
static ATTACH: Icon = Icon { name: "zack-wiki-attach", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><path d="m13.6 7.6-5.5 5.5a3.6 3.6 0 0 1-5.1-5.1l5.6-5.6a2.4 2.4 0 0 1 3.4 3.4l-5.6 5.6a1.2 1.2 0 0 1-1.7-1.7l5.1-5.1"/></g>"# };
static DIAGRAM: Icon = Icon { name: "zack-wiki-diagram", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="5.2" height="5.2" rx="1.3"/><rect x="8.8" y="8.8" width="5.2" height="5.2" rx="1.3"/><path d="M4.6 7.2v2.6a1.6 1.6 0 0 0 1.6 1.6h2.6"/></g>"# };
static WIDGET: Icon = Icon { name: "zack-wiki-widget", view: 16.0, body: r#"<g fill="none" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"><rect x="1.8" y="2.6" width="12.4" height="10.8" rx="1.8"/><path d="M1.8 5.6h12.4M6.6 8.2 5 9.8l1.6 1.6M9.4 8.2 11 9.8l-1.6 1.6"/></g>"# };

fn wide(cx: &Cx<State>) -> bool {
    cx.window_size().0 >= WIDE
}

/// The body field while a page is open; a spare field otherwise, so an event that arrives
/// after the page closed has somewhere to land.
fn body(s: &mut State) -> &mut TextEdit {
    match &mut s.wiki.page {
        Some(page) => &mut page.body,
        None => &mut s.wiki.spare,
    }
}

fn title(s: &mut State) -> &mut TextEdit {
    match &mut s.wiki.page {
        Some(page) => &mut page.title,
        None => &mut s.wiki.spare,
    }
}

fn new_title(s: &mut State) -> &mut TextEdit {
    match &mut s.wiki.creating {
        Some(creating) => &mut creating.title,
        None => &mut s.wiki.spare,
    }
}

pub fn view(state: &State, look: Look, cx: &Cx<State>) -> El {
    let wide = wide(cx);
    let content = if let Some(page) = &state.wiki.page {
        page_view(state, page, look, cx)
    } else if state.wiki.opening.is_some() {
        column("wiki-opening", 780.0, col().pt(80.0).items_center().child(label("Wird geladen …", LEDE, text_3())))
    } else if let Some(slug) = &state.wiki.missing {
        missing(slug, wide)
    } else {
        home(state, look, wide)
    };
    let mut frame = row().key("wiki").w_full().grow(1.0).min_h(0.0);
    if wide {
        frame = frame.child(
            col()
                .key("wiki-aside")
                .w(TREE)
                .min_w(TREE)
                .h_full()
                .pt(6.0)
                .border_sides([0.0, 1.0, 0.0, 0.0], line())
                .child(tree(state, look)),
        );
    }
    frame.child(content)
}

/// A scrolling column for the page, centred at `max` wide.
fn column(key: &str, max: f32, content: El) -> El {
    col()
        .key(key)
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .scroll(ScrollSpec { stick_bottom: false })
        .items_center()
        .child(col().w_full().max_w(max).px(28.0).pb(120.0).child(content))
}

fn missing(slug: &str, wide: bool) -> El {
    column(
        "wiki-missing",
        780.0,
        col()
            .w_full()
            .pt(if wide { 12.0 } else { 0.0 })
            .gap(14.0)
            .children((!wide).then(drawer_button))
            .child(label("Dieses Dokument gibt es nicht.", CARD, text_1()).wrap())
            .child(label(format!("„{slug}“ wurde archiviert oder nie angelegt."), LEDE, text_2()).wrap())
            .child(row().child(ghost("wiki-home", "Zur Wiki-Übersicht", Some(&icons::WIKI), |s: &mut State, tx| s.wiki_show(tx)))),
    )
}

fn drawer_button() -> El {
    round("wiki-drawer", "Dokumente", &icons::WIKI, |s: &mut State, tx| {
        s.wiki.drawer = true;
        if let Some(slug) = s.wiki.current().map(str::to_string) {
            tx.focus(format!("doc-{slug}"), false);
        }
    })
}

// ── Home ─────────────────────────────────────────────────────────────────────────────────────

fn new_button() -> El {
    row()
        .key("wiki-new")
        .role("button")
        .label("Neues Dokument")
        .help("Neues Dokument (N)")
        .focusable(true)
        .press_on_return()
        .h(36.0)
        .pl(12.0)
        .pr(8.0)
        .gap(8.0)
        .center_y()
        .radius(999.0)
        .fill(fill_1())
        .border(1.0, line())
        .hover_fill(fill_2())
        .hover_border(line_strong())
        .press_scale(0.965)
        .motion(rune::tok::motion::SNAPPY)
        .focus_ring(2.0, 2.0, strom().alpha(0.7))
        .on_press_tx(|s: &mut State, tx| s.wiki_new(tx))
        .child(icon(&icons::PLUS, 14.0, text_2()))
        .child(label("Neues Dokument", META_STRONG, text_1()))
        .child(keycap("N"))
}

fn home(state: &State, look: Look, wide: bool) -> El {
    let docs = state.wiki.list();
    let count = if docs.len() == 1 { "1 Dokument".to_string() } else { format!("{} Dokumente", docs.len()) };
    let mut page = col()
        .w_full()
        .gap(4.0)
        .child(header("Wiki", Some(count), Some(new_button())).px(0.0));
    match &state.wiki.docs {
        None => return column("wiki-home", 824.0, page.child(label("Wird geladen …", LEDE, text_3()).pt(20.0))),
        Some(Err(error)) => {
            return column(
                "wiki-home",
                824.0,
                page.child(
                    col()
                        .key("wiki-error")
                        .pt(20.0)
                        .gap(12.0)
                        .child(label(error.one_line(), LEDE, text_2()).wrap())
                        .child(row().child(ghost("wiki-retry", "Nochmal", None, |s: &mut State, tx| s.wiki_load_docs(tx)))),
                ),
            );
        }
        Some(Ok(_)) => {}
    }
    if !wide {
        // As on a phone: the tree is the home.
        page = page.child(col().w_full().pt(4.0).child(tree(state, look)));
        return column("wiki-home", 824.0, page);
    }
    if docs.is_empty() {
        page = page.child(
            col()
                .key("wiki-empty")
                .w_full()
                .py(56.0)
                .gap(16.0)
                .items_center()
                .child(label("Noch keine Dokumente.", LEDE, text_2()))
                .child(primary(state, "wiki-first", "Erstes Dokument anlegen", 230.0, |s: &mut State, tx| s.wiki_new(tx))),
        );
        return column("wiki-home", 824.0, page);
    }
    let mut recent: Vec<&model::DocItem> = docs.iter().collect();
    recent.sort_by_key(|d| std::cmp::Reverse(model::parse_time(&d.updated_at)));
    recent.truncate(12);
    let data = state.model.data.as_ref();
    let mut grid = col().key("wiki-recent").w_full().gap(12.0);
    for pair in recent.chunks(2) {
        let mut line_ = row().w_full().gap(12.0);
        for doc in pair {
            line_ = line_.child(recent_tile(doc, data));
        }
        if pair.len() == 1 {
            line_ = line_.child(el().grow(1.0).w(0.0));
        }
        grid = grid.child(line_);
    }
    page = page.child(label("Zuletzt geändert", EYEBROW, text_2()).pb(6.0)).child(grid);
    column("wiki-home", 824.0, page)
}

fn recent_tile(doc: &model::DocItem, data: Option<&crate::api::Snapshot>) -> El {
    let project = doc.project.as_ref().and_then(|slug| data.and_then(|d| d.projects.iter().find(|p| &p.slug == slug)));
    let hue = project.map_or(hex("#dfe6f5"), |p| project_hue(data, p));
    let slug = doc.slug.clone();
    let card = tile(
        col()
            .key(format!("wiki-recent-{}", doc.slug))
            .role("link")
            .label(&doc.title)
            .focusable(true)
            .press_on_return()
            .grow(1.0)
            .w(0.0)
            .min_w(0.0)
            .min_h(92.0)
            .px(18.0)
            .py(16.0)
            .gap(12.0)
            .justify_between()
            .radius(18.0)
            .hover_fill(fill_1())
            .press_scale(0.985)
            .motion(rune::tok::motion::SNAPPY)
            .focus_ring(2.0, 2.0, strom().alpha(0.7))
            .on_press_tx(move |s: &mut State, tx| s.wiki_open(&slug, tx)),
    )
    .child(label(&doc.title, TITLE, text_1()).w_full().wrap().max_lines(2))
    .child(
        row()
            .w_full()
            .gap(7.0)
            .center_y()
            .child(bead(hue, 7.0))
            .child(label(project.map_or("Allgemein", |p| p.name.as_str()), META, text_2()).truncate().shrink().min_w(0.0))
            .child(el().grow(1.0))
            .children(ago(Some(&doc.updated_at)).map(|age| label(age, META, text_3()))),
    );
    document_menu(card, &doc.id, &doc.slug, None)
}

// ── Tree ─────────────────────────────────────────────────────────────────────────────────────

pub fn tree(state: &State, look: Look) -> El {
    let _ = look;
    let search = row()
        .w_full()
        .px(12.0)
        .pb(12.0)
        .gap(6.0)
        .center_y()
        .child(
            well(row().h(36.0).grow(1.0).min_w(0.0).px(12.0).gap(8.0).center_y().radius(999.0))
                .child(icon(&icons::SEARCH, 14.0, text_2()))
                .child(
                    text_input(&state.wiki.search, META)
                        .key("wiki-search")
                        .label("Im Wiki suchen")
                        .single_line()
                        .grow(1.0)
                        .min_w(0.0)
                        .color(text_1())
                        .placeholder("Im Wiki suchen", text_3())
                        .on_edit(|s: &mut State| &mut s.wiki.search),
                ),
        )
        .child(round("wiki-tree-new", "Neues Dokument", &icons::PLUS, |s: &mut State, tx| s.wiki_new(tx)));
    let body = if state.wiki.search.text.trim().is_empty() { rows(state) } else { hits(state) };
    col().key("wiki-tree").w_full().grow(1.0).min_h(0.0).child(search).child(body)
}

fn hits(state: &State) -> El {
    let mut list = col()
        .key("wiki-hits")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .pb(24.0)
        .gap(1.0)
        .scroll(ScrollSpec { stick_bottom: false });
    let Some((query, result)) = &state.wiki.hits else { return list };
    list = list.child(label("Treffer", EYEBROW, text_3()).pl(10.0).pb(4.0));
    match result {
        Err(error) => list.child(label(error.one_line(), META, text_3()).wrap().px(10.0)),
        Ok(hits) if hits.is_empty() => list.child(label(format!("Nichts gefunden für „{query}“."), META, text_3()).wrap().px(10.0).pt(2.0)),
        Ok(hits) => {
            for (slug, title) in hits {
                let active = state.wiki.current() == Some(slug.as_str());
                let open = slug.clone();
                let mut item = row()
                    .key(format!("hit-{slug}"))
                    .role("link")
                    .label(title)
                    .focusable(true)
                    .press_on_return()
                    .w_full()
                    .h(ROW)
                    .px(10.0)
                    .gap(8.0)
                    .center_y()
                    .radius(10.0)
                    .hover_fill(fill_1())
                    .focus_ring(2.0, 0.0, strom().alpha(0.7))
                    .on_press_tx(move |s: &mut State, tx| {
                        s.wiki.search.clear();
                        s.wiki_open(&open, tx);
                    })
                    .child(icon(&icons::WIKI, 14.0, text_3()))
                    .child(label(title, META, if active { text_1() } else { text_2() }).truncate().shrink().min_w(0.0));
                if active {
                    item = lit(item);
                }
                list = list.child(item);
            }
            list
        }
    }
}

fn creating_row(state: &State, depth: usize) -> El {
    let Some(creating) = &state.wiki.creating else { return el() };
    row()
        .key("wiki-creating")
        .w_full()
        .h(ROW)
        .pl(4.0 + depth as f32 * 14.0)
        .pr(6.0)
        .gap(2.0)
        .center_y()
        .radius(10.0)
        .fill(fill_2())
        .child(el().size(20.0, 20.0).center().child(icon(&icons::WIKI, 12.0, text_3())))
        .child(
            text_input(&creating.title, META)
                .key("wiki-new-title")
                .label("Titel des neuen Dokuments")
                .single_line()
                .grow(1.0)
                .min_w(0.0)
                .color(text_1())
                .placeholder("Titel", text_3())
                .on_edit(new_title)
                .on_input_key(|s: &mut State, event: &KeyEvent, tx: &mut Tx| match event.key {
                    rune::Key::Enter => {
                        s.wiki_submit_create(tx);
                        true
                    }
                    rune::Key::Escape => {
                        s.wiki_cancel_create(tx);
                        true
                    }
                    _ => false,
                })
                .on_focus_change(|s: &mut State, focused: bool, tx: &mut Tx| {
                    // Leaving the field creates the document if it has a title, as on the web.
                    if !focused && s.wiki.creating.is_some() {
                        if s.wiki.creating.as_ref().is_some_and(|c| !c.title.text.trim().is_empty()) {
                            s.wiki_submit_create(tx);
                        } else {
                            s.wiki.creating = None;
                        }
                    }
                }),
        )
}

fn rows(state: &State) -> El {
    let sections = state.wiki.sections(state.model.data.as_ref());
    let collapsed = state.wiki.shown_collapsed();
    let visible = model::visible_rows(&sections, &collapsed);
    let current = state.wiki.current();
    let focused = state.wiki.focused.as_deref().or(current).or(visible.first().map(|r| r.node.doc.slug.as_str()));
    let mut list = col()
        .key("wiki-rows")
        .role("tree")
        .label("Dokumente")
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .pb(24.0)
        .gap(16.0)
        .scroll(ScrollSpec { stick_bottom: false });
    if state.wiki.docs.is_none() {
        return list.child(label("Wird geladen …", META, text_3()).pl(10.0));
    }
    let creating = state.wiki.creating.as_ref();
    let general = sections.iter().any(|s| s.project.is_none());
    if !general && creating.is_some_and(|c| c.parent.is_none() && c.project.is_none()) {
        list = list.child(col().w_full().child(creating_row(state, 0)));
    }
    for (index, section) in sections.iter().enumerate() {
        let project = section.project.clone();
        let section_key = project.clone().unwrap_or_else(|| "__general".into());
        let dropping = state.wiki.drop == Some(Drop::Section(project.clone()));
        let (hover_project, drop_project, new_project) = (project.clone(), project.clone(), project.clone());
        let mut head = row()
            .key(format!("wiki-section-{section_key}"))
            .w_full()
            .h(ROW)
            .pl(10.0)
            .pr(4.0)
            .center_y()
            .radius(10.0)
            .hover_group()
            .on_payload_hover(move |s: &mut State, hover: &rune::PayloadHover, _: &mut Tx| {
                s.wiki.drop = if hover.left() { None } else { Some(Drop::Section(hover_project.clone())) };
            })
            .on_payload_drop_as(move |s: &mut State, dragged: &Dragged, _, tx: &mut Tx| {
                s.wiki.drop = None;
                s.wiki_move(&dragged.0, model::Target::Section(drop_project.clone()), tx);
            })
            .child(label(&section.label, EYEBROW, text_3()).truncate().grow(1.0).min_w(0.0))
            .child(
                el().key(format!("wiki-section-new-{section_key}"))
                    .role("button")
                    .label(format!("Neues Dokument in {}", section.label))
                    .help(format!("Neues Dokument in {}", section.label))
                    .size(24.0, 24.0)
                    .center()
                    .radius(8.0)
                    .hover_fill(Color::WHITE.alpha(0.06))
                    .group_opacity(0.0, 1.0)
                    .on_press_tx(move |s: &mut State, tx| s.wiki_start_create(None, new_project.clone(), tx))
                    .child(icon(&icons::PLUS, 14.0, text_3())),
            );
        if dropping {
            head = head.fill(strom().alpha(0.15));
        }
        let head = collection_menu(head.focusable(true).label(&section.label), state, project);
        let mut block = col()
            .key(format!("wiki-block-{section_key}"))
            .w_full()
            .gap(1.0)
            .child(head);
        if creating.is_some_and(|c| c.parent.is_none() && c.project == section.project) {
            block = block.child(creating_row(state, 0));
        }
        for row_ in visible.iter().filter(|r| r.section == index) {
            block = block.child(tree_row(state, row_, current, focused, &collapsed));
            if creating.is_some_and(|c| c.parent.as_deref() == Some(row_.node.doc.slug.as_str())) {
                block = block.child(creating_row(state, row_.depth + 1));
            }
        }
        list = list.child(block);
    }
    if sections.is_empty() && creating.is_none() {
        list = list.child(label("Noch keine Dokumente.", META, text_3()).pl(10.0).pt(8.0));
    }
    list
}

fn tree_row(state: &State, row_: &model::Row<'_>, current: Option<&str>, focused: Option<&str>, collapsed: &std::collections::HashSet<String>) -> El {
    let node = row_.node;
    let doc = &node.doc;
    let slug = doc.slug.clone();
    let active = current == Some(doc.slug.as_str());
    let kids = !node.children.is_empty();
    let expanded = kids && !collapsed.contains(&doc.id);
    let zone = match &state.wiki.drop {
        Some(Drop::Row(s, zone)) if *s == doc.slug => Some(*zone),
        _ => None,
    };
    let indent = row_.depth as f32 * 14.0;
    let parent = row_.parent.map(|p| p.doc.slug.clone());
    let (open, hover_slug, drop_slug, drag_slug, add_slug, menu_slug, toggle_id) =
        (slug.clone(), slug.clone(), slug.clone(), slug.clone(), slug.clone(), slug.clone(), doc.id.clone());
    let project = doc.project.clone();
    let mut item = row()
        .key(format!("doc-{slug}"))
        .role("treeitem")
        .label(&doc.title)
        .a11y_selected(active)
        
        .focusable(focused == Some(doc.slug.as_str()))
        .press_on_return()
        .w_full()
        .h(ROW)
        .pl(4.0 + indent)
        .pr(4.0)
        .gap(2.0)
        .center_y()
        .radius(10.0)
        .hover_fill(fill_1())
        .hover_group()
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, tx| s.wiki_open(&open, tx))
        .draggable(move |_: &State| Some(DragPayload::new(Dragged(drag_slug.clone()))))
        .on_payload_hover(move |s: &mut State, hover: &rune::PayloadHover, _: &mut Tx| {
            s.wiki.drop = match hover.point() {
                Some(point) if !hover.left() => {
                    let zone = if point.y < point.h * 0.25 {
                        Zone::Before
                    } else if point.y > point.h * 0.75 {
                        Zone::After
                    } else {
                        Zone::Inside
                    };
                    Some(Drop::Row(hover_slug.clone(), zone))
                }
                _ => None,
            };
        })
        .on_payload_drop_as(move |s: &mut State, dragged: &Dragged, point: rune::PointerEvent, tx: &mut Tx| {
            s.wiki.drop = None;
            let target = if point.y < point.h * 0.25 {
                model::Target::Before { sibling: drop_slug.clone(), parent: parent.clone() }
            } else if point.y > point.h * 0.75 {
                model::Target::After { sibling: drop_slug.clone(), parent: parent.clone() }
            } else {
                model::Target::Inside(drop_slug.clone())
            };
            if dragged.0 != drop_slug {
                s.wiki_move(&dragged.0, target, tx);
            }
        });
    let chevron = if kids {
        el().key(format!("doc-toggle-{slug}"))
            .role("button")
            .label(if expanded { "Zuklappen" } else { "Aufklappen" })
            .size(20.0, 20.0)
            .center()
            .radius(6.0)
            .hover_fill(Color::WHITE.alpha(0.08))
            .on_press_tx(move |s: &mut State, _| s.wiki_toggle(&toggle_id, None))
            .child(icon(&icons::CHEVRON, 12.0, text_3()).rotate(if expanded { std::f32::consts::FRAC_PI_2 } else { 0.0 }))
    } else {
        el().size(20.0, 20.0)
    };
    item = item
        .child(chevron)
        .child(
            label(&doc.title, if active { META_STRONG } else { META }, if active { text_1() } else { text_2() })
                .truncate()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .pl(2.0),
        )
        .child(
            row()
                .gap(0.0)
                .group_opacity(if state.wiki.menu.as_deref() == Some(doc.slug.as_str()) { 1.0 } else { 0.0 }, 1.0)
                .child(
                    el().key(format!("doc-add-{slug}"))
                        .role("button")
                        .label(format!("Unterdokument in „{}“", doc.title))
                        .help("Unterdokument")
                        .size(24.0, 24.0)
                        .center()
                        .radius(8.0)
                        .hover_fill(Color::WHITE.alpha(0.08))
                        .on_press_tx(move |s: &mut State, tx| s.wiki_start_create(Some(add_slug.clone()), None, tx))
                        .child(icon(&icons::PLUS, 14.0, text_3())),
                )
                .child(
                    el().key(format!("doc-menu-{slug}"))
                        .role("button")
                        .label(format!("Aktionen für „{}“", doc.title))
                        .help("Mehr")
                        .size(24.0, 24.0)
                        .center()
                        .radius(8.0)
                        .hover_fill(Color::WHITE.alpha(0.08))
                        .on_press_tx(move |s: &mut State, _| {
                            s.wiki.menu = if s.wiki.menu.as_deref() == Some(menu_slug.as_str()) { None } else { Some(menu_slug.clone()) };
                        })
                        .child(icon(&MORE, 14.0, text_3())),
                ),
        );
    let _ = project;
    if kids {
        item = item.expanded(expanded);
    }
    if active {
        item = lit(item);
    }
    let item = match zone {
        Some(Zone::Inside) => item
            .fill(strom().alpha(0.15))
            .border(1.5, strom().alpha(0.6)),
        Some(zone) => {
            let line_ = el().h(2.0).radius(1.0).fill(strom()).pin(Some(10.0 + indent), if zone == Zone::Before { Some(-1.0) } else { None }, Some(4.0), if zone == Zone::After { Some(-1.0) } else { None });
            item.child(line_)
        }
        None => item,
    };
    document_menu(item, &doc.id, &doc.slug, kids.then_some(expanded))
}

fn document_menu(element: El, id: &str, slug: &str, expanded: Option<bool>) -> El {
    use super::context::{Item, references, with_checked_menu};
    let (id, slug) = (id.to_owned(), slug.to_owned());
    let (live_id, live_slug) = (id.clone(), slug.clone());
    with_checked_menu(
        element,
        move |s| {
            s.wiki
                .list()
                .iter()
                .any(|doc| doc.id == live_id && doc.slug == live_slug)
        },
        move |state| {
            let opened = slug.clone();
            let mut items = vec![Item::new("Seite öffnen", move |s, tx| {
                s.wiki_open(&opened, tx)
            })];
            if let Some(expanded) = expanded {
                let id = id.clone();
                items.push(Item::new(
                    if expanded {
                        "Unterdokumente zuklappen"
                    } else {
                        "Unterdokumente aufklappen"
                    },
                    move |s, _| s.wiki_toggle(&id, None),
                ));
            }
            if !state.wiki.locked {
                let parent = slug.clone();
                items.push(Item::new("Unterdokument anlegen …", move |s, tx| {
                    s.wiki_start_create(Some(parent.clone()), None, tx)
                }));
                if state.wiki.current() == Some(slug.as_str()) {
                    let current = slug.clone();
                    items.push(Item::new("Versionen", move |s, tx| {
                        if s.wiki.current() == Some(current.as_str()) {
                            s.wiki_history(tx);
                        }
                    }));
                }
            }
            items.extend(references(id.clone(), format!("/wiki/{slug}")));
            if !state.wiki.locked {
                let archived = slug.clone();
                items.push(
                    Item::new("Archivieren", move |s, tx| {
                        s.wiki_archive(&archived, tx);
                    })
                    .danger(),
                );
            }
            items
        },
    )
}

fn collection_menu(head: El, state: &State, project: Option<String>) -> El {
    use super::context::{Item, link_items, references, with_checked_menu};
    let id = project.as_ref().and_then(|slug| {
        state.model.data.as_ref()?.projects.iter().find(|p| &p.slug == slug).map(|p| p.id.clone())
    });
    let live_project = project.clone().zip(id.clone());
    with_checked_menu(
        head,
        move |s| {
            live_project.as_ref().is_none_or(|(slug, id)| {
                s.model.data.as_ref().is_some_and(|data| {
                    data.projects.iter().any(|p| &p.slug == slug && &p.id == id)
                })
            })
        },
        move |state| {
            let mut items = Vec::new();
            if !state.wiki.locked {
                let scope = project.clone();
                items.push(Item::new("Neues Dokument …", move |s, tx| {
                    s.wiki_start_create(None, scope.clone(), tx)
                }));
            }
            if let Some(id) = &id {
                items.extend(references(id.clone(), "/wiki".into()));
            } else {
                items.extend(link_items("/wiki".into()));
            }
            items
        },
    )
}

// ── Page ─────────────────────────────────────────────────────────────────────────────────────

fn status(page: &Page) -> El {
    if page.uploads > 0 {
        return label("Lädt hoch …", META, text_3()).key("wiki-status");
    }
    match page.status {
        Status::Error => row()
            .key("wiki-status")
            .gap(8.0)
            .center_y()
            .child(label("Nicht gespeichert", META, glut()))
            .child(
                label("Nochmal", META_STRONG, text_1())
                    .key("wiki-retry-save")
                    .role("button")
                    .label("Nochmal speichern")
                    .focusable(true)
                    .press_on_return()
                    .px(6.0)
                    .radius(6.0)
                    .hover_fill(fill_2())
                    .on_press_tx(|s: &mut State, tx| {
                        if let Some(page) = &mut s.wiki.page {
                            page.status = Status::Dirty;
                        }
                        s.wiki_save(tx);
                    }),
            ),
        Status::Saving | Status::Dirty => label("Speichert …", META, text_2()).key("wiki-status"),
        Status::Saved => label("Gespeichert", META, text_2()).key("wiki-status"),
        Status::Idle | Status::Conflict => el(),
    }
}

fn top_bar(state: &State, page: &Page, wide: bool) -> El {
    let data = state.model.data.as_ref();
    let project = page.doc.project_id.as_ref().and_then(|id| data.and_then(|d| d.projects.iter().find(|p| &p.id == id)));
    let mut trail = row().key("wiki-trail").role("navigation").label("Pfad").grow(1.0).min_w(0.0).gap(6.0).center_y().child(
        row()
            .key("wiki-project")
            .role("button")
            .label("Projekt wählen")
            .focusable(true)
            .press_on_return()
            .h(32.0)
            .px(10.0)
            .gap(6.0)
            .center_y()
            .radius(999.0)
            .shrink()
            .min_w(0.0)
            .hover_fill(fill_2())
            .focus_ring(2.0, 2.0, strom().alpha(0.7))
            .on_press_tx(|s: &mut State, _| {
                s.wiki.project_menu = !s.wiki.project_menu;
                s.wiki.page_menu = false;
            })
            .child(icon(&icons::FOLDER, 14.0, text_2()))
            .child(label(project.map_or("Allgemein", |p| p.name.as_str()), META_STRONG, text_2()).truncate().shrink().min_w(0.0)),
    );
    for parent in model::ancestors(state.wiki.list(), page.doc.parent_id.as_deref()) {
        let slug = parent.slug.clone();
        let crumb = label(&parent.title, META_STRONG, text_2())
            .key(format!("wiki-crumb-{}", parent.slug))
            .role("link")
            .label(&parent.title)
            .focusable(true)
            .press_on_return()
            .truncate()
            .shrink()
            .min_w(0.0)
            .radius(4.0)
            .px(4.0).hover_fill(fill_2())
            .on_press_tx(move |s: &mut State, tx| s.wiki_open(&slug, tx));
        trail = trail.child(label("/", META, text_3()))
            .child(document_menu(crumb, &parent.id, &parent.slug, None));
    }
    let edit_button = if page.preview.is_some() || state.wiki.locked {
        el()
    } else if page.editing {
        ghost("wiki-done", "Fertig", Some(&icons::CHECK), |s: &mut State, tx| s.wiki_edit(false, tx))
    } else {
        ghost("wiki-edit", "Bearbeiten", Some(&PEN), |s: &mut State, tx| s.wiki_edit(true, tx))
    };
    let page_actions = row().gap(8.0).center_y()
        .child(status(page))
        .child(edit_button)
        .child(round("wiki-versions-open", "Versionen", &icons::HISTORY, |s: &mut State, tx| s.wiki_history(tx)))
        .child(round("wiki-more", "Mehr", &MORE, |s: &mut State, _| {
            s.wiki.page_menu = !s.wiki.page_menu;
            s.wiki.project_menu = false;
        }));
    row()
        .key("wiki-bar")
        .w_full()
        .h(56.0)
        .pt(4.0)
        .gap(8.0)
        .center_y()
        .children((!wide).then(drawer_button))
        .child(trail)
        .child(document_menu(page_actions, &page.doc.id, page.slug(), None))
}

fn banner(key: &str, text: El, actions: El, warn: bool) -> El {
    let base = row()
        .key(key)
        .role(if warn { "alert" } else { "status" })
        .w_full()
        .mt(8.0)
        .px(16.0)
        .py(12.0)
        .gap(12.0)
        .center_y()
        .flex_wrap()
        .radius(16.0);
    let base = if warn { base.fill(bernstein().alpha(0.1)).border(1.0, bernstein().alpha(0.38)) } else { tile(base) };
    base.child(text.grow(1.0).min_w(220.0).shrink()).child(row().gap(6.0).child(actions))
}

fn actor_name(state: &State, id: Option<&str>, handle: Option<&str>) -> Option<String> {
    let data = state.model.data.as_ref()?;
    data.actor(id, handle).map(|a| a.name.clone())
}

fn page_view(state: &State, page: &Page, look: Look, cx: &Cx<State>) -> El {
    let wide = wide(cx);
    let split = state.wiki_editing() && cx.window_size().0 >= SPLIT;
    let mut content = col().key("wiki-article").w_full().child(top_bar(state, page, wide));
    if let Some(theirs) = &page.conflict {
        let who = actor_name(state, theirs.updated_by.as_deref(), None).unwrap_or_else(|| "Jemand".into());
        content = content.child(banner(
            "wiki-conflict",
            label(format!("{who} hat das Dokument geändert, während du geschrieben hast."), META, text_1()).wrap(),
            row()
                .gap(6.0)
                .child(ghost("wiki-take-theirs", "Neue Fassung laden", None, |s: &mut State, tx| s.wiki_take_theirs(tx)))
                .child(ghost("wiki-keep-mine", "Meine behalten", None, |s: &mut State, tx| s.wiki_keep_mine(tx))),
            true,
        ));
    }
    if let Some(at) = &page.draft {
        content = content.child(banner(
            "wiki-draft",
            label(format!("Dieser Entwurf vom {} wurde nicht gespeichert.", model::edited_at(at)), META, text_1()).wrap(),
            row()
                .gap(6.0)
                .child(ghost("wiki-keep-draft", "Entwurf speichern", None, |s: &mut State, tx| s.wiki_keep_draft(tx)))
                .child(ghost("wiki-discard-draft", "Verwerfen", None, |s: &mut State, _| s.wiki_discard_draft())),
            true,
        ));
    }
    if let Some((version, body)) = &page.preview {
        let who = actor_name(state, None, Some(&version.actor));
        let mut text = format!("Fassung vom {}", model::edited_at(&version.at));
        if let Some(who) = who {
            text.push_str(&format!(" von {who}"));
        }
        let restore = version.id.clone();
        let busy = page.restoring;
        content = content
            .child(banner(
                "wiki-preview",
                label(text, META, text_1()).wrap(),
                row()
                    .gap(6.0)
                    .child(ghost("wiki-restore", if busy { "Stellt her …" } else { "Diese Fassung wiederherstellen" }, None, move |s: &mut State, tx| {
                        if !s.wiki.page.as_ref().is_some_and(|p| p.restoring) {
                            s.wiki_restore(restore.clone(), tx);
                        }
                    }))
                    .child(ghost("wiki-preview-back", "Zurück", None, |s: &mut State, _| {
                        if let Some(page) = s.wiki.page.as_mut().filter(|p| !p.restoring) {
                            page.preview = None;
                        }
                    })),
                false,
            ))
            .child(label(if version.title.is_empty() { "Ohne Titel" } else { &version.title }, PAGE, text_1()).w_full().wrap().pt(20.0).pb(20.0))
            .child(super::markdown::render(state, body, false).key("wiki-preview-body"));
        return column("wiki-page", 780.0, content);
    }
    let author = actor_name(state, page.doc.updated_by.as_deref(), None);
    let mut meta = "Zuletzt geändert".to_string();
    if let Some(author) = author {
        meta.push_str(&format!(" von {author}"));
    }
    meta.push_str(&format!(" am {}", model::edited_at(&page.doc.updated_at)));
    content = content.child(
        col()
            .w_full()
            .pt(20.0)
            .pb(20.0)
            .gap(8.0)
            .child(if state.wiki.locked {
                // Signing out: the title shows, but takes no more edits.
                label(page.title.text.clone(), PAGE, text_1()).key("wiki-title").wrap().w_full()
            } else {
                text_input(&page.title, PAGE)
                    .key("wiki-title")
                    .label("Titel")
                    .w_full()
                    .color(text_1())
                    .placeholder("Ohne Titel", text_3())
                    .on_edit(title)
                    .on_input_change(|s: &mut State, tx: &mut Tx| s.wiki_changed(tx))
                    .on_input_key(|s: &mut State, event: &KeyEvent, tx: &mut Tx| {
                        if matches!(event.key, rune::Key::Enter | rune::Key::Down) && !event.mods.shift {
                            if let Some(page) = &mut s.wiki.page {
                                page.editing = true;
                                page.body.set_caret(0);
                            }
                            tx.focus("wiki-body", true);
                            return true;
                        }
                        false
                    })
                    .on_focus_change(|s: &mut State, focused: bool, tx: &mut Tx| {
                        if !focused {
                            s.wiki_flush(tx);
                        }
                    })
            })
            .child(label(meta, META, text_2()).wrap()),
    );
    // While a sign-out holds the wiki, even a page that opens in edit mode is only read.
    // Only the editor takes dropped files as attachments; elsewhere they reach the window's
    // capture (a transcript dropped on an article read here is not attached to it).
    let body = if state.wiki_editing() {
        editor(state, page, split)
            .on_drop_files(|s: &mut State, paths: &[std::path::PathBuf], tx: &mut Tx| s.wiki_upload_paths(paths, tx))
            .on_drop_hover(|s: &mut State, over: bool, _: &mut Tx| s.wiki.file_hover = over)
    } else {
        reading(state, page)
    };
    let content = content.child(body);
    let mut frame = column("wiki-page", if split { 1320.0 } else { 780.0 }, content);
    if state.wiki.file_hover && state.wiki_editing() {
        frame = frame.child(
            el().pin(Some(12.0), Some(12.0), Some(12.0), Some(12.0))
                .radius(22.0)
                .border(1.5, strom().alpha(0.6))
                .fill(strom().alpha(0.06))
                .center()
                .child(float(row().px(16.0).py(10.0).radius(999.0), look.blur).child(label("Loslassen zum Einfügen", META_STRONG, text_1()))),
        );
    }
    frame
}

fn reading(state: &State, page: &Page) -> El {
    if page.body.text.trim().is_empty() {
        return col()
            .key("wiki-blank")
            .w_full()
            .min_h(240.0)
            .pt(8.0)
            .gap(12.0)
            .role("button")
            .label("Bearbeiten")
            .on_press_tx(|s: &mut State, tx| s.wiki_edit(true, tx))
            .child(label("Noch leer. Drück E oder „Bearbeiten“, um zu schreiben.", LEDE, text_3()).wrap());
    }
    super::markdown::render(state, &page.body.text, true).min_h(240.0)
}

/// The icon for a block, shared by the toolbar and the slash menu.
fn block_icon(block: edit::Block) -> &'static Icon {
    match block {
        edit::Block::Text => &TEXT,
        edit::Block::Heading(1) => &H1,
        edit::Block::Heading(2) => &H2,
        edit::Block::Heading(_) => &H3,
        edit::Block::Bullets => &crate::icons::ALL,
        edit::Block::Numbers => &NUMBERS,
        edit::Block::Checklist => &CHECKS,
        edit::Block::Table => &TABLE,
        edit::Block::Code => &CODE,
        edit::Block::Quote => &QUOTE,
        edit::Block::Rule => &RULE,
        edit::Block::Upload => &ATTACH,
        edit::Block::Mermaid => &DIAGRAM,
        edit::Block::Artifact => &WIDGET,
    }
}

/// A shortcut as this platform writes it: "⇧⌘K" on a Mac, "Strg+Umschalt+K" elsewhere.
fn chord(shift: bool, key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("{}⌘{key}", if shift { "⇧" } else { "" })
    } else {
        format!("Strg+{}{key}", if shift { "Umschalt+" } else { "" })
    }
}

/// What the toolbar tooltip says for a block: its name and how to get it without the mouse.
fn block_help(item: &edit::SlashItem) -> String {
    match item.block {
        edit::Block::Upload => format!("{} · einfügen, hineinziehen oder /bild", item.title),
        edit::Block::Checklist => format!("{} · Zeile mit - [ ] beginnen", item.title),
        _ if !item.hint.is_empty() => format!("{} · Zeile mit {} beginnen", item.title, item.hint),
        _ => format!("{} · /{}", item.title, item.title.split(['-', ' ']).next().unwrap_or(item.title).to_lowercase()),
    }
}

fn tool(key: String, caption: &str, help: String, glyph: &'static Icon, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    el().key(key)
        .role("button")
        .label(caption)
        .help(help)
        .size(30.0, 30.0)
        .center()
        .radius(8.0)
        .hover_fill(fill_2())
        .press_scale(0.94)
        .motion(rune::tok::motion::SNAPPY)
        .on_press_tx(press)
        .child(icon(glyph, 16.0, text_2()))
}

/// Toolbar groups, in the slash menu's order: marks | text and headings | lists | blocks | inserts.
const TOOL_GROUPS: [std::ops::Range<usize>; 4] = [0..4, 4..7, 7..11, 11..14];

fn toolbar() -> El {
    let gap = || el().w(1.0).h(18.0).mx(6.0).fill(line());
    let mut bar = row()
        .key("wiki-toolbar")
        .role("toolbar")
        .label("Format und Blöcke")
        .w_full()
        .gap(2.0)
        .flex_wrap()
        .center_y()
        .pb(8.0);
    let marks: [(&str, &str, String, &'static Icon); 3] = [
        ("bold", "Fett", chord(false, "B"), &BOLD),
        ("italic", "Kursiv", chord(false, "I"), &ITALIC),
        ("link", "Link", chord(true, "K"), &crate::icons::LINK),
    ];
    for (key, caption, keys, glyph) in marks {
        let mark = match key {
            "bold" => "**",
            "italic" => "*",
            _ => "link",
        };
        bar = bar.child(tool(format!("wiki-tool-{key}"), caption, format!("{caption} · {keys}"), glyph, move |s: &mut State, tx| s.wiki_mark(mark, tx)));
    }
    for group in TOOL_GROUPS {
        bar = bar.child(gap());
        for index in group {
            let item = &edit::SLASH[index];
            let block = item.block;
            bar = bar.child(tool(format!("wiki-tool-{index}"), item.title, block_help(item), block_icon(block), move |s: &mut State, tx| s.wiki_block(block, tx)));
        }
    }
    bar
}

fn editor(state: &State, page: &Page, split: bool) -> El {
    let field = auto_grow(
        text_input(&page.body, SOURCE)
            .key("wiki-body")
            .label("Text")
            .return_inserts_newline(true)
            .w_full()
            .padding(16.0)
            .radius(14.0)
            .color(text_1())
            .placeholder("Schreib los. / öffnet die Blöcke.", text_3())
            .on_edit(body)
            .on_input_change(|s: &mut State, tx: &mut Tx| s.wiki_changed(tx))
            .on_input_selection(|s: &mut State, tx: &mut Tx| s.wiki_selection(tx))
            .on_input_key(|s: &mut State, event: &KeyEvent, tx: &mut Tx| s.wiki_body_key(event, tx))
            .on_input_paste(|s: &mut State, content: &rune::ClipboardContent, tx: &mut Tx| s.wiki_paste(content, tx))
            .on_focus_change(|s: &mut State, focused: bool, tx: &mut Tx| {
                if !focused {
                    if let Some(page) = &mut s.wiki.page {
                        page.slash = None;
                    }
                    s.wiki_flush(tx);
                }
            }),
        18,
        100_000,
    );
    let field = well(field.w_full());
    let preview = || {
        col()
            .key("wiki-result")
            .w_full()
            .min_h(240.0)
            .child(if page.body.text.trim().is_empty() { label("Hier erscheint, was du schreibst.", LEDE, text_3()) } else { super::markdown::render(state, &page.body.text, true) })
    };
    let mut out = col().key("wiki-editor").w_full().child(toolbar());
    if split {
        out = out.child(
            row()
                .w_full()
                .gap(28.0)
                .items_start()
                .child(col().grow(1.0).w(0.0).min_w(0.0).child(field))
                .child(col().grow(1.0).w(0.0).min_w(0.0).pt(6.0).child(preview())),
        );
    } else {
        let tab = |key: &str, caption: &str, on: bool, show: bool| {
            let mut tab = row()
                .key(key)
                .role("tab")
                .label(caption)
                .a11y_selected(on)
                .focusable(true)
                .press_on_return()
                .h(30.0)
                .px(12.0)
                .center_y()
                .radius(999.0)
                .hover_fill(fill_1())
                .on_press_tx(move |s: &mut State, tx| {
                    if let Some(page) = &mut s.wiki.page {
                        page.showing_preview = show;
                    }
                    if !show {
                        tx.focus("wiki-body", true);
                    }
                })
                .child(label(caption, META_STRONG, if on { text_1() } else { text_2() }));
            if on {
                tab = lit(tab);
            }
            tab
        };
        out = out
            .child(
                row()
                    .key("wiki-tabs")
                    .role("tablist")
                    .gap(4.0)
                    .pb(10.0)
                    .child(tab("wiki-tab-write", "Schreiben", !page.showing_preview, false))
                    .child(tab("wiki-tab-preview", "Vorschau", page.showing_preview, true)),
            )
            .child(if page.showing_preview { preview() } else { field });
    }
    out
}

// ── Overlays ─────────────────────────────────────────────────────────────────────────────────

fn menu_item(key: String, caption: &str, glyph: Option<&'static Icon>, danger: bool, enabled: bool, press: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    let color = if !enabled {
        text_3()
    } else if danger {
        glut()
    } else {
        text_1()
    };
    let mut item = row()
        .key(key)
        .role("menuitem")
        .label(caption)
        .w_full()
        .h(34.0)
        .px(10.0)
        .gap(10.0)
        .center_y()
        .radius(10.0)
        .children(glyph.map(|g| icon(g, 14.0, if danger { glut() } else { text_2() })))
        .child(label(caption, META, color).truncate().grow(1.0).min_w(0.0));
    if enabled {
        item = item.focusable(true).press_on_return().hover_fill(fill_2()).focus_ring(2.0, 0.0, strom().alpha(0.7)).on_press_tx(press);
    }
    item
}

fn separator() -> El {
    el().w_full().h(1.0).my(4.0).fill(line())
}

fn menu(key: &str, anchor: String, look: Look, items: Vec<El>) -> El {
    float(
        col()
            .key(key)
            .role("menu")
            .w(240.0)
            .padding(6.0)
            .gap(1.0)
            .radius(14.0)
            .anchored(anchor, Side::Bottom, Align::End, 6.0),
        look.blur,
    )
    .children(items)
}

/// A press anywhere else closes an open menu.
fn dismiss() -> El {
    el().key("wiki-menu-dismiss").pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).on_press_tx(|s: &mut State, _| {
        s.wiki.menu = None;
        s.wiki.page_menu = false;
        s.wiki.project_menu = false;
    })
}

fn versions(state: &State, page: &Page, look: Look, cx: &Cx<State>) -> El {
    let Some(history) = &page.history else { return el() };
    let mut list = col()
        .key("wiki-versions")
        .role("listbox")
        .label("Versionen")
        .focusable(true)
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .px(12.0)
        .py(12.0)
        .gap(2.0)
        .scroll(ScrollSpec { stick_bottom: false });
    match &history.versions {
        None => list = list.child(label("Wird geladen …", META, text_3()).padding(12.0)),
        Some(Err(error)) => list = list.child(label(error.one_line(), META, text_2()).wrap().padding(12.0)),
        Some(Ok(versions)) if versions.is_empty() => {
            list = list.child(row().w_full().justify_center().py(32.0).child(label("Noch keine Versionen.", META, text_3())));
        }
        Some(Ok(versions)) => {
            for (index, version) in versions.iter().enumerate() {
                let current = index == 0;
                let who = actor_name(state, None, Some(&version.actor)).unwrap_or_else(|| format!("@{}", version.actor));
                let mut second = who;
                if !version.title.is_empty() {
                    second.push_str(&format!(" · {}", version.title));
                }
                let when = ago(Some(&version.at)).unwrap_or_else(|| model::edited_at(&version.at));
                let mut first = rune::rich(
                    if current { format!("{when} · aktuell") } else { when.clone() },
                    if current { vec![rune::Span::new(when.len(), when.len() + " · aktuell".len()).color(text_3())] } else { vec![] },
                )
                .font(TextStyle::new(14.5, 550.0).lh(20.0))
                .color(text_1())
                .truncate();
                first = first.help(model::edited_at(&version.at));
                let dot = if current {
                    el().size(10.0, 10.0).radius(5.0).fill(strom()).shadow(0.0, 10.0, strom().alpha(0.8))
                } else {
                    el().size(10.0, 10.0).radius(5.0).border(1.0, Color::WHITE.alpha(0.35))
                };
                let mut item = row()
                    .key(format!("wiki-version-{index}"))
                    .role("option")
                    .label(&version.at)
                    .a11y_selected(history.selected == index)
                    .w_full()
                    .min_h(56.0)
                    .px(12.0)
                    .py(8.0)
                    .gap(12.0)
                    .center_y()
                    .radius(14.0)
                    .child(dot)
                    .child(col().grow(1.0).min_w(0.0).child(first).child(label(second, TextStyle::new(12.5, 450.0).lh(17.0), text_2()).truncate()))
                    .children((history.loading.as_deref() == Some(version.id.as_str())).then(|| label("Lädt …", TextStyle::new(12.0, 450.0).lh(16.0), text_3())));
                if current {
                    item = lit(item);
                } else {
                    item = item.hover_fill(fill_1()).on_press_tx(move |s: &mut State, tx| s.wiki_preview(index, tx));
                    if history.selected == index {
                        item = item.fill(fill_1()).border(1.0, line_strong());
                    }
                }
                list = list.child(item);
            }
        }
    }
    let top = cx.chrome_insets();
    let top = if top.trailing > 0.0 { top.height + 6.0 } else { 10.0 };
    let mut sheet = theme::sheet(
        col()
            .key("wiki-versions-sheet")
            .role("dialog")
            .label("Versionen")
            .modal_trap()
            .pin(None, Some(top), Some(10.0), Some(10.0))
            .w(400.0)
            .radius(22.0)
            .pt(10.0)
            .pb(6.0),
        look.blur,
    )
    .child(
        row()
            .w_full()
            .h(50.0)
            .px(20.0)
            .center_y()
            .child(label("Versionen", PANEL, text_1()).grow(1.0))
            .child(round("wiki-versions-close", "Schließen", &icons::CLOSE, |s: &mut State, tx| {
                if let Some(page) = &mut s.wiki.page {
                    page.history = None;
                }
                tx.blur();
            })),
    )
    .child(list);
    sheet = if look.reduced { sheet.transition(Transition::opacity()) } else { sheet.transition(Transition::offset(36.0, 0.0).combined(Transition::opacity())) };
    el().key("wiki-versions-overlay")
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(shade(0.3)).on_press_tx(|s: &mut State, _| {
            if let Some(page) = &mut s.wiki.page {
                page.history = None;
            }
        }))
        .child(sheet)
}

fn slash_menu(page: &Page, look: Look, cx: &Cx<State>) -> Option<El> {
    let slash = page.slash.as_ref()?;
    let caret = cx.caret("wiki-body")?;
    let items = edit::filter(&slash.query);
    let (window_w, window_h) = cx.window_size();
    let height = (items.len() as f32 * 38.0 + 12.0).min(340.0);
    let x = caret[0].min(window_w - 300.0).max(8.0);
    let below = caret[1] + caret[3] + 6.0;
    let y = if below + height > window_h - 8.0 { (caret[1] - height - 6.0).max(8.0) } else { below };
    let mut list = col().gap(1.0);
    for (index, item) in items.iter().enumerate() {
        let block = item.block;
        let mut entry = row()
            .key(format!("wiki-slash-{index}"))
            .role("option")
            .label(item.title)
            .a11y_selected(index == slash.selected)
            .w_full()
            .h(36.0)
            .px(8.0)
            .gap(10.0)
            .center_y()
            .radius(10.0)
            .hover_fill(fill_1())
            .on_press_tx(move |s: &mut State, tx| s.wiki_block(block, tx))
            .child(el().size(24.0, 24.0).radius(7.0).center().fill(fill_2()).child(icon(block_icon(block), 14.0, text_1())))
            .child(label(item.title, META, text_1()).grow(1.0).truncate().min_w(0.0))
            .children((!item.hint.is_empty()).then(|| label(item.hint, KEY, text_3())));
        if index == slash.selected {
            entry = lit(entry);
        }
        list = list.child(entry);
    }
    Some(
        float(
            col()
                .key("wiki-slash")
                .role("listbox")
                .label("Blöcke")
                .pin(Some(x), Some(y), None, None)
                .w(290.0)
                .max_h(340.0)
                .padding(6.0)
                .radius(14.0)
                .scroll(ScrollSpec { stick_bottom: false }),
            look.blur,
        )
        .child(list),
    )
}

/// The wiki's layers over the window: drawer, menus, the slash menu and versions (undo uses
/// the shell's toast).
pub fn overlays(state: &State, look: Look, cx: &Cx<State>) -> Vec<El> {
    let mut out = Vec::new();
    if !wide(cx) && state.wiki.drawer {
        let mut drawer = theme::sheet(
            col()
                .key("wiki-drawer-sheet")
                .role("dialog")
                .label("Dokumente")
                .modal_trap()
                .pin(Some(8.0), Some(8.0), None, Some(8.0))
                .w(320.0)
                .radius(26.0)
                .pt(16.0),
            look.blur,
        )
        .child(tree(state, look));
        if !look.reduced {
            drawer = drawer.transition(Transition::offset(-36.0, 0.0).combined(Transition::opacity()));
        }
        out.push(
            el().key("wiki-drawer-overlay")
                .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
                .child(el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0)).fill(hex("#020309").alpha(0.6)).on_press_tx(|s: &mut State, _| s.wiki.drawer = false))
                .child(drawer),
        );
    }
    if let Some(slug) = &state.wiki.menu {
        let sections = state.wiki.sections(state.model.data.as_ref());
        if let Some(node) = model::find(&sections, slug) {
            let (add, archive) = (slug.clone(), slug.clone());
            let _ = node;
            out.push(dismiss());
            out.push(menu(
                "wiki-row-menu",
                format!("doc-menu-{slug}"),
                look,
                vec![
                    menu_item("wiki-row-add".into(), "Unterdokument", Some(&icons::PLUS), false, true, move |s: &mut State, tx| s.wiki_start_create(Some(add.clone()), None, tx)),
                    separator(),
                    menu_item("wiki-row-archive".into(), "Archivieren", Some(&icons::TRASH), true, true, move |s: &mut State, tx| s.wiki_archive(&archive, tx)),
                ],
            ));
        }
    }
    if let Some(page) = &state.wiki.page {
        if state.wiki.page_menu {
            let slug = page.slug().to_string();
            let (child, archive) = (slug.clone(), slug);
            out.push(dismiss());
            out.push(menu(
                "wiki-page-menu",
                "wiki-more".into(),
                look,
                vec![
                    menu_item("wiki-page-child".into(), "Unterdokument", Some(&icons::PLUS), false, true, move |s: &mut State, tx| {
                        s.wiki.page_menu = false;
                        s.wiki_create("Neues Dokument".into(), Some(child.clone()), None, tx);
                    }),
                    menu_item("wiki-page-versions".into(), "Versionen", Some(&icons::HISTORY), false, true, |s: &mut State, tx| s.wiki_history(tx)),
                    menu_item("wiki-page-browser".into(), "Im Browser öffnen", Some(&icons::EXTERNAL), false, true, |s: &mut State, tx| {
                        s.wiki.page_menu = false;
                        s.open_in_browser(tx);
                    }),
                    separator(),
                    menu_item("wiki-page-archive".into(), "Archivieren", Some(&icons::TRASH), true, true, move |s: &mut State, tx| {
                        s.wiki_flush(tx);
                        s.wiki_archive(&archive, tx);
                    }),
                ],
            ));
        }
        if state.wiki.project_menu {
            let none = page.doc.project_id.is_none();
            let mut items = vec![
                menu_item("wiki-project-none".into(), "Allgemein (kein Projekt)", None, false, !none, |s: &mut State, tx| s.wiki_set_project(None, tx)),
                separator(),
            ];
            if let Some(data) = &state.model.data {
                for project in &data.projects {
                    let slug = project.slug.clone();
                    let on = page.doc.project_id.as_deref() == Some(project.id.as_str());
                    items.push(
                        menu_item(format!("wiki-project-{}", project.slug), &project.name, None, false, !on, move |s: &mut State, tx| s.wiki_set_project(Some(slug.clone()), tx))
                            .child(bead(project_hue(Some(data), project), 7.0)),
                    );
                }
            }
            out.push(dismiss());
            out.push(
                float(
                    col()
                        .key("wiki-project-menu")
                        .role("menu")
                        .label("Projekt wählen")
                        .w(260.0)
                        .max_h(360.0)
                        .padding(6.0)
                        .gap(1.0)
                        .radius(14.0)
                        .scroll(ScrollSpec { stick_bottom: false })
                        .anchored("wiki-project", Side::Bottom, Align::Start, 6.0),
                    look.blur,
                )
                .children(items),
            );
        }
        out.extend(slash_menu(page, look, cx));
        if page.history.is_some() {
            out.push(versions(state, page, look, cx));
        }
    }
    out
}

/// The demo scenes for the headless screenshots and the smoke test.
pub mod scenes {
    use super::*;

    fn open(state: &mut State, slug: &str) {
        let mut tx = Tx::default();
        state.show(Screen::Wiki, &mut tx);
        state.wiki_open(slug, &mut tx);
    }

    pub fn page(state: &mut State) {
        open(state, "architektur");
    }

    pub fn editing(state: &mut State) {
        open(state, "architektur");
        let mut tx = Tx::default();
        state.wiki_edit(true, &mut tx);
    }

    pub fn versions(state: &mut State) {
        open(state, "onboarding");
        let mut tx = Tx::default();
        if let Some(page) = &mut state.wiki.page {
            page.body.replace_text(format!("{}\n\nNeu: Zugänge am ersten Tag prüfen.", page.body.text));
        }
        state.wiki_save(&mut tx);
        state.wiki_history(&mut tx);
    }

    pub fn conflict(state: &mut State) {
        open(state, "onboarding");
        let mut tx = Tx::default();
        state.wiki_conflict_demo(&mut tx);
    }

    pub fn empty(state: &mut State) {
        let mut tx = Tx::default();
        state.wiki.clear_demo();
        state.show(Screen::Wiki, &mut tx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_toolbar_tooltip_names_a_shortcut_that_works() {
        let groups: Vec<usize> = TOOL_GROUPS.iter().cloned().flatten().collect();
        assert_eq!(groups, (0..edit::SLASH.len()).collect::<Vec<_>>(), "every block has one place in the toolbar");
        for item in edit::SLASH {
            let help = block_help(item);
            let (name, how) = help.split_once(" · ").expect("a tooltip names the action, then how to get it");
            assert_eq!(name, item.title);
            if let Some(command) = how.split_whitespace().find_map(|word| word.strip_prefix('/')) {
                let first = edit::filter(command).first().map(|hit| hit.block);
                assert_eq!(first, Some(item.block), "/{command} picks {}", item.title);
            }
        }
        assert!(chord(true, "K").contains('K'));
    }
}
