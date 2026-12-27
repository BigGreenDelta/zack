import { execFile } from "node:child_process";
import {
  effortName,
  type LineChoices,
  type LinePick,
  modelName,
} from "@zack/core/line-model";

export function claudeChoices(model?: string): LineChoices {
  return {
    models: [
      { value: "fable", label: "Fable 🧠🧠🧠🧠" },
      { value: "opus", label: "Opus 🧠🧠🧠" },
      { value: "sonnet", label: "Sonnet 🧠🧠" },
      { value: "haiku", label: "Haiku 🧠" },
    ],
    efforts: ["low", "medium", "high", "xhigh", "max"],
    model: modelName.safeParse(model).data,
  };
}

// Ask only for the catalog shipped with this executable. No refresh or turn.
export async function codexChoices(
  program: string,
  cwd: string,
  env: NodeJS.ProcessEnv,
  model?: string,
): Promise<LineChoices> {
  const choices: LineChoices = {
    models: [],
    efforts: [],
    model: modelName.safeParse(model).data,
  };
  try {
    const stdout = await new Promise<string>((resolve, reject) => {
      const child = execFile(
        program,
        ["debug", "models", "--bundled"],
        {
          cwd,
          env,
          timeout: 5000,
          killSignal: "SIGKILL",
          maxBuffer: 4 * 1024 * 1024,
          windowsHide: true,
        },
        (error, text) => (error ? reject(error) : resolve(text)),
      );
      child.stdin?.end();
    });
    const { models } = JSON.parse(stdout);
    if (!Array.isArray(models)) return choices;
    for (const entry of models) {
      const value = modelName.safeParse(entry?.slug).data;
      if (!value || entry.visibility !== "list") continue;
      const name = entry.display_name;
      const label =
        typeof name === "string" && name.length && name.length <= 40
          ? name
          : undefined;
      const levels = Array.isArray(entry.supported_reasoning_levels)
        ? entry.supported_reasoning_levels.flatMap(
            (item: { effort?: unknown }) =>
              effortName.safeParse(item?.effort).data ?? [],
          )
        : [];
      // The bot has one effort menu for every model.
      choices.efforts = choices.models.length
        ? choices.efforts.filter((item) => levels.includes(item))
        : levels.slice(0, 8);
      choices.models.push({ value, label });
      if (choices.models.length === 12) break;
    }
    if (model && !choices.models.some((m) => m.value === model))
      choices.efforts = [];
  } catch {
    // Older versions have no catalog command.
  }
  return choices;
}

export function picked(
  choices: LineChoices,
  defaults: LinePick,
  input: LinePick,
  claude = false,
): LinePick {
  const { model, effort } = input;
  return {
    model:
      model &&
      (choices.models.some((m) => m.value === model) ||
        (claude &&
          modelName.safeParse(model).success &&
          /^claude-[a-z0-9][a-z0-9._-]*(?:\[1m\])?$/.test(model)))
        ? model
        : defaults.model,
    effort:
      effort && choices.efforts.includes(effort) ? effort : defaults.effort,
  };
}

// Only one plain command. Never parse another line as part of the command.
export const claudeCommands = ["compact", "context", "usage"];
export function claudeCommand(text: string) {
  return /^\/(context|usage|compact(?: [^\p{Cc}\p{Zl}\p{Zp}]{1,512})?)$/u.test(
    text,
  );
}

// Only built-ins that do useful work in a single print turn. Keep settings,
// session controls, background work and new built-ins behind the text prefix.
const printSkills = new Set([
  "code-review",
  "review",
  "security-review",
  "simplify",
  "verify",
  "dataviz",
  "claude-api",
  "deep-research",
]);

export function offeredCommand(text: string, commands: unknown) {
  const name = /^\/([^\s/]+)(?:\s|$)/u.exec(text)?.[1];
  if (!name || !Array.isArray(commands)) return false;
  const choices = commands.filter(
    (entry) =>
      entry?.name === name ||
      (Array.isArray(entry?.aliases) && entry.aliases.includes(name)),
  );
  return (
    choices.length > 0 &&
    choices.every((entry) =>
      entry.builtin === true
        ? printSkills.has(entry.name)
        : typeof entry.source === "string" && !!entry.source,
    )
  );
}
