use super::*;

impl State {
    pub(crate) fn load_mentions(&mut self) {
        self.load(Page::Agents(AgentsPage::Mentions));
    }
}

pub(crate) fn line(state: &State, actor: &Actor) -> Option<El> {
    let row = state.agents.mentions.iter().find(|row| {
        row.id == actor.id && row.handle == actor.handle && !row.handles.is_empty()
    })?;
    let names = row.handles.iter().map(|name| format!("@{name}")).collect::<Vec<_>>().join(", ");
    let mut parts = vec![
        messages::web_agents_old_handles(names),
        messages::web_agents_mention_count(row.mentions, row.places),
    ];
    let left = row.denied + row.others + row.typing + row.uncertain + row.too_long;
    if left > 0 { parts.push(messages::web_agents_mentions_left(left)); }
    if row.others > 0 {
        parts.push(messages::web_agents_mentions_others(row.others));
        if actor.agent() { parts.push(messages::web_agents_mentions_owner().to_string()); }
    }
    if row.denied > 0 { parts.push(messages::web_agents_mentions_denied(row.denied)); }
    if row.typing > 0 { parts.push(messages::web_agents_mentions_typing(row.typing)); }
    if row.uncertain > 0 { parts.push(messages::web_agents_mentions_uncertain(row.uncertain)); }
    if row.too_long > 0 { parts.push(messages::web_agents_mentions_long(row.too_long)); }
    let id = row.id.clone();
    let handle = row.handle.clone();
    Some(wrap_row()
        .child(label(parts.join(" "), META, text_2()).wrap())
        .child(ghost(
            &format!("replace-mentions-{id}"),
            messages::web_agents_replace_drop(),
            None,
            move |state, tx| {
                state.submit(
                    Edit::Agents(AgentsEdit::ReplaceMentions { id: id.clone(), handle: handle.clone() }),
                    Submitted::Agents(Action::Saved { notice: None, reload: vec![AgentsPage::Mentions] }),
                    tx,
                );
            },
        ).disabled(state.pending.is_some())))
}
