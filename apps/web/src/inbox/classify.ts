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
  // Proposals harvested from a source: reviewed in bulk, never one by one.
  if (item.kind === "draft" && item.sourceId) return true;
  if (item.kind !== "draft" || item.fromKind !== "agent") return false;
  const maker = item.from ? roster.get(item.from) : undefined;
  const target = item.assignee ? roster.get(item.assignee) : undefined;
  // Nobody named: the agent's own bookkeeping. A person named: a blocker of
  // the kind "may I put this on your plan".
  if (!target) return true;
  return target.kind === "agent" && !!maker && target.ownerId === maker.ownerId;
}
