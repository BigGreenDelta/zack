import { access, constants, stat } from "node:fs/promises";
import { basename, resolve } from "node:path";
import { maxFileSize } from "@zack/core/file-limit";
import { Usage } from "./commands.ts";
import { agentEnv, findProgram, runProgram } from "./line-agents.ts";

export type Converter = {
  command: string;
  stop: AbortSignal;
  log: (message: string) => void;
};

export function convertible(name: string) {
  return /\.(pdf|docx|pptx|xlsx|html|epub|eml)$/i.test(name);
}

// Quotes group words. No shell, expansions or substitutions.
function words(command: string) {
  const args: string[] = [];
  let quote = "";
  let word: string | undefined;
  for (const char of command) {
    if (quote && char === quote) quote = "";
    else if (!quote && /\s/.test(char)) {
      if (word !== undefined) args.push(word);
      word = undefined;
    } else if (!quote && (char === "'" || char === '"')) {
      quote = char;
      word ??= "";
    } else word = (word ?? "") + char;
  }
  if (word !== undefined) args.push(word);
  if (quote || !args[0])
    throw new Usage("--convert needs a program name and matching quotes.");
  return args;
}

// The service can start in a different folder with a different search path.
export async function converterCommand(command: string) {
  const [name, ...args] = words(command);
  let program: string;
  try {
    program = basename(name) === name ? await findProgram(name) : resolve(name);
    await access(program, constants.X_OK);
    if (!(await stat(program)).isFile()) throw new Error();
  } catch {
    throw new Usage(
      "--convert needs an executable program. Give its full path or a name on PATH.",
    );
  }
  return [program, ...args]
    .map((word) =>
      word && !/[\s'"]/.test(word)
        ? word
        : `'${word.replaceAll("'", `'"'"'`)}'`,
    )
    .join(" ");
}

export async function convertFile(
  { command, stop }: Converter,
  path: string,
  timeout = 120_000,
) {
  const [program, ...args] = words(command);
  const chunks: Buffer[] = [];
  let size = 0;
  const env = agentEnv([], {});
  for (const name of Object.keys(env))
    if (name.startsWith("ZACK_")) delete env[name];
  const result = await runProgram(
    program,
    [...args, path],
    {
      cwd: process.cwd(),
      input: "",
      env,
      signal: AbortSignal.any([stop, AbortSignal.timeout(timeout)]),
      killImmediately: true,
    },
    (child, kill) => {
      child.stdout?.on("data", (chunk: Buffer) => {
        size += chunk.length;
        if (size > maxFileSize) kill();
        else chunks.push(chunk);
      });
    },
  );
  if (result.code !== 0 || !size || size > maxFileSize) return;
  const data = Buffer.concat(chunks);
  if (new TextDecoder("utf8", { fatal: true }).decode(data).trim()) return data;
}
