//! Agents & Vault. Every security action asks once, in place, and has no undo.
use super::Room;
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{Act, AgentTab, State, left};
use crate::theme::Tokens;
use rune::{Cx, El, col, el, row};
use crate::sync::Take;
use zack_proto::road::{Computer, Stop};

pub fn view(s: &State, cx: &mut Cx<State>, room: Room) -> El {
    let t = &s.t;
    let tab = |l: &str, v| (l.to_string(), s.agent_tab == v, Act::AgentTab(v));
    let tools = match s.agent_tab {
        AgentTab::Map => super::map::tools(s, room),
        _ => vec![],
    };
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(
            t,
            "Agents & Vault",
            vec![
                tab("Agents", AgentTab::Agents),
                tab("Map", AgentTab::Map),
                tab("Vault", AgentTab::Vault),
            ],
            tools,
        ))
        .child(match s.agent_tab {
            AgentTab::Agents => agents(s),
            AgentTab::Map => super::map::view(s, cx, room),
            AgentTab::Vault => vault(s),
        })
}

fn state_dot(s: &State, a: AgentState) -> El {
    let t = &s.t;
    let g = match a {
        AgentState::HandingOff => ic(&icons::RIGHT, 12.0, t.ink2),
        AgentState::Idle => el().size(8.0, 8.0).radius(4.0).border(1.5, t.idle),
        AgentState::Working => dot(8.0, t.working.glyph),
        AgentState::Waiting => dot(8.0, t.needs.glyph),
    };
    row().w(12.0).justify_center().items_center().child(g)
}

/// "Keep" takes the spot of "Revoke", so a double click never revokes.
fn revoke(s: &State, id: String, what: &str, act: Act) -> Vec<El> {
    let t = &s.t;
    if s.sure.as_ref() == Some(&id) {
        vec![
            edged(t, "Revoke now", t.needs.ink, act).key("revoke-now"),
            edged(t, "Keep", t.ink2, Act::Sure(None)).key("keep"),
        ]
    } else {
        vec![
            edged(t, "Revoke", t.ink2, Act::Sure(Some(id.clone())))
                .label(format!("Revoke {what}"))
                .key(format!("revoke-{id}")),
        ]
    }
}

/// Actions at the end of a row. The columns keep the width the table head has.
fn acts(width: f32) -> El {
    row().w(width).gap(8.0).items_center().justify_end()
}

