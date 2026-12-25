import { join } from "node:path";
import { directory, hookCredentials, readJson, saveJson } from "./client.ts";
import { readConnectLedger } from "./connect-ledger.ts";
import { rm } from "./home-fs.ts";
import type { SkillSetClientResult } from "./skill-set.ts";
import type { TeamSource } from "./skills-command.ts";

/** Which team skills this machine installed last. Edited files do not matter. */
const receipt = () => join(directory, "team-skills.json");
const signature = ({ manifest }: TeamSource) =>
  manifest.skills.map(({ slug, hash }) => `${slug}:${hash}`).join(" ");

/**
 * The receipt is for the whole computer, so the folders this run did not touch
 * count too: it stays while they have team skills, and a new one is written
 * only when they have the same version. Returns a line for each that has not.
 */
export async function noteTeamSkills(
  source: TeamSource | null,
  results: SkillSetClientResult[],
  version?: string,
): Promise<string[]> {
  try {
    const { otherTeamFolders } = await import("./team-folders.ts");
    const others = await otherTeamFolders(results);
    if (!source?.manifest.skills.length) {
      if (!others.length) await rm(receipt(), { force: true });
      return [];
    }
    if (results.some(({ state }) => state === "failed")) return [];
    const old = others.filter(
      (folder) =>
        folder.version !== version || folder.origin !== source.auth.url,
    );
    if (!old.length)
      await saveJson(receipt(), {
        url: source.auth.url,
        skills: signature(source),
      });
    return old.map(
      ({ path, update }) =>
        `The team skills in ${path} have another version. Update them with \`${update}\`.`,
    );
  } catch {
    // The skills are in place; only the later hint is lost.
    return [];
  }
}

/** One line for the start of a session when the installed team skills are old. */
export async function teamSkillsNotice(budget: AbortSignal) {
  const installed: { url: string; skills: string } | null = await readJson(
    receipt(),
  );
  if (!installed) return;
  const signal = AbortSignal.any([budget, AbortSignal.timeout(1_500)]);
  const auth = await hookCredentials(signal);
  if (installed.url !== auth?.url) return;
  const { teamManifest } = await import("./skills-command.ts");
  if (signature(await teamManifest({ ...auth, signal })) === installed.skills)
    return;
  // Only connect knows the folder of Antigravity.
  const connect = (await readConnectLedger())?.teamSkills?.some(
    ({ harness }) => harness === "antigravity",
  );
  return `The team skills on this computer are out of date. Update them with \`${connect ? "zack connect" : "zack skills install --team"}\`.`;
}
