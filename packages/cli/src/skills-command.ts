import { lstat, readFile } from "node:fs/promises";
import { join } from "node:path";
import type { renderTeamManifest } from "@zack/core/skills/team";
import { builtins } from "./builtins.ts";
import {
  type Credentials,
  fetchApi,
  getConfig,
  getCredentials,
  normalizeUrl,
} from "./client.ts";
import { Usage } from "./commands.ts";
import {
  assertHookPlatformSupported,
  formatSessionHookPlan,
  type HookApplyResult,
  type HookPlan,
  hookConfigPath,
  installSessionHooks,
  planSessionHooks,
  uninstallSessionHooks,
} from "./session-hooks.ts";
import {
  type BundledSkillSet,
  changeSkillSet,
  computeSkillSetDigest,
  inspectSkillSet,
  listSkillSet,
  planSkillSet,
  type SkillSetClient,
  type SkillSetClientResult,
  skillSetClients,
  skillsRootFor,
} from "./skill-set.ts";
import {
  leftOutLines,
  otherWorkspaceLines,
  readTeamLedger,
  sameNameLines,
  withoutBuiltIns,
} from "./team-names.ts";
import { noteTeamSkills } from "./team-notice.ts";

export type SkillsCommandOutput = {
  data: unknown;
  summary: string;
  next: string[];
  text: string;
  ok: boolean;
};

type ParsedSkillsArgs = {
  action: "install" | "update" | "uninstall" | "remove" | "list" | "doctor";
  clients: SkillSetClient[];
  all: boolean;
  team: boolean;
  only?: string[];
  hooks: boolean;
  dryRun: boolean;
};

export function parseSkillsArgs(rawArgs: readonly string[]): ParsedSkillsArgs {
  const args = rawArgs.filter((arg) => arg !== "--json");
  let action: ParsedSkillsArgs["action"] | undefined;
  const clients: SkillSetClient[] = [];
  const only: string[] = [];
  let all = false;
  let team = false;
  let hooks = false;
  let dryRun = false;
  let listFlag = false;

  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (
      !action &&
      (arg === "install" ||
        arg === "update" ||
        arg === "uninstall" ||
        arg === "remove" ||
        arg === "list" ||
        arg === "doctor")
    ) {
      action = arg;
      continue;
    }
    if (arg === "--list") {
      listFlag = true;
      continue;
    }
    if (arg === "--team") {
      team = true;
      continue;
    }
    if (arg === "--all") {
      all = true;
      continue;
    }
    if (arg === "--hooks") {
      hooks = true;
      continue;
    }
    if (arg === "--dry-run") {
      dryRun = true;
      continue;
    }
    if (arg === "--client") {
      const value = args[i + 1];
      const matched = skillSetClients.find((name) => name === value);
      if (!matched) throw new Usage(`Use zack ${builtins.skills.usage}.`);
      if (!clients.includes(matched)) clients.push(matched);
      i += 1;
      continue;
    }
    if (arg === "--only") {
      const value = args[i + 1];
      if (!value || value.startsWith("-"))
        throw new Usage(`Use zack ${builtins.skills.usage}.`);
      for (const part of value.split(",")) {
        const trimmed = part.trim();
        if (!trimmed) throw new Usage(`Use zack ${builtins.skills.usage}.`);
        if (!only.includes(trimmed)) only.push(trimmed);
      }
      i += 1;
      continue;
    }
    throw new Usage(`Use zack ${builtins.skills.usage}.`);
  }

  if (listFlag) {
    if (only.length > 0 || all || hooks || dryRun)
      throw new Usage(`Use zack ${builtins.skills.usage}.`);
    action = "list";
  }
  if (!action) throw new Usage(`Use zack ${builtins.skills.usage}.`);
  if (team && (all || only.length || hooks))
    throw new Usage("Use --team separately from --all, --only and --hooks.");
  if (all && only.length > 0)
    throw new Usage("Use either --all or --only, not both.");
  if (
    (action === "list" || action === "doctor") &&
    (only.length > 0 || all || hooks || dryRun)
  )
    throw new Usage(`Use zack ${builtins.skills.usage}.`);
  if ((action === "uninstall" || action === "remove") && all)
    throw new Usage(`Use zack ${builtins.skills.usage}.`);

  return {
    action,
    clients: clients.length > 0 ? clients : [...skillSetClients],
    all,
    team,
    only: only.length > 0 ? only : undefined,
    hooks,
    dryRun,
  };
}

