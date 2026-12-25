import { lstat, realpath } from "node:fs/promises";
import { join } from "node:path";
import { readConnectLedger } from "./connect-ledger.ts";
import {
  type SkillSetClientResult,
  skillSetClients,
  skillsRootFor,
} from "./skill-set.ts";
import { readTeamLedger } from "./team-names.ts";

type TeamFolder = {
  path: string;
  update: string;
  origin?: string;
  version?: string;
};

/**
 * Folders on this computer that hold team skills, without those this run
 * changed. A link is left out: Zack does not install through one.
 */
export async function otherTeamFolders(results: SkillSetClientResult[]) {
  const done = new Set(
    results.filter(({ state }) => state !== "failed").map(({ path }) => path),
  );
  const roots = new Map<string, string>();
  for (const client of skillSetClients)
    roots.set(
      join(await skillsRootFor(client), "zack-team"),
      `zack skills install --team --client ${client}`,
    );
  for (const { root } of (await readConnectLedger())?.teamSkills ?? [])
    if (!roots.has(root)) roots.set(root, "zack connect");
  const folders: TeamFolder[] = [];
  for (const [root, update] of roots) {
    const info = await lstat(root).catch(() => null);
    if (!info?.isDirectory()) continue;
    const path = await realpath(root);
    if (done.has(path)) continue;
    done.add(path);
    const ledger = await readTeamLedger(path);
    if (ledger === null) continue;
    let tracked: { origin?: string; version?: string } = {};
    try {
      tracked = JSON.parse(ledger);
    } catch {
      // Not readable, so not known to be current.
    }
    folders.push({
      path,
      update,
      origin: tracked.origin,
      version: tracked.version,
    });
  }
  return folders;
}
