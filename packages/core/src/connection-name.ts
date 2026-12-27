import { type Language, t } from "@zack/i18n";

export const harnessNames = {
  "claude-code": "Claude Code",
  codex: "Codex",
  cursor: "Cursor",
  gemini: "Gemini CLI",
  antigravity: "Antigravity",
};

const programs = new Set([...Object.values(harnessNames), "Zack CLI"]);

// Match only CLI labels, including the suffix used for a fresh approval.
function cliLabel(name: string) {
  const match =
    /^(.+?) (on|auf) ([\p{L}\p{N}_.-]+)(?: · ([\w-]+))?( @ [a-f0-9]{6})?$/u.exec(
      name,
    );
  return match && programs.has(match[1]) ? match : null;
}

export function connectionProgram(name: string) {
  return cliLabel(name)?.[1] ?? name;
}

export function connectionName(
  name: string,
  language: Language,
  named = false,
) {
  if (named) return name;
  const match = cliLabel(name);
  if (!match) return name;
  const [, program, , machine, profile] = match;
  const label = t(language, "webAgents.connectionName", { program, machine });
  return profile && profile !== "default" ? `${label} · ${profile}` : label;
}

/** Reconnecting after a CLI upgrade must still find the old approval. */
export function connectionAliases(name: string) {
  const match = cliLabel(name);
  if (!match) return [name];
  const [, program, prep] = match;
  return [
    name,
    name.replace(
      `${program} ${prep} `,
      `${program} ${prep === "on" ? "auf" : "on"} `,
    ),
  ];
}
