import { readdir, rm, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { profile, saveJson } from "./client.ts";
import {
  hookEntries,
  hookPaths,
  inspectCodexTrust,
  installHooks,
  installMcp,
  instructionPath,
  mcpPresent,
  skillRoot,
} from "./connect-harnesses.ts";
import {
  ConnectFiles,
  type ConnectLedger,
  connectFilePath,
  ledgerEntryPresent,
  readConnectLedger,
  readLocal,
  saveConnectLedger,
  withConnectLock,
} from "./connect-ledger.ts";
import {
  antigravityHome,
  claudeHome,
  codexHome,
  cursorHome,
  geminiHome,
  type Harness,
} from "./hook-events.ts";
import { hookCache } from "./hook-runtime.ts";
import {
  changeSkillSet,
  type SkillSetClientResult,
  skillsRootFor,
} from "./skill-set.ts";
import {
  cursorHeader,
  findStandingBlock,
  type StandingIdentity,
  standingBlock,
  standingVersion,
} from "./standing-block.ts";

function newLedger(identity: StandingIdentity): ConnectLedger {
  return {
    schema: 1,
    identity,
    profile: profile(),
    harnesses: [],
    skills: [],
    entries: [],
  };
}

async function applyBlock(files: ConnectFiles, harness: Harness) {
  const configured = await instructionPath(harness);
  const path = await connectFilePath(configured);
  const raw = await readLocal(path);
  const block = findStandingBlock(raw ?? "");
  if (block.state === "damaged")
    return `${path}: damaged Zack markers. Repair the markers and rerun zack connect.`;
  if (block.state === "present") {
    if (block.version !== standingVersion)
      await files.replaceBlock(
        path,
        block.text,
        standingBlock(files.ledger.identity),
      );
    return `${path}: standing block present`;
  }
  if (harness === "cursor" && raw?.trim())
    return `${path}: existing rule kept. Move it before running zack connect again.`;
  const separator = raw ? (raw.endsWith("\n") ? "\n" : "\n\n") : "";
  const header = harness === "cursor" ? cursorHeader : "";
  const state = await files.append(
    "standing block",
    path,
    separator + header + standingBlock(files.ledger.identity),
  );
  return `${path}: standing block ${state}`;
}

const skillClient = (harness: Harness) =>
  harness === "antigravity" ? "gemini" : harness;

async function installSkills(ledger: ConnectLedger, harnesses: Harness[]) {
  const done = new Map<string, SkillSetClientResult>();
  const result: SkillSetClientResult[] = [];
  for (const harness of harnesses) {
    const client = skillClient(harness);
    const preferred = skillRoot(harness);
    const previous =
      harness === "antigravity" ? preferred : await skillsRootFor(client);
    const root = (
      await stat(join(previous, "zack", "SKILL.md")).catch(() => null)
    )?.isFile()
      ? previous
      : preferred;
    if (!done.has(root)) {
      const owned = ledger.skills.some((entry) => entry.root === root);
      if (
        !owned &&
        (await stat(join(root, "zack", "SKILL.md")).catch(() => null))?.isFile()
      ) {
        done.set(root, { client, path: root, state: "current" });
      } else {
        const [skill] = await changeSkillSet("install", undefined, [client], {
          only: ["zack"],
          checkServer: false,
          root,
        });
        if (!owned && skill.state === "installed") {
          ledger.skills.push({ harness, root });
          await saveConnectLedger(ledger);
        }
        done.set(root, skill);
      }
    }
    const skill = done.get(root);
    if (skill) result.push({ ...skill, client });
  }
  return result;
}

export async function installConnection(
  identity: StandingIdentity,
  harnesses: Harness[],
) {
  return withConnectLock(async () => {
    const ledger = (await readConnectLedger()) ?? newLedger(identity);
    if (
      ledger.profile !== profile() ||
      ledger.identity.url !== identity.url ||
      ledger.identity.handle !== identity.handle
    )
      throw new Error(
        "This machine has standing instructions for another Zack connection. Run zack connect --remove before switching.",
      );
    const files = new ConnectFiles(ledger);
    ledger.harnesses = [...new Set([...ledger.harnesses, ...harnesses])];
    await saveConnectLedger(ledger);
    const skills = await installSkills(ledger, harnesses);
    const mcp: Awaited<ReturnType<typeof installMcp>>[] = [];
    const changes: string[] = [];
    // The local hooks only need the handle. Authentication stays in the profile.
    const normalized = /^[a-z0-9][a-z0-9-]{0,79}$/.test(identity.handle);
    const brief = join(hookCache(), "brief.json");
    if ((await readLocal(brief))?.includes('"inactive":true'))
      await rm(brief, { force: true });
    if (normalized)
      await saveJson(join(hookCache(), "identity.json"), {
        handle: identity.handle,
      });
    for (const harness of harnesses) {
      mcp.push(await installMcp(files, harness));
      try {
        changes.push(`${harness} · ${await applyBlock(files, harness)}`);
      } catch {
        changes.push(
          `${harness} · could not write the standing block. Check file permissions.`,
        );
      }
      try {
        changes.push(
          `${harness} hooks · ${await installHooks(files, harness)}`,
        );
      } catch {
        changes.push(
          `${harness} hooks · check the syntax and permissions of ${hookPaths[harness]()}, then run zack connect again.`,
        );
      }
    }
    return { skills, mcp, changes };
  });
}

export async function updateStandingBlocks() {
  return withConnectLock(async () => {
    const ledger = await readConnectLedger();
    if (!ledger) return;
    const files = new ConnectFiles(ledger);
    for (const entry of ledger.entries.filter(
      ({ id }) => id === "standing block",
    )) {
      const block = findStandingBlock((await readLocal(entry.path)) ?? "");
      if (block.state === "present" && block.version !== standingVersion)
        await files.replaceBlock(
          entry.path,
          block.text,
          standingBlock(ledger.identity),
        );
    }
  });
}

export async function removeConnection(onlyHooks = false) {
  return withConnectLock(async () => {
    const ledger = await readConnectLedger();
    if (!ledger) return [];
    const files = new ConnectFiles(ledger);
    const messages = await files.remove(
      ({ id }) => !onlyHooks || id.startsWith("hook "),
    );
    if (!onlyHooks) {
      for (const { harness, root } of [...ledger.skills]) {
        const [skill] = await changeSkillSet(
          "remove",
          undefined,
          [skillClient(harness)],
          { only: ["zack"], root },
        );
        for (const path of skill.modified ?? [])
          messages.push(`Kept changed skill file ${path}.`);
        for (const path of skill.removed ?? [])
          messages.push(`Removed skill file ${path}.`);
        if (skill.state === "failed")
          messages.push(`Could not remove skill at ${root}.`);
        else
          ledger.skills = ledger.skills.filter((entry) => entry.root !== root);
      }
      const cache = join(homedir(), ".cache", "zack", ledger.profile);
      for (const entry of await readdir(cache).catch(() => [])) {
        if (
          /^(?:identity|brief|names|(?:session|quiet)-[a-f0-9]{64})\.json(?:\.requested)?$/.test(
            entry,
          )
        )
          await rm(join(cache, entry), { force: true });
      }
    }
    await saveConnectLedger(
      onlyHooks || ledger.entries.length || ledger.skills.length
        ? ledger
        : null,
    );
    return messages;
  });
}

export async function inspectConnection(harnesses: Harness[]) {
  const ledger = await readConnectLedger();
  const result = [];
  for (const harness of [
    ...new Set([...harnesses, ...(ledger?.harnesses ?? [])]),
  ]) {
    const path = await instructionPath(harness);
    const block = findStandingBlock((await readLocal(path)) ?? "");
    const info =
      block.state === "present"
        ? `standing block v${block.version}`
        : `standing block ${block.state}`;
    const entries =
      ledger?.entries.filter(
        ({ id }) =>
          id.startsWith(`hook ${harness} `) && !id.includes(" trust "),
      ) ?? [];
    const hooks = await Promise.all(
      entries.map((entry) => ledgerEntryPresent(entry).catch(() => false)),
    );
    const skill = (
      await Promise.all([
        stat(join(skillRoot(harness), "zack", "SKILL.md")).catch(() => null),
        skillsRootFor(skillClient(harness)).then((root) =>
          stat(join(root, "zack", "SKILL.md")).catch(() => null),
        ),
      ])
    ).some((item) => item?.isFile());
    const mcp = await mcpPresent(harness).catch(() => false);
    const installed =
      hooks.length >= hookEntries(harness).length && hooks.every(Boolean);
    const trust =
      installed && harness === "codex"
        ? await inspectCodexTrust(hookEntries(harness))
        : installed
          ? "installed"
          : "missing or locally changed";
    const advice =
      harness === "gemini"
        ? "Gemini requires a trusted folder and may ask once to activate the skill."
        : harness === "claude-code"
          ? "Interactive sessions require a trusted folder."
          : undefined;
    result.push({
      name: harness,
      advisory: true,
      ok:
        block.state === "present" &&
        block.version === standingVersion &&
        installed &&
        !trust.startsWith("open") &&
        mcp &&
        skill,
      detail: `${info} · hooks ${trust} · skill ${skill ? "present" : "missing"} · MCP ${mcp ? "present" : "missing"}`,
      fix:
        block.state === "damaged"
          ? `Repair Zack's markers in ${path}.`
          : trust.startsWith("open")
            ? trust
            : !installed || !mcp || !skill || block.state === "missing"
              ? "Run zack connect."
              : advice,
    });
  }
  return result;
}

export async function localMemoryInventory() {
  const claude = claudeHome();
  const codex = codexHome();
  const gemini = geminiHome();
  const files = [
    join(claude, "CLAUDE.md"),
    join(codex, "AGENTS.md"),
    join(codex, "AGENTS.override.md"),
    join(gemini, "GEMINI.md"),
    ...["memories", "memories_v2"].flatMap((base) =>
      ["MEMORY.md", "memory_summary.md"].map((file) => join(codex, base, file)),
    ),
  ];
  const entries = async (path: string) =>
    readdir(path, { withFileTypes: true }).catch(() => []);
  const addFiles = async (path: string, suffix: RegExp) => {
    for (const entry of await entries(path))
      if (
        entry.isFile() &&
        suffix.test(entry.name) &&
        entry.name !== "zack.mdc"
      )
        files.push(join(path, entry.name));
  };
  await addFiles(join(claude, "rules"), /\.md$/i);
  await addFiles(join(antigravityHome(), "rules"), /\.md$/i);
  await addFiles(join(cursorHome(), "rules"), /\.(?:md|mdc)$/i);
  for (const folder of await entries(join(claude, "projects")))
    if (folder.isDirectory())
      await addFiles(join(claude, "projects", folder.name, "memory"), /\.md$/i);
  for (const folder of await entries(join(gemini, "tmp")))
    if (folder.isDirectory())
      files.push(join(gemini, "tmp", folder.name, "memory", "MEMORY.md"));
  const managed =
    (await readConnectLedger().catch(() => null))?.entries.filter(
      ({ id }) => id === "standing block",
    ) ?? [];
  const result = [];
  for (const path of [...new Set(files)].sort()) {
    const info = await stat(path).catch(() => null);
    const blockSize = managed.find((entry) => entry.path === path)?.bytes ?? 0;
    if (info?.isFile() && info.size > blockSize)
      result.push({
        path,
        bytes: info.size - blockSize,
        date: info.mtime.toISOString().slice(0, 10),
      });
  }
  return result;
}
