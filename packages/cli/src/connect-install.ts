import { spawn } from "node:child_process";
import { readdir, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { join } from "node:path";
import { getCredentials, invoke, profile, saveJson } from "./client.ts";
import {
  codexReview,
  cursorHasFileAllowlist,
  cursorMcpAdvice,
  type HookStatus,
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
import { embeddedVersion } from "./embedded.ts";
import { rm } from "./home-fs.ts";
import {
  antigravityHome,
  claudeHome,
  codexHome,
  cursorHome,
  geminiHome,
  type Harness,
} from "./hook-events.ts";
import {
  hookCache,
  hookIdentityPath,
  readHookIdentity,
} from "./hook-runtime.ts";
import { removeConnectedRunner } from "./runner-service.ts";
import {
  changeSkillSet,
  installConnectSkill,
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
    if (block.text !== standingBlock(files.ledger.identity))
      await files.replaceBlock(
        path,
        block.text,
        standingBlock(files.ledger.identity),
      );
    return `${path}: standing block present`;
  }
  if (harness === "cursor" && raw?.trim())
    return `${path}: existing rule kept. Move it before running zack connect again.`;
  const header = harness === "cursor" ? cursorHeader : "";
  const state = await files.insertText(
    "standing block",
    path,
    `${header}${standingBlock(files.ledger.identity)}${raw ? "\n" : ""}`,
    true,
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
    const root =
      ledger.skills.some((entry) => entry.root === previous) ||
      (
        await stat(join(previous, "zack", "SKILL.md")).catch(() => null)
      )?.isFile()
        ? previous
        : preferred;
    if (!done.has(root)) {
      const owned = ledger.skills.some((entry) => entry.root === root);
      const skill = await installConnectSkill(client, root, owned);
      if (!owned && skill.managed) {
        ledger.skills.push({ harness, root });
        await saveConnectLedger(ledger);
      }
      done.set(root, skill);
    }
    const skill = done.get(root);
    if (skill) result.push({ ...skill, client });
  }
  return result;
}

export async function installConnection(
  identity: StandingIdentity,
  harnesses: Harness[],
  options: {
    signal?: AbortSignal;
    deadline?: number;
  } = {},
) {
  const { signal } = options;
  return withConnectLock(async () => {
    signal?.throwIfAborted();
    const ledger = (await readConnectLedger()) ?? newLedger(identity);
    const previousProfile = ledger.profile;
    const changedIdentity =
      previousProfile !== profile() ||
      ledger.identity.url !== identity.url ||
      ledger.identity.handle !== identity.handle ||
      ledger.identity.person !== identity.person;
    if (changedIdentity) {
      await clearHookCache(profile());
      if (previousProfile !== profile())
        await saveJson(hookIdentityPath(previousProfile), {});
      harnesses = [...new Set([...ledger.harnesses, ...harnesses])];
    }
    ledger.profile = profile();
    ledger.identity = identity;
    const files = new ConnectFiles(ledger);
    ledger.harnesses = [...new Set([...ledger.harnesses, ...harnesses])];
    await saveConnectLedger(ledger);
    const skills = await installSkills(ledger, harnesses);
    const mcp: Awaited<ReturnType<typeof installMcp>>[] = [];
    const hooks: Partial<Record<Harness, HookStatus>> = {};
    const changes: string[] = changedIdentity
      ? ["Updated the machine’s standing Zack connection."]
      : [];
    // The local hooks only need the handle. Authentication stays in the profile.
    const normalized = /^[a-z0-9][a-z0-9-]{0,79}$/.test(identity.handle);
    const brief = join(hookCache(), "brief.json");
    if ((await readLocal(brief))?.includes('"inactive":true'))
      await rm(brief, { force: true });
    if (normalized)
      await saveJson(hookIdentityPath(), {
        handle: identity.handle,
      });
    for (const harness of harnesses) {
      signal?.throwIfAborted();
      mcp.push(await installMcp(files, harness, signal));
      signal?.throwIfAborted();
      try {
        changes.push(`${harness} · ${await applyBlock(files, harness)}`);
      } catch {
        changes.push(
          `${harness} · could not write the standing block. Check file permissions.`,
        );
      }
      try {
        const status = await installHooks(
          files,
          harness,
          signal,
          undefined,
          !changedIdentity,
        );
        hooks[harness] = status;
        changes.push(`${harness} hooks · ${status.text}`);
      } catch {
        changes.push(
          `${harness} hooks · check the syntax and permissions of ${hookPaths[harness]()}, then run zack connect again.`,
        );
      }
    }
    signal?.throwIfAborted();
    if (ledger.harnesses.every((harness) => hooks[harness])) {
      ledger.hooksVersion = embeddedVersion;
      ledger.skillsAttempt = embeddedVersion;
      ledger.reportPending = true;
      delete ledger.reportAfter;
      await saveConnectLedger(ledger);
    }
    return { skills, mcp, changes, hooks };
  }, options.deadline);
}

function refreshDue(ledger: ConnectLedger) {
  const retry = ledger.refreshRetry;
  return (
    ledger.hooksVersion !== embeddedVersion &&
    (!retry ||
      retry.version !== embeddedVersion ||
      (retry.attempts < 3 && Date.now() >= retry.after))
  );
}
function reportDue(ledger: ConnectLedger) {
  return ledger.reportPending && Date.now() >= (ledger.reportAfter ?? 0);
}
// Hook and one-shot command processes must not wait on a harness trust probe.
export async function scheduleHookRefresh() {
  const ledger = await readConnectLedger();
  if (
    !ledger ||
    ledger.profile !== profile() ||
    (!refreshDue(ledger) &&
      !reportDue(ledger) &&
      ledger.skillsAttempt === embeddedVersion)
  )
    return;
  const child = spawn(
    process.execPath,
    [
      process.argv[1],
      "__zack-refresh-blocks",
      "--if-outdated",
      "--profile",
      profile(),
    ],
    { detached: true, stdio: "ignore", windowsHide: true },
  );
  child.on("error", () => undefined);
  child.unref();
}

export async function updateStandingBlocks(
  onlyIfOutdated = false,
  hooksOnly = false,
) {
  const due = (ledger: ConnectLedger | null) =>
    ledger &&
    ledger.profile === profile() &&
    (!onlyIfOutdated ||
      refreshDue(ledger) ||
      (!hooksOnly &&
        (reportDue(ledger) || ledger.skillsAttempt !== embeddedVersion)));
  if (!due(await readConnectLedger())) return;
  return withConnectLock(
    async () => {
      const ledger = await readConnectLedger();
      if (!ledger || !due(ledger)) return;
      if (!onlyIfOutdated || refreshDue(ledger)) {
        const files = new ConnectFiles(ledger);
        let complete = true;
        for (const entry of ledger.entries.filter(
          ({ id }) => id === "standing block",
        )) {
          try {
            const block = findStandingBlock(
              (await readLocal(entry.path)) ?? "",
            );
            if (block.state === "present" && block.version !== standingVersion)
              await files.replaceBlock(
                entry.path,
                block.text,
                standingBlock(ledger.identity),
              );
          } catch {
            complete = false;
          }
        }
        for (const harness of ledger.harnesses) {
          const paths = new Set(
            ledger.entries
              .filter(
                (e) =>
                  e.id.startsWith(`hook ${harness} `) &&
                  !e.id.includes(" trust "),
              )
              .map((e) => e.path),
          );
          for (const path of paths) {
            try {
              await installHooks(files, harness, undefined, path);
            } catch {
              complete = false;
            }
          }
        }
        if (complete) {
          ledger.hooksVersion = embeddedVersion;
          delete ledger.refreshRetry;
          ledger.reportPending = true;
          delete ledger.reportAfter;
        } else {
          const previous = ledger.refreshRetry;
          ledger.refreshRetry = {
            version: embeddedVersion,
            attempts:
              (previous?.version === embeddedVersion ? previous.attempts : 0) +
              1,
            after: Date.now() + 60000,
          };
        }
        await saveConnectLedger(ledger);
      }
      if (hooksOnly) return;
      if (!onlyIfOutdated || ledger.skillsAttempt !== embeddedVersion) {
        ledger.skillsAttempt = embeddedVersion;
        await saveConnectLedger(ledger);
        for (const { harness, root } of ledger.skills) {
          await installConnectSkill(skillClient(harness), root, true).catch(
            () => undefined,
          );
        }
      }
      if (!reportDue(ledger)) return;
      ledger.reportAfter = Date.now() + 30000;
      await saveConnectLedger(ledger);
      void (async () => {
        const credentials = await getCredentials();
        if (!credentials || credentials.url !== ledger.identity.url) return;
        const { reportHooks } = await import("./connect.ts");
        if (
          !(await reportHooks(
            credentials,
            await invoke(credentials, "me", {}),
            {},
          ))
        )
          return;
        await withConnectLock(async () => {
          const latest = await readConnectLedger();
          if (
            !latest ||
            latest.reportAfter !== ledger.reportAfter ||
            latest.hooksVersion !== ledger.hooksVersion
          )
            return;
          delete latest.reportPending;
          delete latest.reportAfter;
          await saveConnectLedger(latest);
        }, Date.now() + 5000);
      })().catch(() => undefined);
    },
    onlyIfOutdated ? Date.now() : Date.now() + 20000,
  );
}

async function clearHookCache(name: string) {
  const cache = join(homedir(), ".cache", "zack", name);
  for (const entry of await readdir(cache).catch(() => [])) {
    if (
      /^(?:identity|brief|names|(?:session|quiet)-[a-f0-9]{64})\.json(?:\.requested)?$/.test(
        entry,
      )
    )
      await rm(join(cache, entry), { force: true });
  }
}

export async function removeConnection(onlyHooks = false) {
  return withConnectLock(async () => {
    const ledger = await readConnectLedger();
    if (!ledger) return [];
    const files = new ConnectFiles(ledger);
    const messages = await files.remove(
      ({ id }) => !onlyHooks || id.startsWith("hook "),
    );
    ledger.harnesses = [];
    delete ledger.refreshRetry;
    if (!onlyHooks) {
      if (ledger.runnerProfiles?.includes(profile())) {
        if (await removeConnectedRunner())
          messages.push("Removed the runner service installed by connect.");
        ledger.runnerProfiles = ledger.runnerProfiles.filter(
          (name) => name !== profile(),
        );
        await saveConnectLedger(ledger);
      }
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
      await clearHookCache(ledger.profile);
      if (ledger.entries.length || ledger.skills.length)
        await saveJson(hookIdentityPath(ledger.profile), {});
      else await rm(hookIdentityPath(ledger.profile), { force: true });
    }
    await saveConnectLedger(
      onlyHooks ||
        ledger.runnerProfiles?.length ||
        ledger.entries.length ||
        ledger.skills.length
        ? ledger
        : null,
    );
    return messages;
  });
}

export async function inspectConnection(harnesses: Harness[]) {
  const ledger = await readConnectLedger();
  const identity = await readHookIdentity(ledger?.profile ?? profile());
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
    const trust: HookStatus | null = !installed
      ? null
      : harness === "codex"
        ? await inspectCodexTrust(
            hookEntries(harness),
            undefined,
            entries[0]?.path,
            entries,
          )
        : { state: "ready", text: "installed" };
    const cursorAdvice =
      harness === "cursor" &&
      !(await cursorHasFileAllowlist().catch(() => false));
    const advice =
      harness === "gemini"
        ? "Gemini requires a trusted folder and may ask once to activate the skill."
        : cursorAdvice
          ? cursorMcpAdvice
          : harness === "claude-code"
            ? "Interactive sessions require a trusted folder."
            : undefined;
    result.push({
      name: harness,
      hooks: trust?.state,
      advisory: true,
      ok:
        block.state === "present" &&
        block.version === standingVersion &&
        installed &&
        trust?.state === "ready" &&
        mcp &&
        skill &&
        !!identity?.handle,
      detail: `${info} · hooks ${trust?.text ?? "missing or locally changed"} · skill ${skill ? "present" : "missing"} · MCP ${mcp ? "present" : "missing"}${identity?.handle ? "" : " · hook identity missing"}${cursorAdvice ? ` · ${cursorMcpAdvice}` : ""}`,
      fix:
        block.state === "damaged"
          ? `Repair Zack's markers in ${path}.`
          : trust && trust.state !== "ready"
            ? codexReview
            : !installed ||
                !mcp ||
                !skill ||
                !identity?.handle ||
                block.state === "missing"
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