function formatClientResult(row: SkillSetClientResult): string {
  const lines = [`${row.client}: ${row.state} · ${row.path}`];
  const counts: string[] = [];
  if (row.installed?.length) counts.push(`installed: ${row.installed.length}`);
  if (row.updated?.length) counts.push(`updated: ${row.updated.length}`);
  if (row.removed?.length) counts.push(`removed: ${row.removed.length}`);
  if (row.modified?.length)
    counts.push(`modified (kept): ${row.modified.length}`);
  if (counts.length) lines.push(`  ${counts.join(", ")}`);
  for (const file of row.modified ?? []) {
    lines.push(`  modified (kept): ${file}`);
  }
  if (row.error) lines.push(`  ${row.error}`);
  return lines.join("\n");
}

function formatHookResults(
  label: string,
  results: readonly HookApplyResult[],
): string[] {
  const lines = [label];
  for (const row of results) {
    lines.push(
      `  ${row.client}: ${row.state} · ${row.configPath}${row.error ? ` (${row.error})` : ""}`,
    );
  }
  return lines;
}

export async function runSkillsCommand(
  rawArgs: readonly string[],
  options: {
    json: boolean;
    onPlan?: (text: string) => void;
    platform?: NodeJS.Platform;
    bundle?: BundledSkillSet;
    checkServer?: boolean;
  },
): Promise<SkillsCommandOutput> {
  const parsed = parseSkillsArgs(rawArgs);
  if (parsed.team && parsed.action !== "doctor") {
    if (parsed.action !== "list" && !rawArgs.includes("--client")) {
      const { detectHarnesses } = await import("./connect.ts");
      const detected = await detectHarnesses();
      parsed.clients = skillSetClients.filter((client) =>
        detected.includes(client),
      );
      if (!parsed.clients.length)
        throw new Usage("No agent detected. Choose a --client.");
    }
    return runTeamCommand(parsed);
  }
  const { url } = await getConfig();
  const origin = url ? normalizeUrl(url) : undefined;
  const platform = options.platform ?? process.platform;

  if (parsed.action === "list") {
    const listed = await listSkillSet(origin, parsed.clients, {
      bundle: options.bundle,
      checkServer: options.checkServer,
    });
    const base = listed.skills.filter((s) => s.default);
    const workflow = listed.skills.filter((s) => !s.default);
    const lines = [
      `Base skill (installed by default) · ${listed.version}`,
      ...base.map((s) => `  ${s.name} (${s.bytes} B) — ${s.description}`),
      `Optional workflow skills (${workflow.length}, opt-in via --all or --only <names>):`,
      ...workflow.map((s) => `  ${s.name} (${s.bytes} B) — ${s.description}`),
    ];
    if (listed.prompts.length > 0) {
      lines.push(
        `Starter prompts (${listed.prompts.length}, read via zack docs get prompt/<name>):`,
      );
      for (const prompt of listed.prompts) {
        lines.push(`  ${prompt.name} — ${prompt.title}`);
      }
    }
    if (listed.advisory) lines.push(`Note: ${listed.advisory}`);
    lines.push(
      `Clients: ${listed.clients.map(({ client, state }) => `${client}: ${state}`).join(", ")}`,
    );
    return {
      data: listed,
      summary: `${listed.skills.length} skills (1 default, ${workflow.length} opt-in), ${listed.prompts.length} starter prompts.`,
      next: ["zack skills install", "zack skills install --all"],
      text: lines.join("\n"),
      ok: true,
    };
  }

  if (parsed.action === "doctor") {
    const states = await inspectSkillSet(origin, parsed.clients, {
      bundle: options.bundle,
      checkServer: options.checkServer,
    });
    const team = await inspectTeam(parsed.clients);
    const drift = team.some((row) => row.state !== "current");
    const advisory = states.find((row) => row.advisory)?.advisory;
    const issues = states.filter(
      ({ state }) => state === "outdated" || state === "unmanaged",
    );
    const installed = states.some(
      ({ state }) => state === "current" || state === "modified",
    );
    const lines = [
      ...states.map(({ client, state }) => `${client}: ${state}`),
      ...team.map(({ client, state }) => `${client} team: ${state}`),
      ...(advisory ? [`Note: ${advisory}`] : []),
    ];
    return {
      data: {
        clients: states,
        ...(team.length ? { team } : {}),
        ...(advisory ? { advisory } : {}),
      },
      summary:
        (installed || team.length) && !issues.length && !drift
          ? "Zack skills are current."
          : "Zack skills need attention.",
      next: [
        drift
          ? "zack skills install --team"
          : issues.length
            ? "zack skills update"
            : "zack skills install",
      ],
      text: lines.join("\n"),
      ok: issues.length === 0 && !drift,
    };
  }

  // Validate platform for --hooks before touching any files.
  if (parsed.hooks) {
    assertHookPlatformSupported(platform);
  }

  if (parsed.dryRun) {
    const skillPlan = await planSkillSet(parsed.action, parsed.clients, {
      all: parsed.all,
      only: parsed.only,
      bundle: options.bundle,
      checkServer: false,
    });
    const hookPlan =
      parsed.hooks &&
      (parsed.action === "install" || parsed.action === "update")
        ? await planSessionHooks(parsed.clients, { platform })
        : undefined;
    const lines = [
      "Dry run (no files modified):",
      ...skillPlan.map(
        (row) =>
          `  ${row.client}: ${row.action} [${row.skills.join(", ") || "none"}] · ${row.path}`,
      ),
      ...(hookPlan ? [formatSessionHookPlan(hookPlan)] : []),
    ];
    return {
      data: {
        dryRun: true,
        skills: skillPlan,
        ...(hookPlan ? { hooks: hookPlan } : {}),
      },
      summary: "Zack skill dry-run plan.",
      next: [
        parsed.hooks ? "zack skills install --hooks" : "zack skills install",
      ],
      text: lines.join("\n"),
      ok: true,
    };
  }

  let hookPlan: HookPlan | undefined;
  if (
    parsed.hooks &&
    (parsed.action === "install" || parsed.action === "update")
  ) {
    hookPlan = await planSessionHooks(parsed.clients, { platform });
    if (!options.json && options.onPlan) {
      options.onPlan(formatSessionHookPlan(hookPlan));
    }
  }

  const skillResults = await changeSkillSet(
    parsed.action,
    origin,
    parsed.clients,
    {
      all: parsed.all,
      only: parsed.only,
      bundle: options.bundle,
      checkServer: options.checkServer,
    },
  );

  let hookOutcome:
    | {
        plan?: HookPlan;
        scriptPath?: string;
        scriptRemoved?: boolean;
        scriptModified?: boolean;
        results: HookApplyResult[];
      }
    | undefined;

  if (parsed.action === "install" || parsed.action === "update") {
    if (parsed.hooks) {
      const succeeded = skillResults
        .filter((row) => row.state !== "failed")
        .map((row) => row.client);
      const skipped: HookApplyResult[] = skillResults
        .filter((row) => row.state === "failed")
        .map((row) => ({
          client: row.client,
          configPath: hookConfigPath(row.client),
          state: "skipped",
          error: "Skipped because skill installation failed for this client.",
        }));
      if (succeeded.length > 0) {
        const installed = await installSessionHooks(succeeded, { platform });
        hookOutcome = {
          plan: hookPlan,
          scriptPath: installed.scriptPath,
          scriptModified: installed.scriptModified,
          results: [...installed.results, ...skipped],
        };
      } else {
        hookOutcome = { plan: hookPlan, results: skipped };
      }
    }
  } else if ((!parsed.only || parsed.hooks) && platform !== "win32") {
    const succeeded = skillResults
      .filter((row) => row.state !== "failed")
      .map((row) => row.client);
    const skipped: HookApplyResult[] = skillResults
      .filter((row) => row.state === "failed")
      .map((row) => ({
        client: row.client,
        configPath: hookConfigPath(row.client),
        state: "skipped",
        error: "Skipped because skill removal failed for this client.",
      }));
    if (succeeded.length > 0) {
      const removed = await uninstallSessionHooks(succeeded, { platform });
      hookOutcome = {
        scriptRemoved: removed.scriptRemoved,
        scriptModified: removed.scriptModified,
        results: [...removed.results, ...skipped],
      };
    } else if (skipped.length > 0) {
      hookOutcome = { results: skipped };
    }
  }

  const failed =
    skillResults.some(({ state }) => state === "failed") ||
    (hookOutcome?.results.some(({ state }) => state === "failed") ?? false);

  const advisory = skillResults.find((row) => row.advisory)?.advisory;
  const textLines = skillResults.map(formatClientResult);
  if (advisory) textLines.push(`Note: ${advisory}`);
  if (hookOutcome) {
    const label =
      parsed.action === "install" || parsed.action === "update"
        ? `Session-start hooks${hookOutcome.scriptPath ? ` (script: ${hookOutcome.scriptPath}${hookOutcome.scriptModified ? ", local script preserved" : ""})` : ""}:`
        : `Session-start hooks${hookOutcome.scriptRemoved ? " (script removed)" : hookOutcome.scriptModified ? " (local script preserved)" : ""}:`;
    textLines.push(...formatHookResults(label, hookOutcome.results));
  }

  return {
    data: hookOutcome
      ? {
          skills: skillResults,
          hooks: hookOutcome,
          ...(advisory ? { advisory } : {}),
        }
      : skillResults,
    summary: "Zack skill status.",
    next: ["zack skills doctor"],
    text: textLines.join("\n"),
    ok: !failed,
  };
}

