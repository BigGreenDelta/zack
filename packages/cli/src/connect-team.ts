import { stat } from "node:fs/promises";
import { dirname } from "node:path";
import type { Credentials } from "./client.ts";
import { skillClient, skillRoot } from "./connect-harnesses.ts";
import {
  type ConnectLedger,
  readConnectLedger,
  saveConnectLedger,
  withConnectLock,
} from "./connect-ledger.ts";
import { rmdir } from "./home-fs.ts";
import type { Harness } from "./hook-events.ts";
import { changeSkillSet, type SkillSetClientResult } from "./skill-set.ts";
import {
  applyTeam,
  checkedPath,
  type TeamResult,
  teamBundle,
  teamManifest,
  teamRoot,
} from "./skills-command.ts";
import { leftOutLines, readTeamLedger } from "./team-names.ts";
import { noteTeamSkills } from "./team-notice.ts";

/** Team skills get this long; the rest of the setup matters more. */
const teamTimeout = 8_000;

function describe(harness: Harness, result: TeamResult) {
  const names = result.skills?.length ? ` · ${result.skills.join(", ")}` : "";
  return [
    `${harness} team skills · ${result.error ?? `${result.state}${names} · ${result.path}`}`,
    ...(result.modified ?? []).map(
      (path) => `Kept changed skill file ${path}.`,
    ),
    ...result.notes,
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
    const leftOut = leftOutLines(source.leftOut);
    if (!source.manifest.skills.length && !owned.length) return leftOut;
    const team = await teamBundle(source);
    return await withConnectLock(async () => {
      const ledger = await readConnectLedger();
      if (!ledger) return [];
      const messages = leftOut;
      if (!team.only.length) messages.push(...(await removeTeamSkills(ledger)));
      else {
        // A program that is gone from this computer loses its folder.
        messages.push(
          ...(await removeTeamSkills(
            ledger,
            ({ harness }) => !harnesses.includes(harness),
          )),
        );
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
              (await readTeamLedger(root)) === null
            ) {
              ledger.teamSkills.push({ harness, root });
              await saveConnectLedger(ledger);
            }
            const result = await applyTeam(client, root, team);
            results.push(result);
            messages.push(...describe(harness, result));
          } catch (error) {
            // Counts as failed, so the receipt does not call this folder current.
            const reason = error instanceof Error ? error.message : `${error}`;
            results.push({ client, path: "", state: "failed", error: reason });
            messages.push(`${harness} team skills · ${reason}`);
          }
        }
        messages.push(
          ...(await noteTeamSkills(source, results, team.bundle.version)),
        );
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
export async function removeTeamSkills(
  ledger: ConnectLedger,
  include: (entry: { harness: Harness }) => boolean = () => true,
) {
  if (!ledger.teamSkills) return [];
  const messages: string[] = [];
  for (const { harness, root } of ledger.teamSkills.filter(include)) {
    try {
      await checkedPath(dirname(root), "zack-team");
    } catch (error) {
      messages.push(
        `${harness} team skills · ${error instanceof Error ? error.message : error}`,
      );
      continue;
    }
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
    // The program's folder may only be away for a while: still ours when back.
    if (
      result.state === "missing" &&
      !(await stat(dirname(root)).catch(() => null))
    )
      continue;
    await rmdir(root).catch(() => undefined);
    ledger.teamSkills = ledger.teamSkills.filter(
      (entry) => entry.root !== root,
    );
  }
  if (!ledger.teamSkills.length) delete ledger.teamSkills;
  await noteTeamSkills(null, []);
  return messages;
}
