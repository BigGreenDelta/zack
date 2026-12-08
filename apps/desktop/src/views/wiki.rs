//! The wiki: document tree and page.

use super::*;
use super::pages::page;
use rune::ScrollSpec;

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
