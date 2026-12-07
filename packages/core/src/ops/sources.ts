import { and, desc, eq, inArray, isNull } from "drizzle-orm";
import { z } from "zod";
import { createExtractor, extractionResultSchema } from "../ai/index.ts";
import { type Db, writeTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { found, OpError, validation } from "../errors.ts";
import { Audit } from "../events.ts";
import { defineOp, type OpContext } from "./define.ts";
import {
  datetime,
  getProject,
  limit,
  projectRef,
  recordId,
  stamp,
  taskNo,
  title,
} from "./fields.ts";
import { addTimeline, setProjectStatus } from "./projects.ts";
import { createTask } from "./tasks.ts";

async function processSource(
  ctx: OpContext,
  source: typeof s.source.$inferSelect,
) {
  async function finish(
    result?: Awaited<ReturnType<typeof extract>>,
    failure?: string,
  ) {
    const events = await writeTransaction(ctx.db, async (db) => {
      const [current] = await db
        .select()
        .from(s.source)
        .where(eq(s.source.id, source.id));
      if (current?.status !== "processing") return [];
      const audit = new Audit(db, {
        actorId: ctx.actor.id,
        via: ctx.via,
        op: "source.ingest",
        at: stamp(ctx),
      });
      const run = { ...ctx, db, audit, afterCommit: [] };
      if (result) {
        const [project] = source.projectId
          ? await db
              .select()
              .from(s.project)
              .where(eq(s.project.id, source.projectId))
          : [];
        const currentTitles = await db
          .select({ title: s.task.title, num: s.task.num })
          .from(s.task)
          .where(
            inArray(s.task.status, [
              "draft",
              "backlog",
              "todo",
              "doing",
              "review",
            ]),
          );
        const seen = new Set(
          currentTitles.map((task) => task.title.toLowerCase().trim()),
        );
        const existing = new Set(currentTitles.map((task) => task.num));
        for (const draft of result.data.tasks) {
          const key = draft.title.toLowerCase().trim();
          if (
            seen.has(key) ||
            (draft.duplicateOf != null &&
              existing.has(taskNo(draft.duplicateOf)))
          )
            continue;
          if (!source.text.includes(draft.evidence))
            validation("Extraction evidence must be a verbatim source quote.");
          const { evidence, duplicateOf: _duplicate, ...input } = draft;
          const task = await createTask(
            run,
            {
              ...input,
              assignee: input.assignee ?? null,
              project: input.project ?? project?.slug,
            },
            source.id,
          );
          // Evidence is quoted, not generated prose; preserve it verbatim.
          await audit.insert("comment", {
            taskId: task.id,
            authorId: ctx.actor.id,
            body: evidence,
          });
          await audit.flush(`Extracted draft Z-${task.num}.`);
          seen.add(key);
        }
        for (const entry of result.data.timeline) {
          await addTimeline(run, entry, source);
          await audit.flush("Extracted timeline entry.");
        }
        for (const status of result.data.projectStatuses ?? []) {
          await setProjectStatus(run, status.project, status.text);
          await audit.flush("Updated project status from source.");
        }
      }
      await audit.update("source", current, {
        status: result ? "ready" : "failed",
        error: failure,
      });
      await audit.flush(
        result ? "Finished source extraction." : "Source extraction failed.",
      );
      return audit.events;
    });
    ctx.bus?.publish(events);
  }

  async function extract() {
    const [openTasks, projects, actors] = await Promise.all([
      ctx.db
        .select({ num: s.task.num, title: s.task.title })
        .from(s.task)
        .where(
          inArray(s.task.status, [
            "draft",
            "backlog",
            "todo",
            "doing",
            "review",
          ]),
        ),
      ctx.db
        .select({
          slug: s.project.slug,
          name: s.project.name,
          tier: s.project.tier,
        })
        .from(s.project)
        .where(isNull(s.project.archivedAt)),
      ctx.db
        .select({
          handle: s.actor.handle,
          name: s.actor.name,
          kind: s.actor.kind,
        })
        .from(s.actor)
        .where(isNull(s.actor.disabledAt)),
    ]);
    const extractor = ctx.extractor ?? createExtractor(process.env);
    const data = extractionResultSchema.parse(
      await extractor.extract({ source, openTasks, projects, actors }),
    );
    return { data };
  }

  try {
    await finish(await extract());
  } catch (error) {
    await finish(
      undefined,
      error instanceof OpError && error.message === "AI not configured."
        ? `${error.message} ${error.hint ?? ""}`.trim()
        : "Source extraction failed. Check the source text and extractor configuration.",
    );
  }
}

const ingest = defineOp({
  name: "source.ingest",
  summary: "Extract draft tasks and timeline entries from source text.",
  kind: "write",
  positional: ["title"],
  input: z.strictObject({
    kind: z.enum(s.sourceKind.enumValues).describe("Source type."),
    title,
    text: z
      .string()
      .min(1)
      .max(2_000_000)
      .refine((text) => text.trim().length > 0, "Enter source text.")
      .describe("Transcript or thread text."),
    project: projectRef.optional(),
    occurredAt: datetime.optional(),
    meta: z
      .record(z.string(), z.json())
      .optional()
      .describe("Source metadata."),
  }),
  async handler(ctx, { project, occurredAt, ...input }) {
    const projectId = project ? (await getProject(ctx, project)).id : null;
    const source = await ctx.audit.insert("source", {
      ...input,
      projectId,
      occurredAt: occurredAt ?? stamp(ctx),
      createdBy: ctx.actor.id,
    });
    ctx.afterCommit.push((db) => processSource({ ...ctx, db }, source));
    return { id: source.id, title: source.title, status: source.status };
  },
});
export async function resumeSources(
  ctx: Pick<OpContext, "db" | "bus" | "extractor">,
) {
  const sources = await ctx.db
    .select({ source: s.source, actor: s.actor })
    .from(s.source)
    .innerJoin(s.actor, eq(s.actor.id, s.source.createdBy))
    .where(eq(s.source.status, "processing"));
  for (const { source, actor } of sources)
    await processSource(
      { ...ctx, actor, via: "system", now: new Date() },
      source,
    );
}

const list = defineOp({
  name: "source.list",
  summary: "List previously ingested sources.",
  kind: "read",
  input: z.strictObject({
    project: projectRef.optional(),
    status: z
      .enum(s.sourceStatus.enumValues)
      .optional()
      .describe("Processing status."),
    limit,
  }),
  async handler(ctx, { project, status, limit }) {
    const parent = project ? await getProject(ctx, project) : undefined;
    return ctx.db
      .select({
        id: s.source.id,
        kind: s.source.kind,
        title: s.source.title,
        project: s.project.slug,
        occurredAt: s.source.occurredAt,
        status: s.source.status,
        error: s.source.error,
      })
      .from(s.source)
      .leftJoin(s.project, eq(s.project.id, s.source.projectId))
      .where(
        and(
          parent ? eq(s.source.projectId, parent.id) : undefined,
          status ? eq(s.source.status, status) : undefined,
        ),
      )
      .orderBy(desc(s.source.occurredAt))
      .limit(limit ?? 100);
  },
});
const get = defineOp({
  name: "source.get",
  summary: "Read a source and its processing status.",
  kind: "read",
  positional: ["id"],
  input: z.strictObject({ id: recordId.describe("Source ID.") }),
  async handler(ctx, { id }) {
    const [row] = await ctx.db
      .select()
      .from(s.source)
      .where(eq(s.source.id, id));
    return found(row, "Source");
  },
});
export const sourceOps = [ingest, list, get] as const;

export function startJobs(jobs: ((db: Db) => Promise<void>)[], ctx: OpContext) {
  for (const job of jobs) {
    const pending = new Promise<void>((resolve) => setTimeout(resolve, 0)).then(
      () => job(ctx.db),
    );
    if (ctx.background) ctx.background(pending);
    else void pending.catch(() => console.error("Zack background job failed."));
  }
}
