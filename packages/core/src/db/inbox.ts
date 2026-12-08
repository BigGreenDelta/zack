import { and, eq, isNull, ne, notInArray, or, sql } from "drizzle-orm";
import type { Area, AreaState } from "../area-definitions.ts";
import * as s from "./schema.ts";

export function inboxArea(
  item: typeof s.inboxItem.$inferSelect,
): Area | undefined {
  if (item.timeWeekId) return "time";
  if (item.ideaId || item.experimentId || item.ideaCommentId) return "ideas";
  if (item.portfolioSuggestionId) return "asse";
}

export const coreRequest = () =>
  and(
    isNull(s.request.handoff),
    sql`(${s.request.approval}->'payload'->>'kind') is distinct from 'run-task'`,
  );

export function visibleInboxAreas(areas: AreaState) {
  return and(
    areas.time ? undefined : isNull(s.inboxItem.timeWeekId),
    areas.ideas
      ? undefined
      : and(
          isNull(s.inboxItem.ideaId),
          isNull(s.inboxItem.experimentId),
          isNull(s.inboxItem.ideaCommentId),
        ),
    areas.asse ? undefined : isNull(s.inboxItem.portfolioSuggestionId),
    areas.runner
      ? undefined
      : sql`not exists (
      select 1 from ${s.request}
      where ${s.request.id} = ${s.inboxItem.requestId} and not (${coreRequest()})
    )`,
  );
}

// A revert can reopen the inbox row without changing its task or suggestion.
export function visibleInboxItems(includeIdeas = false) {
  return and(
    or(
      eq(s.inboxItem.kind, "request"),
      isNull(s.task.id),
      notInArray(s.task.status, ["trash", "done"]),
    ),
    or(ne(s.inboxItem.kind, "suggestion"), isNull(s.comment.resolvedAt)),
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
