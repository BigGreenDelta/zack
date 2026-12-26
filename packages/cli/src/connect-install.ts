import { readdir, stat } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join } from "node:path";
import {
  backgroundCli,
  getCredentials,
  profile,
  readProfile,
  saveJson,
} from "./client.ts";
import {
  codexReview,
  cursorHasFileAllowlist,
  cursorMcpAdvice,
  type HookStatus,
  hookPaths,
  inspectWakeHooks,
  installHooks,
  installMcp,
  instructionPath,
  mcpPresent,
  skillClient,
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
import { removeTeamSkills } from "./connect-team.ts";
import { embeddedVersion } from "./embedded.ts";
import { rm } from "./home-fs.ts";
import type { Harness } from "./hook-events.ts";
import {
  hookCache,
  hookIdentityPath,
  readHookIdentity,
} from "./hook-runtime.ts";
import { removeConnectedRunner } from "./runner-service.ts";
import { codexDaemonRunning, localWakeExecutable } from "./session-wake.ts";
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
      delete ledger.refreshRetry;
      ledger.skillsAttempt = embeddedVersion;
      ledger.reportAfter = 0;
      await saveConnectLedger(ledger);
    }
    return { skills, mcp, changes, hooks };
  }, options.deadline);
}

export async function refreshHandle(
  url: string,
  cacheKey: string,
  handle: string,
) {
  const belongs = (ledger: ConnectLedger | null) =>
    ledger?.profile === profile() &&
    ledger.identity.url === url &&
    ledger.identity.handle !== handle;
  if (!belongs(await readConnectLedger())) return;
  await withConnectLock(async () => {
    const ledger = await readConnectLedger();
    const saved = await readProfile();
    if (
      !ledger ||
      !belongs(ledger) ||
      saved.url !== url ||
      !saved.oauth ||
      cacheKey !== `${profile()}:${saved.oauth.clientId}`
    )
      return;
    const hooks = await readHookIdentity();
    if (hooks?.handle) await saveJson(hookIdentityPath(), { handle });
    if (await refreshBlocks(ledger, handle)) ledger.identity.handle = handle;
    await saveConnectLedger(ledger);
  });
}

async function refreshBlocks(ledger: ConnectLedger, handle?: string) {
  const files = new ConnectFiles(ledger);
  let complete = true;
  for (const entry of ledger.entries.filter(
    ({ id }) => id === "standing block",
  )) {
    try {
      const block = findStandingBlock((await readLocal(entry.path)) ?? "");
      if (
        block.state === "present" &&
        (handle || block.version !== standingVersion)
      )
        await files.replaceBlock(
          entry.path,
          block.text,
          standingBlock(
            handle ? { ...ledger.identity, handle } : ledger.identity,
          ),
        );
    } catch {
      complete = false;
    }
  }
  return complete;
}

async function refreshHooks(ledger: ConnectLedger) {
  const files = new ConnectFiles(ledger);
  let complete = await refreshBlocks(ledger);
  for (const harness of ledger.harnesses) {
    for (const [path, entries] of recordedHooks(ledger, harness)) {
      try {
        if ((await Promise.all(entries.map(ledgerEntryPresent))).some(Boolean))
          await installHooks(files, harness, undefined, path);
      } catch {
        complete = false;
      }
    }
  }
  if (complete) {
    ledger.hooksVersion = embeddedVersion;
    delete ledger.refreshRetry;
  } else {
    const previous = ledger.refreshRetry;
    ledger.refreshRetry = {
      version: embeddedVersion,
      attempts:
        (previous?.version === embeddedVersion ? previous.attempts : 0) + 1,
      after: Date.now() + 60000,
    };
  }
}

