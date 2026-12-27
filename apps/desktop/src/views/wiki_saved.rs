//! Ours: the section "Saved" of the wiki and the page of one saved chat, as on the web
//! (`apps/web/src/wiki/saved/SavedList.tsx`, `SavedPage.tsx`).

use super::markdown::H1;
use super::wiki_memory::{empty_state, link, title_link};
use super::*;
use crate::i18n::messages;
use crate::wiki::memory::View;
use crate::wiki::saved::{Filing, Row};

/// "Saved" above the page tree, with how many still wait; nothing while there is none.
pub fn entry(state: &State) -> Option<El> {
    let saved = &state.wiki.views.saved;
    saved.rows.as_ref().filter(|rows| !rows.is_empty())?;
    let waiting = saved.waiting();
    Some(
        row()
            .key("wiki-saved-link")
            .role("link")
            .label(messages::saved_title())
            .focusable(true)
            .press_on_return()
            .w_full()
            .h(theme::roomy(30.0))
            .px(10.0)
            .gap(7.0)
            .center_y()
            .radius(10.0)
            .hover_fill(fill_1())
            .focus_ring(2.0, 0.0, strom().alpha(0.7))
            .on_press_tx(|s: &mut State, tx| s.memory_show(View::Saved, tx))
            .child(icon(&icons::TRANSCRIPT, 12.0, text_2()))
            .child(label(messages::saved_title(), META, text_2()).grow(1.0).min_w(0.0))
            .children((waiting > 0).then(|| label(waiting.to_string(), META, text_3()))),
    )
}

/// "Waiting · urgent" of a chat that is not sorted yet.
fn standing(filing: &Filing) -> El {
    row()
        .gap(4.0)
        .child(label(filing.state_label(), META, text_2()))
        .children((filing.urgent && !filing.sorted()).then(|| label(format!("· {}", messages::web_agents_chore_urgent()), META, bernstein())))
}

fn line_of(chat: &Row) -> El {
    let id = chat.id.clone();
    let mut second = row().w_full().gap(4.0);
    let filing = chat.saved.clone().unwrap_or_default();
    let note = filing.note.as_deref().filter(|note| !note.is_empty());
    if !filing.sorted() {
        second = second.child(standing(&filing));
    }
    if let Some(note) = note {
        let note = note.replace('\n', " ");
        let note = if filing.sorted() { note } else { format!("· {note}") };
        second = second.child(label(note, META, text_3()).truncate().grow(1.0).w(0.0).min_w(0.0));
    }
    col()
        .key(format!("wiki-saved-{}", chat.id))
        .role("link")
        .label(&chat.title)
        .focusable(true)
        .press_on_return()
        .w_full()
        .px(10.0)
        .py(8.0)
        .gap(2.0)
        .radius(10.0)
        .hover_fill(fill_1())
        .focus_ring(2.0, 0.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, tx| s.open_saved(&id, tx))
        .child(
            row()
                .w_full()
                .gap(12.0)
                .child(label(&chat.title, BODY, text_1()).truncate().grow(1.0).w(0.0).min_w(0.0))
                .child(label(ago(Some(&chat.occurred_at)).unwrap_or_default(), META, text_3())),
        )
        .children((!filing.sorted() || note.is_some()).then_some(second))
}

