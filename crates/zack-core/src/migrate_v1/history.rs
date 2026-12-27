//! What the v1 event log says that the v1 rows no longer do: when a page was a draft, since when it
//! has a name, and who finished a task.

use super::{fail, slug};
use sqlx::PgConnection;
use std::collections::HashMap;
use zack_proto::{Id, Time};

/// Who could read something in v1's own terms, applied to v2's promise that publishing a page never
/// publishes what was recorded while it was a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Shown {
    Shared,
    Draft,
    /// The log does not cover this page.
    Unknown,
}

#[derive(Debug, Default)]
struct Page {
    /// From when on it was a draft or not. The first entry also covers everything before it.
    turns: Vec<(Time, bool)>,
    /// Since when it has a name, in the form v2 gives it.
    names: HashMap<String, Time>,
}

#[derive(Debug, Default)]
pub(super) struct History {
    pages: HashMap<Id, Page>,
    pub finished: HashMap<Id, Id>,
}

impl History {
    pub async fn read(connection: &mut PgConnection) -> Result<Self, String> {
        type Row = (
            Time,
            String,
            Option<String>,
            Option<String>,
            bool,
            Vec<String>,
        );
        let what = "reading the v1 history";
        let rows: Vec<Row> = sqlx::query_as(
            "SELECT e.at,c.value->>'id',c.value->'before'->>'draft',c.value->'after'->>'draft',
                jsonb_typeof(c.value->'before') IS DISTINCT FROM 'object',
                ARRAY(SELECT jsonb_array_elements_text(CASE jsonb_typeof(c.value->'after'->'aliases') WHEN 'array'
                    THEN c.value->'after'->'aliases' ELSE '[]' END)
                    UNION ALL SELECT c.value->'after'->>'slug' WHERE c.value->'after'->>'slug' IS NOT NULL)
             FROM event e CROSS JOIN LATERAL jsonb_array_elements(e.changes) c
             WHERE c.value->>'entity'='doc' AND jsonb_typeof(c.value->'after')='object' ORDER BY e.at,e.created_at,e.id",
        )
        .fetch_all(&mut *connection)
        .await
        .map_err(|e| fail(what, &e))?;
        let mut history = Self::default();
        for (at, id, before, after, born, names) in rows {
            let Ok(id) = id.parse() else { continue };
            let page = history.pages.entry(id).or_default();
            let flag = |v: Option<String>| v.map(|v| v == "true");
            let after = flag(after);
            if page.turns.is_empty() {
                // A page made before v1 had drafts was never one.
                let first = if born {
                    after.or(Some(false))
                } else {
                    flag(before)
                };
                page.turns.extend(first.map(|draft| (at, draft)));
            }
            if let Some(draft) = after
                && page.turns.last().is_none_or(|(_, last)| *last != draft)
            {
                page.turns.push((at, draft));
            }
            for name in names {
                page.names.entry(slug(&name, true, 120)).or_insert(at);
            }
        }
        let done: Vec<(String, Id)> = sqlx::query_as(
            "SELECT c.value->>'id',e.actor_id FROM event e CROSS JOIN LATERAL jsonb_array_elements(e.changes) c
             WHERE c.value->>'entity'='task' AND c.value->'after'->>'status'='done'
               AND c.value->'before'->>'status' IS DISTINCT FROM 'done' AND e.actor_id IS NOT NULL ORDER BY e.at,e.id",
        )
        .fetch_all(connection)
        .await
        .map_err(|e| fail(what, &e))?;
        history.finished = done
            .into_iter()
            .filter_map(|(task, who)| Some((task.parse().ok()?, who)))
            .collect();
        Ok(history)
    }

    /// Something recorded at one moment, such as a fact.
    pub fn at(&self, page: Id, time: Time) -> Shown {
        let turns = self.pages.get(&page).map_or(&[][..], |p| &p.turns);
        match turns
            .iter()
            .rev()
            .find(|(from, _)| *from <= time)
            .or(turns.first())
        {
            Some((_, true)) => Shown::Draft,
            Some(_) => Shown::Shared,
            None => Shown::Unknown,
        }
    }
    /// A text that was the current one from one moment until another. It was published if the page
    /// was no draft at any time in between: publishing shows the text of that moment.
    pub fn during(&self, page: Id, from: Time, until: Time) -> Shown {
        let turns = self.pages.get(&page).map_or(&[][..], |p| &p.turns);
        match self.at(page, from) {
            Shown::Draft
                if turns
                    .iter()
                    .any(|(at, draft)| !draft && *at > from && *at < until) =>
            {
                Shown::Shared
            }
            shown => shown,
        }
    }
    /// An earlier or other name of the page.
    pub fn name(&self, page: Id, name: &str) -> Shown {
        match self.pages.get(&page).and_then(|p| p.names.get(name)) {
            Some(since) => self.at(page, *since),
            None => Shown::Unknown,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_is_published_when_its_time_reaches_into_the_open() {
        let page = Id::new_v4();
        let day = |n: i64| Time::from_timestamp(n * 86_400, 0).unwrap();
        let history = History {
            pages: HashMap::from([(
                page,
                Page {
                    turns: vec![
                        (day(1), true),
                        (day(10), false),
                        (day(20), true),
                        (day(30), false),
                    ],
                    names: HashMap::from([("old".into(), day(3)), ("new".into(), day(12))]),
                },
            )]),
            finished: HashMap::new(),
        };
        for (from, until, shown) in [
            (1, 5, Shown::Draft),
            // Replaced in the very moment the page was published.
            (5, 10, Shown::Draft),
            (5, 11, Shown::Shared),
            (10, 12, Shown::Shared),
            (21, 25, Shown::Draft),
            (21, 31, Shown::Shared),
        ] {
            assert_eq!(
                history.during(page, day(from), day(until)),
                shown,
                "{from}..{until}"
            );
        }
        assert_eq!(history.at(page, day(0)), Shown::Draft);
        assert_eq!(history.at(page, day(10)), Shown::Shared);
        assert_eq!(history.name(page, "old"), Shown::Draft);
        assert_eq!(history.name(page, "new"), Shown::Shared);
        assert_eq!(history.name(page, "never seen"), Shown::Unknown);
        assert_eq!(history.at(Id::new_v4(), day(5)), Shown::Unknown);
    }
}
