//! How portfolio entries are connected (`asset.map` edges, `link.add`, `link.remove`), as the
//! web's asse/Connections.tsx: the list in an entry's detail and the dialog that adds one.
use super::asse::*;
use super::*;
use crate::api::asse::{AsseEdit, MapNode, PortfolioLink};
use std::collections::BTreeMap;

impl State {
    pub(super) fn submit_connect(&mut self, tx: &mut Tx) {
        let Some(form) = &mut self.asse.connect else {
            return;
        };
        let label_text = form.label.text.trim().to_string();
        if form.from.is_empty() || form.to.is_empty() {
            form.error = Some("Wähl Ausgang und Ziel für die Verbindung.".into());
            return;
        }
        if form.from == form.to {
            form.error = Some("Wähl zwei verschiedene Einträge.".into());
            return;
        }
        if label_text.is_empty() {
            form.error = Some("Beschreib kurz, wie beide zusammenhängen.".into());
            return;
        }
        form.error = None;
        let rev = form.rev();
        let from = form.from.clone();
        let to = form.to.clone();
        let note = form.note.text.trim().to_string();
        self.submit_asse(
            AsseEdit::AddLink {
                from,
                to,
                label: label_text,
                note,
            },
            Action::LinkAdded(rev),
            tx,
        );
    }
}

pub fn connection_list(
    state: &State,
    edges: &[PortfolioLink],
    only: Option<&str>,
) -> El {
    let nodes: BTreeMap<&str, &MapNode> = state
        .asse
        .map
        .as_ref()
        .and_then(|r| r.as_ref().ok())
        .map(|m| m.nodes.iter().map(|n| (n.id.as_str(), n)).collect())
        .unwrap_or_default();

    let mut list = col().key("asse-connection-list").w_full().gap(6.0);
    for edge in edges {
        let edge_id = edge.id.clone();
        let mut body = col().grow(1.0).min_w(0.0).gap(3.0);
        if let Some(only_ref) = only {
            let outgoing = edge.from == only_ref;
            let other = if outgoing { &edge.to } else { &edge.from };
            body = body.child(
                row()
                    .w_full()
                    .gap(8.0)
                    .center_y()
                    .flex_wrap()
                    .child(label(
                        format!("{} {}", if outgoing { "→" } else { "←" }, edge.label),
                        META,
                        text_2(),
                    ))
                    .child(node_link(nodes.get(other.as_str()).copied(), &edge.id, "other")),
            );
        } else {
            body = body
                .child(node_link(nodes.get(edge.from.as_str()).copied(), &edge.id, "from"))
                .child(label(format!("↓ {}", edge.label), META, text_2()))
                .child(node_link(nodes.get(edge.to.as_str()).copied(), &edge.id, "to"));
        }
        if !edge.note.is_empty() {
            body = body.child(label(&edge.note, META, text_3()).w_full().wrap());
        }

        list = list.child(
            tile(
                row()
                    .key(format!("asse-conn-{}", edge.id))
                    .w_full()
                    .px(12.0)
                    .py(10.0)
                    .gap(10.0)
                    .center_y()
                    .radius(14.0),
            )
            .child(icon(&icons::LINK, 15.0, text_2()))
            .child(body)
            .child(
                round(
                    &format!("asse-conn-remove-{}", edge.id),
                    "Verbindung entfernen",
                    &icons::TRASH,
                    move |s, tx| {
                        s.submit_asse(
                            AsseEdit::RemoveLink(edge_id.clone()),
                            Action::LinkRemoved,
                            tx,
                        );
                    },
                )
                .disabled(state.pending.is_some()),
            ),
        );
    }
    list
}

