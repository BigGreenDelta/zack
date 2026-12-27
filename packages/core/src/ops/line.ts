import { eq } from "drizzle-orm";
import { z } from "zod";
import { asServer } from "../acl/identity.ts";
import { inPerson, ownerInPerson, workspaceOwners } from "../acl/rights.ts";
import * as s from "../db/schema.ts";
import * as ours from "../db/schema-ours.ts";
import { conflict, forbidden } from "../errors.ts";
import {
  changeSettings,
  type LineContext,
  lineOpen,
  lineSettings,
  linkOfMember,
  listAgents,
  makeLineCredential,
  makeLinkCode,
  readLine,
  settingsInput,
  timeZoneInput,
  unlink,
} from "../line.ts";
import { defineOp, type RunContext } from "./define.ts";

/** A chat with the bot is a person's own: no token and no agent sets it up. */
function inApp(ctx: RunContext) {
  if (!inPerson(ctx) || (ctx.via !== "ui" && !ctx.app))
    forbidden(
      "Only a person signed in to Zack can connect Telegram.",
      "Ask your human to do this in Zack under Settings.",
    );
}

/** Our tables are closed to limited callers; each step names its own member. */
const server = <T>(ctx: RunContext, run: (line: LineContext) => Promise<T>) =>
  asServer(ctx.db, () => run({ db: ctx.db, now: ctx.now }));

/** The bot's stream and the member's own apps look again after the commit. */
const changed = (ctx: RunContext, op: string) =>
  ctx.audit.events.push({
    entity: "line",
    id: ctx.actor.id,
    op,
    actorId: ctx.actor.id,
    audience: [ctx.actor.id],
  });

const show = defineOp({
  name: "line.show",
  mcp: "code-only",
  summary:
    "Signed-in app only. Show my Telegram connection, its settings and my agents on it.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    inApp(ctx);
    return server(ctx, async (line) => {
      const [bot, linked] = [
        await readLine(ctx.db),
        await linkOfMember(line, ctx.actor.id),
      ];
      return {
        /** The bot's name in Telegram, once the line works. */
        bot: bot?.bot ?? null,
        account: linked
          ? {
              name: linked.link.name,
              username: linked.link.username,
              linkedAt: new Date(linked.link.linkedAt).toISOString(),
            }
          : null,
        settings: linked ? await lineSettings(ctx.db, linked) : null,
        agents: await listAgents(
          ctx.db,
          ctx.actor.id,
          linked?.link.agentId ?? null,
        ),
        /** For the workspace owner: the credential of the bot, never itself. */
        credential:
          ctx.actor.role === "owner"
            ? {
                madeAt: bot ? new Date(bot.madeAt).toISOString() : null,
                seenAt: bot?.seenAt ? new Date(bot.seenAt).toISOString() : null,
                connected: !!lineOpen.bot,
              }
            : null,
      };
    });
  },
});

const connect = defineOp({
  name: "line.connect",
  mcp: "code-only",
  summary:
    "Signed-in app only. Make a one-time link that connects my Telegram account.",
  kind: "write",
  input: z.strictObject({
    timeZone: timeZoneInput.optional().describe("For quiet hours."),
  }),
  async handler(ctx, { timeZone }) {
    inApp(ctx);
    return server(ctx, async () => {
      const bot = (await readLine(ctx.db))?.bot;
      if (!bot)
        conflict(
          "The Telegram bot of this workspace is not running yet.",
          "Ask a workspace owner to set it up.",
        );
      const { code, expiresAt } = await makeLinkCode(
        ctx.db,
        ctx.now,
        ctx.actor.id,
        timeZone,
      );
      return { link: `https://t.me/${bot}?start=${code}`, expiresAt };
    });
  },
});

const update = defineOp({
  name: "line.update",
  mcp: "code-only",
  summary:
    "Signed-in app only. Change which agent answers me in Telegram, and the hours.",
  kind: "write",
  input: settingsInput,
  async handler(ctx, input) {
    inApp(ctx);
    return server(ctx, async (line) => {
      const linked = await linkOfMember(line, ctx.actor.id);
      if (!linked) conflict("Telegram is not connected.");
      const next = await changeSettings(ctx.db, linked, input);
      if (next.link.agentId !== linked.link.agentId) changed(ctx, "line.link");
      return lineSettings(ctx.db, next);
    });
  },
});

const disconnect = defineOp({
  name: "line.disconnect",
  mcp: "code-only",
  summary: "Signed-in app only. End my Telegram connection at once.",
  kind: "write",
  input: z.strictObject({}),
  async handler(ctx) {
    inApp(ctx);
    await server(ctx, async (line) => {
      await unlink(line, ctx.actor.id);
      await ctx.db
        .delete(ours.telegramCode)
        .where(eq(ours.telegramCode.actorId, ctx.actor.id));
    });
    changed(ctx, "line.link");
    return { account: null };
  },
});

const credential = defineOp({
  name: "line.credential",
  mcp: "code-only",
  summary:
    "Workspace owner only, in the signed-in app. Make the credential of the Telegram bot, shown once. It replaces the one before and disconnects every member.",
  kind: "write",
  input: z.strictObject({}),
  async handler(ctx) {
    inApp(ctx);
    if (!ownerInPerson(ctx))
      forbidden(
        "Only a workspace owner can make the credential of the Telegram bot.",
      );
    const made = await server(ctx, () => makeLineCredential(ctx.db, ctx.now));
    // For the owners' history; there is nothing to undo and nothing secret in it.
    const audience = await workspaceOwners(ctx.db);
    const entry = {
      entity: "workspace_settings" as const,
      id: ours.lineId,
      before: null,
      after: { line: "credential" },
      irreversible: true,
    };
    const [row] = await ctx.db
      .insert(s.event)
      .values({
        at: ctx.now.toISOString(),
        actorId: ctx.actor.id,
        via: ctx.via,
        op: "line.credential",
        entity: entry.entity,
        entityId: entry.id,
        after: entry.after,
        changes: [entry],
        summary: "Made a new credential for the Telegram bot.",
        audience,
      })
      .returning({ id: s.event.id });
    ctx.audit.eventIds.push(row.id);
    ctx.audit.events.push({
      entity: "line",
      id: entry.id,
      op: "line.credential",
      actorId: ctx.actor.id,
      // Whoever was connected sees in their settings that it ended.
      audience: [...new Set([...audience, ...made.disconnected])],
    });
    return { secret: made.credential };
  },
});

export const lineOps = [show, connect, update, disconnect, credential] as const;
