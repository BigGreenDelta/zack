//! Agents & Vault. Every security action asks once, in place, and has no undo.
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::marks;
use crate::model::*;
use crate::state::{Act, State, left};
use crate::theme::Tokens;
use rune::{El, Icon, col, el, row};

pub fn view(s: &State, width: f32) -> El {
    let t = &s.t;
    let tab = |l: &str, v| (l.to_string(), s.vault_tab == v, Act::VaultTab(v));
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(
            t,
            t!("actions.agents_vault"),
            vec![
                tab(t!("state.agents"), false),
                tab(t!("agents.vault"), true),
            ],
            vec![],
        ))
        .child(if s.vault_tab {
            vault(s)
        } else {
            agents(s, width)
        })
}

fn state_dot(s: &State, a: AgentState) -> El {
    let t = &s.t;
    let g = match a {
        AgentState::HandingOff => ic(&icons::RIGHT, 12.0, t.ink2),
        AgentState::Idle | AgentState::Unknown => {
            el().size(8.0, 8.0).radius(4.0).border(1.5, t.idle)
        }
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
            edged(t, t!("agents.revoke_now"), t.needs.ink, act).key("revoke-now"),
            edged(t, t!("sync.keep"), t.ink2, Act::Sure(None)).key("keep"),
        ]
    } else {
        vec![
            edged(
                t,
                t!("agents.revoke_2"),
                t.ink2,
                Act::Sure(Some(id.clone())),
            )
            .label(t!("agents.revoke", what = what))
            .key(format!("revoke-{id}")),
        ]
    }
}

/// The logo a name brings, else the plain icon of what it names.
fn logo(t: &Tokens, name: &str, plain: &'static Icon) -> El {
    let plain = || ic(plain, 14.0, t.ink3);
    let mark = marks::known(name, 16.0, t.ink2).unwrap_or_else(plain);
    row()
        .size(16.0, 16.0)
        .items_center()
        .justify_center()
        .child(mark)
}

/// Actions at the end of a row. The columns keep the width the table head has.
fn acts(width: f32) -> El {
    row().w(width).gap(8.0).items_center().justify_end()
}

