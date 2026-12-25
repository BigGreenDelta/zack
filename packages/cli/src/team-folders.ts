import { lstat, realpath } from "node:fs/promises";
import { join, sep } from "node:path";
import { profile } from "./client.ts";
import { skillClient, skillRoot } from "./connect-harnesses.ts";
import { readConnectLedger } from "./connect-ledger.ts";
import type { Harness } from "./hook-events.ts";
import {
  type SkillSetClient,
  type SkillSetClientResult,
  skillSetClients,
  skillsRootFor,
} from "./skill-set.ts";
import { readTeamLedger } from "./team-names.ts";

/** What was installed last in one folder. */
export type TeamRecord = {
  client: SkillSetClient;
  url: string;
  skills: string;
};
/** By folder. An earlier version kept one `url` and `skills` for all. */
export type TeamReceipt = {
  folders?: Record<string, TeamRecord>;
  url?: string;
  skills?: string;
};

type TeamFolder = {
  path: string;
  harness: Harness;
  update?: Update;
  record?: TeamRecord;
  origin?: string;
  version?: string;
};
type Update = { start: string; client?: SkillSetClient };

/** The variable that moves a program's folder, and the skills below it. */
const homes: Partial<Record<SkillSetClient, [string, string]>> = {
  "claude-code": ["CLAUDE_CONFIG_DIR", "skills"],
  codex: ["CODEX_HOME", "skills"],
  gemini: ["GEMINI_CLI_HOME", join(".gemini", "skills")],
};
const shell = (value: string) =>
  process.platform === "win32"
    ? `'${value.replaceAll("'", "''")}'`
    : `'${value.replaceAll("'", "'\\''")}'`;
const real = (root: string) =>
  realpath(join(root, "zack-team")).catch(() => null);

/**
 * The command that updates this very folder. Where the program's variable is
 * set, or no longer leads here, the command brings its own value.
 */
async function updateOf(
  client: SkillSetClient,
  path: string,
): Promise<Update | undefined> {
  const zack = `zack ${profile() === "default" ? "" : `--profile ${profile()} `}`;
  // Only connect knows the folder of Antigravity.
  if (path === (await real(skillRoot("antigravity"))))
    return { start: `${zack}connect` };
  const start = `${zack}skills install --team`;
  const here = path === (await real(await skillsRootFor(client)));
  const [name, below] = homes[client] ?? [];
  if (here && !(name && process.env[name])) return { start, client };
  const end = `${sep}${below}${sep}zack-team`;
  if (!name || !path.endsWith(end)) return here ? { start, client } : undefined;
  const value = shell(path.slice(0, -end.length));
  return {
    start:
      process.platform === "win32"
        ? `$env:${name} = ${value}; ${start}`
        : `${name}=${value} ${start}`,
    client,
  };
}

/** The commands that update these folders, as few as possible. */
export function updateCommands(folders: TeamFolder[]) {
  const commands = new Map<string, Set<string>>();
  for (const { update } of folders) {
    if (!update) continue;
    const clients = commands.get(update.start) ?? new Set();
    if (update.client) clients.add(` --client ${update.client}`);
    commands.set(update.start, clients);
  }
  return [...commands]
    .map(([start, clients]) => `\`${start}${[...clients].join("")}\``)
    .join(" and ");
}

/**
 * Folders on this computer that hold team skills, without those this run
 * changed. A link is left out: Zack does not install through one.
 */
export async function teamFolders(
  receipt: TeamReceipt | null,
  results: SkillSetClientResult[] = [],
) {
  const done = new Set(
    results.filter(({ state }) => state !== "failed").map(({ path }) => path),
  );
  const roots = new Map<string, Harness>();
  for (const client of skillSetClients)
    roots.set(join(await skillsRootFor(client), "zack-team"), client);
  for (const { root, harness } of (await readConnectLedger())?.teamSkills ?? [])
    if (!roots.has(root)) roots.set(root, harness);
  for (const [root, { client }] of Object.entries(receipt?.folders ?? {}))
    if (!roots.has(root)) roots.set(root, client);
  const folders: TeamFolder[] = [];
  for (const [root, harness] of roots) {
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
    const client = skillClient(harness);
    const { url, skills } = receipt ?? {};
    folders.push({
      path,
      harness,
      update: await updateOf(client, path),
      record: receipt?.folders
        ? receipt.folders[path]
        : url && skills !== undefined && url === tracked.origin
          ? { client, url, skills }
          : undefined,
      origin: tracked.origin,
      version: tracked.version,
    });
  }
  return folders;
}
