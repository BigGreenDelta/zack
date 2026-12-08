import { z } from "zod";
import type { ManifestEntry } from "../contract.ts";
import { bundledDoc, bundledDocs } from "../docs.ts";
import { OpError } from "../errors.ts";
import { groupedMcpManifest, groupedMcpUnavailable } from "../mcp.ts";
import { groupedAddress } from "../tools.ts";
import { defineOp } from "./define.ts";

const docsList = defineOp({
  name: "docs.list",
  kind: "read",
  summary: "List Zack's bundled help and operation reference.",
  input: z.strictObject({}),
  async handler() {
    return [
      ...[...bundledDocs().values()].map(({ name, title }) => ({
        name,
        title,
      })),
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
        .describe(
          "Guide name from docs.list, such as time, skill or operations.",
        ),
      operation: z
        .string()
        .trim()
        .min(1)
        .max(80)
        .optional()
        .describe(
          "For operations, an exact operation name or namespace such as time.add or time.",
        ),
    }),
    async handler(_, { name, operation }) {
      const key = name.replace(/\.md$/, "");
      if (key === "operations") {
        const catalog = getManifest();
        const grouped = new Set(
          groupedMcpManifest(catalog).map(({ name }) => name),
        );
        const entries = catalog.filter(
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
            "Send JSON to POST /api/v1/op/<name>. In the CLI, split the operation name into command words and use kebab-case flags. For inbox.clear in grouped MCP, send the dismissal reason as resolution.",
            ...entries.map((op) => {
              const [group, action] = groupedAddress(op.name);
              const availability = grouped.has(op.name)
                ? `Grouped MCP: zack_${group} with action "${action}".`
                : groupedMcpUnavailable(op.name).message;
              return `## ${op.name}\n\n${op.summary} (${op.kind})\n\n${availability}\n\n\`\`\`json\n${JSON.stringify(op.input, null, 2)}\n\`\`\``;
            }),
          ].join("\n\n"),
        };
      }
      if (operation !== undefined)
        throw new OpError("validation", "Use operation with name=operations.");
      const guide = bundledDoc(key);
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
