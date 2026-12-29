//! Agents & Vault. Every security action asks once, in place, and has no undo.
use super::widgets::*;
use crate::icons;
use crate::model::*;
use crate::state::{Act, State, left};
use crate::sync::Take;
use crate::theme::Tokens;
use rune::{El, col, el, row};
use zack_proto::road::{Computer, Stop};

pub fn view(s: &State) -> El {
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
        .child(if s.vault_tab { vault(s) } else { agents(s) })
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

/// Actions at the end of a row. The columns keep the width the table head has.
fn acts(width: f32) -> El {
    row().w(width).gap(8.0).items_center().justify_end()
}

fn agents(s: &State) -> El {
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
        .child(para(note, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(if s.conn == 1 {
            copy(Kind::Secondary, t!("agents.copy_again"))
        } else {
            copy(Kind::Primary, t!("actions.copy_connect_prompt"))
        });
    let heads = [
        (t!("agents.agent"), 0.25),
        (t!("agents.state"), 0.27),
        (t!("agents.machine"), 0.15),
        (t!("agents.wake"), 0.16),
        (t!("agents.access"), 0.17),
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
            t!("agents.all_key_access_of", id = a.id)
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
            txt(t!("agents.no_agent_is_connected_yet"), BODY, t.ink3)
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
        (Stop::Asked, false) => t!("road.asked_to_close_short"),
        (Stop::Asked, true) => t!("road.removed_short"),
        _ if c.closed => t!("road.closed"),
        _ if c.online && c.agents_allowed => t!("road.on_agents"),
        _ if c.online => t!("road.on_no_agents"),
        _ => t!("road.off"),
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
        true => t!("road.none_app").to_owned(),
        false => t!("road.note_app", command = "zack computer agents on"),
    };
    let add = button(
        t,
        Kind::Secondary,
        Some(&icons::PLUS),
        t!("road.add_a_computer"),
        "",
        Act::AddComputer,
    );
    let title = table_title(t, t!("road.computers"))
        .min_h(44.0)
        .py(6.0)
        .child(para(note, BODY, t.ink2).grow(1.0).w(0.0).min_w(0.0))
        .child(add.key("add-computer"));
    let heads = [
        (t!("road.name"), 0.25),
        (t!("road.state"), 0.42),
        (t!("road.system"), 0.33),
        ("", COMPUTER_W),
    ];
    let rows = shown.iter().map(|c| {
        let id = c.id.to_string();
        let live = !c.removed && c.online && !c.closed && c.stop != Stop::Asked;
        let light = match live {
            true => dot(8.0, t.working.glyph),
            false => el().size(8.0, 8.0).radius(4.0).border(1.5, t.idle),
        };
        let system = match c.root {
            true => t!("road.as_administrator", system = c.system),
            false => c.system.clone(),
        };
        let mut does = vec![];
        let sure = format!("c:{id}");
        if s.sure.as_ref() == Some(&sure) {
            let remove = Act::Take(Take::Remove, id.clone());
            does.push(ghost(t, t!("road.remove_now"), t.needs.ink, remove).key("remove-now"));
            does.push(ghost(t, t!("sync.keep"), t.ink2, Act::Sure(None)).key("keep"));
        } else if !c.removed {
            if live {
                let open = ghost(
                    t,
                    t!("road.open"),
                    t.ink2,
                    Act::VisitComputer(c.name.clone()),
                );
                let label = t!("road.open_on", name = c.name);
                does.push(open.label(label).key(format!("open-{id}")));
            }
            if !c.closed && c.stop != Stop::Asked {
                let close = ghost(
                    t,
                    t!("road.close"),
                    t.ink2,
                    Act::Take(Take::Close, id.clone()),
                );
                does.push(
                    close
                        .label(t!("road.close_name", name = c.name))
                        .key(format!("close-{id}")),
                );
            }
            if c.agents_allowed && c.agents_asked == 0 {
                let out = Act::Take(Take::Agents, id.clone());
                let label = t!("road.no_agents_on", name = c.name);
                let out = ghost(t, t!("road.no_agents"), t.ink2, out).label(label);
                does.push(out.key(format!("agents-{id}")));
            }
            let remove = ghost(t, t!("road.remove"), t.ink2, Act::Sure(Some(sure)));
            does.push(
                remove
                    .label(t!("road.remove_name", name = c.name))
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
            .child(acts(COMPUTER_W).children(does))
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
    let note = t!("agents.when_claude_code_waits");
    para(note, BODY, t.ink3).px(8.0).py(12.0)
}

/// Columns of the vault. What a key may do starts exactly under "Machine".
const KEY_W: f32 = 0.32;
const AGENT_W: f32 = 0.38;
const WHERE_W: f32 = 0.3;
const ENDS_W: f32 = 100.0;
const ACTS_W: f32 = 250.0;
/// Four words fit into it.
const COMPUTER_W: f32 = 300.0;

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
    let open = button(
        t,
        Kind::Secondary,
        None,
        t!("hub.app_open"),
        "",
        Act::Folders,
    );
    let folders = col()
        .mt(28.0)
        .child(
            table_title(t, t!("files.title"))
                .child(gap())
                .child(open.key("folders")),
        )
        .child(el().py(8.0).child(cut(t!("files.app_about"), BODY, t.ink3)));
    let shared = s.shell.shared.iter().enumerate().map(|(n, one)| {
        let act = Act::StopShare(one.clone());
        let stop = button(t, Kind::Secondary, None, t!("files.app_stop"), "", act)
            .key(format!("stop-{n}"));
        row()
            .min_h(36.0)
            .px(8.0)
            .gap(8.0)
            .items_center()
            .child(cut(
                t!("files.app_shared", folder = one.folder),
                BODY,
                t.ink,
            ))
            .child(gap())
            .child(stop)
    });
    let folders = folders.children(shared);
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
        .child(el().py(8.0).child(cut(t!("hub.app_about"), BODY, t.ink3)));
    let (outer, inner) = tables("vault");
    outer.child(
        inner
            .child(access)
            .child(cols)
            .child(services)
            .child(folders),
    )
}
