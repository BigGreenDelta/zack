//! Saved views: the page with all of them, and the dialog for the name, the picture and the readers.
use super::overlays::{clear, dialog, foot, leave, typed_in};
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::state::lists::Do;
use crate::state::{Act, State};
use rune::{El, col, row, text_input};

pub fn page(s: &State) -> El {
    let t = &s.t;
    let there = |v: &&crate::model::SavedView| v.filter.list.is_none() || s.has_crm();
    let rows = s.db.views.iter().filter(there).map(|v| {
        let fits = |i: &&std::sync::Arc<_>| s.db.matches(i, &v.filter);
        let n = match v.filter.list {
            Some(_) => s.customers_in(&v.filter),
            None => s.db.issues.iter().filter(fits).count(),
        };
        let name = row()
            .gap(9.0)
            .child(ic(State::view_icon(&v.icon), 14.0, t.ink3))
            .child(cut(&v.name, MEDIUM, t.ink));
        let who = if v.private {
            row()
                .gap(6.0)
                .child(ic(&icons::LOCK, 12.0, t.ink3))
                .child(cut(t!("linear-lists.only_you"), BODY, t.ink2))
        } else {
            row().child(cut(t!("linear-lists.everyone"), BODY, t.ink2))
        };
        let count = txt(n.to_string(), num(BODY), t.ink);
        let e = table_row(t)
            .key(format!("saved-{}", v.id))
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(cell(240.0, name))
            .child(cell(0.0, row().child(cut(s.view_caption(v), BODY, t.ink2))))
            .child(cell(110.0, who))
            .child(cell(60.0, row().justify_end().child(count)).pr(0.0));
        let e = e
            .role("button")
            .label(&*v.name)
            .on_press(on(Act::View(v.id.clone())));
        actions::menu(focusable(e, t), On::View(v.id.clone()))
    });
    let (outer, inner) = tables("views");
    let head = table_head(
        t,
        &[
            (t!("menu.view"), 240.0),
            (t!("linear-lists.shows"), 0.0),
            (t!("linear-lists.who_sees_it"), 110.0),
            (t!("state.issues"), 60.0),
        ],
    );
    let hint = t!("linear-lists.views_hint");
    let hint = txt(hint, META, t.ink3).px(8.0).mt(14.0);
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(t, t!("actions.views"), vec![], vec![]))
        .child(outer.child(inner.child(head).children(rows).child(hint)))
}

pub fn form(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let form = &s.lists.form;
    let name = typed_in(t, text_input(&form.name, SECTION))
        .key("view-name")
        .label(t!("contacts.name_2"))
        .placeholder(clear(t!("linear-lists.name_of_the_view")), t.ink3)
        .color(t.ink)
        .autofocus()
        .on_edit(|s: &mut State| &mut s.lists.form.name)
        .on_submit(on(Do::Named.into()));
    let now = State::view_icon(&form.icon).name;
    let pictures = icons::VIEW.iter().map(|i| {
        let active = i.name == now;
        let e = row()
            .size(26.0, 28.0)
            .items_center()
            .justify_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed);
        let e = if active { e.fill(t.selected) } else { e };
        let ink = if active { t.ink } else { t.ink3 };
        let e = e
            .key(format!("picture-{}", i.name))
            .child(ic(i, 16.0, ink))
            .role("radio")
            .checked(active)
            .label(i.name)
            .on_press(on(Do::Icon(i.name).into()));
        focusable(e, t)
    });
    let who = [
        (t!("linear-lists.everyone"), false),
        (t!("linear-lists.only_you"), true),
    ];
    let who = who.map(|(text, private)| {
        let on = form.private == private;
        (None, text.to_string(), on, Do::Private(private).into())
    });
    // Whose view it is decides who sees it.
    let of = form.of.as_ref();
    let theirs = of.and_then(|id| s.db.views.iter().find(|v| v.id == *id));
    let mine = theirs.is_none_or(|v| s.db.is_mine(&v.owner));
    let body = col()
        .px(20.0)
        .pt(18.0)
        .pb(16.0)
        .gap(14.0)
        .child(name.mr(28.0))
        .child(
            row()
                .key("pictures")
                .role("radiogroup")
                .label(t!("linear-lists.picture"))
                .flex_wrap()
                .gap(0.0)
                .ml(-6.0)
                .children(pictures),
        )
        .children(
            mine.then(|| row().child(segment(t, t!("linear-lists.who_sees_it"), who.into()))),
        );
    let text = if of.is_some() {
        t!("phone.save")
    } else {
        t!("linear-lists.save_view")
    };
    let save = button(t, Kind::Primary, None, text, "ret", Do::Named.into());
    let bar = foot(s).child(save.key("save-view-form"));
    let title = if of.is_some() {
        t!("linear-lists.edit_view_title")
    } else {
        t!("linear-lists.save_view")
    };
    let all = col().child(body).child(bar).child(leave(t));
    dialog(s, size, title, 460.0, all)
}
