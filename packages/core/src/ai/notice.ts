import { and, eq, isNull } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { Audit } from "../events.ts";

/** Identity of the background AI module in the audit history. */
export function systemAudit(db: Db, at: Date, op: string) {
  return new Audit(db, {
    actorId: null,
    via: "system",
    at: at.toISOString(),
    op,
    proposed: false,
  });
}

/**
 * Tells the workspace owners one sentence in their Inbox. While an earlier AI
 * notice is still unread, the new sentence joins it (at most three), so the
 * Inbox holds one card about background AI, never a feed.
 */
export async function noticeOwners(db: Db, text: string, at: Date) {
  const owners = await db
    .select({ id: s.actor.id })
    .from(s.actor)
    .where(
      and(
        eq(s.actor.role, "owner"),
        eq(s.actor.kind, "human"),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    );
  const audit = systemAudit(db, at, "ai.notice");
  for (const owner of owners) {
    const [open] = await db
      .select()
      .from(s.inboxItem)
      .where(
        and(
          eq(s.inboxItem.actorId, owner.id),
          eq(s.inboxItem.kind, "notice"),
          isNull(s.inboxItem.clearedAt),
        ),
      )
      .limit(1);
    if (open) {
      const sentences = [
        ...(open.title ?? "").split(/(?<=\.)\s+/u).filter(Boolean),
        text,
      ];
      const title = [...new Set(sentences)].slice(-3).join(" ");
      if (title !== open.title)
        await audit.update("inbox_item", open, { title });
    } else
      await audit.insert("inbox_item", {
        actorId: owner.id,
        kind: "notice",
        title: text,
      });
  }
  await audit.flush(text);
}
