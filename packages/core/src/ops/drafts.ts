import { eq, inArray, or, sql } from "drizzle-orm";
import { z } from "zod";
import { mayEdit } from "../acl/recipients.ts";
import { areaDisabled, isAreaOn } from "../areas.ts";
import type { LiveEvent } from "../contract.ts";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { agentRules, agentRulesId, textDraft as d } from "../db/schema-ours.ts";
import { conflict, forbidden, found, validation } from "../errors.ts";
import { changes, mergeMarkdown } from "../merge-markdown.ts";
import { fieldLimits } from "../text-limits.ts";
import { ownerInApp, readAgentRules, rules } from "./agent-rules.ts";
import { defineOp, type RunContext } from "./define.ts";
import { draftHelpers, revokeLostHelp } from "./draft-help.ts";
import { mayReadDrafts } from "./draft-read.ts";
import { cardChanged } from "./draft-reminders.ts";
import { actorRef, checkText, getActor } from "./fields.ts";
import { markDigestLineResolved } from "./memory-core.ts";
import { checkNote, noteKinds, openNote } from "./note-drafts.ts";
import { updateDoc } from "./projects.ts";
import { update as updateTask } from "./tasks.ts";

type Draft = typeof d.$inferSelect;
const target = z.strictObject({
  kind: z.enum(["page", "rules", "task", ...noteKinds]),
  id: z.uuid().optional(),
});
type Target = z.output<typeof target>;

/** Bind the permission check, published text, draft key and ordinary writer. */
async function open(ctx: RunContext, { kind, id }: Target) {
  if (ctx.actor.kind !== "human" || !mayReadDrafts(ctx))
    forbidden("Open drafts in the signed-in app.");
  const { db } = ctx;
  if (kind === "rules") {
    ownerInApp(ctx);
    if (id && id !== agentRulesId) validation("Unknown workspace rules.");
    const published = await readAgentRules(db);
    return {
      key: { rulesId: agentRulesId },
      where: eq(d.rulesId, agentRulesId),
      published,
      publish: async (text: string) =>
        (await rules.run(ctx, { text, replaces: published })).text,
    };
  }
  if (!id) validation("A record id is required.");
  if (kind === "task") {
    const task = found(
      await db.query.task.findFirst({ where: eq(s.task.id, id) }),
      "Task",
    );
    if (!(await mayEdit(db, ctx.actor.id, "task", id)))
      forbidden("Editing this task requires Edit.");
    return {
      key: { taskId: id },
      where: eq(d.taskId, id),
      published: task.body ?? "",
      publish: async (text: string) =>
        (
          await updateTask.run(ctx, {
            id: task.num,
            body: text,
            expectedBody: task.body,
          })
        ).body ?? "",
    };
  }
  if (kind !== "page") return openNote(ctx, kind, id);
  if (!(await isAreaOn(db, "wiki"))) throw areaDisabled("wiki");
  const page = found(
    await db.query.doc.findFirst({ where: eq(s.doc.id, id) }),
    "Page",
  );
  if (!(await mayEdit(db, ctx.actor.id, "doc", id)))
    forbidden("Editing this page requires Edit.");
  return {
    key: { docId: id },
    where: eq(d.docId, id),
    published: page.bodyMd,
    publish: async (text: string) => {
      if (page.draft && page.archivedAt)
        conflict("Restore the page before publishing it.");
      const saved = await updateDoc(
        ctx,
        page,
        {
          bodyMd: text,
          ...(page.draft
            ? {
                draft: false,
                ownerId: page.ownerId ?? ctx.actor.id,
                verifiedAt: ctx.now.toISOString(),
                verifiedBy: ctx.actor.id,
              }
            : {}),
        },
        undefined,
        page.updatedAt,
      );
      if ("suggested" in saved) forbidden("Editing this page requires Edit.");
      // As `doc.verify` does: its line in the digest is settled.
      if (page.draft)
        await markDigestLineResolved(ctx, "doc_draft", page.slug, "approved");
      return text;
    },
  };
}

function rebase(row: Draft, published: string) {
  const text = mergeMarkdown(row.base, row.text, published);
  return text === null
    ? { text: row.text, base: row.base, clash: true }
    : { text, base: published, clash: false };
}

/** A direct edit, accepted suggestion or undo keeps the draft beside the new
 * text. No second event. Only a person's save changes authorship or age. */