type TeamManifest = ReturnType<typeof renderTeamManifest>;
const slugPattern = /^[a-z0-9][a-z0-9-]{0,79}$/;
const pathPattern = /^(?:SKILL\.md|references\/[a-z0-9][a-z0-9-]{0,79}\.md)$/;

async function teamFetch(auth: Credentials, path: string) {
  const response = await fetchApi(
    auth.url,
    `/skills/team/${path}`,
    { headers: { "x-zack-via": "cli" }, signal: auth.signal },
    auth,
  );
  if (!response.ok)
    throw new Error(
      `Cannot read team skills (HTTP ${response.status}). Run zack connect to check access.`,
    );
  return response;
}

export async function teamManifest(given?: Credentials) {
  const auth = given ?? (await getCredentials());
  if (!auth) throw new Usage("Run zack connect to access team skills.");
  const manifest: TeamManifest = await (
    await teamFetch(auth, "manifest.json")
  ).json();
  const seen = new Set<string>();
  if (!manifest || !Array.isArray(manifest.skills))
    throw new Error("Invalid team manifest.");
  for (const skill of manifest.skills) {
    if (
      !skill ||
      typeof skill.slug !== "string" ||
      !slugPattern.test(skill.slug) ||
      seen.has(skill.slug) ||
      typeof skill.description !== "string" ||
      !/^[a-f0-9]{64}$/.test(skill.hash) ||
      !Array.isArray(skill.files) ||
      !skill.files.includes("SKILL.md") ||
      new Set(skill.files).size !== skill.files.length ||
      skill.files.some(
        (file) => typeof file !== "string" || !pathPattern.test(file),
      )
    )
      throw new Error("Invalid team skill or file path.");
    seen.add(skill.slug);
  }
  const { skills, leftOut } = withoutBuiltIns(manifest.skills);
  return { auth, manifest: { ...manifest, skills }, leftOut };
}

