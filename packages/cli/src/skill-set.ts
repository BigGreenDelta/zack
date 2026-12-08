import { createHash, randomUUID } from "node:crypto";
import {
  lstat,
  mkdir,
  readdir,
  readFile,
  rename,
  rm,
  writeFile,
} from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import { fetchApi } from "./client.ts";

export type SkillSetClient = "claude-code" | "codex" | "cursor" | "gemini";

export const skillSetClients: readonly SkillSetClient[] = [
  "claude-code",
  "codex",
  "cursor",
  "gemini",
];

const ledgerFile = ".zack-skills-ledger.json";
const legacyMarker = ".zack-skill.json";
const skillNamePattern = /^[a-z][a-z0-9-]*$/;
const fileNamePattern = /^(?:SKILL\.md|references\/[a-z][a-z0-9-]*\.md)$/;
const versionPattern = /^[a-zA-Z0-9.+-]+\.[a-f0-9]{64}$/;

export type RemoteSkillEntry = {
  name: string;
  description: string;
  files: Record<string, string>;
};

export type RemotePromptEntry = {
  name: string;
  title: string;
  whenToUse: string;
  markdown: string;
};

export type RemoteSkillSet = {
  version: string;
  skills: Record<string, RemoteSkillEntry>;
  prompts: Record<string, RemotePromptEntry>;
};

export type SkillLedger = {
  schema: 1;
  origin: string;
  version: string;
  only: string[] | null;
  skills: Record<string, Record<string, string>>;
};

export type SkillSetOptions = {
  only?: readonly string[];
};

export type SkillSetClientResult = {
  client: SkillSetClient;
  path: string;
  state:
    | "installed"
    | "updated"
    | "current"
    | "removed"
    | "missing"
    | "modified"
    | "failed";
  skills?: string[];
  installed?: string[];
  updated?: string[];
  removed?: string[];
  modified?: string[];
  files?: string[];
  error?: string;
};

function sha256(text: string) {
  return createHash("sha256").update(text).digest("hex");
}

function legacyDigest(files: Record<string, string>) {
  const sorted = Object.fromEntries(
    Object.keys(files)
      .sort()
      .map((file) => [file, files[file]]),
  );
  return sha256(JSON.stringify(sorted));
}

