import { and, eq } from "drizzle-orm";
import { z } from "zod";
import { type Db, writeTransaction } from "./db/index.ts";
import { lineWork as work } from "./db/schema-ours.ts";
import {
  type LineContext,
  LineError,
  type Listener,
  lineOpen,
} from "./line.ts";
import {
  conversationOf,
  currentWork,
  sameConversation,
  workEnabled,
  workListener,
} from "./line-work.ts";

const input = z.strictObject({
  run: z.guid().toLowerCase(),
  to: z.guid().toLowerCase(),
  result: z.enum(["joined", "late"]).optional(),
});
export type AddResult = "joined" | "late";
const unknown = () => new LineError("unknown", "Work not found.");

/**
 * The listener asks right before it hands a further message to a running
 * turn, and says afterwards what became of it. The links of both people are
 * read again each time.
 */
export async function joinWork(
  ctx: LineContext,
  { agent }: Listener,
  verify: (db: Db) => Promise<void>,
  body: unknown,
) {
  const parsed = input.safeParse(body);
  if (!parsed.success) throw new LineError("input", "Invalid work request.");
  const { run, to, result } = parsed.data;
  const join = await writeTransaction(ctx.db, async (db) => {
    await verify(db);
    if (!workEnabled() || !(await workListener(db, agent.id))?.adds)
      throw unknown();
    const row = await currentWork(db, run, agent.id);
    if (!row || row.done || row.answer) throw unknown();
    if (row.addTo !== to) return false;
    if (result === "late") {
      // From here on it is a request like any other.
      await db
        .update(work)
        .set({ addTo: null })
        .where(and(eq(work.id, run), eq(work.addTo, to)));
      return true;
    }
    const turn = await currentWork(db, to, agent.id);
    return (
      !!turn &&
      !turn.done &&
      !turn.answer &&
      sameConversation(conversationOf(turn), conversationOf(row))
    );
  });
  if (join && result) lineOpen.bot?.added?.(run, to, result);
  return { join };
}

/** What the bot shows on the further message. No words, no names. */
export async function addedEvent(
  db: Db,
  run: string,
  to: string,
  result: AddResult,
) {
  const row = await currentWork(db, run);
  if (!row) return;
  const { link, group, thread, chat, ref } = row;
  return {
    run,
    to,
    result,
    link,
    group,
    thread,
    ref,
    chat: { kind: "private", id: chat },
  };
}
