import { isLanguage, languages } from "@zack/i18n";
import { eq } from "drizzle-orm";
import { z } from "zod";
import * as s from "../db/schema.ts";
import { forbidden } from "../errors.ts";
import { languageOfActor, workspaceLanguage } from "../language.ts";
import { defineOp } from "./define.ts";
import { human } from "./fields.ts";

const get = defineOp({
  name: "language.get",
  mcp: "code-only",
  summary: "Show my interface language and the workspace default.",
  kind: "read",
  input: z.strictObject({}),
  async handler(ctx) {
    const [actor] = await ctx.db
      .select()
      .from(s.actor)
      .where(eq(s.actor.id, ctx.actor.id));
    return {
      own: isLanguage(actor?.language) ? actor.language : null,
      workspace: await workspaceLanguage(ctx.db),
      resolved: await languageOfActor(ctx.db, actor ?? ctx.actor),
      available: [...languages],
    };
  },
});

const set = defineOp({
  name: "language.set",
  summary: "Set my language (null inherits) or the workspace language.",
  kind: "write",
  positional: ["language"],
  input: z.strictObject({
    language: z
      .enum(["en", "de", "auto"])
      .nullable()
      .describe("en, de or auto (workspace only)."),
    workspace: z
      .boolean()
      .optional()
      .describe("Set the workspace default (owner)."),
  }),
  async handler(ctx, { language, workspace }) {
    human(ctx);
    if (workspace) {
      if (ctx.actor.role !== "owner")
        forbidden("Only the workspace owner can set the workspace language.");
      await ctx.db
        .insert(s.workspaceSettings)
        .values({ defaultLanguage: language ?? "en" })
        .onConflictDoUpdate({
          target: s.workspaceSettings.id,
          set: { defaultLanguage: language ?? "en" },
        });
    } else {
      if (language === "auto")
        forbidden("Use null to follow the workspace default.");
      const [actor] = await ctx.db
        .select()
        .from(s.actor)
        .where(eq(s.actor.id, ctx.actor.id));
      if (actor && actor.language !== language)
        await ctx.audit.update("actor", actor, { language });
    }
    return get.run(ctx, {});
  },
});

export const languageOps = [get, set] as const;
