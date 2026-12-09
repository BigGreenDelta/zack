import { and, desc, eq, gt, isNull, or } from "drizzle-orm";
import { z } from "zod";
import { agentConnection, harnessSession } from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import { defineOp, type OpContext } from "./define.ts";

const identifier = z.string().regex(/^[A-Za-z0-9][A-Za-z0-9_-]{0,127}$/);
const touch = defineOp({
  name: "session.touch",
  summary: "Report session activity.",
  kind: "write",
  mcp: "code-only",
  input: z.strictObject({
    harness: z.enum([
      "claude-code",
      "codex",
      "gemini",
      "antigravity",
      "cursor",
      "opencode",
    ]),
    session: identifier,
    machine: z.string().min(1).max(255),
    cwd: z.string().min(1).max(4096),
    thread: identifier.optional(),
    state: z.enum(["busy", "idle", "ended"]),
  }),
  async handler(ctx, input) {
    if (!ctx.connectionId || ctx.actor.kind !== "agent")
      forbidden("An agent connection is required.");
    const lastSeen = ctx.now.toISOString();
    const [row] = await ctx.db
      .insert(harnessSession)
      .values({ ...input, lastSeen, connectionId: ctx.connectionId })
      .onConflictDoUpdate({
        target: [
          harnessSession.connectionId,
          harnessSession.harness,
          harnessSession.session,
        ],
        set: { ...input, lastSeen },
      })
      .returning({ id: harnessSession.id });
    return row;
  },
});

export async function visibleSessions(ctx: OpContext) {
  const cutoff = new Date(ctx.now.getTime() - 24 * 3600000).toISOString();
  const rows = await ctx.db
    .select({ session: harnessSession })
    .from(harnessSession)
    .innerJoin(
      agentConnection,
      eq(harnessSession.connectionId, agentConnection.id),
    )
    .where(
      and(
        ctx.actor.kind === "agent"
          ? eq(agentConnection.agentId, ctx.actor.id)
          : eq(agentConnection.ownerId, ctx.actor.id),
        isNull(agentConnection.revokedAt),
        or(
          isNull(agentConnection.expiresAt),
          gt(agentConnection.expiresAt, ctx.now.toISOString()),
        ),
        gt(harnessSession.lastSeen, cutoff),
      ),
    )
    .orderBy(desc(harnessSession.lastSeen));
  return rows.map(({ session }) => session);
}

const list = defineOp({
  name: "session.list",
  summary: "List my recent agent sessions.",
  kind: "read",
  mcp: "code-only",
  input: z.strictObject({}),
  handler: visibleSessions,
});
export const sessionOps = [touch, list] as const;
