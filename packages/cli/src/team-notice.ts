import { join } from "node:path";
import {
  directory,
  hookCredentials,
  readJson,
  saveJson,
  withOwnedLock,
} from "./client.ts";
import { rm } from "./home-fs.ts";
import type { SkillSetClientResult } from "./skill-set.ts";
import type { TeamSource } from "./skills-command.ts";
import type { TeamReceipt, TeamRecord } from "./team-folders.ts";

/** Which team skills this machine installed last. Edited files do not matter. */
const receipt = () => join(directory, "team-skills.json");
const readReceipt = (): Promise<TeamReceipt | null> => readJson(receipt());
const signature = ({ manifest }: TeamSource) =>
  manifest.skills.map(({ slug, hash }) => `${slug}:${hash}`).join(" ");

/**
 * The receipt is for the whole computer, with an entry for each folder: what
 * this run installed, and for the others what they had. Returns a line for
 * each folder that has something else now.
 */
export async function noteTeamSkills(
  source: TeamSource | null,
  results: SkillSetClientResult[],
  version?: string,
): Promise<string[]> {
  try {
    // Installs at the same time would each write back what they read. The lock
    // is one of its own: connect holds connect-install.lock here.
    return await withOwnedLock(
      join(directory, "team-skills.lock"),
      () => note(source, results, version),
      Date.now() + 5_000,
    );
  } catch {
    // The skills are in place; only the later hint is lost.
    return [];
  }
}

async function note(
  source: TeamSource | null,
  results: SkillSetClientResult[],
  version?: string,
): Promise<string[]> {
  const { teamFolders, updateCommands } = await import("./team-folders.ts");
  const others = await teamFolders(await readReceipt(), results);
  const folders: Record<string, TeamRecord> = {};
  for (const { path, record } of others) if (record) folders[path] = record;
  const installed = source?.manifest.skills.length ? source : null;
  if (installed)
    for (const { client, path, state } of results)
      if (state !== "failed")
        folders[path] = {
          client,
          url: installed.auth.url,
          skills: signature(installed),
        };
  if (Object.keys(folders).length) await saveJson(receipt(), { folders });
  else await rm(receipt(), { force: true });
  if (!installed || results.some(({ state }) => state === "failed")) return [];
  const { url } = installed.auth;
  return others.flatMap((folder) => {
    const { path, origin } = folder;
    const update = updateCommands([folder]);
    if (origin && origin !== url)
      return `The team skills in ${path} are from ${origin}.${update && ` To replace them with those of ${url}, use ${update}.`}`;
    if (folder.version === version) return [];
    return `The team skills in ${path} have another version.${update && ` Update them with ${update}.`}`;
  });
}

/**
 * One line for the start of a session when installed team skills are old. It
 * is about the workspace of this session: only that one can be asked.
 */
export async function teamSkillsNotice(budget: AbortSignal) {
  const saved = await readReceipt();
  if (!saved) return;
  const signal = AbortSignal.any([budget, AbortSignal.timeout(1_500)]);
  const auth = await hookCredentials(signal);
  if (!auth) return;
  const { teamFolders, updateCommands } = await import("./team-folders.ts");
  const folders = (await teamFolders(saved)).filter(
    ({ record, update }) => update && record?.url === auth.url,
  );
  if (!folders.length) return;
  const { teamManifest } = await import("./skills-command.ts");
  const current = signature(await teamManifest({ ...auth, signal }));
  const old = folders.filter(({ record }) => record?.skills !== current);
  if (!old.length) return;
  const names = [...new Set(old.map(({ harness }) => harness))].join(", ");
  return `The team skills of ${auth.url} for ${names} are out of date. Update them with ${updateCommands(old)}.`;
}