export async function refreshDrafts(db: Db, events: readonly LiveEvent[]) {
  const pages = events
    .filter((e) => e.entity === "doc" && e.id)
    .map((e) => e.id);
  const tasks = events
    .filter((e) => e.entity === "task" && e.id)
    .map((e) => e.id);
  const notes = events
    .filter(
      (e) =>
        e.entity === "idea" || e.entity === "asset" || e.entity === "routine",
    )
    .map((e) => e.id);
  const settings = events.some((e) => e.id === agentRulesId);
  const rights = events.some(
    (e) => e.entity === "access" || e.entity === "actor",
  );
  if (!pages.length && !tasks.length && !notes.length && !settings && !rights)
    return;
  const rows = await db
    .select({
      row: d,
      task: s.task.body,
      page: s.doc.bodyMd,
      rules: agentRules.text,
      idea: s.idea.notesMd,
      asset: s.asset.notes,
      routine: s.routine.body,
    })
    .from(d)
    .leftJoin(s.doc, eq(d.docId, s.doc.id))
    .leftJoin(s.task, eq(d.taskId, s.task.id))
    .leftJoin(s.idea, eq(d.ideaId, s.idea.id))
    .leftJoin(s.asset, eq(d.assetId, s.asset.id))
    .leftJoin(s.routine, eq(d.routineId, s.routine.id))
    .leftJoin(agentRules, eq(d.rulesId, agentRules.id))
    .where(
      or(
        rights ? sql`cardinality(${d.helpFor}) > 0` : undefined,
        inArray(d.docId, pages),
        inArray(d.taskId, tasks),
        inArray(d.ideaId, notes),
        inArray(d.routineId, notes),
        inArray(d.assetId, notes),
        settings ? eq(d.rulesId, agentRulesId) : undefined,
      ),
    );
  for (const { row, page, rules, task, idea, asset, routine } of rows) {
    if (row.helpFor.length) await revokeLostHelp(db, row);
    const published =
      row.kind === "task" || row.kind === "idea"
        ? (task ?? idea ?? "")
        : (page ?? rules ?? asset ?? routine);
    if (published === null || (published === row.base && !row.clash)) continue;
    await refreshText(db, row, published);
  }
}

// The CRM endpoint writes outside the operation registry.
export async function refreshContact(db: Db, id: string, notes: string | null) {
  const [row] = await db.select().from(d).where(eq(d.contactId, id));
  if (row) await refreshText(db, row, notes ?? "");
}

async function refreshText(db: Db, row: Draft, published: string) {
  const next = rebase(row, published);
  if (next.text === published) {
    await db.delete(d).where(eq(d.id, row.id));
    return;
  }
  await db
    .update(d)
    .set({ ...next, firstPublication: false })
    .where(eq(d.id, row.id));
}

async function state(ctx: RunContext, input: Target) {
  const source = await open(ctx, input);
  const [row] = await ctx.db.select().from(d).where(source.where);
  const draft = row ? { ...row, ...rebase(row, source.published) } : null;
  return { source, draft, published: source.published };
}

const get = defineOp({
  name: "draft.get",
  kind: "read",
  mcp: "code-only",
  summary: "Read both texts in the signed-in app.",
  input: target.extend({ helpers: z.boolean().optional() }),
  async handler(ctx, input) {
    const { published, draft } = await state(ctx, input);
    const helpers =
      input.helpers && draft ? await draftHelpers(ctx, draft) : undefined;
    return { published, draft, ...(helpers && { helpers }) };
  },
});

const compare = defineOp({
  name: "draft.changes",
  kind: "read",
  mcp: "code-only",
  summary: "Compare the draft with the current publication.",
  input: target,
  async handler(ctx, input) {
    const { published, draft } = await state(ctx, input);
    const before = published.split("\n"),
      after = (draft?.text ?? published).split("\n");
    const ranges = changes(before, after) ?? [
      { from: 0, to: before.length, start: 0, end: after.length },
    ];
    return {
      published,
      draft,
      changes: ranges.map(({ from, to, start, end }) => ({
        from,
        to,
        removed: before.slice(from, to),
        added: after.slice(start, end),
      })),
    };
  },
});