/// The section: the ones that still wait on top, the sorted ones below.
pub fn list(state: &State) -> El {
    let saved = &state.wiki.views.saved;
    let mut out = col().w_full().gap(20.0).child(label(messages::saved_title(), H1, text_1()).pl(10.0));
    let Some(rows) = &saved.rows else {
        return out.child(label(messages::desktop_wiki_memory_loading(), LEDE, text_3()));
    };
    if rows.is_empty() {
        return out.child(empty_state("wiki-saved-empty", messages::saved_empty()));
    }
    let (sorted, open): (Vec<_>, Vec<_>) = rows.iter().partition(|row| row.sorted());
    if !open.is_empty() {
        out = out.child(col().key("wiki-saved-open").w_full().children(open.into_iter().map(line_of)));
    }
    if !sorted.is_empty() {
        out = out.child(
            col()
                .key("wiki-saved-sorted")
                .w_full()
                .child(label(messages::saved_sorted(), META_STRONG, text_2()).px(10.0).pb(4.0))
                .children(sorted.into_iter().map(line_of)),
        );
    }
    out.children(saved.more.then(|| row().w_full().justify_center().child(link("wiki-saved-more", messages::web_history_load_older(), |s, tx| s.saved_more(tx)))))
}

/// At least this high: a guess that is too high would leave the window empty.
fn least_height(text: &str) -> f32 {
    let lines: usize = text.lines().filter(|l| !l.trim().is_empty()).map(|l| 1 + l.len() / 160).sum();
    (lines as f32 * 16.0).max(16.0)
}

/// From one chat back to the section.
pub fn back() -> El {
    row().child(link("wiki-saved-back", &format!("← {}", messages::saved_title()), |s, tx| s.memory_show(View::Saved, tx)))
}

/// One stored chat: its note and state, where its knowledge went, every word of it.
pub fn chat(state: &State) -> El {
    let saved = &state.wiki.views.saved;
    let out = col().w_full().px(10.0).gap(18.0);
    let chat = match &saved.chat {
        None => return out.child(label(messages::desktop_wiki_memory_loading(), LEDE, text_3())),
        Some(Err(_)) => return out.child(empty_state("wiki-saved-missing", messages::saved_missing())),
        Some(Ok(chat)) => chat,
    };
    let mut meta = row().gap(8.0).child(label(ago(Some(&chat.occurred_at)).unwrap_or_default(), META, text_3()));
    if let Some(filing) = &chat.saved {
        meta = meta.child(standing(filing));
    }
    let mut out = out.child(col().w_full().gap(6.0).child(label(&chat.title, H1, text_1()).w_full().wrap()).child(meta));
    if let Some(note) = chat.saved.as_ref().and_then(|s| s.note.as_deref()).filter(|note| !note.is_empty()) {
        out = out.child(tile(col().key("wiki-saved-note").w_full().padding(16.0).radius(18.0)).child(label(note, BODY, text_1()).wrap().w_full()));
    }
    if !chat.pages.is_empty() {
        out = out.child(col().key("wiki-saved-pages").w_full().gap(6.0).child(label(messages::saved_pages(), META_STRONG, text_2())).children(
            chat.pages.iter().map(|page| {
                let slug = page.slug.clone();
                let link = title_link(&format!("wiki-saved-page-{}", page.slug), &page.title, move |s, tx| s.wiki_open(&slug, tx));
                let line = row().gap(8.0).child(link);
                if page.draft { line.child(label(messages::publish_draft(), META, text_3())) } else { line }
            }),
        ));
    } else if chat.saved.as_ref().is_some_and(Filing::sorted) {
        out = out.child(label(messages::saved_no_pages(), META_STRONG, text_2()));
    }
    let Some((version, pieces)) = &saved.text else {
        return out.child(label(messages::desktop_wiki_memory_loading(), LEDE, text_3()));
    };
    let (shown, heights) = (pieces.clone(), pieces.clone());
    out.child(el().w_full().h(1.0).fill(line())).child(
        col()
            .key(format!("wiki-saved-text-{}", chat.id))
            .w_full()
            .gap(14.0)
            .growth(rune::GrowthSpec::default())
            .virtual_rows(
                pieces.len(),
                200.0,
                |_: &State, index| format!("piece-{index}").into(),
                move |state: &State, index| markdown::render(state, &shown[index], false),
            )
            .virtual_row_estimates(move |_: &State, index| least_height(&heights[index]))
            .virtual_row_estimates_version((&chat.id, version)),
    )
}