fn agents(s: &State, width: f32) -> El {
    // What an agent does is a sentence. Where room is short it gets some from the words beside it.
    let [name, state_w, machine_w, wake, access] = match width < 900.0 {
        true => [0.24, 0.35, 0.17, 0.13, 0.11],
        false => [0.25, 0.27, 0.18, 0.15, 0.15],
    };
    let t = &s.t;
    let live = s.live.is_some();
    let note = match s.conn {
        0 => t!("agents.paste_one_prompt_into_claude"),
        1 if live => {
            t!("agents.copied_your_agent_runs_zack")
        }
        1 => {
            t!("agents.copied_paste_it_into_your")
        }
        _ => t!("agents.claude_studio_connected_in_14"),
    };
    let copy =
        |k, l: &str| button(t, k, Some(&icons::COPY), l, "", Act::CopyPrompt).key("copy-prompt");
    // One line above the roster, not a panel: the agents below are the page.
    let connect = table_title(t, t!("agents.connect_an_agent"))
        .key("connect")
        .min_h(44.0)
        .py(6.0)
        .children(
            ["Claude Code", "Codex", "OpenCode", "Hermes Agent"].map(|name| {
                marks::agent_colored(t, &[name], 20.0)
                    .role("image")
                    .label(name)
            }),
        )
        .child(para(note, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(if s.conn == 1 {
            copy(Kind::Secondary, t!("agents.copy_again"))
        } else {
            copy(Kind::Primary, t!("actions.copy_connect_prompt"))
        });
    let heads = [
        (t!("agents.agent"), name),
        (t!("agents.state"), state_w),
        (t!("agents.machine"), machine_w),
        (t!("agents.wake"), wake),
        (t!("agents.access"), access),
        ("", 126.0),
    ];
    let rows = s.agents().into_iter().map(|a| {
        let line = s.agent_line(a);
        let dot = match &line {
            Some(line) => {
                let dot = life_dot(t, line.standing, 8.0);
                row().w(12.0).justify_center().items_center().child(dot)
            }
            None => state_dot(s, a.state),
        };
        let words = match &line {
            Some(line) => said(line, num(BODY), t.ink),
            None => cut(a.state.name(), num(BODY), t.ink),
        };
        let mut state = row().child(dot).child(words);
        // In a narrow window the time of a limit needs the whole place.
        if !a.on.is_empty() && a.account(&s.db).is_none() {
            state = state.child(link(t, &a.on, t.ink2, Act::Open(a.on.clone())));
        }
        let machine = match &a.t3 {
            Some(t3) => {
                let label: String = t3.label.chars().take(24).collect();
                let label = format!("T3 · {label}");
                row()
                    .child(logo(t, "T3 Code", &icons::MONITOR))
                    .child(link_cut(t, &label, t.ink2, Act::OpenUrl(t3.link())))
            }
            None => row()
                .child(logo(t, &a.machine, &icons::MONITOR))
                .child(cut(&a.machine, BODY, t.ink2)),
        };
        let what = if live {
            t!("agents.all_key_access_of", id = a.id)
        } else {
            a.id.clone()
        };
        let e = table_row(t)
            .key(format!("agent-{}", a.id))
            .child(cell(
                name,
                row()
                    .child(badge(s, &a.id))
                    .child(cut(&a.id, MEDIUM, t.ink)),
            ))
            .child(cell(state_w, state))
            .child(cell(machine_w, machine))
            .child(cell(wake, row().child(cut(&a.wake, BODY, t.ink2))))
            .child(cell(access, row().child(cut(&a.access, BODY, t.ink3))))
            .child(acts(126.0).children(revoke(
                s,
                format!("a:{}", a.id),
                &what,
                Act::RevokeAgent(a.id.clone()),
            )));
        let e = actions::menu(e, On::Agent(a.id.clone()));
        motion::fade(s.newcomer.as_ref() == Some(&a.id), e)
    });
    let (outer, inner) = tables("agents");
    let mut inner = inner
        .children(s.shell.away.is_none().then_some(connect))
        .child(table_head(t, &heads))
        .children(rows);
    if s.db.agents.is_empty() {
        inner = inner.child(
            txt(t!("agents.no_agent_is_connected_yet"), BODY, t.ink3)
                .px(8.0)
                .py(12.0),
        );
    } else {
        inner = inner.child(window_note(t));
    }
    outer.child(inner)
}

/// Only Claude Code and OpenCode tell that they wait in their own window. Silence about the others
/// would look like good news.
fn window_note(t: &Tokens) -> El {
    let note = t!("agents.when_claude_code_or_opencode_waits");
    para(note, META, t.ink3).px(8.0).py(12.0)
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
        (t!("agents.key"), KEY_W),
        (t!("agents.agent"), AGENT_W),
        (t!("agents.machine"), WHERE_W),
        (t!("agents.ends_in"), ENDS_W),
        ("", ACTS_W),
    ];
    let rows = s.db.leases.iter().map(|l| {
        let id = format!("l:{}", l.id);
        let place = if l.all {
            t!("agents.all_agents", machine = l.machine)
        } else {
            l.machine.clone()
        };
        let ends = if l.min < 10 { t.needs.ink } else { t.ink };
        table_row(t)
            .key(format!("lease-{}", l.id))
            .child(cell(
                KEY_W,
                row()
                    .child(logo(t, &l.key, &icons::LOCK))
                    .child(cut(&l.key, MONO, t.ink)),
            ))
            .child(cell(
                AGENT_W,
                row()
                    .child(badge(s, &l.who))
                    .child(cut(&l.who, BODY, t.ink)),
            ))
            .child(cell(
                WHERE_W,
                row()
                    .child(logo(t, &l.machine, &icons::MONITOR))
                    .child(cut(place, BODY, t.ink2)),
            ))
            .child(cell(ENDS_W, row().child(txt(left(l.min), num(BODY), ends))))
            .child(acts(ACTS_W).children(revoke(
                s,
                id,
                &t!("agents.for", key = l.key, who = l.who),
                Act::Revoke(l.id.clone()),
            )))
    });
    let mut access = col()
        .child(table_title(t, t!("agents.active_access")))
        .child(table_head(t, &heads))
        .children(rows);
    if s.db.leases.is_empty() {
        access = access.child(table_row(t).child(txt(
            if s.vault_unavailable {
                t!("agents.access_unavailable_reopen_the_vault")
            } else {
                t!("agents.no_agent_can_read_a")
            },
            BODY,
            t.ink3,
        )));
    }
    let cols = s.db.vault.iter().map(|c| {
        let open = s.cols.contains(&c.name);
        let n = c.keys.len();
        let used = if c.last.is_empty() {
            t!("agents.never_used").to_string()
        } else {
            t!("agents.last_used_by", last = c.last)
        };
        let name = named()
            .child(ic(
                if open { &icons::DOWN } else { &icons::CHEV },
                14.0,
                t.ink3,
            ))
            .child(cut(&c.name, MEDIUM, t.ink))
            .child(txt(tn!("agents.keys", n), num(BODY), t.ink3));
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
            .label(t!("agents.keys", name = c.name, n = n))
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
                                    .child(logo(t, k, &icons::LOCK))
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
            table_title(t, t!("agents.collections")).child(gap()).child(
                button(
                    t,
                    Kind::Secondary,
                    Some(&icons::PLUS),
                    t!("agents.add_key_in_browser"),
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
            table_title(t, t!("hub.tools")).child(gap()).child(
                button(
                    t,
                    Kind::Secondary,
                    None,
                    t!("hub.app_open"),
                    "",
                    Act::Services,
                )
                .key("services"),
            ),
        )
        .child(
            el().px(8.0)
                .pb(8.0)
                .child(cut(t!("hub.app_about"), META, t.ink3)),
        );
    // Nothing of a part that the company does not use.
    let services = (!s.off(zack_proto::parts::Part::Services)).then_some(services);
    let (outer, inner) = tables("vault");
    outer.child(inner.child(access).child(cols).children(services))
}