const save = defineOp({
  name: "draft.save",
  kind: "write",
  mcp: "code-only",
  summary: "Save a shared draft without publishing.",
  input: target.extend({
    text: z.string(),
    replaces: z.string(),
    revision: z.uuid().nullable(),
    draftId: z.uuid().optional(),
    resolveAgainst: z.string().optional(),
    restoreClash: z.boolean().optional(),
    firstPublication: z.boolean().optional(),
    checks: z
      .strictObject({ before: z.string(), after: z.string() })
      .optional(),
  }),
  async handler(ctx, input) {
    const { source, published: original, draft } = await state(ctx, input);
    let published = original;
    const { kind, replaces, revision, resolveAgainst } = input;
    if (revision && (!draft || input.draftId !== draft.id))
      conflict("The draft ended. Read the published text again.");
    const current = draft?.text ?? published;
    const resolving = resolveAgainst !== undefined;
    if (
      resolving &&
      (!draft ||
        draft.revision !== revision ||
        resolveAgainst !== published ||
        current !== replaces)
    )
      conflict("The draft or publication changed during resolution.");
    // Two first saves can race. Rebase edits made on either an older draft
    // or an older publication. Never trust a revision alone after a rebase.
    // Undo can recreate a discarded clash, but never over a new draft.
    const merged = mergeMarkdown(replaces, input.text, current);
    const restore = input.restoreClash && !draft && merged === null;
    const text = restore ? input.text : merged;
    if (text === null || (draft?.clash && !resolving))
      return { status: "clash" as const, published, draft };
    if (kind === "task") checkText(ctx, "body", text);
    if (kind === "rules" && text.length > fieldLimits.agentRules)
      validation("The draft exceeds the agent rules length limit.");
    if (input.firstPublication && (kind !== "page" || published !== ""))
      validation("First publication needs a new empty page.");
    // A checkbox can take effect without publishing the surrounding draft.
    // Reject a stale preview or a client trying to change any other byte.
    if (input.checks && input.checks.after !== published) {
      if (kind === "page" || kind === "task" || kind === "rules")
        validation("Use the ordinary checkbox writer.");
      const untick = (s: string) =>
        s.replace(/^([ \t]*[-+*][ \t]+\[)[ xX](?=\][ \t])/gm, "$1 ");
      if (
        input.checks.before !== published ||
        untick(input.checks.after) !== untick(published)
      )
        conflict("Read the current checklist again.");
      published = await source.publish(input.checks.after);
    }
    const { db, actor } = ctx;
    if (
      text === published &&
      !(draft?.firstPublication ?? input.firstPublication)
    ) {
      if (draft) await db.delete(d).where(source.where);
      return { status: "cleared" as const, published, draft: null };
    }
    const changedAt = ctx.now.toISOString();
    const values = {
      text: checkNote(kind, text),
      base: restore ? replaces : published,
      revision: crypto.randomUUID(),
      changedAt,
      changedBy: actor.id,
      remindedAt: null,
      contributors: [...new Set([...(draft?.contributors ?? []), actor.id])],
      clash: !!restore,
    };
    if (!draft && kind === "rules")
      await db
        .insert(agentRules)
        .values({ id: agentRulesId })
        .onConflictDoNothing();
    const [saved] = draft
      ? await db.update(d).set(values).where(eq(d.id, draft.id)).returning()
      : await db
          .insert(d)
          .values({
            ...values,
            ...source.key,
            kind,
            since: changedAt,
            firstPublication: input.firstPublication,
          })
          .returning();
    if (draft?.remindedAt) cardChanged(ctx, draft.changedBy);
    return { status: "saved" as const, published, draft: saved };
  },
});

const expected = target.extend({ revision: z.uuid() });
const publish = defineOp({
  name: "draft.publish",
  kind: "write",
  mcp: "code-only",
  summary: "Published a shared draft.",
  input: expected,
  async handler(ctx, input) {
    const { source, published, draft } = await state(ctx, input);
    if (!draft) conflict("The draft ended.");
    if (draft.clash || draft.revision !== input.revision) {
      if (draft.clash)
        await ctx.db.update(d).set({ clash: true }).where(source.where);
      return { status: "clash" as const, published, draft };
    }
    const text = await source.publish(draft.text);
    await ctx.db.delete(d).where(source.where);
    if (draft.remindedAt) cardChanged(ctx, draft.changedBy);
    return { status: "published" as const, published: text, draft: null };
  },
});

const discard = defineOp({
  name: "draft.discard",
  kind: "write",
  mcp: "code-only",
  summary: "Discard the draft you read.",
  input: expected,
  async handler(ctx, input) {
    const { source, published, draft } = await state(ctx, input);
    if (draft?.revision !== input.revision)
      conflict("The draft changed. Read it again.");
    await ctx.db.delete(d).where(source.where);
    if (draft.remindedAt) cardChanged(ctx, draft.changedBy);
    return { published };
  },
});

/** Only the agent's person can ask for help, until this draft ends or the invitation expires. */
const ask = defineOp({
  name: "draft.ask",
  kind: "write",
  mcp: "code-only",
  summary: "Let my agent read this draft on request or take back access.",
  input: expected.extend({
    agent: actorRef,
    draftId: z.uuid().optional(),
    revoke: z.boolean().optional(),
  }),
  async handler(ctx, input) {
    const { draft } = await state(ctx, input);
    if (input.kind !== "page" && input.kind !== "task")
      forbidden("Agents only read the published text here.");
    if (
      !draft ||
      (input.draftId
        ? draft.id !== input.draftId
        : draft.revision !== input.revision)
    )
      conflict("The draft changed. Read it again.");
    const agent = await getActor(ctx, input.agent);
    if (agent.kind !== "agent" || agent.ownerId !== ctx.actor.id)
      forbidden("Choose one of your own agents.");
    if (
      !(await mayEdit(
        ctx.db,
        agent.id,
        input.kind === "page" ? "doc" : "task",
        found(input.id, "Record"),
      ))
    )
      forbidden("This agent needs Edit on the record.");
    const helpUntil = { ...draft.helpUntil };
    if (input.revoke) delete helpUntil[agent.id];
    else helpUntil[agent.id] = new Date(Date.now() + 86_400_000).toISOString();
    await ctx.db
      .update(d)
      .set({ helpFor: Object.keys(helpUntil), helpUntil })
      .where(eq(d.id, draft.id));
    return { agent: agent.handle, revision: draft.revision };
  },
});

export const draftOps = [get, compare, save, publish, discard, ask] as const;
