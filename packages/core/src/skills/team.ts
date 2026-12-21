import { createHash } from "node:crypto";
import type { doc } from "../db/schema.ts";
import { skillSetDigest } from "../docs.ts";
import { extractWikiLinks } from "../ops/memory-core.ts";

type Page = Pick<
  typeof doc.$inferSelect,
  | "slug"
  | "title"
  | "updatedAt"
  | "verifiedAt"
  | "factFlag"
  | "archivedAt"
  | "standMd"
  | "bodyMd"
  | "agentNotes"
  | "aliases"
  | "kind"
  | "playbook"
>;

export const teamSlug = /^[a-z0-9][a-z0-9-]{0,79}$/;
const oneLine = (text: string) => text.replace(/[\s\u0085]+/gu, " ").trim();

export function teamLinks(page: Page) {
  const book = page.playbook;
  if (!book) return [];
  return extractWikiLinks([
    page.standMd,
    page.bodyMd,
    page.agentNotes,
    book.purpose,
    book.whenToUse,
    ...book.requires,
    ...book.steps.flatMap((step) => [step.title, step.body]),
  ])
    .filter(
      (link) => link.targetKind === "doc" && teamSlug.test(link.rawTarget),
    )
    .map((link) => link.rawTarget);
}

function reference(page: Page) {
  const sections = [
    page.standMd && ["Stand", page.standMd],
    page.bodyMd && ["Page", page.bodyMd],
    page.agentNotes && ["Agent notes", page.agentNotes],
  ].filter((section): section is string[] => Array.isArray(section));
  const contents = sections
    .map(([title, text]) => `## ${title}\n\n${text}`)
    .join("\n\n");
  const index =
    contents.split("\n").length > 200 &&
    sections
      .map(
        ([title]) => `[${title}](#${title.toLowerCase().replaceAll(" ", "-")})`,
      )
      .join(" · ");
  const lines = [
    `# ${page.title}`,
    `Source [[${page.slug}]]\nupdatedAt: ${page.updatedAt}\nverifiedAt: ${page.verifiedAt ?? "unverified"}`,
    page.factFlag &&
      `> Check the source before relying on this fact. ${page.factFlag}`,
    index,
    contents,
  ];
  return `${lines.filter(Boolean).join("\n\n")}\n`;
}

export function compileTeamSkill(page: Page, pages: readonly Page[]) {
  const { slug, title, playbook: book, verifiedAt } = page;
  if (
    !teamSlug.test(slug) ||
    page.kind !== "playbook" ||
    !book ||
    page.archivedAt
  )
    throw new Error("Expected an active playbook with a valid slug.");
  const description = oneLine(book.whenToUse);
  const links = new Set(teamLinks(page));
  const refs = pages
    .filter(
      (ref) =>
        !ref.archivedAt &&
        ref.slug !== slug &&
        teamSlug.test(ref.slug) &&
        (links.has(ref.slug) || ref.aliases.some((alias) => links.has(alias))),
    )
    .sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0));
  const files: Record<string, string> = {};
  let updatedAt = page.updatedAt;
  const pointers = refs.map((ref) => {
    const path = `references/${ref.slug}.md`;
    files[path] = reference(ref);
    if (Date.parse(ref.updatedAt) > Date.parse(updatedAt))
      updatedAt = ref.updatedAt;
    return `- For ${oneLine(ref.title)}, read \`${path}\`.`;
  });
  const header = [
    "---",
    `name: ${JSON.stringify(slug)}`,
    `description: ${JSON.stringify(description)}`,
    "---",
    "",
    `# ${oneLine(title)}`,
    "",
    "## Purpose",
    "",
    oneLine(book.purpose),
    "",
    "## Intake cues",
    "",
    book.requires.length
      ? book.requires.map(oneLine).join(" · ")
      : "Use the facts supplied with the case.",
    "",
    "## Decision rules",
    "",
    "Choose the rules that apply to this case.",
    "",
  ];
  const rules = book.steps.map((step) =>
    [
      `- **${oneLine(step.title)}**`,
      step.requiresApproval && "Get approval before acting.",
      step.body
        ?.trim()
        .replace(/\r\n?|\u2028|\u2029/g, "\n")
        .replaceAll("\n", "\n  "),
    ]
      .filter(Boolean)
      .join(" "),
  );
  const guidance = [
    ...rules,
    ...(pointers.length ? ["", "## References", "", ...pointers] : []),
  ];
  const memory = [
    "",
    "## Live case memory",
    "",
    'For exceptions and prior decisions, check Verlauf with `zack search "<case>"`. Use `zack prime` for current workspace context.',
    "",
  ];
  const render = (lines: string[]) =>
    [...header, ...lines, ...memory].join("\n");
  let markdown = render(guidance);
  if (markdown.split("\n").length > 350) {
    let path = "references/playbook.md";
    for (let i = 2; Object.hasOwn(files, path); i++)
      path = `references/playbook-${i}.md`;
    files[path] = [
      `# ${oneLine(title)}`,
      "",
      "## Rules",
      "",
      ...guidance,
      "",
    ].join("\n");
    markdown = render([
      `For the complete rules and reference index, read \`${path}\`.`,
    ]);
  }
  files["SKILL.md"] = markdown;
  const hash = skillSetDigest({ [slug]: { files } });
  return { slug, title, description, updatedAt, verifiedAt, hash, files };
}

export type TeamSkill = ReturnType<typeof compileTeamSkill>;

export function renderTeamManifest(skills: readonly TeamSkill[]) {
  const entries = skills
    .map(({ files, ...meta }) => ({
      ...meta,
      files: Object.keys(files).sort(),
    }))
    .sort((a, b) => (a.slug < b.slug ? -1 : a.slug > b.slug ? 1 : 0));
  const latest = entries.reduce(
    (max, entry) => Math.max(max, Date.parse(entry.updatedAt)),
    0,
  );
  const version = createHash("sha256")
    .update(
      JSON.stringify([
        latest,
        ...entries.map(({ slug, hash }) => [slug, hash]),
      ]),
    )
    .digest("hex");
  return { version, skills: entries };
}
