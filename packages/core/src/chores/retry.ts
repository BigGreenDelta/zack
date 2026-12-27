import { inArray, sql } from "drizzle-orm";
import type { MemoryJobInput } from "../ai/memory.ts";
import { isAreaOn } from "../areas.ts";
import { resultRows } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { RunContext } from "../ops/define.ts";
import { openDrafts } from "../ops/draft-loss.ts";
import { factSources, hasOpenSuggestion } from "../ops/memory.ts";
import { getMemorySettings, workspaceDay } from "../ops/memory-core.ts";
import { mergeFace, standEntries } from "./inputs.ts";
import { triesOf } from "./log.ts";
import type { Chore, Subject } from "./types.ts";
import { scheduleWiki } from "./wiki.ts";

// Shared by the dashboard and the owner write under the workspace lock.
// A later overnight check also supersedes the button, even after a page edit.
export const retryable = sql`c.state='failed' and c.subject->>'kind'='wiki'
  and not exists (select 1 from ours_chore n where n.retry_of=c.id or
    (n.job=c.job and n.created_at>c.created_at and
     jsonb_path_query_array(n.subject,'$.pages[*].id') @>
     jsonb_path_query_array(c.subject,'$.pages[*].id')))`;

export async function retryWiki(ctx: RunContext, id: string) {
  const { db } = ctx;
  const [row] = resultRows<
    Pick<Chore, "attempts"> & { subject: Extract<Subject, { kind: "wiki" }> }
  >(
    await db.execute(
      sql`select c.subject, c.attempts from ours_chore c where c.id=${id} and ${retryable}`,
    ),
  );
  if (!row || !(await isAreaOn(db, "wiki"))) return false;
  const { pages, job } = row.subject;
  const ids = pages.map((p) => p.id);
  const docs = await db.select().from(s.doc).where(inArray(s.doc.id, ids));
  const doc = docs.find((d) => d.id === ids[0]);
  const duplicate = docs.find((d) => d.id === ids[1]);
  if (
    !doc ||
    docs.length !== ids.length ||
    docs.some((d) => d.archivedAt || d.draft || d.fadedAt) ||
    (await openDrafts(db, ids)).length
  )
    return false;
  for (const page of docs)
    if (await hasOpenSuggestion(ctx, page.id)) return false;

  const { standMaxChars } = await getMemorySettings(ctx);
  let input: MemoryJobInput[typeof job];
  if (job === "merge_proposal") {
    if (!duplicate) return false;
    input = {
      primary: mergeFace(doc),
      secondary: mergeFace(duplicate),
      standMaxChars,
    };
  } else {
    const { slug, title, standMd, agentNotes } = doc;
    const page = { slug, title, standMd, agentNotes, standMaxChars };
    if (job === "fact_check") {
      const sources = await factSources(ctx, doc);
      if (!standMd || !sources.length) return false;
      input = { ...page, sources };
    } else {
      const entries = await standEntries(db, doc);
      if (!entries.length) return false;
      input = { ...page, entries };
    }
  }
  return scheduleWiki(ctx, { job, doc, duplicate, input }, workspaceDay(ctx), {
    id,
    lost: triesOf(row),
  });
}
