//! "@Name" in a comment reaches that person: a card in their Inbox that only tells, so nothing waits
//! for it, and the same notices as for any other card. Agents hear of comments in their own way.
use crate::{
    Call, Tx,
    access::{actor_sees_issue, db},
    requests,
    sync::Frame,
};
use zack_proto::{ErrorCode, Id, Scope};

/// Somebody that a comment can name.
struct Who {
    id: Id,
    human: bool,
    /// The name and the handle, in small letters.
    names: [String; 2],
}

/// One card for each person that a new comment names and that may read the issue.
pub(crate) async fn tell(
    tx: &mut Tx<'_>,
    call: Call<'_>,
    frame: &mut Frame,
    (issue, scope): (Id, Option<Scope>),
    (comment, body): (Id, &str),
) -> Result<(), ErrorCode> {
    if !body.contains('@') {
        return Ok(());
    }
    let all: Vec<(Id, bool, String, String)> = sqlx::query_as(
        "SELECT id,kind='human',name,handle FROM actors WHERE workspace_id=$1 AND enabled AND archived_at IS NULL ORDER BY id",
    )
    .bind(call.auth.workspace)
    .fetch_all(&mut **tx)
    .await
    .map_err(db)?;
    let all: Vec<_> = all
        .into_iter()
        .map(|(id, human, name, handle)| Who {
            id,
            human,
            names: [name.trim().to_lowercase(), handle.to_lowercase()],
        })
        .collect();
    for person in named(body, &all) {
        if person != call.auth.actor
            && actor_sees_issue(tx, call.auth.workspace, person, issue).await?
        {
            let shared = scope != Some(Scope::Private);
            requests::mention(tx, call, frame, (issue, shared), (comment, body), person).await?;
        }
    }
    Ok(())
}

/// The people that a text names, each once. The longest name wins, so "@Ada Codex" is the agent and
/// not Ada. A quote repeats what somebody else said, and code means something else by the sign.
fn named(text: &str, all: &[Who]) -> Vec<Id> {
    let mut found = vec![];
    let mut fence = false;
    for line in text.lines() {
        let bare = line.trim_start();
        if bare.starts_with("```") || bare.starts_with("~~~") {
            fence = !fence;
            continue;
        }
        if fence || bare.starts_with('>') {
            continue;
        }
        let line = line.to_lowercase();
        // What stands between two backticks is code. A single one is a sign like any other.
        let parts: Vec<&str> = line.split('`').collect();
        for (n, part) in parts.iter().enumerate() {
            if n % 2 == 1 && n + 1 < parts.len() {
                continue;
            }
            for (at, _) in part.match_indices('@') {
                let word = |c: char| c.is_alphanumeric() || c == '_';
                if part[..at].ends_with(|c| word(c) || matches!(c, '.' | '-' | '+' | '/')) {
                    continue;
                }
                let rest = &part[at + 1..];
                let whole = |name: &str| {
                    rest.strip_prefix(name).is_some_and(|after| {
                        let mut after = after.chars();
                        let next = after.next();
                        // A handle goes on behind a hyphen, a sentence does not.
                        !(next.is_some_and(word)
                            || next == Some('-') && after.next().is_some_and(word))
                    })
                };
                let long = |w: &Who| {
                    let names = w.names.iter().filter(|n| !n.is_empty() && whole(n));
                    names.map(|n| n.len()).max().unwrap_or(0)
                };
                let most = all.iter().map(long).max().unwrap_or(0);
                for w in all.iter().filter(|w| most > 0 && long(w) == most) {
                    if w.human && !found.contains(&w.id) {
                        found.push(w.id);
                    }
                }
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_behind_the_sign_means_that_person() {
        let who = |n: u128, human, name: &str, handle: &str| Who {
            id: Id::from_u128(n),
            human,
            names: [name.to_lowercase(), handle.to_lowercase()],
        };
        let all = [
            who(1, true, "Ada", "ada"),
            who(2, true, "Ada Älsson", "ada-a"),
            who(3, false, "Ada Codex", "ada-codex"),
            who(4, true, "Bo", "bo-2"),
        ];
        for (text, means) in [
            ("@Ada please look", vec![1]),
            ("please look, @ada.", vec![1]),
            ("(@Ada's idea) and @Bo", vec![1, 4]),
            ("@Ada @Ada and once more @ada", vec![1]),
            ("@Ada Älsson has it", vec![2]),
            ("@ada-a has it", vec![2]),
            ("@bo-2: yours", vec![4]),
            // The agent, not the person whose name it starts with.
            ("@Ada Codex go on", vec![]),
            ("@ada-codex go on", vec![]),
            // Another word, an address, nobody.
            ("@Adam", vec![]),
            ("@ada-b", vec![]),
            ("write to mail@ada or me.@ada", vec![]),
            ("@ Ada", vec![]),
            ("@", vec![]),
            // Not said here.
            ("> @Ada please look\n\nDone.", vec![]),
            ("```\n@Ada\n```\n@Bo", vec![4]),
            ("run `@Ada` and tell @Bo", vec![4]),
            ("a single ` and @Bo", vec![4]),
        ] {
            let means: Vec<_> = means.into_iter().map(Id::from_u128).collect();
            assert_eq!(named(text, &all), means, "{text:?}");
        }
    }
}
