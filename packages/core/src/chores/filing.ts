import {
  and,
  asc,
  desc,
  eq,
  inArray,
  isNotNull,
  isNull,
  or,
  sql,
} from "drizzle-orm";
import { z } from "zod";
import { homeOf } from "../acl/extraction.ts";
import { asServer } from "../acl/identity.ts";
import { readFor } from "../acl/recipients.ts";
import { hasEvidence, normalizeEvidence, pieces } from "../ai/batches.ts";
import { jobRequest } from "../ai/run.ts";
import { type Db, deferredTransaction, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { chore } from "../db/schema-ours.ts";
import { OpError } from "../errors.ts";
import type { EventBus } from "../events.ts";
import type { Actor, OpContext, RunContext } from "../ops/define.ts";
import {
  agentManualSlug,
  agentPagesLeft,
  getMemorySettings,
  guardMemoryText,
  resolveDocBySlugOrAlias,
  slugifyTitle,
} from "../ops/memory-core.ts";
import { cited } from "../ops/person-agent.ts";
import { textLimit } from "../text-limits.ts";
import { active, chosen, selectAgent } from "./access.ts";
import { triesOf } from "./log.ts";
import { otherParts } from "./parts.ts";
import { closed, finish, release } from "./personal.ts";
import {
  hide,
  maskSource,
  type Secret,
  secret,
  secretProblem,
} from "./secrets.ts";
import type { Chore, RequestData } from "./types.ts";

// Filing a stored source into the wiki. The agent only ever answers one
// question about one part of the text: which facts are worth keeping, and on
// which of the pages it was shown. It gets no tools. The server looks the pages
// up, checks every fact against the text and files them all at the end through
// `doc.import`, so a repeated part or a crash never files a fact twice.

const answer = z.strictObject({
  facts: z
    .array(
      z.strictObject({
        page: z.string().trim().min(1).max(120).nullable(),
        newPage: z.string().trim().min(1).max(120).nullable(),
        kind: z.enum(["note", "decision", "learning", "correction"]),
        settled: z.boolean(),
        text: z.string().trim().min(1).max(textLimit("fact", "agent")),
        quote: z.string().trim().min(1).max(500),
      }),
    )
    // Even the longest source stays below what one import takes.
    .max(25),
  overturned: z.array(z.string().trim().min(1).max(20)).max(200),
  secrets: z.array(secret).max(50),
});
export const filingOutput = answer;
type Answer = z.output<typeof answer>;
type Page = {
  slug: string;
  title: string;
  summary?: string;
  /** What other parts of the same chat put on it. */
  sameChat?: string[];
};
type Data = { text: string; pages: Page[] };
/** Kept on the chore until everything is filed. `page` null: a new page. */
type Fact = Pick<Answer["facts"][number], "kind" | "text" | "quote"> & {
  id: string;
  page: string | null;
  title: string;
};

const instructions = `You file what one saved conversation or document says into a team wiki, one part at a time. From text, keep only what is still worth knowing in some months: facts, settled decisions, things learned, corrections of earlier facts. Leave out small talk, work steps, tool output and anything only the moment needed. An empty list is a good answer for a part without such facts.

One fact per item, understandable without the conversation, in the language of the page or else of the text, at most ${textLimit("fact", "agent")} characters, without passwords, tokens, keys, bank or card numbers. quote is the sentence that proves it, copied character for character from text, at most 500 characters.

kind is decision only when the people clearly settled it, and then settled is true. A proposal, a question, a guess, an option being weighed or someone thinking aloud is never a decision: leave it out, or if it matters keep it as a note that says it is open, with settled false.

page is the slug of the page in pages the fact belongs to. If none fits, page is null and newPage is a short title for a new page. Prefer an existing page, and use the same newPage title again for the same subject. Exactly one of page and newPage is set.

A page with sameChat was made or extended by another saved part of this same conversation, and sameChat lists the facts it got from there. A new fact about the same subject belongs on that page, also when you would word its title differently. Use newPage only for a subject that is really another one, and do not repeat what sameChat already says.

kept lists facts taken from earlier parts. Do not repeat them. If this part shows that one of them no longer holds, put its id in overturned and add the fact that replaces it.

secrets lists every password, access token, private key or other credential still readable in text, so that it can be removed there: passage is the value alone, copied character for character, without the words around it. Never put such a value anywhere else. Placeholders such as *** or [password removed] and mere mentions of a password are no secrets.

Return at most 25 facts, the most lasting ones, and every field of the schema.`;

const words = (text: string) =>
  text.toLowerCase().match(/[\p{L}\p{N}]{3,}/gu) ?? [];

/** The pages this agent may read, those the text names first and with their summary. */
async function pagesFor(
  db: Db,
  agent: string,
  home: string | undefined,
  text: string,
  parts: string[],
): Promise<Page[]> {
  const chat = await chatFacts(db, parts);
  const docs = await db
    .select({
      id: s.doc.id,
      slug: s.doc.slug,
      title: s.doc.title,
      aliases: s.doc.aliases,
      summary: sql<string | null>`left(${s.doc.standMd}, 600)`,
    })
    .from(s.doc)
    .where(
      and(
        isNull(s.doc.archivedAt),
        sql`${s.doc.slug} <> ${agentManualSlug}`,
        or(
          eq(s.doc.draft, false),
          eq(s.doc.createdBy, agent),
          // A draft another agent made from the same chat.
          inArray(s.doc.id, [...chat.keys()]),
        ),
        home ? eq(s.doc.projectId, home) : undefined,
      ),
    )
    .orderBy(desc(s.doc.updatedAt), asc(s.doc.slug));
  const said = new Set(words(text));
  const share = (name: string) => {
    const parts = words(name);
    return parts.filter((word) => said.has(word)).length / (parts.length || 1);
  };
  let room = 20_000;
  return docs
    .map((doc) => ({
      ...doc,
      facts: chat.get(doc.id),
      score: Math.max(...[doc.title, doc.slug, ...doc.aliases].map(share)),
    }))
    .sort((a, b) => +!!b.facts - +!!a.facts || b.score - a.score)
    .slice(0, 300)
    .map(({ slug, title, summary, score, facts }, i) => {
      if (!facts)
        return i < 15 && score && summary
          ? { slug, title, summary }
          : { slug, title };
      const sameChat: string[] = [];
      let left = Math.min(room, 2_000);
      const fits = ({ length }: string) => {
        if (length > left) return false;
        left -= length;
        room -= length;
        return true;
      };
      const about = summary && fits(summary) ? { summary } : {};
      for (const fact of facts) if (fits(fact)) sameChat.push(fact);
      return { slug, title, ...about, sameChat };
    });
}

/** The facts these sources gave, by page, newest first. */
async function chatFacts(db: Db, sources: string[]) {
  const rows = await db
    .select({ page: s.docEntry.docId, text: s.docEntry.text })
    .from(s.docEntry)
    .where(
      and(
        inArray(
          s.docEntry.source,
          sources.map((id) => `source:${id}`),
        ),
        inArray(s.docEntry.reviewState, ["accepted", "pending"]),
        isNull(s.docEntry.supersededById),
      ),
    )
    .orderBy(desc(s.docEntry.createdAt), asc(s.docEntry.id));
  const facts = new Map<string, string[]>();
  for (const { page, text } of rows)
    facts.set(page, [...(facts.get(page) ?? []), text]);
  return facts;
}

const factsOf = (row: Chore) => (row.answer ?? []) as Fact[];

/** What the agent gets for the part it is about to read. */
export async function filingRequest(
  db: Db,
  agent: string,
  row: Chore,
): Promise<RequestData | null> {
  if (row.subject.kind !== "file") return null;
  const { part, at } = row.subject;
  const [source] = await db
    .select()
    .from(s.source)
    .where(eq(s.source.id, row.subject.source));
  const rest = source?.text.slice(at);
  if (!source || !rest) return null;
  const parts = pieces(rest);
  const text = rest.slice(...parts[0]);
  const home = await homeOf(db, agent, source.projectId);
  const chat = await otherParts(db, row);
  const pages = await readFor(db, agent, (tx) =>
    pagesFor(tx, agent, home, text, chat),
  );
  const kept: Omit<Fact, "quote">[] = [];
  let room = 40_000;
  for (const { quote: _quote, ...fact } of factsOf(row).toReversed()) {
    room -= fact.text.length + fact.title.length + 80;
    if (room < 0) break;
    kept.unshift(fact);
  }
  return jobRequest(
    instructions,
    {
      title: source.title,
      date: source.occurredAt,
      part: `${part + 1}/${part + parts.length}`,
      pages,
      kept,
      text,
    },
    answer,
  );
}

/**
 * Checks each fact against the text and the pages shown. `note` names the
 * first problem for the one correction; `value` leaves out what breaks a rule.
 */
export function screenFacts(
  actor: Actor,
  request: RequestData,
  value: Answer,
): { value: Answer; note?: string } {
  const { text, pages }: Data = JSON.parse(request.data);
  const said = normalizeEvidence(text);
  let note: string | undefined;
  const secrets = value.secrets.filter((one, i) => {
    const wrong = secretProblem(text, one);
    if (wrong) note ??= `secrets.${i}${wrong}`;
    return !wrong;
  });
  const masked = ({ text, quote, newPage }: Answer["facts"][number]) => ({
    text: hide(text, secrets),
    quote: hide(quote, secrets),
    newPage: newPage && hide(newPage, secrets),
  });
  const problem = (fact: Answer["facts"][number]) => {
    if (!fact.page === !fact.newPage)
      return " must set exactly one of page and newPage.";
    if (fact.page && !pages.some((page) => page.slug === fact.page))
      return ".page must be a slug from pages.";
    if (fact.newPage && slugifyTitle(fact.newPage) === agentManualSlug)
      return ".newPage names a page only people keep.";
    if (!hasEvidence(said, fact.quote))
      return ".quote must be copied exactly from text.";
    try {
      guardMemoryText({ actor }, masked(fact));
    } catch {
      return " contains a secret, bank or card number. Leave the value out.";
    }
  };
  const facts = value.facts.flatMap((fact, i) => {
    const wrong = problem(fact);
    if (wrong) note ??= `facts.${i}${wrong}`;
    if (wrong) return [];
    // Thinking aloud never becomes a decision, whatever it was called.
    const open = fact.kind === "decision" && !fact.settled;
    const kind = open ? ("note" as const) : fact.kind;
    return [{ ...fact, ...masked(fact), kind }];
  });
  return { value: { ...value, facts, secrets }, note };
}

const target = (fact: Pick<Fact, "page" | "title">) =>
  fact.page ?? `new:${fact.title.toLowerCase()}`;

/** Where the next part begins once the secrets are out. The rest is counted
 * from the end, so a secret across the cut is read again and never skipped. */
function nextStart(text: string, at: number, secrets: Secret[]) {
  const next = pieces(text.slice(at))[1];
  const total = hide(text, secrets).length;
  return next ? total - hide(text.slice(at + next[0]), secrets).length : total;
}

/** Keeps a part's facts and moves on, in the same write as the answer. */
export async function keepFacts(
  db: Db,
  actor: Actor,
  row: Chore,
  value: Answer,
  now: Date,
): Promise<void> {
  if (row.subject.kind !== "file" || !row.request) return;
  const { source: id, part, at, person } = row.subject;
  const { secrets } = value;
  const { pages }: Data = JSON.parse(row.request.data);
  const titles = new Map(pages.map((page) => [page.slug, page.title]));
  const key = (fact: Fact) =>
    `${target(fact)}\n${normalizeEvidence(fact.text)}`;
  const facts = new Map(
    factsOf(row)
      .filter((fact) => !value.overturned.includes(fact.id))
      .map((fact) => {
        const { title, text, quote } = fact;
        const clean = {
          ...fact,
          title: hide(title, secrets),
          text: hide(text, secrets),
          quote: hide(quote, secrets),
        };
        return [key(clean), clean];
      }),
  );
  value.facts.forEach(({ page, newPage, kind, text, quote }, i) => {
    const title = page ? titles.get(page) : newPage;
    const fact = { id: `f${part}-${i}`, page, kind, text, quote };
    const next = { ...fact, title: title ?? "" };
    if (!facts.has(key(next))) facts.set(key(next), next);
  });
  const [source] = await db.select().from(s.source).where(eq(s.source.id, id));
  if (!source) return;
  const next = nextStart(source.text, at, secrets);
  const text = await maskSource(db, actor, person, source, secrets, now);
  await db
    .update(chore)
    .set({
      state: next < text.length ? "waiting" : "answered",
      subject: {
        ...row.subject,
        part: part + 1,
        at: next,
        lost: triesOf(row) - 1,
      },
      answer: [...facts.values()],
      request: null,
      attempts: 0,
      retried: false,
      leaseId: null,
      leaseEnd: null,
    })
    .where(eq(chore.id, row.id));
}

/** Files what a fully read source gave, as far as today's page limit goes. */
async function fileRow(
  db: Db,
  deferred: ((db: Db) => void)[],
  id: string,
  bus?: EventBus,
): Promise<void> {
  const [row] = await db.select().from(chore).where(eq(chore.id, id));
  if (row?.state !== "answered" || row.subject.kind !== "file") return;
  const now = new Date();
  const set = (values: Partial<typeof chore.$inferInsert>) =>
    db.update(chore).set(values).where(eq(chore.id, id));
  const holder = row.agentId ?? "";
  const { reason } = await selectAgent(db, row, now, { holder });
  // The wiki is switched off: wait until it is back.
  if (reason === "changed") return;
  const [actor] = await db.select().from(s.actor).where(eq(s.actor.id, holder));
  const [found] = await db
    .select({ source: s.source, project: s.project.slug })
    .from(s.source)
    .leftJoin(s.project, eq(s.project.id, s.source.projectId))
    .where(eq(s.source.id, row.subject.source));
  if (reason || !actor || !found) {
    await finish(db, row, "failed", now, "access");
    return;
  }
  const { source, project } = found;
  const ctx: OpContext = {
    db,
    actor,
    via: "cli",
    now,
    bus,
    deferred,
    filing: true,
  };
  const home = await homeOf(db, holder, source.projectId);
  // Pages may have moved since the text was read.
  const facts = await readFor(db, holder, async (tx) => {
    const placed: Fact[] = [];
    const known = new Map<string, string | null>();
    for (const fact of factsOf(row)) {
      const key = target(fact);
      let page = known.get(key);
      if (page === undefined) {
        const read = { ...ctx, db: tx };
        const [titled] = await tx
          .select()
          .from(s.doc)
          .where(
            and(
              sql`lower(${s.doc.title}) = ${fact.title.toLowerCase()}`,
              isNull(s.doc.archivedAt),
              home ? eq(s.doc.projectId, home) : undefined,
            ),
          )
          .orderBy(asc(s.doc.createdAt))
          .limit(1);
        const named =
          fact.page && (await resolveDocBySlugOrAlias(read, fact.page));
        const doc =
          named && !named.archivedAt && (!home || named.projectId === home)
            ? named
            : titled;
        page = doc && doc.slug !== agentManualSlug ? doc.slug : null;
        known.set(key, page);
      }
      placed.push({ ...fact, page });
    }
    return placed;
  });
  let left = await agentPagesLeft(ctx, await getMemorySettings(ctx));
  const allowed = new Map<string, boolean>();
  const today: Fact[] = [];
  const later: Fact[] = [];
  for (const fact of facts) {
    const key = target(fact);
    if (!allowed.has(key)) allowed.set(key, !!fact.page || left-- > 0);
    (allowed.get(key) ? today : later).push(fact);
  }
  if (today.length)
    try {
      // This module is part of the registry's own import graph.
      const { callOp } = await import("../ops/index.ts");
      const filed = await callOp(ctx, "doc.import", {
        label: Array.from(source.title).slice(0, 120).join(""),
        sourceId: source.id,
        items: today.map(({ page, title, kind, text, quote }) => ({
          ...(page
            ? { doc: page }
            : { title, ...(project ? { project } : {}) }),
          kind,
          text,
          quote,
          source: `source:${source.id}`,
          at: new Date(source.occurredAt).toISOString(),
        })),
      });
      if (filed.importId)
        row.subject = {
          ...row.subject,
          imports: [...(row.subject.imports ?? []), filed.importId],
        };
    } catch (error) {
      if (!(error instanceof OpError)) throw error;
      await finish(db, row, "failed", now, "program");
      return;
    }
  if (later.length)
    await set({ answer: later, reason: "cap", subject: row.subject });
  else await finish(db, row, "done", now);
}

/** After the last part's answer has committed, and on the minute tick. */
export async function fileAnswered(db: Db, bus?: EventBus): Promise<void> {
  const rows = await db
    .select({ id: chore.id })
    .from(chore)
    .where(
      and(eq(chore.state, "answered"), sql`${chore.subject}->>'kind'='file'`),
    )
    .orderBy(desc(chore.urgent), asc(chore.createdAt), asc(chore.id));
  for (const { id } of rows)
    await deferredTransaction(db, (tx, deferred) =>
      fileRow(tx, deferred, id, bus),
    );
}

/** A source half read by an agent that is gone starts again with another. */
const restart = ({ subject }: Chore, tries: number) => ({
  answer: null,
  agentId: null,
  attempts: 0,
  subject:
    subject.kind === "file"
      ? { ...subject, part: 0, at: 0, lost: (subject.lost ?? 0) + tries }
      : subject,
});

/** Chats a save script stored for someone to file: each gets its chore once. */
async function queueSaved(db: Db) {
  const { source } = s;
  const saved = await db
    .update(source)
    .set({ meta: sql`${source.meta} - 'awaitingIntake'` })
    .from(s.actor)
    .where(
      and(
        sql`${source.meta} @> '{"origin":"fast-save","awaitingIntake":true}'`,
        eq(s.actor.id, source.createdBy),
        or(eq(s.actor.kind, "human"), isNotNull(s.actor.ownerId)),
        sql`not ${cited}`,
      ),
    )
    .returning({
      id: source.id,
      createdAt: source.createdAt,
      urgent: sql<boolean>`${source.meta} @> '{"urgent":true}'`,
      person: sql<string>`coalesce(${s.actor.ownerId}, ${s.actor.id})`,
    });
  for (const { id, person, ...values } of saved)
    await db
      .insert(chore)
      .values({ ...filingOf(id, person), ...values })
      .onConflictDoNothing();
}

/** The server's minute tick: new saves, gone sources, dead leases, agents that left. */
export async function resumeFiling(db: Db, bus?: EventBus): Promise<void> {
  await writeTransaction(db, async (tx) => {
    const now = new Date();
    await queueSaved(tx);
    const rows = await tx
      .select({
        row: chore,
        source: s.source.id,
        stays: sql<boolean>`exists (select 1 from actor a join actor p on p.id=a.owner_id
          join ours_chore_agent c on c.agent_id=a.id where a.id=${chore.agentId} and ${active} and ${chosen}
          and c.seen_at > ${new Date(+now - 86_400_000).toISOString()})`,
      })
      .from(chore)
      .leftJoin(
        s.source,
        sql`${s.source.id}::text = ${chore.subject}->>'source'`,
      )
      .where(
        and(
          inArray(chore.state, ["waiting", "leased", "answered"]),
          sql`${chore.subject}->>'kind'='file'`,
        ),
      );
    for (const { row, source, stays } of rows) {
      const set = (values: Partial<typeof chore.$inferInsert>) =>
        tx.update(chore).set(values).where(eq(chore.id, row.id));
      if (!source) await set(closed("obsolete", now, "changed"));
      else if (row.state === "leased" && Date.parse(row.leaseEnd ?? "") <= +now)
        await release(tx, row, now);
      else if (
        row.state === "waiting" &&
        row.subject.kind === "file" &&
        row.subject.part > 0 &&
        // Gone, not seen for a day, switched off, or no longer allowed to
        // read this source.
        (!stays ||
          (await selectAgent(tx, row, now, { holder: row.agentId ?? "" }))
            .reason === "access")
      )
        await set(restart(row, row.attempts));
    }
  });
  await fileAnswered(db, bus);
}

const filingOf = (source: string, person: string) => ({
  job: "source.file" as const,
  projects: [],
  subject: { kind: "file" as const, source, person, part: 0, at: 0 },
});

/** One chore per source, ever. */
export async function queueFiling(
  ctx: RunContext,
  source: { id: string },
  person: string,
  urgent: boolean,
): Promise<void> {
  await asServer(ctx.db, async () => {
    // An earlier part of the same chat may still wait for the minute tick.
    await queueSaved(ctx.db);
    await ctx.db
      .insert(chore)
      .values({ ...filingOf(source.id, person), urgent })
      .onConflictDoNothing();
  });
}

/** Try again goes on where it stopped. False: not this person's failed filing. */
export async function retryFiling(
  ctx: RunContext,
  id: string,
): Promise<boolean> {
  const { db } = ctx;
  const [found] = await db
    .select({ row: chore, text: s.source.text, left: s.actor.id })
    .from(chore)
    .innerJoin(
      s.source,
      sql`${s.source.id}::text = ${chore.subject}->>'source'`,
    )
    .leftJoin(
      s.actor,
      and(
        eq(s.actor.id, chore.agentId),
        isNull(s.actor.disabledAt),
        isNull(s.actor.removedAt),
      ),
    )
    .where(
      and(
        eq(chore.id, id),
        eq(chore.state, "failed"),
        sql`${chore.subject}->>'kind'='file' and ${chore.subject}->>'person'=${ctx.actor.id}`,
      ),
    );
  if (found?.row.subject.kind !== "file") return false;
  const { row, text, left } = found;
  const { subject } = found.row;
  const read = !!left && subject.at >= text.length;
  await db
    .update(chore)
    .set({
      state: read ? "answered" : "waiting",
      reason: null,
      finishedAt: null,
      ...(left
        ? { attempts: 0, subject: { ...subject, lost: triesOf(row) } }
        : restart(row, triesOf(row))),
    })
    .where(eq(chore.id, row.id));
  if (read) ctx.afterCommit.push((db) => fileAnswered(db, ctx.bus));
  return true;
}
