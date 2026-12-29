//! The customers in the window: their group in the sidebar, and which file draws which screen.
use super::widgets::*;
use super::{
    Room, crm_import, crm_merge, crm_record, crm_report, crm_rules, crm_setup, crm_table, crm_tasks,
};
use crate::icons;
use crate::state::crm::{CrmAct, Sheet};
use crate::state::{Act, Screen, State};
use rune::{El, Icon, row};

pub(super) fn view(s: &State, room: Room) -> El {
    match s.screen {
        Screen::Companies | Screen::Deals => crm_table::view(s, room),
        Screen::Tasks => crm_tasks::view(s, room),
        Screen::Reports => crm_report::view(s, room),
        Screen::Record => crm_record::view(s, room),
        Screen::CrmSetup => crm_setup::view(s, room),
        Screen::CrmImport => crm_import::view(s, room),
        Screen::CrmMerge => crm_merge::view(s, room),
        _ => crm_table::view(s, room),
    }
}
pub(super) fn sheet(s: &State, size: (f32, f32), sheet: &Sheet) -> El {
    match sheet {
        Sheet::Record(x) => crm_record::sheet(s, size, x),
        Sheet::Lists(x) => crm_table::sheet(s, size, x),
        Sheet::Rules(x) => crm_rules::sheet(s, size, x),
        Sheet::Tasks(x) => crm_tasks::sheet(s, size, x),
        Sheet::Report(x) => crm_report::sheet(s, size, x),
        Sheet::Setup(x) => crm_setup::sheet(s, size, x),
        Sheet::Import(x) => crm_import::sheet(s, size, x),
        Sheet::Merge(x) => crm_merge::sheet(s, size, x),
    }
}

/// Whether the place in the sidebar is the one on screen. The page of a record belongs to its list.
pub(super) fn here(s: &State, to: Screen) -> bool {
    let of = s.crm.on.as_ref().filter(|_| s.screen == Screen::Record);
    s.screen == to || of.is_some_and(|r| Screen::list_of(r.kind) == to)
}
/// The places below one line that folds them. The plus beside it adds one. In a folded sidebar the
/// icons stand alone.
pub(super) fn group(
    s: &State,
    mini: bool,
    go: impl Fn(&'static Icon, &str, &str, Screen) -> El,
) -> Vec<El> {
    let t = &s.t;
    let mut out = vec![];
    if !mini {
        let open = !s.crm.fold;
        let chev = if open { &icons::DOWN } else { &icons::CHEV };
        let name = t!("crm_app.customers");
        let fold = row()
            .key("crm-fold")
            .h(28.0)
            .grow(1.0)
            .min_w(0.0)
            .px(8.0)
            .gap(6.0)
            .items_center()
            .radius(6.0)
            .hover_fill(t.hover)
            .held(t.pressed)
            .child(cut(name, META, t.ink3))
            .child(ic(chev, 12.0, t.ink3))
            .role("button")
            .label(name)
            .expanded(open)
            .on_press(on(Act::Crm(CrmAct::Fold)));
        let add = icon_button(t, &icons::PLUS, t!("crm_app.new"), Act::Crm(CrmAct::Menu));
        let head = row()
            .h(28.0)
            .mb(1.0)
            .gap(2.0)
            .items_center()
            .child(focusable(fold, t))
            .child(add.key("crm-add"));
        out.push(head);
        if !open {
            return out;
        }
    }
    out.extend([
        go(
            &icons::USERS,
            t!("crm_app.contacts"),
            "G C",
            Screen::Contacts,
        ),
        go(
            &icons::COMPANY,
            t!("crm_app.companies"),
            "G O",
            Screen::Companies,
        ),
        go(&icons::DEAL, t!("crm_app.deals"), "G D", Screen::Deals),
        go(&icons::TASK, t!("crm_app.tasks"), "G J", Screen::Tasks),
        go(
            &icons::REPORT,
            t!("crm_app.reports"),
            "G R",
            Screen::Reports,
        ),
    ]);
    out.extend(crm_import::going(s).filter(|_| !mini));
    out
}
