import { readFile } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { readLocal } from "./connect-ledger.ts";
import { embeddedSkillSet } from "./embedded-skills.ts";
import type { SkillSetClient } from "./skill-set.ts";

/**
 * Splits off playbooks with the address of a skill Zack brings itself: an
 * agent that searches folders recursively would see two with one name.
 */
export function withoutBuiltIns<T extends { slug: string }>(skills: T[]) {
  const builtIn = ({ slug }: T) => Object.hasOwn(embeddedSkillSet.skills, slug);
  return {
    skills: skills.filter((skill) => !builtIn(skill)),
    leftOut: skills.filter(builtIn).map(({ slug }) => slug),
  };
}

export const leftOutLines = (leftOut: string[]) =>
  leftOut.length
    ? [
        `Team skills left out, Zack has its own with this name: ${leftOut.join(", ")}.`,
      ]
    : [];

/** A person's own skills with the name of a team skill, one line each. */
export async function sameNameLines(
  client: SkillSetClient,
  root: string,
  slugs: string[],
) {
  const folders = new Set([dirname(root)]);
  // The folder these programs share beside their own.
  if (client !== "claude-code")
    folders.add(join(homedir(), ".agents", "skills"));
  const lines: string[] = [];
  for (const folder of folders)
    for (const slug of slugs) {
      const path = join(folder, slug, "SKILL.md");
      const own = await readFile(path).catch(() => null);
      if (own)
        lines.push(
          `Your own skill ${path} has the same name as the team skill ${slug}. Rename one of them.`,
        );
    }
  return lines;
}

/** Says when the folder held the team skills of another workspace. */
export function otherWorkspaceLines(
  root: string,
  before: string | null,
  url: string | undefined,
) {
  if (!before || !url) return [];
  const { origin, skills } = JSON.parse(before);
  const names = Object.keys(skills);
  if (origin === url || !names.length) return [];
  return [
    `Replaced the team skills of ${origin} in ${root}: ${names.join(", ")}.`,
  ];
}

export const readTeamLedger = (root: string) =>
  readLocal(join(root, ".zack-skills-ledger.json"));
