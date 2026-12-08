import {
  fromJsonSchema,
  type JsonSchemaType,
  McpServer,
} from "@modelcontextprotocol/server";
import type { ManifestEntry } from "./contract.ts";

export const zackVersion = "1.0.0";

const groups = {
  prime: "Session briefing",
  search: "Workspace search",
  task: "Tasks and links",
  comment: "Comments and suggestions",
  inbox: "Inbox cards",
  project: "Projects and focus",
  doc: "Wiki documents",
  timeline: "Project timeline",
  source: "Source material",
  history: "Audit history",
  people: "People and API tokens",
  push: "Web Push devices",
  run: "Agent execution leases and results",
};

function address(name: string) {
  const [namespace, action] = name.split(".");
  if (namespace === "suggestion") return ["comment", name];
  if (["actor", "agent", "token"].includes(namespace)) return ["people", name];
  if (name === "me") return ["people", "me"];
  if (name === "sweep") return ["task", "sweep"];
  return [namespace, action ?? name];
}

type Field = {
  type?: string;
  description?: string;
  enum?: unknown[];
  items?: Field;
  anyOf?: Field[];
};
type Fields = Record<string, Field>;

// The inbox operation already uses "action" for its dismissal reason.
const wireKey = (name: string) => (name === "action" ? "resolution" : name);
const opKey = (name: string) => (name === "resolution" ? "action" : name);

function resultText(data: unknown, summary: string) {
  const serialized = JSON.stringify(data ?? null);
  if (serialized.length <= 240) return serialized;
  if (Array.isArray(data)) return `${data.length} records.`;
  if (data && typeof data === "object") {
    const item = data as Record<string, unknown>;
    if (typeof item.num === "number")
      return `Z-${item.num} · ${item.status ?? ""} · ${item.title ?? ""}`;
    if (typeof item.slug === "string")
      return `${item.slug} · ${item.title ?? item.name ?? ""}`;
    if (
      item.actor &&
      typeof item.actor === "object" &&
      "handle" in item.actor &&
      Array.isArray(item.tasks) &&
      Array.isArray(item.projects)
    )
      return `@${item.actor.handle} · ${item.tasks.length} open tasks · ${item.projects.length} projects`;
  }
  return summary;
}

function properties(op: ManifestEntry) {
  return (op.input.properties ?? {}) as Fields;
}

function publicField(field: Field): Field {
  const variant =
    field.anyOf?.find((item) => item.type === "string") ??
    field.anyOf?.find((item) => item.type !== "null") ??
    field;
  const { type, enum: values, items } = variant;
  return {
    type,
    enum: values,
    items: items ? publicField(items) : undefined,
    description: field.description ?? variant.description,
  };
}

