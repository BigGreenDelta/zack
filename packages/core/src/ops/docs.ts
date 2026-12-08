import { z } from "zod";
import { namespaceArea } from "../area-definitions.ts";
import { readAreas, requireEnabled, visibleManifest } from "../areas.ts";
import type { ManifestEntry } from "../contract.ts";
import { bundledDoc, bundledDocs, guideArea } from "../docs.ts";
import { OpError } from "../errors.ts";
import { defineOp } from "./define.ts";

const docsList = defineOp({
  name: "docs.list",
  kind: "read",
  summary: "List Zack's bundled help and operation reference.",
  input: z.strictObject({}),
  async handler(ctx) {
    return [
      ...[...bundledDocs(await readAreas(ctx.db)).values()].map(
        ({ name, title }) => ({
          name,
          title,
        }),
      ),
      {
        name: "operations",
        title: "Operation reference with live input schemas",
      },
    ];
  },
});
const docsGet = (getManifest: () => ManifestEntry[]) =>
  defineOp({
    name: "docs.get",
    kind: "read",
    summary: "Read Zack help or the current operation reference.",
    positional: ["name"],
    input: z.strictObject({
      name: z
        .string()
        .max(80)
        .describe("Guide name from docs.list, such as skill or operations."),
      operation: z
        .string()
        .trim()
        .min(1)
        .max(80)
        .optional()
        .describe(
          "For operations, an exact operation name or namespace such as task.claim or task.",
        ),
    }),
    async handler(ctx, { name, operation }) {
      const areas = await readAreas(ctx.db);
      const key = name.replace(/\.md$/, "");
      if (key === "operations") {
        const area = operation && namespaceArea(operation);
        if (area && area !== "core") requireEnabled(areas, area);
        const entries = visibleManifest(getManifest(), areas).filter(
          (op) =>
            !operation ||
            op.name === operation ||
            op.name.startsWith(`${operation}.`),
        );
        if (!entries.length)
          throw new OpError(
            "not_found",
            "No operations match that name or namespace.",
            "Omit operation to read the full catalog.",
          );
        return {
          name: key,
          title: "Operation reference",
          markdown: [
            "# Zack operations",
            "Send JSON to POST /api/v1/op/<name>. In the CLI, split the operation name into command words and use kebab-case flags. In MCP, use the namespace tool and the action suffix. Use the full operation name as the action for actor, agent, person and token operations in zack_people, and suggestion operations in zack_comment. Use zack_people action me for me and zack_task action sweep for sweep. Send assumption.* and multi-part idea.* names as full actions to zack_idea, and evidence.* as full actions to zack_experiment. For inbox.clear, send the dismissal reason as resolution.",
            ...entries.map(
              (op) =>
                `## ${op.name}\n\n${op.summary} (${op.kind})\n\n\`\`\`json\n${JSON.stringify(op.input, null, 2)}\n\`\`\``,
            ),
          ].join("\n\n"),
        };
      }
      if (operation !== undefined)
        throw new OpError("validation", "Use operation with name=operations.");
      const area = guideArea(key);
      if (area) requireEnabled(areas, area);
      const guide = bundledDoc(key, areas);
      if (!guide)
        throw new OpError(
          "not_found",
          "Guide not found.",
          "Use docs.list to choose a guide name.",
        );
      return guide;
    },
  });
export const docsOps = (getManifest: () => ManifestEntry[]) =>
  [docsList, docsGet(getManifest)] as const;
