import type { InboxItem } from "./model";

/**
 * Blocker or record. A blocker stops a person or an agent until this person
 * acts, and is a card in the pile. A record ("Notiert") is something an agent
 * wrote down for its own work, or for another agent of the same person:
 * nobody waits for it, it is not in the pile and not in the counter.
 *
 * The server decides (packages/core/src/ops/records.ts) and sends `role` on
 * every Inbox row, so the pile, the counters, the badge and push agree with
 * prime and Slack. The browser only reads it.
 */
export function isRecord(item: Pick<InboxItem, "role">) {
  return item.role === "record";
}
