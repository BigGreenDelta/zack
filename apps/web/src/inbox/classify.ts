import type { Actor } from "../tasks/model";
import type { InboxItem } from "./model";

/**
 * Blocker or record. A blocker stops a person or an agent until this person
 * acts, and is a card in the pile. A record ("Notiert") is something an agent
 * wrote down for its own work, or for another agent of the same owner: nobody
 * waits for it, it is not in the pile and not in the counter.
 *
 * This is the one place that decides. When the server sends the field, this
 * function reads it and nothing else changes.
 */
export type Roster = ReadonlyMap<
  string,
  Pick<Actor, "kind" | "ownerId" | "handle">
>;

export function isRecord(item: InboxItem, roster: Roster) {
  // Hearing that someone mentioned you needs nothing from you.
  if (item.kind === "mention") return true;
  if (item.kind !== "draft" || item.fromKind !== "agent") return false;
  const maker = item.from ? roster.get(item.from) : undefined;
  // Nobody named: the agent's own bookkeeping, or a harvested proposal (those
  // are one line in Notiert, reviewed together).
  if (!item.assignee) return true;
  // Somebody named, and the client cannot place them: a blocker, never a record.
  const target = roster.get(item.assignee);
  if (!target || !maker) return false;
  // A person's time is asked for: a blocker. Another agent of the same owner:
  // the agent's own work.
  return target.kind === "agent" && target.ownerId === maker.ownerId;
}
