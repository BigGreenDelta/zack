import { and, asc, eq, inArray, isNotNull, or } from "drizzle-orm";
import { z } from "zod";
import { namespaceArea } from "../area-definitions.ts";
import { readAreas, requireEnabled, visibleManifest } from "../areas.ts";
import type { ManifestEntry } from "../contract.ts";
import { doc } from "../db/schema.ts";
import { bundledDoc, bundledDocs, guideArea } from "../docs.ts";
import { OpError } from "../errors.ts";
import { groupedMcpManifest, groupedMcpUnavailable } from "../mcp.ts";
import {
  compileTeamSkill,
  renderTeamManifest,
  teamLinks,
  teamSlug,
} from "../skills/team.ts";
import { groupedAddress } from "../tools.ts";
import { defineOp, type RunContext } from "./define.ts";
import { textArrayOverlap } from "./memory-core.ts";
import { discoverableDoc, memoryVisibility } from "./memory-visibility.ts";

function playbooks(ctx: RunContext, slug?: string) {
  return and(
    discoverableDoc(memoryVisibility(ctx.actor)),
    eq(doc.kind, "playbook"),
    isNotNull(doc.playbook),
    slug ? eq(doc.slug, slug) : undefined,
  );
}

async function teamGuide(ctx: RunContext, name: string) {
  const manifest = name === "team/manifest.json";
  const [, slug, folder, ref, ...rest] = name.split("/");
  if (
    !manifest &&
    (!teamSlug.test(slug) ||
      rest.length ||
      (folder !== undefined &&
        (folder !== "references" || !ref || !teamSlug.test(ref))))
  ) {
    throw new OpError("not_found", "Team skill not found.");
  }
  const books = (
    await ctx.db
      .select()
      .from(doc)
      .where(playbooks(ctx, manifest ? undefined : slug))
  ).filter((book) => teamSlug.test(book.slug));
  const links = [...new Set(books.flatMap(teamLinks))];
  const pages = links.length
    ? await ctx.db
        .select()
        .from(doc)
        .where(
          and(
            discoverableDoc(memoryVisibility(ctx.actor)),
            or(inArray(doc.slug, links), textArrayOverlap(doc.aliases, links)),
          ),
        )
    : [];
  const skills = books.map((book) => compileTeamSkill(book, pages));
  if (manifest)
    return {
      name,
      title: "Team skills",
      markdown: JSON.stringify(renderTeamManifest(skills)),
    };
  const skill = skills[0];
  const markdown = skill?.files[ref ? `references/${ref}.md` : "SKILL.md"];
  if (!markdown) throw new OpError("not_found", "Team skill not found.");
  return { name, title: skill.title, markdown };
}

const docsList = defineOp({
  name: "docs.list",
  kind: "read",
  summary: "List Zack help, team skills and the operation reference.",
  input: z.strictObject({}),
  async handler(ctx) {
    const areas = await readAreas(ctx.db);
    const teamSkills = areas.wiki
      ? await ctx.db
          .select({ slug: doc.slug, title: doc.title })
          .from(doc)
          .where(playbooks(ctx))
          .orderBy(asc(doc.slug))
      : [];
    return [
      ...[...bundledDocs(areas).values()].map(({ name, title }) => ({
        name,
        title,
      })),
      {
        name: "operations",
        title: "Operation reference with live input schemas",
      },
      ...teamSkills
        .filter(({ slug }) => teamSlug.test(slug))
        .map(({ slug, title }) => ({
          section: "teamSkills" as const,
          name: `team/${slug}`,
          title,
        })),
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
        .max(180)
        .describe(
          "Guide from docs.list, team/<slug>, or team/<slug>/references/<ref>.",
        ),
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
        const catalog = visibleManifest(getManifest(), areas);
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
      if (key.startsWith("team/")) {
        requireEnabled(areas, "wiki");
        return teamGuide(ctx, key);
      }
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
