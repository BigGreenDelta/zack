import { eq } from "drizzle-orm";
import { z } from "zod";
import { areaDefinitions, areaIds } from "../area-definitions.ts";
import { assertAreaCanChange, readAreas } from "../areas.ts";
import { workspaceArea } from "../db/schema.ts";
import { defineOp } from "./define.ts";
import { owner } from "./fields.ts";

const list = defineOp({
  name: "area.list",
  mcp: "code-only",
  kind: "read",
  summary: "Show the workspace's area settings.",
  input: z.strictObject({}),
  async handler(ctx) {
    const areas = await readAreas(ctx.db);
    return areaIds.map((id) => ({
      id,
      ...areaDefinitions[id],
      enabled: areas[id],
    }));
  },
});

const set = defineOp({
  name: "area.set",
  mcp: "code-only",
  kind: "write",
  summary: "Turn a workspace area on or off. Only owners can change areas.",
  positional: ["area"],
  input: z.strictObject({
    area: z.enum(areaIds).describe("Workspace area to change."),
    enabled: z.boolean().describe("Whether the area should be available."),
  }),
  async handler(ctx, { area, enabled }) {
    owner(ctx);
    const [before] = await ctx.db
      .select()
      .from(workspaceArea)
      .where(eq(workspaceArea.area, area));
    if (!before) throw new Error(`Missing workspace area row: ${area}`);
    if (before.enabled !== enabled) {
      await assertAreaCanChange(ctx.db, area, enabled);
      await ctx.audit.update("workspace_area", before, { enabled });
    }
    return { area, enabled };
  },
});

export const areaOps = [list, set] as const;
