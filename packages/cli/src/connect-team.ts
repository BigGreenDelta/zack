import { join } from "node:path";
import type { Credentials } from "./client.ts";
import { skillClient, skillRoot } from "./connect-harnesses.ts";
import {
  type ConnectLedger,
  readConnectLedger,
  readLocal,
  saveConnectLedger,
  withConnectLock,
} from "./connect-ledger.ts";
import { rmdir } from "./home-fs.ts";
import type { Harness } from "./hook-events.ts";
import { changeSkillSet, type SkillSetClientResult } from "./skill-set.ts";
import {
  applyTeam,
  checkedPath,
  teamBundle,
  teamManifest,
  teamRoot,
} from "./skills-command.ts";
import { noteTeamSkills } from "./team-notice.ts";

/** Team skills get this long; the rest of the setup matters more. */
const teamTimeout = 8_000;

function describe(harness: Harness, result: SkillSetClientResult) {
  const names = result.skills?.length ? ` · ${result.skills.join(", ")}` : "";
  return [
    `${harness} team skills · ${result.error ?? `${result.state}${names} · ${result.path}`}`,
    ...(result.modified ?? []).map(
      (path) => `Kept changed skill file ${path}.`,
    ),
  ];
}

/**
 * The playbooks of the workspace as skills, as `zack skills install --team`
 * does it, for the harnesses connect set up. Only a folder connect filled
 * first goes into its ledger, so `--remove` leaves a person's own install.
 * Never throws: the connection stands without them.
 */
export async function connectTeamSkills(
  credentials: Credentials,
  harnesses: Harness[],
  deadline?: number,
): Promise<string[]> {
  if (!harnesses.length) return [];
  const until = Math.min(
    Date.now() + teamTimeout,
    // Leave the end of the setup time to finish.
    deadline === undefined ? Number.POSITIVE_INFINITY : deadline - 3_000,
  );
  try {
    const signal = AbortSignal.timeout(Math.max(0, until - Date.now()));
    const source = await teamManifest({ ...credentials, signal });
    const owned = (await readConnectLedger())?.teamSkills ?? [];
    if (!source.manifest.skills.length && !owned.length) return [];
    const team = await teamBundle(source);
    return await withConnectLock(async () => {
      const ledger = await readConnectLedger();
      if (!ledger) return [];
      const messages: string[] = [];
      if (!team.only.length) messages.push(...(await removeTeamSkills(ledger)));
      else {
        const results: SkillSetClientResult[] = [];
        for (const harness of harnesses) {
          const client = skillClient(harness);
          try {
            const root =
              harness === "antigravity"
                ? await checkedPath(skillRoot(harness), "zack-team")
                : await teamRoot(client);
            ledger.teamSkills ??= [];
            if (
              !ledger.teamSkills.some((entry) => entry.root === root) &&
              (await readLocal(join(root, ".zack-skills-ledger.json"))) === null
            ) {
              ledger.teamSkills.push({ harness, root });
              await saveConnectLedger(ledger);
            }
            const result = await applyTeam(client, root, team);
            results.push(result);
            messages.push(...describe(harness, result));
          } catch (error) {
            messages.push(
              `${harness} team skills · ${error instanceof Error ? error.message : error}`,
            );
          }
        }
        await noteTeamSkills(source, results);
      }
      await saveConnectLedger(ledger);
      return messages;
    }, until);
  } catch (error) {
    return [
      `Team skills · not installed: ${error instanceof Error ? error.message : error} Zack works without them. Retry with zack skills install --team.`,
    ];
  }
}

/** Removes what connect installed. The caller holds the lock and saves. */
export async function removeTeamSkills(ledger: ConnectLedger) {
  if (!ledger.teamSkills) return [];
  const messages: string[] = [];
  for (const { harness, root } of [...ledger.teamSkills]) {
    const [result] = await changeSkillSet(
      "remove",
      undefined,
      [skillClient(harness)],
      { root },
    );
    for (const path of result.modified ?? [])
      messages.push(`Kept changed skill file ${path}.`);
    for (const path of result.removed ?? [])
      messages.push(`Removed skill file ${path}.`);
    if (result.state === "failed") {
      messages.push(`Could not remove team skills at ${root}.`);
      continue;
    }
    await rmdir(root).catch(() => undefined);
    ledger.teamSkills = ledger.teamSkills.filter(
      (entry) => entry.root !== root,
    );
  }
  if (!ledger.teamSkills.length) {
    delete ledger.teamSkills;
    await noteTeamSkills(null, []);
  }
  return messages;
}
