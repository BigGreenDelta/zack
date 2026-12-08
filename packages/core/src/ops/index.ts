import { eq } from "drizzle-orm";
import { z } from "zod";
import { accessLabels, levelOf, permits, requiredAccess } from "../access.ts";
import type { ManifestEntry, OpKind } from "../contract.ts";
import { writeTransaction } from "../db/index.ts";
import { actor } from "../db/schema.ts";
import { OpError, operationHint } from "../errors.ts";
import { Audit } from "../events.ts";
import { audit, overview } from "../time/audit.ts";
import { timeExport } from "../time/export.ts";
import { gridOps } from "../time/grid.ts";
import { importOps } from "../time/import.ts";
import { masterOps } from "../time/master.ts";
import { report } from "../time/report.ts";
import { trackingOps } from "../time/tracking.ts";
import { workflowOps } from "../time/workflow.ts";
import { assetOps } from "./assets.ts";
import { collaborationOps } from "./collaboration.ts";
import { identifierCollision } from "./collision.ts";
import { connectionOps } from "./connections.ts";
import type { OpContext } from "./define.ts";
import { deleteContentOps } from "./delete-content.ts";
import { deleteIdeaOps } from "./delete-ideas.ts";
import { deletePortfolioOps } from "./delete-portfolio.ts";
import { docsOps } from "./docs.ts";
import { stamp } from "./fields.ts";
import { ideaOps } from "./ideas.ts";
import { peopleOps } from "./people.ts";
import { portfolioEvidenceOps } from "./portfolio-evidence.ts";
import { projectOps } from "./projects.ts";
import { pushOps } from "./push.ts";
import { removeActorOps } from "./remove-actors.ts";
import { routineOps } from "./routines.ts";
import { runOps } from "./runs.ts";
import { sourceOps, startJobs } from "./sources.ts";
import { systemOps } from "./system.ts";
import { taskOps } from "./tasks.ts";

export const operations = [
  ...taskOps,
  ...collaborationOps,
  ...projectOps,
  ...sourceOps,
  ...peopleOps,
  ...removeActorOps,
  ...deleteContentOps,
  ...deleteIdeaOps,
  ...deletePortfolioOps,
  ...connectionOps,
  ...pushOps,
  ...systemOps,
  ...runOps,
  ...masterOps,
  ...trackingOps,
  ...gridOps,
  ...workflowOps,
  report,
  audit,
  overview,
  timeExport,
  ...importOps,
  ...docsOps((): ManifestEntry[] => manifest),
  ...ideaOps,
  ...assetOps,
  ...portfolioEvidenceOps,
  ...routineOps,
] as const;
type Operation = (typeof operations)[number];
export type OpName = Operation["name"];
type Op<N extends OpName> = Extract<Operation, { name: N }>;
export type OpInput<N extends OpName> = z.input<Op<N>["input"]>;
export type OpOutput<N extends OpName> = Awaited<ReturnType<Op<N>["handler"]>>;

const byName = new Map<string, Operation>(
  operations.map((op) => [op.name, op]),
);
export const manifest: ManifestEntry[] = operations.map((op) => ({
  name: op.name,
  summary: op.summary,
  kind: op.kind,
  input: z.toJSONSchema(op.input, { io: "input" }),
  cli: { positional: op.positional },
}));

export function normalizeOpError(error: unknown, name?: string): OpError {
  if (error instanceof OpError) return error;
  if (error instanceof z.ZodError) {
    const issue = error.issues[0];
    return new OpError(
      "validation",
      `${issue.path.join(".") || "Input"}: ${issue.message}`,
      name ? operationHint(name) : "Check the operation's input schema.",
    );
  }
  const cause =
    error && typeof error === "object" && "cause" in error
      ? error.cause
      : error;
  if (
    cause &&
    typeof cause === "object" &&
    "code" in cause &&
    (cause.code === "23505" || cause.code === "23503")
  ) {
    return new OpError(
      "conflict",
      cause.code === "23505"
        ? "A record already uses that identifier."
        : "Other records depend on this change.",
    );
  }
  return new OpError("internal", "An internal error occurred.");
}

