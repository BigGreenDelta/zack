import { workspaceOwners } from "../acl/rights.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { Chore } from "./types.ts";

/**
 * One history entry per finished or failed chore. It holds only ids and
 * counts: names of chats and pages are looked up for whoever reads it
 * (history.ts), so nothing a source says is kept here.
 */
export type ChoreRecord = {
  chore: string;
  job: Chore["job"];
  reason: Chore["reason"];
  tries: number;
  /** What was filed, one `doc.import` each. */
  imports: string[];
  /** The pages a wiki check was about. */
  pages: string[];
};

/** Tries of this chore so far, with those of earlier parts and retries. */
export const triesOf = ({
  attempts,
  subject,
}: Pick<Chore, "attempts" | "subject">) =>
  Math.max(attempts, 1) + ((subject.kind !== "personal" && subject.lost) || 0);

export async function logChore(
  db: Db,
  row: Chore,
  state: "done" | "failed",
  now: Date,
  reason: Chore["reason"] = null,
) {
  const { id, job, subject, agentId } = row;
  const wiki = subject.kind === "wiki";
  const pages = wiki ? subject.pages.map((page) => page.id) : [];
  const record: ChoreRecord = {
    chore: id,
    job,
    reason,
    tries: triesOf(row),
    imports: (subject.kind === "file" && subject.imports) || [],
    pages,
  };
  const entity = wiki ? "doc" : "source";
  const entityId = wiki ? pages[0] : subject.source;
  await db.insert(s.event).values({
    at: now.toISOString(),
    actorId: agentId,
    via: "system",
    op: `chore.${state}`,
    entity,
    entityId,
    after: record,
    // The access rules read here which projects the entry is about.
    changes: (wiki ? pages : [entityId]).map((id) => ({
      entity,
      id,
      before: null,
      after: null,
      irreversible: true,
    })),
    summary:
      state === "done"
        ? "Finished a background chore."
        : "Could not finish a background chore.",
    audience: wiki ? await workspaceOwners(db) : [subject.person],
  });
}
