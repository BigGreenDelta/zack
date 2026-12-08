import { type AnyColumn, type SQL, sql } from "drizzle-orm";

/**
 * Blockers and records. A draft an agent wrote for its own work, or for
 * another agent of the same owner, is a record ("Notiert"): people see what
 * is being done where, nobody waits for it, the agent may close it itself
 * with proof, and it expires when abandoned. Every other draft (a task for a
 * person, for another owner's agent, or extracted from a source) asks a
 * person for their time and is a blocker.
 */
export const recordDays = 7;

type Who = { id: string; kind: string; ownerId: string | null };

export function isRecord(
  task: { status: string; sourceId: string | null },
  creator: Who | null | undefined,
  assignee: Who | null | undefined,
) {
  return (
    task.status === "draft" &&
    !task.sourceId &&
    creator?.kind === "agent" &&
    assignee?.kind === "agent" &&
    (assignee.id === creator.id ||
      (!!creator.ownerId && assignee.ownerId === creator.ownerId))
  );
}

type ActorColumns = { id: AnyColumn; kind: AnyColumn; ownerId: AnyColumn };

/** isRecord in SQL, for a task joined with its creator and assignee. */
export function recordSql(
  task: { status: AnyColumn; sourceId: AnyColumn },
  creator: ActorColumns,
  assignee: ActorColumns,
): SQL<boolean> {
  return sql<boolean>`coalesce(${task.status} = 'draft'
    and ${task.sourceId} is null
    and ${creator.kind} = 'agent'
    and ${assignee.kind} = 'agent'
    and (${assignee.id} = ${creator.id}
      or (${creator.ownerId} is not null and ${assignee.ownerId} = ${creator.ownerId})), false)`;
}
