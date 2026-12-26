import { and, eq, inArray, isNull, ne, notInArray, or, sql } from "drizzle-orm";
import type { AreaState } from "../area-definitions.ts";
import { visibleSuggestionsCard } from "./page-card-rows.ts";
import { visibleInboxRecord } from "./record-areas.ts";
import * as s from "./schema.ts";
import { textDraft } from "./schema-ours.ts";

export function visibleInboxAreas(areas: AreaState) {
  return and(
    visibleInboxRecord(areas, (field) => s.inboxItem[field]),
    areas.ideas
      ? undefined
      : sql`(${s.inboxItem.meta}->>'kind' is distinct from 'text_draft' or ${s.inboxItem.meta}->>'ideaNum' is null)`,
    areas.asse
      ? undefined
      : sql`(${s.inboxItem.meta}->>'kind' is distinct from 'text_draft' or ${s.inboxItem.meta}->>'assetId' is null)`,
  );
}

// A revert can reopen the inbox row without changing its task or suggestion.
export function visibleInboxItems(includeIdeas = false) {
  return and(
    sql`(${s.inboxItem.meta}->>'kind' is distinct from 'text_draft' or exists (select 1 from ${textDraft} where ${textDraft.id} = ${s.inboxItem.id} and ${textDraft.changedBy} = ${s.inboxItem.actorId}))`,
    or(
      eq(s.inboxItem.kind, "request"),
      and(
        eq(s.task.status, "done"),
        sql`${s.inboxItem.meta}->>'kind' = 'text_draft'`,
      ),
      isNull(s.task.id),
      inArray(s.inboxItem.kind, [
        "time_reminder",
        "time_runaway",
        "time_budget",
      ]),
      notInArray(s.task.status, ["trash", "done"]),
    ),
    or(ne(s.inboxItem.kind, "suggestion"), isNull(s.comment.resolvedAt)),
    visibleSuggestionsCard(),
    ...(includeIdeas
      ? [
          or(
            ne(s.inboxItem.kind, "experiment_due"),
            and(eq(s.experiment.state, "laeuft"), isNull(s.idea.archivedAt)),
          ),
          or(
            ne(s.inboxItem.kind, "idea_revisit"),
            and(eq(s.idea.stage, "geparkt"), isNull(s.idea.archivedAt)),
          ),
          or(
            ne(s.inboxItem.kind, "idea_draft"),
            and(eq(s.idea.draft, true), isNull(s.idea.archivedAt)),
          ),
          or(
            ne(s.inboxItem.kind, "idea_suggestion"),
            isNull(s.ideaComment.resolvedAt),
          ),
        ]
      : []),
  );
}
