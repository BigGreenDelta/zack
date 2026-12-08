import { existsSync, readFileSync } from "node:fs";
import { z } from "zod";
import type { ManifestEntry } from "../contract.ts";
import { OpError } from "../errors.ts";
import { defineOp } from "./define.ts";

export const bundledDocs = {
  setup: { title: "Connect a CLI or MCP client", file: "setup.md" },
  time: {
    title: "Time tracking, reports and Clockify import",
    file: "time.md",
  },
  ideen: {
    title:
      "Ideenbörse: ideas, assumptions, experiments, evidence and playbooks",
    file: "ideen.md",
  },
  asse: {
    title: "Asse: products, contacts, levers, proof and routines",
    file: "asse.md",
  },
  slack: { title: "Slack integration", file: "integrations/slack.md" },
  extraction: {
    title: "Transcript and voice extraction",
    file: "integrations/extraction.md",
  },
};
type Doc = keyof typeof bundledDocs;

export function readBundledDoc(name: Doc) {
  const relative = bundledDocs[name].file;
  const roots = ["./docs/", "../docs/", "../../../../docs/"];
  const file = roots
    .map((root) => new URL(root + relative, import.meta.url))
    .find((candidate) => existsSync(candidate));
  if (!file) throw new Error("Missing bundled Zack documentation.");
  return readFileSync(file, "utf8");
}

const docsList = defineOp({
  name: "docs.list",
  kind: "read",
  summary: "List Zack's bundled help and operation reference.",
  input: z.strictObject({}),
  async handler() {
    return [
      ...Object.entries(bundledDocs).map(([name, { title }]) => ({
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
          "Guide name from docs.list, such as asse, time or operations.",
        ),
    }),
    async handler(_, { name }) {
      const key = name.replace(/\.md$/, "");
      if (key === "operations")
        return {
          name: key,
          title: "Operation reference",
          markdown: [
            "# Zack operations",
            "Send JSON to POST /api/v1/op/<name>. Use the namespace and action in MCP or run zack <namespace> <action> in the CLI.",
            ...getManifest().map(
              (op) =>
                `## ${op.name}\n\n${op.summary} (${op.kind})\n\n\`\`\`json\n${JSON.stringify(op.input, null, 2)}\n\`\`\``,
            ),
          ].join("\n\n"),
        };
      if (!Object.hasOwn(bundledDocs, key))
        throw new OpError("not_found", "Use docs.list to choose a guide name.");
      const doc = bundledDocs[key as Doc];
      return {
        name: key,
        title: doc.title,
        markdown: readBundledDoc(key as Doc),
      };
    },
  });
export const docsOps = (getManifest: () => ManifestEntry[]) =>
  [docsList, docsGet(getManifest)] as const;
