import type { ManifestEntry } from "@zack/core/contract";

export type Command = {
  path: string[];
  op: ManifestEntry;
  defaults?: Record<string, unknown>;
};

const shortcuts: Record<
  string,
  { name: string; defaults?: Record<string, unknown> }
> = {
  whoami: { name: "me" },
  add: { name: "task.create" },
  ls: { name: "task.list", defaults: { mine: true } },
  start: { name: "task.status", defaults: { status: "doing" } },
  done: { name: "task.status", defaults: { status: "done" } },
  todo: { name: "task.status", defaults: { status: "todo" } },
  backlog: { name: "task.status", defaults: { status: "backlog" } },
  trash: { name: "task.status", defaults: { status: "trash" } },
  comment: { name: "comment.add" },
  inbox: { name: "inbox.list" },
};

export function commandTree(manifest: ManifestEntry[]): Command[] {
  const commands: Command[] = manifest.map((op) => ({
    path: op.name.split("."),
    op,
  }));
  for (const [command, { name, defaults }] of Object.entries(shortcuts)) {
    const op = manifest.find((entry) => entry.name === name);
    if (op) commands.push({ path: [command], op, defaults });
  }
  return commands.sort(
    (a, b) =>
      b.path.length - a.path.length ||
      a.path.join(" ").localeCompare(b.path.join(" ")),
  );
}

type Field = {
  type?: string;
  description?: string;
  enum?: string[];
  anyOf?: Field[];
  items?: Field;
};

export class Usage extends Error {}
const flags = (op: ManifestEntry) =>
  Object.entries((op.input.properties ?? {}) as Record<string, Field>).map(
    ([key, schema]) => ({
      key,
      schema,
      flag: key.replace(/[A-Z]/g, (c) => `-${c.toLowerCase()}`),
    }),
  );
function hasType(schema: Field, type: string): boolean {
  return (
    schema.type === type ||
    !!schema.anyOf?.some((variant) => hasType(variant, type))
  );
}
function fieldType(schema: Field): Field {
  return schema.type
    ? schema
    : (schema.anyOf?.find((value) => value.type === "array") ?? schema);
}
function decode(schema: Field, value: string) {
  if (value === "null" && hasType(schema, "null")) return null;
  if (hasType(schema, "boolean")) {
    if (value !== "true" && value !== "false")
      throw new Usage("Boolean flags take true or false.");
    return value === "true";
  }
  if (hasType(schema, "number") || hasType(schema, "integer")) {
    if (value.trim() && Number.isFinite(Number(value))) return Number(value);
    if (!hasType(schema, "string"))
      throw new Usage(`Expected a number, got "${value}".`);
  }
  return value;
}

export function printHelp(commands: Command[], prefix: string[] = []) {
  const listing = commands.filter((cmd) =>
    prefix.every((part, index) => part === cmd.path[index]),
  );
  const exact = listing.find((cmd) => cmd.path.length === prefix.length);
  if (exact) {
    const fields = flags(exact.op).filter(
      ({ key }) => !Object.hasOwn(exact.defaults ?? {}, key),
    );
    const positional =
      exact.op.cli.positional?.filter((key) =>
        fields.some((field) => field.key === key),
      ) ?? [];
    const suffix = positional.map((key) => ` [${key}]`).join("");
    console.log(
      `Usage: zack ${prefix.join(" ")}${suffix} [flags]\n${exact.op.summary}\n`,
    );
    for (const { schema, flag } of fields) {
      console.log(
        `  --${flag}${hasType(schema, "boolean") ? "" : " <value>"}  ${schema.description ?? ""}`,
      );
    }
    console.log(
      "  --input <json|->  Send a JSON object; - reads stdin.\n  --json  Print raw JSON.",
    );
  } else {
    console.log(
      `Usage: zack ${prefix.length ? `${prefix.join(" ")} ` : ""}<command> [flags]`,
    );
    if (!prefix.length)
      console.log(
        "\n  login --url <url> --token <token>  Save credentials.\n  mcp  Run a stdio MCP server.",
      );
    for (const { path, op } of listing)
      console.log(`  ${path.join(" ")}  ${op.summary}`);
    if (!listing.length && !prefix.length)
      console.log("Set up credentials to load operation-specific help.");
  }
}

export function parseInput(
  command: Command,
  args: string[],
  stdin: () => Promise<string>,
) {
  const fields = flags(command.op);
  const positionals = command.op.cli.positional ?? [];
  const input: Record<string, unknown> = Object.assign(
    Object.create(null),
    command.defaults,
  );
  const positionalValues: string[] = [];
  let outputJson = false;
  let json: string | undefined;
  let flagsEnded = false;
  let providedFlags = false;
  for (let i = 0; i < args.length; i++) {
    const arg = args[i];
    if (!flagsEnded && arg === "--") {
      flagsEnded = true;
      continue;
    }
    if (flagsEnded || !arg.startsWith("--")) {
      positionalValues.push(arg);
      continue;
    }
    const equals = arg.indexOf("=");
    const token = equals < 0 ? arg.slice(2) : arg.slice(2, equals);
    const attached = equals < 0 ? undefined : arg.slice(equals + 1);
    const next = () => {
      if (attached !== undefined) return attached;
      if (args[i + 1] === undefined || args[i + 1].startsWith("--"))
        throw new Usage(`--${token} needs a value.`);
      return args[++i];
    };
    if (token === "json") {
      outputJson = true;
      continue;
    }
    if (token === "input") {
      json = next();
      continue;
    }

    const negate = token.startsWith("no-");
    const field = fields.find(
      ({ flag }) => flag === (negate ? token.slice(3) : token),
    );
    if (!field || Object.hasOwn(command.defaults ?? {}, field.key))
      throw new Usage(`Unknown flag --${token}.`);
    const { key, schema } = field;
    if (hasType(schema, "boolean")) {
      if (attached !== undefined) input[key] = decode(schema, attached);
      else if (!negate && /^(true|false)$/.test(args[i + 1] ?? ""))
        input[key] = decode(schema, next());
      else input[key] = !negate;
    } else {
      if (negate) throw new Usage(`Unknown flag --${token}.`);
      const array = fieldType(schema);
      if (array.type === "array") {
        const value = next();
        if (value === "null" && hasType(schema, "null")) input[key] = null;
        else
          input[key] = [
            ...(Array.isArray(input[key]) ? input[key] : []),
            decode(array.items ?? {}, value),
          ];
      } else input[key] = decode(schema, next());
    }
    providedFlags = true;
  }
  return (async () => {
    if (
      json !== undefined ||
      (!providedFlags && !positionalValues.length && !process.stdin.isTTY)
    ) {
      if (providedFlags || positionalValues.length)
        throw new Usage(
          "Supply --input by itself or use flags and positionals.",
        );
      const text = json !== undefined && json !== "-" ? json : await stdin();
      if (text.trim() || json !== undefined) {
        let data: unknown;
        try {
          data = JSON.parse(text);
        } catch {
          throw new Usage("Invalid JSON input.");
        }
        if (!data || typeof data !== "object" || Array.isArray(data))
          throw new Usage("JSON input must be an object.");
        return { input: { ...data, ...command.defaults }, outputJson };
      }
    }
    const available = positionals.filter((key) => !Object.hasOwn(input, key));
    for (const [i, value] of positionalValues.entries()) {
      const field = fields.find((field) => field.key === available[i]);
      if (!field) throw new Usage(`Unexpected argument "${value}".`);
      input[field.key] = decode(field.schema, value);
    }
    return { input, outputJson };
  })();
}