export function callOp<N extends OpName>(
  ctx: OpContext,
  name: N,
  input: OpInput<N>,
): Promise<OpOutput<N>> {
  return invokeOp(ctx, name, input) as Promise<OpOutput<N>>;
}
export async function invokeOp(
  ctx: OpContext,
  name: string,
  input: unknown,
): Promise<unknown> {
  return (await invokeOpWithEvents(ctx, name, input)).data;
}

/**
 * The one access check for anything an agent does: operations and the file
 * upload endpoint. Read-only MCP and the connection's level both apply.
 */
export function requireAccess(
  ctx: Pick<OpContext, "readonly" | "scopes">,
  name: string,
  kind: OpKind,
) {
  if (ctx.readonly && kind !== "read")
    throw new OpError("forbidden", "Only read operations are available.");
  if (!permits(ctx.scopes, { kind }))
    throw new OpError(
      "forbidden",
      `This agent connection allows "${accessLabels[levelOf(ctx.scopes ?? []) ?? "read"].title}"; ${name} needs "${accessLabels[requiredAccess(kind)].title}".`,
      "Ask your human to raise this agent's access under Agents in Zack, or leave this step to them.",
    );
}

export async function invokeOpWithEvents(
  ctx: OpContext,
  name: string,
  input: unknown,
) {
  const operation = byName.get(name);
  if (!operation) {
    const group = name.split(".")[0];
    throw new OpError(
      "not_found",
      "Operation not found.",
      manifest.some((op) => op.name.startsWith(`${group}.`))
        ? operationHint(group)
        : 'Read docs.get with {"name":"operations"} or GET /api/v1/ops to choose an operation.',
    );
  }
  if (ctx.actor.disabledAt)
    throw new OpError("forbidden", "This actor is disabled.");
  if (ctx.readonly && operation.kind !== "read")
    throw new OpError("forbidden", "Only read operations are available.");
  // Disconnecting itself or declaring what it can do needs no access level.
  const own = input as Record<string, unknown> | null;
  const aboutItself =
    !!ctx.connectionId &&
    own?.id === ctx.connectionId &&
    (name === "connection.revoke" ||
      (name === "connection.update" &&
        Object.keys(own).every(
          (key) => key === "id" || key === "capabilities",
        )));
  if (!aboutItself) requireAccess(ctx, name, operation.kind);
  try {
    const identity = (at: string) => ({
      actorId: ctx.via === "system" ? null : ctx.actor.id,
      via: ctx.via,
      op: name,
      proposed: !!ctx.proposed,
      at,
    });
    const afterCommit: ((db: OpContext["db"]) => Promise<void>)[] = [];
    if (operation.kind === "read") {
      const data = await operation.run(
        { ...ctx, audit: new Audit(ctx.db, identity(stamp(ctx))), afterCommit },
        input,
      );
      return { data };
    }
    const result = await writeTransaction(ctx.db, async (db) => {
      const [current] = await db
        .select()
        .from(actor)
        .where(eq(actor.id, ctx.actor.id));
      if (!current || current.disabledAt)
        throw new OpError(
          "forbidden",
          "This actor is disabled or no longer exists.",
        );
      const now = ctx.clock?.() ?? ctx.now;
      const audit = new Audit(db, identity(now.toISOString()));
      const data = await operation.run(
        { ...ctx, actor: current, now, db, audit, afterCommit },
        input,
      );
      await audit.flush(operation.summary);
      return { data, events: audit.eventIds, liveEvents: audit.events };
    });
    const settle = (db: OpContext["db"]) => {
      ctx.bus?.publish(result.liveEvents);
      startJobs(afterCommit, { ...ctx, db });
    };
    // Inside a caller's transaction nothing is visible yet: publish on its commit.
    if (ctx.deferred) ctx.deferred.push(settle);
    else settle(ctx.db);
    return { data: result.data, events: result.events };
  } catch (error) {
    const normalized =
      (await identifierCollision(ctx, error, name, input)) ??
      normalizeOpError(error, name);
    if (normalized.code === "internal") throw error;
    throw normalized;
  }
}
