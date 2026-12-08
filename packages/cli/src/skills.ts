import { createHash, randomUUID } from "node:crypto";
import {
  lstat,
  mkdir,
  mkdtemp,
  readdir,
  readFile,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fetchApi } from "./client.ts";

const roots = {
  "claude-code": ".claude/skills",
  codex: ".agents/skills",
  cursor: ".cursor/skills",
};
export const skillClients = Object.keys(roots) as (keyof typeof roots)[];
const marker = ".zack-skill.json";
const fileName = /^(?:SKILL\.md|references\/[a-z][a-z0-9-]*\.md)$/;
const versionPattern = /^[a-zA-Z0-9.+-]+\.[a-f0-9]{64}$/;
type Bundle = { version: string; files: Record<string, string> };

function digest(files: Bundle["files"]) {
  const sorted = Object.fromEntries(
    Object.keys(files)
      .sort()
      .map((file) => [file, files[file]]),
  );
  return createHash("sha256").update(JSON.stringify(sorted)).digest("hex");
}

async function remoteBundle(url: string): Promise<Bundle> {
  const response = await fetchApi(url, "/skills/zack/manifest.json");
  if (!response.ok)
    throw new Error(
      `The Zack skill bundle is unavailable (HTTP ${response.status}).`,
    );
  const bundle = await response.json();
  if (
    !bundle ||
    typeof bundle.version !== "string" ||
    !versionPattern.test(bundle.version) ||
    !bundle.files ||
    typeof bundle.files["SKILL.md"] !== "string" ||
    Object.entries(bundle.files).some(
      ([file, contents]) =>
        !fileName.test(file) || typeof contents !== "string",
    ) ||
    !bundle.version.endsWith(`.${digest(bundle.files)}`)
  )
    throw new Error("The server returned an invalid Zack skill bundle.");
  return bundle;
}

async function entries(path: string) {
  try {
    if (!(await lstat(path)).isDirectory()) return null;
    return await readdir(path, { withFileTypes: true });
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return undefined;
    throw error;
  }
}
async function installed(path: string) {
  const found = await entries(path);
  if (found === undefined) return { state: "missing" } as const;
  const unmanaged = { state: "unmanaged" } as const;
  if (!found?.some((entry) => entry.name === marker && entry.isFile()))
    return unmanaged;
  const markerText = await readFile(join(path, marker), "utf8");
  let metadata: { origin?: string; version?: string };
  try {
    metadata = JSON.parse(markerText);
  } catch {
    return unmanaged;
  }
  if (
    !metadata?.origin ||
    typeof metadata.version !== "string" ||
    !versionPattern.test(metadata.version)
  )
    return unmanaged;
  const files: Bundle["files"] = {};
  for (const entry of found) {
    if (entry.name === marker) continue;
    if (entry.name === "references" && entry.isDirectory()) {
      const refs = await entries(join(path, "references"));
      if (!refs?.length) return unmanaged;
      for (const ref of refs) {
        const name = `references/${ref.name}`;
        if (!ref.isFile() || !fileName.test(name)) return unmanaged;
        files[name] = await readFile(join(path, name), "utf8");
      }
    } else if (entry.name === "SKILL.md" && entry.isFile()) {
      files[entry.name] = await readFile(join(path, entry.name), "utf8");
    } else return unmanaged;
  }
  if (!files["SKILL.md"] || !metadata.version.endsWith(`.${digest(files)}`))
    return unmanaged;
  return {
    state: "managed",
    origin: metadata.origin,
    version: metadata.version,
  } as const;
}
const location = (client: keyof typeof roots) =>
  join(homedir(), roots[client], "zack");

export async function inspectSkills(url: string) {
  const bundle = await remoteBundle(url);
  return Promise.all(
    skillClients.map(async (client) => {
      const local = await installed(location(client));
      const state =
        local.state !== "managed"
          ? local.state
          : local.origin !== url
            ? "other host"
            : local.version === bundle.version
              ? "current"
              : "outdated";
      return { client, state };
    }),
  );
}

export async function changeSkills(
  action: "install" | "update" | "remove",
  url: string | undefined,
  clients: readonly (keyof typeof roots)[],
) {
  const bundle = action === "remove" || !url ? null : await remoteBundle(url);
  return Promise.all(
    clients.map(async (client) => {
      const path = location(client);
      const parent = dirname(path);
      if (!bundle && action !== "remove")
        throw new Error("Set ZACK_URL or sign in first.");
      if (action === "remove" && (await installed(path)).state === "missing")
        return { client, path, state: "missing" };
      await mkdir(parent, { recursive: true });
      const lock = join(parent, ".zack-skill.lock");
      await mkdir(lock);
      try {
        const local = await installed(path);
        if (local.state === "unmanaged")
          throw new Error(
            `${path} contains a local or edited skill. Move it before managing Zack skills.`,
          );
        if (local.state === "managed" && url && local.origin !== url)
          throw new Error(
            `${path} is managed by another Zack host. Remove it before switching hosts.`,
          );
        if (!bundle) {
          if (local.state === "managed") await rm(path, { recursive: true });
          return {
            client,
            path,
            state: local.state === "managed" ? "removed" : "missing",
          };
        }
        if (local.state === "managed" && local.version === bundle.version)
          return { client, path, state: "current" };
        const stage = await mkdtemp(join(parent, ".zack-stage-"));
        const backup = join(parent, `.zack-backup-${randomUUID()}`);
        try {
          for (const [file, contents] of Object.entries(bundle.files)) {
            const target = join(stage, file);
            await mkdir(dirname(target), { recursive: true });
            await writeFile(target, contents, { flag: "wx" });
          }
          await writeFile(
            join(stage, marker),
            JSON.stringify({ origin: url, version: bundle.version }),
          );
          if (local.state === "managed") await rename(path, backup);
          try {
            await rename(stage, path);
          } catch (error) {
            if (local.state === "managed") await rename(backup, path);
            throw error;
          }
          await rm(backup, { recursive: true, force: true });
        } finally {
          await rm(stage, { recursive: true, force: true });
        }
        return {
          client,
          path,
          state: local.state === "managed" ? "updated" : "installed",
        };
      } finally {
        await rm(lock, { recursive: true });
      }
    }),
  );
}