// The bundled ledger requires names starting with a letter. Escape digit-leading
// slugs and the escape prefix itself, including paths in Markdown pointers.
const localName = (name: string) => name.replace(/^(?=\d|n-)/, "n-");
const localRefs = (text: string) =>
  text.replaceAll(/references\/(?=\d|n-)/g, "references/n-");
const remoteRefs = (text: string) =>
  text.replaceAll(/references\/n-(?=\d|n-)/g, "references/");

export async function checkedPath(parent: string, part: string) {
  const path = join(parent, part);
  const info = await lstat(path).catch((error) => {
    if (error.code === "ENOENT") return null;
    throw error;
  });
  if (info?.isSymbolicLink())
    throw new Error(`Refusing symlinked team skill path ${path}.`);
  return path;
}

export async function teamRoot(client: SkillSetClient) {
  return checkedPath(await skillsRootFor(client), "zack-team");
}

async function runTeamCommand(
  parsed: ParsedSkillsArgs,
): Promise<SkillsCommandOutput> {
  const { action, clients, dryRun } = parsed;
  const removing = action === "remove" || action === "uninstall";
  const source = removing ? null : await teamManifest();
  const skills = source?.manifest.skills ?? [];
  if (action === "list" || dryRun) {
    const lines = skills.map((skill) => `${skill.slug} — ${skill.description}`);
    const summary = dryRun
      ? `Dry run: ${action} team skills for ${clients.join(", ")}.`
      : `${skills.length} team skills.`;
    return {
      data: dryRun ? { dryRun, action, clients, skills } : source?.manifest,
      summary,
      text: [summary, ...lines, ...leftOutLines(source?.leftOut ?? [])].join(
        "\n",
      ),
      next: ["zack skills install --team"],
      ok: true,
    };
  }

  const team = await teamBundle(source);
  const results: TeamResult[] = [];
  for (const client of clients)
    results.push(await applyTeam(client, await teamRoot(client), team));
  const others = await noteTeamSkills(source, results, team.bundle.version);
  return {
    data: results,
    summary: "Team skill status.",
    text: [
      ...results.flatMap((row) => [formatClientResult(row), ...row.notes]),
      ...leftOutLines(source?.leftOut ?? []),
      ...others,
    ].join("\n"),
    next: ["zack skills doctor"],
    ok: results.every((row) => row.state !== "failed"),
  };
}

