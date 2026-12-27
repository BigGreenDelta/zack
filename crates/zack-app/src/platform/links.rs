//! `zack://` links: from a browser, another app, a notification or a second launch.
use crate::state::{Act, Screen, State, ToastAct};
use rune::Tx;

#[derive(Clone, Debug, PartialEq)]
pub enum Link {
    /// Bring the window forward, nothing else.
    Front,
    Go(Screen),
    /// An issue or a proposal.
    Issue(String),
    /// A question in the inbox, by its id.
    Ask(String),
    Project(String),
    Page(String),
}
impl Link {
    /// `None` for anything that is not ours. A link comes from anywhere, so ids are plain or refused.
    pub fn parse(url: &str) -> Option<Self> {
        let (scheme, rest) = url.trim().split_once("://")?;
        if !scheme.eq_ignore_ascii_case(super::SCHEME) {
            return None;
        }
        let rest = rest.split(['?', '#']).next()?.trim_end_matches('/');
        let (head, id) = rest.split_once('/').unwrap_or((rest, ""));
        let plain = !id.is_empty()
            && id.len() <= 128
            && id
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        let id = || plain.then(|| id.to_string());
        Some(match (head, rest.contains('/')) {
            ("issue" | "proposal", true) => Self::Issue(id()?),
            ("ask", true) => Self::Ask(id()?),
            ("project", true) => Self::Project(id()?),
            ("page", true) => Self::Page(id()?),
            ("inbox", false) => Self::Go(Screen::Inbox),
            ("my", false) => Self::Go(Screen::My),
            ("issues", false) => Self::Go(Screen::Issues),
            ("projects", false) => Self::Go(Screen::Projects),
            ("views", false) => Self::Go(Screen::Views),
            ("wiki", false) => Self::Go(Screen::Wiki),
            ("agents", false) => Self::Go(Screen::Agents),
            _ => Self::Front,
        })
    }
}

/// `App::on_open_url`.
pub fn opened(s: &mut State, url: &str, tx: &mut Tx) {
    // Windows reports a click on a notification as a link, with ours inside.
    let link = match rune_notify::click_from_url(url) {
        Some(click) => super::notify::target(&click),
        None => Link::parse(url),
    };
    if let Some(link) = link {
        follow(s, link, None, tx);
    }
}

/// Brings the window forward, also from the Dock, and goes there once the workspace is known.
/// `token` is the permission a Linux desktop gives to take the focus.
pub fn follow(s: &mut State, link: Link, token: Option<&str>, tx: &mut Tx) {
    if let Some(w) = &s.shell.window {
        w.open();
        match token {
            Some(token) => w.activate(token),
            None => w.focus(),
        }
    }
    s.shell.link = Some(link);
    poll(s, tx);
}

/// Follows a link that waited for the workspace. True if the screen changed.
pub(super) fn poll(s: &mut State, tx: &mut Tx) -> bool {
    if s.live.is_some() && s.db.who.is_empty() {
        return false;
    }
    let Some(link) = s.shell.link.take() else {
        return false;
    };
    if s.locked.is_some() {
        return false;
    }
    let missing = |s: &mut State, what: &str| {
        s.say(
            format!("This {what} is not in your workspace"),
            ToastAct::None,
        );
        vec![]
    };
    let acts = match link {
        Link::Front => vec![],
        Link::Go(to) => vec![Act::Go(to)],
        Link::Issue(id) if s.db.issue(&id).is_some() => vec![Act::Open(id)],
        Link::Issue(_) => missing(s, "issue"),
        Link::Ask(id) if s.db.inbox.iter().any(|a| a.id == id) => {
            vec![Act::Go(Screen::Inbox), Act::Item(id)]
        }
        Link::Ask(_) => {
            s.say("This question is already answered", ToastAct::None);
            vec![Act::Go(Screen::Inbox)]
        }
        Link::Project(id) if s.db.projects.iter().any(|p| p.id == id) => {
            vec![Act::OpenProject(id)]
        }
        Link::Project(_) => missing(s, "project"),
        Link::Page(id) if s.db.page(&id).is_some() => vec![Act::OpenPage(id)],
        Link::Page(_) => missing(s, "page"),
    };
    s.pointer = false;
    tx.instant();
    // Also arms the timer of what was said above.
    s.run(Act::CloseOverlay, tx);
    for act in acts {
        s.run(act, tx);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_name_places_and_nothing_else() {
        for (url, link) in [
            ("zack://issue/Z-42", Some(Link::Issue("Z-42".into()))),
            ("ZACK://proposal/Z-7/", Some(Link::Issue("Z-7".into()))),
            ("zack://ask/01J-a_b.c", Some(Link::Ask("01J-a_b.c".into()))),
            ("zack://inbox", Some(Link::Go(Screen::Inbox))),
            ("zack://wiki/?from=mail", Some(Link::Go(Screen::Wiki))),
            // Something newer than this app still brings it forward.
            ("zack://", Some(Link::Front)),
            ("zack://meeting/1", Some(Link::Front)),
            // Ids are plain.
            ("zack://issue/", Some(Link::Front)),
            ("zack://issue/../../etc", None),
            ("zack://page/a%20b", None),
            ("https://example.com/issue/Z-42", None),
            ("issue/Z-42", None),
        ] {
            assert_eq!(Link::parse(url), link, "{url}");
        }
        assert_eq!(
            Link::parse(&format!("zack://issue/{}", "a".repeat(129))),
            None
        );
    }
    #[test]
    fn a_link_opens_what_it_names() {
        let mut s = State::mock();
        let mut tx = Tx::default();
        opened(&mut s, "zack://issue/Z-42", &mut tx);
        assert_eq!(s.open.as_deref(), Some("Z-42"));
        let ask = s.db.inbox[1].id.clone();
        opened(&mut s, &format!("zack://ask/{ask}"), &mut tx);
        assert_eq!((s.screen, s.item.as_ref()), (Screen::Inbox, Some(&ask)));
        assert!(s.open.is_none());
        opened(&mut s, "zack://issue/NOPE-1", &mut tx);
        assert!(
            s.toast
                .as_ref()
                .unwrap()
                .text
                .contains("not in your workspace")
        );
        opened(&mut s, "zack://ask/gone", &mut tx);
        assert!(s.toast.as_ref().unwrap().text.contains("already answered"));
    }
    #[test]
    fn a_link_waits_for_the_workspace() {
        let mut s = State::mock();
        let who = std::mem::take(&mut s.db.who);
        // Nothing listens there, so the workspace never arrives by itself.
        let login = crate::sync::Login {
            origin: "http://127.0.0.1:1".into(),
            token: "t".into(),
            key: None,
            profile: None,
        };
        s.live = Some(crate::sync::start(login, None, || {}).unwrap());
        let mut tx = Tx::default();
        opened(&mut s, "zack://issue/Z-42", &mut tx);
        assert!(s.open.is_none() && s.toast.is_none());
        s.db.who = who;
        assert!(poll(&mut s, &mut tx));
        assert_eq!(s.open.as_deref(), Some("Z-42"));
        assert!(!poll(&mut s, &mut tx));
    }
}
