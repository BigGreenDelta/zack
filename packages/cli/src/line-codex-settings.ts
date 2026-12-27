import { access, readdir, realpath } from "node:fs/promises";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { parse } from "smol-toml";
import { readLocal } from "./connect-ledger.ts";
import { codexHome } from "./hook-events.ts";

// --ignore-user-config does not stop skill discovery. Disable each SKILL.md
// by path, without reading its contents or trusting its declared name.
async function closedSkills(folder: string, signal: AbortSignal) {
  const roots = new Set([
    resolve(codexHome(), "skills"),
    join(homedir(), ".agents", "skills"),
  ]);
  for (let dir = resolve(folder); dir !== dirname(dir); dir = dirname(dir))
    roots.add(join(dir, ".agents", "skills"));

  const seen = new Set<string>();
  const disabled: string[] = [];
  async function visit(dir: string, depth: number) {
    signal.throwIfAborted();
    const real = await realpath(dir).catch(() => undefined);
    if (!real || seen.has(real)) return;
    seen.add(real);
    const entries = await readdir(real, { withFileTypes: true }).catch(
      () => [],
    );
    if (entries.some((entry) => entry.name === "SKILL.md")) {
      const path = JSON.stringify(join(real, "SKILL.md"));
      disabled.push(`{path=${path},enabled=false}`);
      return;
    }
    if (!depth) return;
    for (const entry of entries)
      if (
        !entry.name.startsWith(".") &&
        (entry.isDirectory() || entry.isSymbolicLink())
      )
        await visit(join(real, entry.name), depth - 1);
  }
  for (const dir of roots) await visit(dir, 6);
  return disabled.length ? ["-c", `skills.config=[${disabled.join(",")}]`] : [];
}

export async function codexSettings(
  folder: string,
  own: boolean,
  resume: boolean,
  signal: AbortSignal,
) {
  if (!own) return closedSkills(folder, signal);
  if (!resume) return [];
  // Resume remembers the previous CLI overrides, even a profile that no
  // longer exists. Select the person's permissions explicitly on this turn.
  const config = parse(
    (await readLocal(join(codexHome(), "config.toml"))) ?? "",
  );
  const profile = config.default_permissions;
  const projects = config.projects as
    | Record<string, { trust_level?: string }>
    | undefined;
  // Codex looks for trust at the folder, then at the root of its repository.
  let trust = projects?.[folder]?.trust_level;
  for (
    let dir = resolve(folder);
    projects && !trust && dir !== dirname(dir);
    dir = dirname(dir)
  ) {
    try {
      await access(join(dir, ".git"));
      trust = projects[dir]?.trust_level;
      break;
    } catch {
      // Keep looking for the repository.
    }
  }
  // The same as for a new conversation without these settings.
  const sandbox =
    config.sandbox_mode ??
    (trust === "trusted" ? "workspace-write" : "read-only");
  const approval = config.approval_policy ?? "on-request";
  const args = [
    "-c",
    typeof profile === "string"
      ? `default_permissions=${JSON.stringify(profile)}`
      : `sandbox_mode=${JSON.stringify(sandbox)}`,
  ];
  if (typeof approval === "string")
    args.push("-c", `approval_policy=${JSON.stringify(approval)}`);
  return args;
}