export type TeamSource = Awaited<ReturnType<typeof teamManifest>>;

export async function teamBundle(source: TeamSource | null) {
  const skills = source?.manifest.skills ?? [];
  // Isolate team ownership from the bundled installer and its automatic updates.
  // Its validator requires a base entry, which is excluded from the selection.
  // It is empty, so the version depends on the team skills alone, not on the CLI.
  const entries: BundledSkillSet["skills"] = {
    zack: { name: "zack", description: "", files: { "SKILL.md": "" } },
  };
  const only = skills.map((skill) => localName(skill.slug));
  if (source)
    for (const { slug, description, files, hash } of skills) {
      const downloaded: Record<string, string> = {};
      for (const file of files)
        downloaded[file] = await (
          await teamFetch(source.auth, `${slug}/${file}`)
        ).text();
      if (computeSkillSetDigest({ [slug]: { files: downloaded } }) !== hash)
        throw new Error(
          `Team skill ${slug} changed during download. Retry the install.`,
        );
      const name = localName(slug);
      entries[name] = {
        name,
        description,
        files: Object.fromEntries(
          Object.entries(downloaded).map(([file, text]) => [
            localRefs(file),
            localRefs(text),
          ]),
        ),
      };
    }
  const bundle = {
    version: `team.${computeSkillSetDigest(entries)}`,
    skills: entries,
    prompts: {},
  };
  const slugs = skills.map(({ slug }) => slug);
  return { only, bundle, url: source?.auth.url, slugs };
}

export type TeamResult = SkillSetClientResult & { notes: string[] };

export async function applyTeam(
  client: SkillSetClient,
  root: string,
  { only, bundle, url, slugs }: Awaited<ReturnType<typeof teamBundle>>,
): Promise<TeamResult> {
  const before = await readTeamLedger(root);
  const [result] = await changeSkillSet(
    only.length ? "install" : "uninstall",
    url,
    [client],
    { root, bundle, only, checkServer: false },
  );
  if (result.state === "failed") return { ...result, notes: [] };
  return {
    ...result,
    notes: [
      ...otherWorkspaceLines(root, before, url),
      ...(await sameNameLines(client, root, slugs)),
    ],
  };
}

async function inspectTeam(clients: SkillSetClient[]) {
  const results: { client: SkillSetClient; state: string }[] = [];
  let server: Awaited<ReturnType<typeof teamManifest>> | undefined;
  for (const client of clients) {
    try {
      const root = await teamRoot(client);
      const path = await checkedPath(root, ".zack-skills-ledger.json");
      const ledger = await readFile(path, "utf8").catch((error) => {
        if (error.code === "ENOENT") return null;
        throw error;
      });
      if (ledger === null) continue;
      server ??= await teamManifest();
      const tracked = JSON.parse(ledger);
      const skills = server.manifest.skills;
      let outdated =
        tracked.origin !== server.auth.url ||
        Object.keys(tracked.skills).length !== skills.length;
      for (const { slug, files, hash } of skills) {
        const name = localName(slug);
        if (
          !Object.hasOwn(tracked.skills, name) ||
          Object.keys(tracked.skills[name]).length !== files.length
        ) {
          outdated = true;
          break;
        }
        const dir = await checkedPath(root, name);
        const contents: Record<string, string> = {};
        for (const file of files) {
          let path = dir;
          for (const part of localRefs(file).split("/"))
            path = await checkedPath(path, part);
          contents[file] = remoteRefs(await readFile(path, "utf8"));
        }
        if (computeSkillSetDigest({ [slug]: { files: contents } }) !== hash)
          outdated = true;
      }
      results.push({ client, state: outdated ? "outdated" : "current" });
    } catch (error) {
      results.push({
        client,
        state:
          (error as NodeJS.ErrnoException).code === "ENOENT"
            ? "outdated"
            : "unverified",
      });
    }
  }
  return results;
}