export function computeSkillSetDigest(
  skills: Record<string, { files: Record<string, string> }>,
  prompts: Record<string, { markdown: string }> = {},
) {
  const flat: Record<string, string> = {};
  for (const name of Object.keys(skills).sort()) {
    const files = skills[name].files;
    for (const file of Object.keys(files).sort()) {
      flat[`skills/${name}/${file}`] = files[file];
    }
  }
  for (const name of Object.keys(prompts).sort()) {
    flat[`prompts/${name}.md`] = prompts[name].markdown;
  }
  return sha256(JSON.stringify(flat));
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function validateSkillFiles(files: unknown): files is Record<string, string> {
  if (!isPlainObject(files) || typeof files["SKILL.md"] !== "string")
    return false;
  return Object.entries(files).every(
    ([file, contents]) =>
      fileNamePattern.test(file) && typeof contents === "string",
  );
}

export async function remoteSkillSet(url: string): Promise<RemoteSkillSet> {
  const response = await fetchApi(url, "/skills/manifest.json");
  if (response.status === 404) {
    // Fall back to the single-skill bundle on older Zack servers.
    const legacy = await fetchApi(url, "/skills/zack/manifest.json");
    if (!legacy.ok)
      throw new Error(
        `The Zack skill bundle is unavailable (HTTP ${legacy.status}).`,
      );
    const body = await legacy.json();
    if (
      !isPlainObject(body) ||
      typeof body.version !== "string" ||
      !versionPattern.test(body.version) ||
      !validateSkillFiles(body.files) ||
      !body.version.endsWith(`.${legacyDigest(body.files)}`)
    )
      throw new Error("The server returned an invalid Zack skill bundle.");
    return {
      version: body.version,
      skills: {
        zack: { name: "zack", description: "", files: body.files },
      },
      prompts: {},
    };
  }
  if (!response.ok)
    throw new Error(
      `The Zack skill bundle is unavailable (HTTP ${response.status}).`,
    );
  const bundle = await response.json();
  if (
    !isPlainObject(bundle) ||
    typeof bundle.version !== "string" ||
    !versionPattern.test(bundle.version) ||
    !isPlainObject(bundle.skills) ||
    !isPlainObject(bundle.skills.zack)
  )
    throw new Error("The server returned an invalid Zack skill bundle.");

  const skills: Record<string, RemoteSkillEntry> = {};
  for (const [name, entry] of Object.entries(bundle.skills)) {
    if (
      !skillNamePattern.test(name) ||
      !isPlainObject(entry) ||
      typeof entry.name !== "string" ||
      typeof entry.description !== "string" ||
      !validateSkillFiles(entry.files)
    )
      throw new Error("The server returned an invalid Zack skill bundle.");
    skills[name] = {
      name: entry.name,
      description: entry.description,
      files: entry.files,
    };
  }

  const prompts: Record<string, RemotePromptEntry> = {};
  if (bundle.prompts !== undefined) {
    if (!isPlainObject(bundle.prompts))
      throw new Error("The server returned an invalid Zack skill bundle.");
    for (const [name, entry] of Object.entries(bundle.prompts)) {
      if (
        !skillNamePattern.test(name) ||
        !isPlainObject(entry) ||
        typeof entry.name !== "string" ||
        typeof entry.title !== "string" ||
        typeof entry.whenToUse !== "string" ||
        typeof entry.markdown !== "string"
      )
        throw new Error("The server returned an invalid Zack skill bundle.");
      prompts[name] = {
        name: entry.name,
        title: entry.title,
        whenToUse: entry.whenToUse,
        markdown: entry.markdown,
      };
    }
  }

  const expectedDigest = computeSkillSetDigest(skills, prompts);
  if (!bundle.version.endsWith(`.${expectedDigest}`))
    throw new Error("The server returned an invalid Zack skill bundle.");

  return { version: bundle.version, skills, prompts };
}

async function statOrNull(path: string) {
  try {
    return await lstat(path);
  } catch (error) {
    if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
    throw error;
  }
}

async function readRegularFile(
  path: string,
): Promise<
  | { kind: "missing" }
  | { kind: "other" }
  | { kind: "file"; text: string; hash: string }
> {
  const info = await statOrNull(path);
  if (!info) return { kind: "missing" };
  if (!info.isFile()) return { kind: "other" };
  const text = await readFile(path, "utf8");
  return { kind: "file", text, hash: sha256(text) };
}

async function writeAtomic(path: string, contents: string) {
  await mkdir(dirname(path), { recursive: true });
  const temp = `${path}.${randomUUID()}.tmp`;
  try {
    await writeFile(temp, contents, { flag: "wx" });
    await rename(temp, path);
  } finally {
    await rm(temp, { force: true });
  }
}

async function pruneEmptyDirs(dir: string, stopAt: string) {
  let current = dir;
  while (current !== stopAt && current.startsWith(`${stopAt}`)) {
    const info = await statOrNull(current);
    if (!info?.isDirectory()) break;
    const items = await readdir(current);
    if (items.length > 0) break;
    await rm(current, { recursive: true });
    const parent = dirname(current);
    if (parent === current) break;
    current = parent;
  }
}

export async function skillsRootFor(client: SkillSetClient): Promise<string> {
  const home = homedir();
  if (client === "claude-code") {
    return join(
      process.env.CLAUDE_CONFIG_DIR || join(home, ".claude"),
      "skills",
    );
  }
  if (client === "codex") {
    if (process.env.CODEX_HOME) return join(process.env.CODEX_HOME, "skills");
    const preferred = join(home, ".codex", "skills");
    if (
      (await statOrNull(join(preferred, ledgerFile))) ||
      (await statOrNull(join(preferred, "zack")))
    )
      return preferred;
    const legacy = join(home, ".agents", "skills");
    if (
      (await statOrNull(join(legacy, ledgerFile))) ||
      (await statOrNull(join(legacy, "zack")))
    )
      return legacy;
    return preferred;
  }
  if (client === "gemini") {
    return join(process.env.GEMINI_CLI_HOME || home, ".gemini", "skills");
  }
  return join(home, ".cursor", "skills");
}

async function readLedger(root: string): Promise<SkillLedger | null> {
  const entry = await readRegularFile(join(root, ledgerFile));
  if (entry.kind !== "file") return null;
  let parsed: unknown;
  try {
    parsed = JSON.parse(entry.text);
  } catch {
    throw new Error(
      `The Zack skill ledger at ${join(root, ledgerFile)} is corrupted. Fix or remove it before retrying.`,
    );
  }
  if (
    !isPlainObject(parsed) ||
    parsed.schema !== 1 ||
    typeof parsed.origin !== "string" ||
    typeof parsed.version !== "string" ||
    !isPlainObject(parsed.skills)
  )
    throw new Error(
      `The Zack skill ledger at ${join(root, ledgerFile)} is invalid. Fix or remove it before retrying.`,
    );
  const skills: Record<string, Record<string, string>> = {};
  for (const [name, files] of Object.entries(parsed.skills)) {
    if (!skillNamePattern.test(name) || !isPlainObject(files))
      throw new Error(
        `The Zack skill ledger at ${join(root, ledgerFile)} has an invalid entry.`,
      );
    const hashes: Record<string, string> = {};
    for (const [file, hash] of Object.entries(files)) {
      if (!fileNamePattern.test(file) || typeof hash !== "string")
        throw new Error(
          `The Zack skill ledger at ${join(root, ledgerFile)} has an invalid file hash.`,
        );
      hashes[file] = hash;
    }
    skills[name] = hashes;
  }
  const only = Array.isArray(parsed.only)
    ? parsed.only.filter((item): item is string => typeof item === "string")
    : null;
  return {
    schema: 1,
    origin: parsed.origin,
    version: parsed.version,
    only,
    skills,
  };
}

async function readLegacyInstall(root: string): Promise<{
  state: "missing" | "unmanaged" | "managed";
  ledger?: SkillLedger;
}> {
  const zackDir = join(root, "zack");
  const dirInfo = await statOrNull(zackDir);
  if (!dirInfo) return { state: "missing" };
  if (!dirInfo.isDirectory()) return { state: "unmanaged" };
  const marker = await readRegularFile(join(zackDir, legacyMarker));
  if (marker.kind !== "file") return { state: "unmanaged" };
  let meta: { origin?: string; version?: string };
  try {
    meta = JSON.parse(marker.text);
  } catch {
    return { state: "unmanaged" };
  }
  if (
    typeof meta?.origin !== "string" ||
    typeof meta?.version !== "string" ||
    !versionPattern.test(meta.version)
  )
    return { state: "unmanaged" };

  const files: Record<string, string> = {};
  const hashes: Record<string, string> = {};
  const entries = await readdir(zackDir, { withFileTypes: true });
  for (const entry of entries) {
    if (entry.name === legacyMarker) continue;
    if (entry.name === "SKILL.md" && entry.isFile()) {
      const text = await readFile(join(zackDir, entry.name), "utf8");
      files[entry.name] = text;
      hashes[entry.name] = sha256(text);
    } else if (entry.name === "references" && entry.isDirectory()) {
      const refs = await readdir(join(zackDir, "references"), {
        withFileTypes: true,
      });
      for (const ref of refs) {
        const rel = `references/${ref.name}`;
        if (!ref.isFile() || !fileNamePattern.test(rel))
          return { state: "unmanaged" };
        const text = await readFile(join(zackDir, rel), "utf8");
        files[rel] = text;
        hashes[rel] = sha256(text);
      }
    } else {
      return { state: "unmanaged" };
    }
  }
  if (!files["SKILL.md"] || !meta.version.endsWith(`.${legacyDigest(files)}`))
    return { state: "unmanaged" };
  return {
    state: "managed",
    ledger: {
      schema: 1,
      origin: meta.origin,
      version: meta.version,
      only: null,
      skills: { zack: hashes },
    },
  };
}

function resolveSelection(
  action: "install" | "update",
  bundle: RemoteSkillSet,
  existing: SkillLedger | null,
  only: readonly string[] | undefined,
): { targetSkills: string[]; savedOnly: string[] | null } {
  const available = Object.keys(bundle.skills).sort();
  if (only && only.length > 0) {
    const requested = [...new Set(only)];
    const unknown = requested.filter(
      (name) => !Object.hasOwn(bundle.skills, name),
    );
    if (unknown.length > 0)
      throw new Error(
        `Unknown skill(s): ${unknown.join(", ")}. Available skills: ${available.join(", ")}.`,
      );
    if (action === "update" && existing) {
      return { targetSkills: requested, savedOnly: existing.only };
    }
    return { targetSkills: requested, savedOnly: requested };
  }
  if (action === "update" && existing?.only && existing.only.length > 0) {
    const kept = existing.only.filter((name) =>
      Object.hasOwn(bundle.skills, name),
    );
    return { targetSkills: kept, savedOnly: kept };
  }
  return { targetSkills: available, savedOnly: null };
}

export async function inspectSkillSet(
  url: string,
  clients: readonly SkillSetClient[] = skillSetClients,
) {
  const bundle = await remoteSkillSet(url);
  return Promise.all(
    clients.map(async (client) => {
      const root = await skillsRootFor(client);
      let ledger: SkillLedger | null;
      try {
        ledger = await readLedger(root);
      } catch {
        return { client, state: "unmanaged" as const };
      }
      if (!ledger) {
        const legacy = await readLegacyInstall(root);
        if (legacy.state === "missing")
          return { client, state: "missing" as const };
        if (legacy.state === "unmanaged")
          return { client, state: "unmanaged" as const };
        ledger = legacy.ledger ?? null;
      }
      if (!ledger) return { client, state: "missing" as const };
      if (ledger.origin !== url)
        return { client, state: "other host" as const };

      const desiredNames =
        ledger.only && ledger.only.length > 0
          ? ledger.only.filter((name) => Object.hasOwn(bundle.skills, name))
          : Object.keys(bundle.skills).sort();

      let modified = false;
      let outdated = false;

      // Check every tracked file for local modifications or stale skills left behind.
      for (const [skillName, files] of Object.entries(ledger.skills)) {
        const inSet = Object.hasOwn(bundle.skills, skillName);
        if (!inSet) outdated = true;
        for (const [rel, trackedHash] of Object.entries(files)) {
          const onDisk = await readRegularFile(join(root, skillName, rel));
          if (onDisk.kind === "missing") {
            if (inSet) outdated = true;
          } else if (onDisk.kind === "other" || onDisk.hash !== trackedHash) {
            modified = true;
          } else if (
            inSet &&
            (!Object.hasOwn(bundle.skills[skillName].files, rel) ||
              sha256(bundle.skills[skillName].files[rel]) !== trackedHash)
          ) {
            outdated = true;
          }
        }
      }

      // Check every desired skill/file is present and matches current bundle.
      for (const skillName of desiredNames) {
        const expectedFiles = bundle.skills[skillName].files;
        for (const [rel, contents] of Object.entries(expectedFiles)) {
          const tracked = ledger.skills[skillName]?.[rel];
          const expectedHash = sha256(contents);
          if (!tracked) {
            const onDisk = await readRegularFile(join(root, skillName, rel));
            if (onDisk.kind === "missing") outdated = true;
            else if (onDisk.kind === "other" || onDisk.hash !== expectedHash)
              modified = true;
            else outdated = true;
          } else if (tracked !== expectedHash) {
            const onDisk = await readRegularFile(join(root, skillName, rel));
            if (
              onDisk.kind === "missing" ||
              (onDisk.kind === "file" && onDisk.hash === tracked)
            )
              outdated = true;
            else modified = true;
          }
        }
      }

      if (outdated) return { client, state: "outdated" as const };
      if (modified) return { client, state: "modified" as const };
      return { client, state: "current" as const };
    }),
  );
}

export async function listSkillSet(
  url: string,
  clients: readonly SkillSetClient[] = skillSetClients,
) {
  const bundle = await remoteSkillSet(url);
  const clientStates = await inspectSkillSet(url, clients);
  return {
    version: bundle.version,
    skills: Object.values(bundle.skills)
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((entry) => ({
        name: entry.name,
        description: entry.description,
        bytes: Buffer.byteLength(entry.files["SKILL.md"], "utf8"),
        files: Object.keys(entry.files).sort(),
      })),
    prompts: Object.values(bundle.prompts)
      .sort((a, b) => a.name.localeCompare(b.name))
      .map((entry) => ({
        name: entry.name,
        title: entry.title,
        whenToUse: entry.whenToUse,
        bytes: Buffer.byteLength(entry.markdown, "utf8"),
      })),
    clients: clientStates,
  };
}

export async function changeSkillSet(
  action: "install" | "update" | "remove" | "uninstall",
  url: string | undefined,
  clients: readonly SkillSetClient[],
  options: SkillSetOptions = {},
): Promise<SkillSetClientResult[]> {
  const removing = action === "remove" || action === "uninstall";
  const bundleRequest =
    removing || !url ? Promise.resolve(null) : remoteSkillSet(url);

  return Promise.all(
    clients.map(async (client): Promise<SkillSetClientResult> => {
      let root = await skillsRootFor(client);
      try {
        const bundle = await bundleRequest;
        root = await skillsRootFor(client);
        if (!bundle && !removing)
          throw new Error("Set ZACK_URL or sign in first.");
        if (removing && !(await statOrNull(root)))
          return { client, path: root, state: "missing" };

        await mkdir(root, { recursive: true });
        const lock = join(root, ".zack-skill.lock");
        try {
          await mkdir(lock);
        } catch (error) {
          if ((error as NodeJS.ErrnoException).code === "EEXIST")
            throw new Error(
              `Another skill command holds ${lock}. If it stopped, remove that empty lock directory and retry.`,
            );
          throw error;
        }

        try {
          let existing = await readLedger(root);
          let migratedLegacy = false;
          if (!existing) {
            const legacy = await readLegacyInstall(root);
            if (legacy.state === "managed" && legacy.ledger) {
              existing = legacy.ledger;
              migratedLegacy = true;
            }
          }

          if (existing && url && existing.origin !== url) {
            throw new Error(
              `${root} belongs to ${existing.origin}. Run ZACK_URL=${existing.origin} zack skills uninstall --client ${client} before switching hosts.`,
            );
          }

          const installedPaths: string[] = [];
          const updatedPaths: string[] = [];
          const removedPaths: string[] = [];
          const modifiedPaths: string[] = [];

          if (removing) {
            if (!existing) {
              return { client, path: root, state: "missing" };
            }
            const targets =
              options.only && options.only.length > 0
                ? [...new Set(options.only)]
                : Object.keys(existing.skills);
            const nextSkills: Record<string, Record<string, string>> = {};
            for (const [skillName, files] of Object.entries(existing.skills)) {
              if (!targets.includes(skillName)) {
                nextSkills[skillName] = { ...files };
                continue;
              }
              for (const [rel, trackedHash] of Object.entries(files)) {
                const filePath = join(root, skillName, rel);
                const onDisk = await readRegularFile(filePath);
                if (onDisk.kind === "missing") continue;
                if (onDisk.kind === "file" && onDisk.hash === trackedHash) {
                  await rm(filePath, { force: true });
                  removedPaths.push(filePath);
                } else {
                  modifiedPaths.push(filePath);
                }
              }
              if (migratedLegacy && skillName === "zack") {
                await rm(join(root, "zack", legacyMarker), { force: true });
              }
              await pruneEmptyDirs(join(root, skillName, "references"), root);
              await pruneEmptyDirs(join(root, skillName), root);
            }
            const remainingNames = Object.keys(nextSkills);
            if (remainingNames.length === 0) {
              await rm(join(root, ledgerFile), { force: true });
            } else {
              const nextOnly = existing.only
                ? existing.only.filter((name) => remainingNames.includes(name))
                : null;
              await writeAtomic(
                join(root, ledgerFile),
                `${JSON.stringify(
                  {
                    schema: 1,
                    origin: existing.origin,
                    version: existing.version,
                    only: nextOnly && nextOnly.length > 0 ? nextOnly : null,
                    skills: nextSkills,
                  } satisfies SkillLedger,
                  null,
                  2,
                )}\n`,
              );
            }
            return {
              client,
              path: root,
              state:
                removedPaths.length > 0
                  ? "removed"
                  : modifiedPaths.length > 0
                    ? "modified"
                    : "missing",
              removed: removedPaths,
              modified: modifiedPaths,
            };
          }

          if (!bundle || !url)
            throw new Error("Set ZACK_URL or sign in first.");

          const { targetSkills, savedOnly } = resolveSelection(
            action === "update" ? "update" : "install",
            bundle,
            existing,
            options.only,
          );

          const nextSkills: Record<string, Record<string, string>> = {};
          const preserveUntargeted =
            action === "update" && options.only && options.only.length > 0;

          // Keep tracked skills untouched when running `update --only`.
          if (preserveUntargeted && existing) {
            for (const [skillName, files] of Object.entries(existing.skills)) {
              if (!targetSkills.includes(skillName)) {
                nextSkills[skillName] = { ...files };
              }
            }
          }

          // Reconcile every target skill from the server bundle.
          for (const skillName of targetSkills) {
            const entry = bundle.skills[skillName];
            const prevFiles = existing?.skills[skillName] ?? {};
            const nextFiles: Record<string, string> = {};

            for (const [rel, contents] of Object.entries(entry.files)) {
              const filePath = join(root, skillName, rel);
              const nextHash = sha256(contents);
              const trackedHash = prevFiles[rel];
              const onDisk = await readRegularFile(filePath);

              if (onDisk.kind === "missing") {
                await writeAtomic(filePath, contents);
                nextFiles[rel] = nextHash;
                if (trackedHash) updatedPaths.push(filePath);
                else installedPaths.push(filePath);
              } else if (onDisk.kind === "other") {
                modifiedPaths.push(filePath);
                if (trackedHash) nextFiles[rel] = trackedHash;
              } else if (onDisk.hash === nextHash) {
                nextFiles[rel] = nextHash;
              } else if (
                trackedHash !== undefined &&
                onDisk.hash === trackedHash
              ) {
                await writeAtomic(filePath, contents);
                nextFiles[rel] = nextHash;
                updatedPaths.push(filePath);
              } else {
                // User-modified or unowned file: keep intact and report it.
                modifiedPaths.push(filePath);
                if (trackedHash !== undefined) nextFiles[rel] = trackedHash;
              }
            }

            // Remove reference files that left this skill.
            for (const [rel, trackedHash] of Object.entries(prevFiles)) {
              if (Object.hasOwn(entry.files, rel)) continue;
              const filePath = join(root, skillName, rel);
              const onDisk = await readRegularFile(filePath);
              if (onDisk.kind === "missing") continue;
              if (onDisk.kind === "file" && onDisk.hash === trackedHash) {
                await rm(filePath, { force: true });
                removedPaths.push(filePath);
              } else {
                modifiedPaths.push(filePath);
              }
            }
            await pruneEmptyDirs(join(root, skillName, "references"), root);

            if (Object.keys(nextFiles).length > 0) {
              nextSkills[skillName] = nextFiles;
            }
          }

          // Remove skills that left the bundle (or were removed from the set).
          if (existing && !preserveUntargeted) {
            for (const [skillName, prevFiles] of Object.entries(
              existing.skills,
            )) {
              if (targetSkills.includes(skillName)) continue;
              // Remove when the skill left the server set, or when --only explicitly narrowed an install.
              const leftSet = !Object.hasOwn(bundle.skills, skillName);
              if (!leftSet && !(options.only && options.only.length > 0)) {
                nextSkills[skillName] = { ...prevFiles };
                continue;
              }
              for (const [rel, trackedHash] of Object.entries(prevFiles)) {
                const filePath = join(root, skillName, rel);
                const onDisk = await readRegularFile(filePath);
                if (onDisk.kind === "missing") continue;
                if (onDisk.kind === "file" && onDisk.hash === trackedHash) {
                  await rm(filePath, { force: true });
                  removedPaths.push(filePath);
                } else {
                  modifiedPaths.push(filePath);
                }
              }
              await pruneEmptyDirs(join(root, skillName, "references"), root);
              await pruneEmptyDirs(join(root, skillName), root);
            }
          }

          if (migratedLegacy) {
            await rm(join(root, "zack", legacyMarker), { force: true });
          }

          const nextLedger: SkillLedger = {
            schema: 1,
            origin: url,
            version: bundle.version,
            only: savedOnly,
            skills: nextSkills,
          };
          await writeAtomic(
            join(root, ledgerFile),
            `${JSON.stringify(nextLedger, null, 2)}\n`,
          );

          const state: SkillSetClientResult["state"] =
            !existing && installedPaths.length > 0
              ? "installed"
              : installedPaths.length > 0 ||
                  updatedPaths.length > 0 ||
                  removedPaths.length > 0
                ? "updated"
                : modifiedPaths.length > 0
                  ? "modified"
                  : "current";

          return {
            client,
            path: root,
            state,
            skills: Object.keys(nextSkills).sort(),
            installed: installedPaths,
            updated: updatedPaths,
            removed: removedPaths,
            modified: modifiedPaths,
            files: [...installedPaths, ...updatedPaths],
          };
        } finally {
          await rm(lock, { recursive: true, force: true });
        }
      } catch (error) {
        return {
          client,
          path: root,
          state: "failed",
          error: error instanceof Error ? error.message : String(error),
        };
      }
    }),
  );
}
