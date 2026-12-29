//! Agents & Vault. Every security action asks once, in place, and has no undo.
use super::widgets::*;
use crate::actions::{self, On};
use crate::icons;
use crate::marks;
use crate::model::*;
use crate::state::{Act, AgentTab, Screen, State, left};
use crate::theme::Tokens;
use rune::{El, col, el, row};

pub fn view(s: &State, width: f32) -> El {
    let tab = |l: &str, v| (l.to_string(), s.agent_tab == v, Act::AgentTab(v));
    let tabs = vec![
        tab(t!("state.agents"), AgentTab::Agents),
        tab(t!("agents.vault"), AgentTab::Vault),
    ];
    col()
        .grow(1.0)
        .min_h(0.0)
        .child(header(&s.t, t!("actions.agents_vault"), tabs, vec![]))
        .child(match s.agent_tab {
            AgentTab::Agents => agents(s, width),
            AgentTab::Vault => vault(s),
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

/// "Keep" takes the spot of "Disconnect", so a double click never disconnects. Whoever may not end an
/// agent has no button there.
fn disconnect(s: &State, a: &Agent) -> Vec<El> {
    let t = &s.t;
    let id = a.ends();
    if !s.may_disconnect(a) {
        return vec![];
    }
    if a.connection()
        .is_some_and(|c| s.leaving.iter().any(|l| l == c))
    {
        return vec![txt(t!("access.ending"), META_M, t.ink3).key(format!("leaving-{id}"))];
    }
    if s.sure.as_ref() == Some(&id) {
        let act = Act::Disconnect(a.id.clone(), a.connection().map(str::to_owned));
        vec![
            edged(t, t!("agents.disconnect_now"), t.needs.ink, act).key("disconnect-now"),
            edged(t, t!("sync.keep"), t.ink2, Act::Sure(None)).key("keep"),
        ]
    } else {
        vec![
            edged(
                t,
                t!("agents.disconnect"),
                t.ink2,
                Act::Sure(Some(id.clone())),
            )
            .label(t!("agents.disconnect_it", id = a.id, machine = a.machine))
            .help(t!("agents.disconnect_does"))
            .key(format!("disconnect-{id}")),
        ]
    }
}

/// Actions at the end of a row. The columns keep the width the table head has.
fn acts(width: f32) -> El {
    row().w(width).gap(8.0).items_center().justify_end()
}

/// Room for the question at the end of a row, in every language.
const ACTS: f32 = 168.0;

fn agents(s: &State, width: f32) -> El {
    // What an agent does is a sentence. Where room is short it gets some from the words beside it.
    let [name, state_w, machine_w, wake] = match width < 900.0 {
        true => [0.26, 0.38, 0.21, 0.15],
        false => [0.29, 0.33, 0.21, 0.17],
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
        ("", ACTS),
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
        // Whose it is stands there when it is not yours.
        let owner = s.db.person(&a.id).map_or("", |w| &*w.boss);
        let whose = (!s.db.is_mine(&a.id)).then(|| {
            let words = match owner {
                "" => t!("agents.of_nobody").into(),
                _ => t!("agents.of", who = s.db.name(owner)),
            };
            cut(&words, META, t.ink3).key(format!("of-{}", a.id))
        });
        let e = table_row(t)
            .key(format!("agent-{}", a.id))
            .child(cell(
                name,
                row().child(badge(s, &a.id)).child(
                    col()
                        .grow(1.0)
                        .w(0.0)
                        .min_w(0.0)
                        .child(cut(&a.id, MEDIUM, t.ink))
                        .children(whose),
                ),
            ))
            .child(cell(state_w, state))
            .child(cell(machine_w, machine))
            .child(cell(wake, row().child(cut(&a.wake, BODY, t.ink2))))
            .child(acts(ACTS).children(disconnect(s, a)));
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
            head = head.child(about(t, &used));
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
                        // Who can use it right now is worth more than what it is for.
                        let used = s.uses_key(&c.name, k).map(|l| {
                            let words = format!("{} · {}", l.who, left(l.left(s.db.now())));
                            let e = link_cut(t, &words, t.ink, Act::Go(Screen::Access));
                            row()
                                .grow(ABOUT_W * 10.0)
                                .w(0.0)
                                .min_w(0.0)
                                .child(e.key(format!("in-use-{k}")))
                        });
                        row()
                            .h(32.0)
                            .items_center()
                            .child(
                                named()
                                    .child(el().w(14.0))
                                    .child(logo(t, k, &icons::LOCK))
                                    .child(cut(k, MONO, t.ink)),
                            )
                            .child(used.unwrap_or_else(|| about(t, right)))
                    })),
            );
        }
        e
    });
    let cols = col()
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
    let (outer, inner) = tables("vault");
    outer.child(inner.child(cols))
}