function refreshDue(ledger: ConnectLedger) {
  const retry = ledger.refreshRetry;
  return retry?.version === embeddedVersion
    ? retry.attempts < 3 && Date.now() >= retry.after
    : ledger.hooksVersion !== embeddedVersion;
}
function reportDue(ledger: ConnectLedger) {
  return ledger.reportAfter !== undefined && Date.now() >= ledger.reportAfter;
}
export async function updateStandingBlocks(
  onlyIfOutdated = false,
  mode: "all" | "hooks" | "background" = "all",
) {
  const due = (ledger: ConnectLedger | null) =>
    ledger?.profile === profile() &&
    (!onlyIfOutdated ||
      refreshDue(ledger) ||
      (mode !== "hooks" &&
        (reportDue(ledger) || ledger.skillsAttempt !== embeddedVersion)));
  if (!due(await readConnectLedger())) return;
  if (mode === "background")
    return backgroundCli("__zack-refresh-blocks", "--if-outdated");
  const snapshot = await withConnectLock(
    async () => {
      const ledger = await readConnectLedger();
      if (!ledger || !due(ledger)) return;
      if (!onlyIfOutdated || refreshDue(ledger)) {
        await refreshHooks(ledger);
        ledger.reportAfter = 0;
        await saveConnectLedger(ledger);
      }
      if (mode === "hooks") return;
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
      return ledger;
    },
    onlyIfOutdated ? Date.now() : Date.now() + 20000,
  );
  if (!snapshot) return;
  const credentials = await getCredentials().catch(() => null);
  if (!credentials || credentials.url !== snapshot.identity.url) return;
  const { reportHooks } = await import("./connect.ts");
  const quiet = { ...credentials, skipUpdate: true };
  if (!(await reportHooks(quiet).catch(() => false))) return;
  await withConnectLock(async () => {
    const current = await readConnectLedger();
    if (!current || current.reportAfter !== snapshot.reportAfter) return;
    delete current.reportAfter;
    const empty =
      !current.entries.length &&
      !current.skills.length &&
      !current.teamSkills?.length &&
      !current.harnesses.length &&
      !current.runnerProfiles?.length;
    await saveConnectLedger(empty ? null : current);
  }, Date.now() + 5000);
}

async function clearHookCache(name: string) {
  const cache = join(homedir(), ".cache", "zack", name);
  for (const entry of await readdir(cache).catch(() => [])) {
    if (
      /^(?:identity|brief|names|touch-failure|(?:session|quiet)-[a-f0-9]{64})\.json(?:\.requested)?$/.test(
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
    ledger.reportAfter = 0;
    delete ledger.refreshRetry;
    if (!onlyHooks) {
      ledger.runnerExpected = false;
      if (ledger.runnerProfiles?.includes(profile())) {
        if (await removeConnectedRunner())
          messages.push("Removed the runner service installed by connect.");
        ledger.runnerProfiles = ledger.runnerProfiles.filter(
          (name) => name !== profile(),
        );
        await saveConnectLedger(ledger);
      }
      messages.push(...(await removeTeamSkills(ledger)));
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
    await saveConnectLedger(ledger);
    return messages;
    // A refresh in the background may hold the lock for a moment.
  }, Date.now() + 5000);
}

function* recordedHooks(ledger: ConnectLedger | null, harness: Harness) {
  const entries =
    ledger?.entries.filter(
      (e) => e.id.startsWith(`hook ${harness} `) && e.json?.array,
    ) ?? [];
  for (const path of new Set(entries.map((e) => e.path)))
    yield [path, entries.filter((e) => e.path === path)] as const;
}

export async function observeWake(
  ledger: ConnectLedger | null,
  harness: Harness,
  cached?: HookStatus,
) {
  let trust: HookStatus | undefined, daemon: boolean | undefined;
  for (const [path, entries] of recordedHooks(ledger, harness)) {
    const state =
      cached && path === hookPaths[harness]()
        ? cached
        : await inspectWakeHooks(harness, path, entries).catch(() => undefined);
    if (!state) continue;
    if (state.state !== "ready") {
      if (!trust || trust.state === "unknown") trust = state;
      continue;
    }
    trust = state;
    if (harness !== "codex") break;
    daemon = await codexDaemonRunning(await localWakeExecutable("codex"), {
      env: { ...process.env, CODEX_HOME: dirname(path) },
    });
    if (daemon) break;
  }
  return { name: harness, trust, daemon, hooks: trust?.state };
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
    const { trust, daemon } = await observeWake(ledger, harness);
    const skill = (
      await Promise.all([
        stat(join(skillRoot(harness), "zack", "SKILL.md")).catch(() => null),
        skillsRootFor(skillClient(harness)).then((root) =>
          stat(join(root, "zack", "SKILL.md")).catch(() => null),
        ),
      ])
    ).some((item) => item?.isFile());
    const mcp = await mcpPresent(harness).catch(() => false);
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
      daemon,
      advisory: true,
      ok:
        block.state === "present" &&
        block.version === standingVersion &&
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
            : !trust ||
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