fn node_link(node: Option<&MapNode>, edge_id: &str, role_suffix: &str) -> El {
    let Some(node) = node else {
        return label("Archivierter Eintrag", META, text_3());
    };
    if node.kind == "idea" {
        return label(&node.title, STRONG, text_1()).wrap();
    }
    let id = node.id.clone();
    let kind = node.kind.clone();
    row()
        .key(format!("asse-node-link-{edge_id}-{role_suffix}"))
        .role("button")
        .label(&node.title)
        .focusable(true)
        .press_on_return()
        .px(4.0)
        .py(2.0)
        .radius(6.0)
        .hover_fill(fill_2())
        .focus_ring(2.0, 1.0, strom().alpha(0.7))
        .on_press_tx(move |s: &mut State, tx| {
            if kind == "project" {
                if let Some(slug) = id.strip_prefix("project:") {
                    s.close_asset_detail(tx);
                    s.show_project(slug, tx);
                }
            } else if let Some(aid) = id.strip_prefix("asset:") {
                s.open_asset_detail(aid.into(), tx);
            }
        })
        .child(label(&node.title, STRONG, strom()).wrap())
}

pub fn connect_dialog(state: &State, look: Look) -> El {
    let Some(form) = &state.asse.connect else {
        return el();
    };
    let map = state.asse.map.as_ref();
    let from_label = node_title(map, (!form.from.is_empty()).then_some(form.from.as_str()))
        .unwrap_or_else(|| "Ausgang wählen".into());
    let to_label = node_title(map, (!form.to.is_empty()).then_some(form.to.as_str()))
        .unwrap_or_else(|| "Ziel wählen".into());

    let mut body = col().w_full().gap(12.0);
    if !form.fixed_from {
        body = body.child(
            col()
                .w_full()
                .gap(4.0)
                .child(label("Von", META_STRONG, text_2()))
                .child(select_field(
                    "asse-connect-from",
                    "Von",
                    &from_label,
                    AssePick::ConnectFrom,
                )),
        );
    }
    body = body
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(label("Mit", META_STRONG, text_2()))
                .child(select_field(
                    "asse-connect-to",
                    "Mit",
                    &to_label,
                    AssePick::ConnectTo,
                )),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(label("Verbindung", META_STRONG, text_2()))
                .child(
                    input(
                        &form.label,
                        "asse-connect-label",
                        "Verbindung",
                        "z. B. öffnet die Tür zu",
                    )
                    .max_len(crate::text_limits::LINK_LABEL)
                    .on_edit(|s: &mut State| &mut s.asse.connect.as_mut().unwrap().label)
                    .on_submit(State::submit_connect),
                ),
        )
        .child(
            col()
                .w_full()
                .gap(4.0)
                .child(label("Notiz", META_STRONG, text_2()))
                .child(
                    super::asse_detail::long_text(
                        &form.note,
                        "asse-connect-note",
                        "Optional",
                        70.0,
                        crate::text_limits::LINK_NOTE,
                    )
                    .on_edit(|s: &mut State| &mut s.asse.connect.as_mut().unwrap().note),
                ),
        );

    if let Some(err) = &form.error {
        body = body.child(label(err, META, glut()).wrap().role("status"));
    }

    let can_submit = !form.from.is_empty()
        && !form.to.is_empty()
        && !form.label.text.trim().is_empty()
        && state.pending.is_none();

    let dialog = super::sheets::rise(
        theme::sheet(
            col()
                .key("asse-connect-dialog")
                .role("dialog")
                .label("Verbinden mit …")
                .w(460.0)
                .padding(20.0)
                .gap(14.0)
                .radius(22.0)
                .modal_tx(true, |s: &mut State, tx| {
                    s.asse.connect = None;
                    tx.blur();
                }),
            look.blur,
        )
        .child(
            row()
                .w_full()
                .center_y()
                .child(label("Verbinden mit …", PANEL, text_1()).grow(1.0))
                .child(round("asse-connect-close", "Schließen", &icons::CLOSE, |s, tx| {
                    s.asse.connect = None;
                    tx.blur();
                })),
        )
        .child(body)
        .child(
            row()
                .w_full()
                .justify_end()
                .gap(8.0)
                .child(ghost("asse-connect-cancel", "Abbrechen", None, |s, tx| {
                    s.asse.connect = None;
                    tx.blur();
                }))
                .child(
                    primary(state, "asse-connect-submit", "Verbinden", 116.0, State::submit_connect)
                        .disabled(!can_submit),
                ),
        ),
        look,
        16.0,
    );

    super::sheets::scrim("asse-connect-overlay").child(layer().center().child(dialog))
}
