//! The first screen: one button from nothing to an open workspace with the agents connected. The
//! same screen brings a person back whose sign-in has ended.
use super::widgets::*;
use crate::icons;
use crate::signin::Step;
use crate::state::{Act, SERVER, State};
use crate::theme::Tokens;
use rune::{Align, El, col, el, row, text_input};

const WIDTH: f32 = 360.0;

fn words(t: &Tokens, title: &str, body: &str) -> El {
    col()
        .gap(6.0)
        .items_center()
        .child(
            para(title, TITLE, t.ink)
                .align(Align::Center)
                .role("heading"),
        )
        .children((!body.is_empty()).then(|| {
            para(body, CONTEXT, t.ink2)
                .align(Align::Center)
                .max_w(WIDTH)
        }))
}
/// The one filled button of this screen, larger than those inside the workspace.
fn main_button(t: &Tokens, label: &str, act: Act) -> El {
    let e = motion::press(row())
        .key("sign-in")
        .h(40.0)
        .w(240.0)
        .items_center()
        .justify_center()
        .radius(8.0)
        .fill(t.accent.solid)
        .hover_fill(t.accent.hover)
        .child(txt(label, LEAD, t.on));
    focusable(e.role("button").label(label).on_press(on(act)), t)
}
fn quiet(t: &Tokens, label: &str, act: Act) -> El {
    button(t, Kind::Quiet, None, label, "", act)
}

pub fn view(s: &State, size: (f32, f32)) -> El {
    let t = &s.t;
    let Some(w) = &s.welcome else { return el() };
    let again =
        |title: &str, why: &str| (words(t, title, why), main_button(t, "Sign in", Act::SignIn));
    // The field shows one line of an address, and anybody can write a link. So the whole host stands
    // here, for as long as it is the one in the field.
    let linked = w.linked.as_ref().filter(|o| s.server.text.trim() == **o);
    let linked = linked.map_or_else(String::new, |o| {
        let host = o.trim_start_matches("https://");
        format!("A link filled in this address. Sign in only if {host} is your team's server.")
    });
    let choices = matches!(w.step, Step::Ready | Step::Failed(_));
    let away = choices && s.shell.away.is_some();
    let (text, action) = match &w.step {
        _ if away => (
            words(t, "Welcome to Zack", crate::platform::moving::AWAY),
            super::overlays::move_button(t, Kind::Primary),
        ),
        Step::Ready if !linked.is_empty() => again("Welcome to Zack", &linked),
        Step::Ready => match &w.problem {
            Some(why) => again("Sign in again", why),
            None if w.ask => again(
                "Welcome to Zack",
                "Enter the address of your team's server, then sign in once in your browser.",
            ),
            None => again(
                "Welcome to Zack",
                "Sign in once in your browser. It connects this app and every agent on this computer.",
            ),
        },
        Step::Asking => (
            words(t, "Opening your browser", ""),
            quiet(t, "Cancel", Act::SignInCancel),
        ),
        Step::Approve { link, code } => (
            match w.lost {
                false => words(
                    t,
                    "Approve in your browser",
                    "Zack opens by itself afterwards. If the page asks for a code, type this one.",
                ),
                true => words(
                    t,
                    "Open this page yourself",
                    "No browser opened on this computer. Type or copy the address into a browser, here or on another device. If the page asks for a code, type the one below.",
                )
                .child(
                    para(link, LEAD, t.ink)
                        .key("sign-in-address")
                        .align(Align::Center)
                        .max_w(480.0)
                        .mt(14.0)
                        .selectable(true),
                ),
            }
            .child(
                txt(code.clone(), PAGE.mono(), t.ink)
                    .key("sign-in-code")
                    .label(format!("Code {code}"))
                    .mt(14.0),
            ),
            col()
                .gap(6.0)
                .items_center()
                .children(w.lost.then(|| {
                    let copy = Act::CopyAddress(link.clone());
                    button(t, Kind::Primary, None, "Copy the address", "", copy)
                }))
                .child(button(
                    t,
                    Kind::Secondary,
                    None,
                    "Open the page again",
                    "",
                    Act::OpenUrl(link.clone()),
                ))
                // The system does not always say that nothing opened.
                .children((!w.lost).then(|| {
                    quiet(t, "Copy the address", Act::CopyAddress(link.clone()))
                }))
                .child(quiet(t, "Cancel", Act::SignInCancel)),
        ),
        Step::Agents(found, note) => {
            let done = !found.is_empty() && found.iter().all(|a| a.ok);
            let title = match done {
                true => "Agents connected",
                false => "Connecting your agents",
            };
            let list = found.iter().map(|a| {
                // The tick says it all once every one of them has it.
                let state = (!done).then(|| cut(a.text.clone(), BODY, t.ink2));
                row()
                    .max_w(WIDTH)
                    .gap(8.0)
                    .items_center()
                    .child(ic(
                        if a.ok { &icons::CHECK } else { &icons::OFF },
                        14.0,
                        t.ink2,
                    ))
                    .child(crate::marks::agent_colored(t, &[&a.name], 20.0))
                    .child(txt(a.name.clone(), MEDIUM, t.ink))
                    .children(state)
            });
            (
                words(t, title, note.as_deref().unwrap_or_default()),
                col().gap(6.0).min_h(132.0).children(list),
            )
        }
        Step::Failed(why) => (
            words(t, "Not signed in yet", format!("{why} {linked}").trim()),
            main_button(t, "Try again", Act::SignIn),
        ),
    };
    let mut links = row().h(28.0).gap(4.0).items_center();
    if choices {
        if !w.returning {
            links = links.child(quiet(t, "Look around with sample data", Act::Sample));
        }
        if s.live.is_some() {
            links = links.child(quiet(t, "Back to the workspace", Act::SignInCancel));
        }
        if !w.ask && !away {
            links = links.child(quiet(t, "Use another server", Act::Connect));
        }
    }
    let address = (choices && w.ask).then(|| {
        let input = text_input(&s.server, BODY.lh(20.0))
            .key("server")
            .label("Address of your Zack server")
            .placeholder(SERVER, t.ink3)
            .color(t.ink)
            // `autofocus` is for dialogs only.
            .on_mount(|_: &mut State, tx| tx.focus("server", false))
            .on_edit(|s: &mut State| &mut s.server)
            .on_submit(on(Act::SignIn));
        field(t, input, s.server.focused).w(WIDTH)
    });
    col()
        .key("welcome")
        .size(size.0, size.1)
        // The window has no other handle here.
        .child(el().w_full().h(52.0).window_drag())
        .child(
            col()
                .grow(1.0)
                .w_full()
                .pb(52.0)
                .gap(28.0)
                .items_center()
                .justify_center()
                .child(super::wordmark(t, 40.0, false))
                .child(text.role("status"))
                .children(address)
                .child(action)
                .child(links),
        )
}