export function createZackMcp(
  manifest: ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
  readonly = false,
  version = zackVersion,
) {
  const server = new McpServer({ name: "zack", version });
  for (const [group, description] of Object.entries(groups)) {
    const actions = new Map(
      manifest.flatMap((op) => {
        const [family, action] = address(op.name);
        return family === group && (!readonly || op.kind === "read")
          ? [[action, op] as const]
          : [];
      }),
    );
    if (!actions.size) continue;
    const valid = [...actions.keys()];
    const fields: Fields = { action: { type: "string", enum: valid } };
    let nullable = false;
    const usage = [];
    for (const [action, op] of actions) {
      const required = op.input.required?.map(wireKey).join(", ");
      if (required) usage.push(`${action}(${required})`);
      for (const [key, schema] of Object.entries(properties(op))) {
        nullable ||= !!schema.anyOf?.some((variant) => variant.type === "null");
        const field = publicField(schema);
        const fieldKey = wireKey(key);
        const previous = fields[fieldKey];
        if (!previous) fields[fieldKey] = field;
        else if (previous.type !== field.type)
          fields[fieldKey] = {
            anyOf: [...(previous.anyOf ?? [previous]), field],
          };
        else if (previous.enum && field.enum)
          previous.enum = [...new Set([...previous.enum, ...field.enum])];
        else if (!field.enum) delete previous.enum;
      }
    }
    if (nullable)
      fields.clear = {
        type: "array",
        items: { type: "string" },
        description: "Nullable fields to reset.",
      };

    // Advertise the flat schema; validate against the chosen action after dispatch.
    const wireSchema = {
      type: "object",
      properties: fields,
      required: ["action"],
    } as JsonSchemaType;
    const inputSchema = {
      "~standard": {
        version: 1 as const,
        vendor: "zack",
        jsonSchema: { input: () => wireSchema, output: () => wireSchema },
        validate(input: unknown) {
          if (!input || typeof input !== "object" || Array.isArray(input))
            return { issues: [{ message: "Pass an object with an action." }] };
          return { value: input as Record<string, unknown> };
        },
      },
    };
    const validators = new Map<Field, ReturnType<typeof fromJsonSchema>>();
    server.registerTool(
      `zack_${group}`,
      {
        description: usage.length
          ? `${description}. Required: ${usage.join("; ")}.`
          : `${description}.`,
        inputSchema,
        annotations: {
          readOnlyHint: [...actions.values()].every((op) => op.kind === "read"),
          destructiveHint: [...actions.values()].some(
            (op) => op.kind === "destructive",
          ),
        },
      },
      async (args) => {
        const { action, clear, ...input } = args as Record<string, unknown>;
        try {
          const op =
            typeof action === "string" ? actions.get(action) : undefined;
          if (!op) throw new Error(`action: Choose ${valid.join(", ")}.`);
          const allowed = properties(op);
          if (clear !== undefined) {
            if (
              !nullable ||
              !Array.isArray(clear) ||
              clear.some((key) => typeof key !== "string")
            )
              throw new Error("clear: Pass an array of nullable field names.");
            for (const key of clear) {
              if (
                !Object.hasOwn(allowed, key) ||
                !allowed[key].anyOf?.some((item) => item.type === "null")
              )
                throw new Error(`clear: ${key} cannot be reset for ${action}.`);
              if (Object.hasOwn(input, key))
                throw new Error(
                  `${key}: Remove the value when resetting this field.`,
                );
              Object.defineProperty(input, key, {
                value: null,
                enumerable: true,
              });
            }
          }
          const unexpected = Object.keys(input).filter((key) =>
            key === "resolution"
              ? !Object.hasOwn(allowed, "action")
              : !Object.hasOwn(allowed, key),
          );
          const missing = (op.input.required ?? [])
            .map(wireKey)
            .filter((key) => !Object.hasOwn(input, key));
          const invalid: string[] = [];
          for (const [key, value] of Object.entries(input)) {
            if (unexpected.includes(key)) continue;
            const field = allowed[opKey(key)];
            let schema = validators.get(field);
            if (!schema) {
              schema = fromJsonSchema(field as JsonSchemaType);
              validators.set(field, schema);
            }
            const result = await schema["~standard"].validate(value);
            if (result.issues) {
              const descriptor = publicField(field);
              const expected =
                descriptor.enum?.join(" | ") ??
                descriptor.description ??
                descriptor.type;
              invalid.push(expected ? `${key} (${expected})` : key);
            }
          }
          const errors = [
            missing.length ? `Missing: ${missing.join(", ")}.` : "",
            unexpected.length
              ? `Fields unavailable for ${action}: ${unexpected.join(", ")}.`
              : "",
            invalid.length ? `Invalid: ${invalid.join("; ")}.` : "",
          ].filter(Boolean);
          if (errors.length) throw new Error(errors.join(" "));
          const data = await invoke(
            op.name,
            Object.fromEntries(
              Object.entries(input).map(([key, value]) => [opKey(key), value]),
            ),
          );
          const structuredContent = JSON.parse(JSON.stringify({ data }));
          return {
            structuredContent,
            content: [{ type: "text", text: resultText(data, op.summary) }],
          };
        } catch (error) {
          const message =
            error instanceof Error ? error.message : "Operation failed.";
          const hint =
            error && typeof error === "object" && "hint" in error
              ? error.hint
              : undefined;
          return {
            isError: true,
            content: [
              {
                type: "text",
                text:
                  hint && !message.includes(String(hint))
                    ? `${message} ${hint}`
                    : message,
              },
            ],
          };
        }
      },
    );
  }
  return server;
}
