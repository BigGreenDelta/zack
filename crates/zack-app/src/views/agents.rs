//! Agents & Vault. Every security action asks once, in place, and has no undo.
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{Act, AgentTab, State};
use crate::theme::Tokens;
use rune::{El, col, el, row};

pub fn view(s: &State) -> El {
    let tab = |l: &str, v| (l.to_string(), s.agent_tab == v, Act::AgentTab(v));
    let tabs = vec![
        tab("Agents", AgentTab::Agents),
        tab("Vault", AgentTab::Vault),
    ];
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(&s.t, "Agents & Vault", tabs, vec![]))
        .child(match s.agent_tab {
            AgentTab::Agents => agents(s),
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
    outer.child(inner)
}

/// Only Claude Code tells that it waits in its own window. Silence about the others would look like
/// good news.
fn window_note(t: &Tokens) -> El {
    let note = "When Claude Code waits for you in its own window, the Inbox says so. Other agents do not tell Zack, so look there yourself.";
    para(note, BODY, t.ink3).px(8.0).py(12.0)
}

/// Columns of the vault: a name, and what is said about it.
const NAME_W: f32 = 0.55;
const ABOUT_W: f32 = 0.45;

/// Name side of a collection row. Anything inside is indented by a spacer.
fn named() -> El {
    row()
        .grow(NAME_W * 10.0)
        .w(0.0)
        .min_w(0.0)
        .pr(12.0)
        .gap(8.0)
        .items_center()
}
/// What is said about a key or a collection.
fn about(t: &Tokens, words: &str) -> El {
    row()
        .grow(ABOUT_W * 10.0)
        .w(0.0)
        .min_w(0.0)
        .items_center()
        .child(cut(words, BODY, t.ink3).help_when_truncated(words))
}

fn vault(s: &State) -> El {
    let t = &s.t;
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
            head = head.child(about(t, &used));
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
                            .child(about(t, right))
                    })),
            );
        }
        e
    });
    let cols = col()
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
    let (outer, inner) = tables("vault");
    outer.child(inner.child(cols))
}
