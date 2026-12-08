import { builtins } from "./builtins.ts";
import { getConfig, normalizeUrl } from "./client.ts";
import { Usage } from "./commands.ts";
import {
  formatSessionHookPlan,
  type HookApplyResult,
  type HookPlan,
  installSessionHooks,
  planSessionHooks,
  uninstallSessionHooks,
} from "./session-hooks.ts";
import {
  changeSkillSet,
  listSkillSet,
  type SkillSetClient,
  type SkillSetClientResult,
  skillSetClients,
} from "./skill-set.ts";

export type SkillsCommandOutput = {
  data: unknown;
  summary: string;
  next: string[];
  text: string;
  ok: boolean;
  preface?: string;
};

type ParsedSkillsArgs = {
  action: "install" | "update" | "uninstall" | "remove" | "list";
  clients: SkillSetClient[];
  only?: string[];
  hooks: boolean;
};

export function parseSkillsArgs(rawArgs: readonly string[]): ParsedSkillsArgs {
  const args = rawArgs.filter((arg) => arg !== "--json");
  let action: ParsedSkillsArgs["action"] | undefined;
  const clients: SkillSetClient[] = [];
  const only: string[] = [];
  let hooks = false;
  let listFlag = false;

  for (let i = 0; i < args.length; i += 1) {
    const arg = args[i];
    if (
      !action &&
      (arg === "install" ||
        arg === "update" ||
        arg === "uninstall" ||
        arg === "remove" ||
        arg === "list")
    ) {
      action = arg;
      continue;
    }
    if (arg === "--list") {
      listFlag = true;
      continue;
    }
    if (arg === "--hooks") {
      hooks = true;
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
    if (only.length > 0 || hooks)
      throw new Usage(`Use zack ${builtins.skills.usage}.`);
    action = "list";
  }
  if (!action) throw new Usage(`Use zack ${builtins.skills.usage}.`);
  if (action === "list" && (only.length > 0 || hooks))
    throw new Usage(`Use zack ${builtins.skills.usage}.`);

  return {
    action,
    clients: clients.length > 0 ? clients : [...skillSetClients],
    only: only.length > 0 ? only : undefined,
    hooks,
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
  options: { json: boolean; onPlan?: (text: string) => void },
): Promise<SkillsCommandOutput> {
  const parsed = parseSkillsArgs(rawArgs);
  const { url } = await getConfig();
  const origin = url ? normalizeUrl(url) : undefined;

  if (parsed.action === "list") {
    if (!origin) throw new Usage("Set ZACK_URL or sign in first.");
    const listed = await listSkillSet(origin, parsed.clients);
    const lines = [
      `Skills (${listed.skills.length}) · ${listed.version}`,
      ...listed.skills.map(
        (skill) => `  ${skill.name} (${skill.bytes} B) — ${skill.description}`,
      ),
    ];
    if (listed.prompts.length > 0) {
      lines.push(
        `Starter prompts (${listed.prompts.length}, read via zack docs get prompt/<name>):`,
      );
      for (const prompt of listed.prompts) {
        lines.push(`  ${prompt.name} — ${prompt.title}`);
      }
    }
    lines.push(
      `Clients: ${listed.clients.map(({ client, state }) => `${client}: ${state}`).join(", ")}`,
    );
    return {
      data: listed,
      summary: `${listed.skills.length} skills, ${listed.prompts.length} starter prompts.`,
      next: ["zack skills install", "zack skills install --hooks"],
      text: lines.join("\n"),
      ok: true,
    };
  }

  let hookPlan: HookPlan | undefined;
  if (
    parsed.hooks &&
    (parsed.action === "install" || parsed.action === "update")
  ) {
    hookPlan = await planSessionHooks(parsed.clients);
    if (!options.json && options.onPlan) {
      options.onPlan(formatSessionHookPlan(hookPlan));
    }
  }

  const skillResults = await changeSkillSet(
    parsed.action,
    origin,
    parsed.clients,
    { only: parsed.only },
  );

  let hookOutcome:
    | {
        plan?: HookPlan;
        scriptPath?: string;
        scriptRemoved?: boolean;
        results: HookApplyResult[];
      }
    | undefined;

  if (parsed.action === "install" || parsed.action === "update") {
    if (parsed.hooks) {
      const installed = await installSessionHooks(parsed.clients);
      hookOutcome = { plan: hookPlan, ...installed };
    }
  } else if (!parsed.only || parsed.hooks) {
    const removed = await uninstallSessionHooks(parsed.clients);
    hookOutcome = removed;
  }

  const failed =
    skillResults.some(({ state }) => state === "failed") ||
    (hookOutcome?.results.some(({ state }) => state === "failed") ?? false);

  const textLines = skillResults.map(formatClientResult);
  if (hookOutcome) {
    const label =
      parsed.action === "install" || parsed.action === "update"
        ? `Session-start hooks (script: ${hookOutcome.scriptPath}):`
        : `Session-start hooks${hookOutcome.scriptRemoved ? " (script removed)" : ""}:`;
    textLines.push(...formatHookResults(label, hookOutcome.results));
  }

  return {
    data: hookOutcome
      ? { skills: skillResults, hooks: hookOutcome }
      : skillResults,
    summary: "Zack skill status.",
    next: ["zack doctor"],
    text: textLines.join("\n"),
    ok: !failed,
  };
}