fn agents(s: &State) -> El {
    let t = &s.t;
    let live = s.live.is_some();
    let note = match s.conn {
        0 => "Paste one prompt into Claude Code, Codex, OpenCode or Hermes. It connects itself.",
        1 if live => {
            "Copied. Your agent runs zack connect and asks you once in the browser to approve."
        }
        1 => {
            "Copied. Paste it into your agent, it appears below. The code works once, for 10 minutes."
        }
        _ => "claude-studio connected in 14 seconds.",
    };
    let copy =
        |k, l: &str| button(t, k, Some(&icons::COPY), l, "", Act::CopyPrompt).key("copy-prompt");
    // One line above the roster, not a panel: the agents below are the page.
    let connect = table_title(t, "Connect an agent")
        .key("connect")
        .min_h(44.0)
        .py(6.0)
        .child(para(note, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(if s.conn == 1 {
            copy(Kind::Secondary, "Copy again")
        } else {
            copy(Kind::Primary, "Copy connect prompt")
        });
    let heads = [
        ("Agent", 0.25),
        ("State", 0.27),
        ("Machine", 0.15),
        ("Wake", 0.16),
        ("Access", 0.17),
        ("", 126.0),
    ];
    let rows = s.agents().into_iter().map(|a| {
        let quiet = a.quiet(&s.db);
        let dot = quiet.as_ref().map_or(a.state, |_| AgentState::Idle);
        let mut state = row().child(state_dot(s, dot)).child(cut(
            quiet.as_deref().unwrap_or(a.state.name()),
            BODY,
            t.ink,
        ));
        if !a.on.is_empty() {
            state = state.child(link(t, &a.on, t.ink2, Act::Open(a.on.clone())));
        }
        let what = if live {
            format!("all key access of {}", a.id)
        } else {
            a.id.clone()
        };
        let e = table_row(t)
            .key(format!("agent-{}", a.id))
            .child(cell(
                0.25,
                row()
                    .child(badge(s, &a.id))
                    .child(cut(&a.id, MEDIUM, t.ink)),
            ))
            .child(cell(0.27, state))
            .child(cell(0.15, row().child(cut(&a.machine, BODY, t.ink2))))
            .child(cell(0.16, row().child(cut(&a.wake, BODY, t.ink2))))
            .child(cell(0.17, row().child(cut(&a.access, BODY, t.ink3))))
            .child(acts(126.0).children(revoke(
                s,
                format!("a:{}", a.id),
                &what,
                Act::RevokeAgent(a.id.clone()),
            )));
        motion::fade(s.newcomer.as_ref() == Some(&a.id), e)
    });
    let (outer, inner) = tables("agents");
    let mut inner = inner
        .children(s.shell.away.is_none().then_some(connect))
        .child(table_head(t, &heads))
        .children(rows);
    if s.db.agents.is_empty() {
        inner = inner.child(
            txt("No agent is connected yet.", BODY, t.ink3)
                .px(8.0)
                .py(12.0),
        );
    } else {
        inner = inner.child(window_note(t));
    }
    outer.child(inner.children(computers(s)))
}

/// What is true now, and what was only asked for.
fn state_of(c: &Computer) -> &'static str {
    match (c.stop, c.removed) {
        (Stop::Asked, false) => "Asked to close, has not looked since",
        (Stop::Asked, true) => "Removed, has not looked since",
        _ if c.closed => "Closed",
        _ if c.online => "On",
        _ => "Off",
    }
}
/// The computers that reach each other. One is added in a terminal of one of them, and opened there.
fn computers(s: &State) -> Option<El> {
    let t = &s.t;
    let all = s.computers.as_ref()?;
    let mut shown: Vec<&Computer> = all
        .iter()
        .filter(|c| !c.removed || c.stop == Stop::Asked)
        .collect();
    shown.sort_by_key(|c| c.removed);
    let note = match shown.is_empty() {
        true => {
            "Your computers can reach each other with ssh. Run zack computer add in a terminal on this one."
        }
        false => {
            "They reach each other through your Zack server, which cannot read it. To add one, paste this command into a terminal here."
        }
    };
    let copy = button(
        t,
        Kind::Secondary,
        Some(&icons::COPY),
        "Copy command",
        "",
        Act::CopyComputerAdd,
    );
    let title = table_title(t, "Computers")
        .min_h(44.0)
        .py(6.0)
        .child(para(note, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(copy.key("copy-computer-add"));
    let heads = [
        ("Name", 0.25),
        ("State", 0.42),
        ("System", 0.33),
        ("", ACTS_W),
    ];
    let rows = shown.iter().map(|c| {
        let id = c.id.to_string();
        let live = !c.removed && c.online && !c.closed && c.stop != Stop::Asked;
        let light = match live {
            true => dot(8.0, t.working.glyph),
            false => el().size(8.0, 8.0).radius(4.0).border(1.5, t.idle),
        };
        let system = match c.root {
            true => format!("{}, as administrator", c.system),
            false => c.system.clone(),
        };
        let mut acts = vec![];
        let sure = format!("c:{id}");
        if s.sure.as_ref() == Some(&sure) {
            let remove = Act::Take(Take::Remove, id.clone());
            acts.push(ghost(t, "Remove now", t.needs.ink, remove).key("remove-now"));
            acts.push(ghost(t, "Keep", t.ink2, Act::Sure(None)).key("keep"));
        } else if !c.removed {
            if !c.closed && c.stop != Stop::Asked {
                let close = ghost(t, "Close", t.ink2, Act::Take(Take::Close, id.clone()));
                acts.push(
                    close
                        .label(format!("Close {}", c.name))
                        .key(format!("close-{id}")),
                );
            }
            let remove = ghost(t, "Remove", t.ink2, Act::Sure(Some(sure)));
            acts.push(
                remove
                    .label(format!("Remove {}", c.name))
                    .key(format!("remove-{id}")),
            );
        }
        table_row(t)
            .key(format!("computer-{id}"))
            .child(cell(0.25, row().child(cut(&c.name, MEDIUM, t.ink))))
            .child(cell(
                0.42,
                row()
                    .child(row().w(12.0).justify_center().items_center().child(light))
                    .child(cut(state_of(c), BODY, t.ink)),
            ))
            .child(cell(0.33, row().child(cut(system, BODY, t.ink2))))
            .child(hang(ACTS_W).children(acts))
    });
    let mut table = col().mt(28.0).key("computers").child(title);
    if !shown.is_empty() {
        table = table.child(table_head(t, &heads)).children(rows);
    }
    Some(table)
}

/// Only Claude Code tells that it waits in its own window. Silence about the others would look like
/// good news.
fn window_note(t: &Tokens) -> El {
    let note = "When Claude Code waits for you in its own window, the Inbox says so. Other agents do not tell Zack, so look there yourself.";
    para(note, BODY, t.ink3).px(8.0).py(12.0)
}

/// Columns of the vault. What a key may do starts exactly under "Machine".
const KEY_W: f32 = 0.32;
const AGENT_W: f32 = 0.38;
const WHERE_W: f32 = 0.3;
const ENDS_W: f32 = 100.0;
const ACTS_W: f32 = 250.0;

/// Name side of a collection row, as wide as "Key" and "Agent" together. Padding counts toward a
/// share, so it carries the padding of both cells and anything inside is indented by a spacer.
fn named() -> El {
    row()
        .grow((KEY_W + AGENT_W) * 10.0)
        .w(0.0)
        .min_w(0.0)
        .pr(24.0)
        .gap(8.0)
        .items_center()
}
/// What is said about a key or a collection. It starts at "Machine", runs on under "Ends in" and ends
/// where the row ends.
fn about(t: &Tokens, words: &str) -> [El; 2] {
    let more = ENDS_W + ACTS_W;
    let words = row()
        .pin(Some(0.0), Some(0.0), Some(-more), Some(0.0))
        .items_center()
        .child(cut(words, BODY, t.ink3));
    [
        el().grow(WHERE_W * 10.0)
            .w(0.0)
            .min_w(0.0)
            .pr(12.0)
            .h_full()
            .child(words),
        el().w(more),
    ]
}

fn vault(s: &State) -> El {
    let t = &s.t;
    let heads = [
        ("Key", KEY_W),
        ("Agent", AGENT_W),
        ("Machine", WHERE_W),
        ("Ends in", ENDS_W),
        ("", ACTS_W),
    ];
    let rows = s.db.leases.iter().map(|l| {
        let id = format!("l:{}", l.id);
        let place = if l.all {
            format!("{}, all agents", l.machine)
        } else {
            l.machine.clone()
        };
        let ends = if l.min < 10 { t.needs.ink } else { t.ink };
        table_row(t)
            .key(format!("lease-{}", l.id))
            .child(cell(KEY_W, row().child(cut(&l.key, MONO, t.ink))))
            .child(cell(
                AGENT_W,
                row()
                    .child(badge(s, &l.who))
                    .child(cut(&l.who, BODY, t.ink)),
            ))
            .child(cell(WHERE_W, row().child(cut(place, BODY, t.ink2))))
            .child(cell(ENDS_W, row().child(txt(left(l.min), num(BODY), ends))))
            .child(acts(ACTS_W).children(revoke(
                s,
                id,
                &format!("{} for {}", l.key, l.who),
                Act::Revoke(l.id.clone()),
            )))
    });
    let mut access = col()
        .child(table_title(t, "Active access"))
        .child(table_head(t, &heads))
        .children(rows);
    if s.db.leases.is_empty() {
        access = access.child(table_row(t).child(txt(
            if s.vault_unavailable {
                "Access unavailable. Reopen the Vault to retry."
            } else {
                "No agent can read a key right now."
            },
            BODY,
            t.ink3,
        )));
    }
    let cols = s.db.vault.iter().map(|c| {
        let open = s.cols.contains(&c.name);
        let n = c.keys.len();
        let used = if c.last.is_empty() {
            "Never used".to_string()
        } else {
            format!("Last used by {}", c.last)
        };
        let name = named()
            .child(ic(
                if open { &icons::DOWN } else { &icons::CHEV },
                14.0,
                t.ink3,
            ))
            .child(cut(&c.name, MEDIUM, t.ink))
            .child(txt(
                if n == 1 {
                    "1 key".into()
                } else {
                    format!("{n} keys")
                },
                num(BODY),
                t.ink3,
            ));
        let mut head = row()
            .h(44.0)
            .px(8.0)
            .items_center()
            .hover_fill(t.hover)
            .child(name);
        if s.live.is_none() {
            head = head.children(about(t, &used));
        }
        let head = head
            .role("button")
            .label(format!("{}, {n} keys", c.name))
            .expanded(open);
        let mut e = col()
            .border_sides([0.0, 0.0, 1.0, 0.0], t.line)
            .child(focusable(
                head.on_press(on(Act::Collection(c.name.clone()))),
                t,
            ));
        if open {
            e = e.child(
                col()
                    .px(8.0)
                    .pb(10.0)
                    .children(c.keys.iter().map(|(k, right)| {
                        row()
                            .h(32.0)
                            .items_center()
                            .child(
                                named()
                                    .child(el().w(14.0))
                                    .child(ic(&icons::LOCK, 12.0, t.ink3))
                                    .child(cut(k, MONO, t.ink)),
                            )
                            .children(about(t, right))
                    })),
            );
        }
        e
    });
    let cols = col()
        .mt(28.0)
        .child(
            table_title(t, "Collections").child(gap()).child(
                button(
                    t,
                    Kind::Secondary,
                    Some(&icons::PLUS),
                    "Add key in browser",
                    "",
                    Act::AddKey,
                )
                .key("add-key"),
            ),
        )
        .child(
            col()
                .border_sides([1.0, 0.0, 0.0, 0.0], t.line)
                .children(cols),
        );
    let services = col()
        .mt(28.0)
        .child(
            table_title(t, "Tools").child(gap()).child(
                button(
                    t,
                    Kind::Secondary,
                    None,
                    "Open in browser",
                    "",
                    Act::Services,
                )
                .key("services"),
            ),
        )
        .child(el().py(8.0).child(cut(
            "Services like Railway that agents use without seeing the sign-in",
            BODY,
            t.ink3,
        )));
    let (outer, inner) = tables("vault");
    outer.child(inner.child(access).child(cols).child(services))
}
