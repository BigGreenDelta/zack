//! The contacts of a project: the end of its header, and the list of contacts with only its own.
use super::issues::TIGHT;
use super::widgets::*;
use super::{Room, crm};
use crate::icons;
use crate::state::contacts::ContactAct;
use crate::state::{Act, State};
use rune::{Cx, El, col, row};
use zack_proto::parts::Part;

/// From here on List and Board have their words, as beside the views of All Issues.
const NAMED: f32 = 800.0;

fn act(a: ContactAct) -> Act {
    Act::Contact(a)
}

/// The end of the project's header. Its contacts are always one click away, also before the first one.
/// `width` is what the header has. Beside an open panel with little room only the tab that is on is
/// named.
pub fn header_end(s: &State, head: El, width: f32) -> El {
    let t = &s.t;
    let on = s.contacts.on;
    let menu = t!("contacts.project_menu");
    let menu = icon_button(t, &icons::MORE, menu, act(ContactAct::ProjectMenu));
    let menu = menu.key("project-menu");
    if !on && s.off(Part::Contacts) {
        return head.child(gap()).child(menu);
    }
    let tab = |name: &str, x: bool| (name.to_string(), on == x, act(ContactAct::Tab(x)));
    let mut tabs = vec![
        tab(t!("state.issues"), false),
        // A server before 1.1 has only the people.
        match s.has_crm() {
            true => tab(t!("crm_app.customers"), true),
            false => tab(t!("state.contacts"), true),
        },
    ];
    if s.open.is_some() && width < TIGHT {
        tabs.retain(|x| x.1);
    }
    let head = head.children(tab_strip(t, tabs, f32::MAX)).child(gap());
    let tools = (on && s.has_crm()).then(|| crm::tools(s, false, width >= NAMED));
    head.children(tools.flatten()).child(menu)
}

pub fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    let e = col().grow(1.0).min_h(0.0);
    match s.has_crm() {
        true => e.children(crm::list(s, cx, room)),
        false => before(s).mr(room.covered),
    }
}
/// A server before 1.1 has contacts, and none of what they are changed with now.
fn before(s: &State) -> El {
    let t = &s.t;
    let here = |c: &&std::sync::Arc<crate::model::Contact>| Some(&c.project) == s.proj.as_ref();
    let mut all: Vec<_> = s.db.contacts.iter().filter(here).collect();
    all.sort_by_cached_key(|c| c.name.to_lowercase());
    let line = |c: &std::sync::Arc<crate::model::Contact>| {
        let more = [&c.role, &c.company, &c.email, &c.phone].into_iter();
        let more: Vec<_> = more.filter(|x| !x.is_empty()).map(String::as_str).collect();
        row()
            .key(format!("contact-{}", c.id))
            .h(37.0)
            .px(16.0)
            .gap(12.0)
            .items_center()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(cut(&c.name, MEDIUM, t.ink))
            .child(cut(more.join(" · "), BODY, t.ink3).min_w(0.0).shrink())
    };
    let icon = ic(&icons::LOCK, 14.0, t.ink3);
    let older = crm::callout(t, icon, t!("company.server_is_older"), None);
    let all = col().children(all.into_iter().map(line));
    let all = col().child(older.mx(16.0).my(12.0)).child(all);
    scroll("contacts").child(all)
}
