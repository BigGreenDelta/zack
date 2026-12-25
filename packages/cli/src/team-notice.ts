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

export async function noteTeamSkills(
  source: TeamSource | null,
  results: SkillSetClientResult[],
) {
  try {
    if (!source?.manifest.skills.length) await rm(receipt(), { force: true });
    else if (results.every(({ state }) => state !== "failed"))
      await saveJson(receipt(), {
        url: source.auth.url,
        skills: signature(source),
      });
  } catch {
    // The skills are in place; only the later hint is lost.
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
