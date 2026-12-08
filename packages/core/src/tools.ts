import {
  fromJsonSchema,
  type JsonSchemaType,
} from "@modelcontextprotocol/server";
import type { ManifestEntry } from "./contract.ts";
import { OpError, operationHint } from "./errors.ts";

// The grouped tool surface shared by MCP and the agent loop: one tool per
// namespace with an `action` enum, generated from the operation registry.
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
  client: "Time tracking clients",
  time: "Timers, timesheets, reports and billing",
  docs: "Zack guides and operation reference",
  idea: "Ideas, assumptions, voting rounds and comments",
  experiment: "Validation experiments and evidence",
  playbook: "Validation experiment playbooks",
  asset: "Portfolio products, contacts and levers",
  link: "Portfolio connections",
  win: "Portfolio proof points",
  routine: "Recurring tasks and run evidence",
};

function address(name: string) {
  const [namespace, ...parts] = name.split(".");
  if (namespace === "suggestion") return ["comment", name];
  if (["actor", "agent", "token"].includes(namespace)) return ["people", name];
  if (name === "me") return ["people", "me"];
  if (name === "sweep") return ["task", "sweep"];
  if (namespace === "assumption" || (namespace === "idea" && parts.length > 1))
    return ["idea", name];
  if (namespace === "evidence") return ["experiment", name];
  return [namespace, parts.join(".") || name];
}

type Field = {
  type?: string;
  description?: string;
  enum?: unknown[];
  items?: Field;
  properties?: Fields;
  required?: string[];
  additionalProperties?: boolean | Field;
  anyOf?: Field[];
};
type Fields = Record<string, Field>;

// The inbox operation already uses "action" for its dismissal reason.
const wireKey = (name: string) => (name === "action" ? "resolution" : name);
const opKey = (name: string) => (name === "resolution" ? "action" : name);

export function resultText(data: unknown, summary: string) {
  const serialized = JSON.stringify(data ?? null);
  if (serialized.length <= 240) return serialized;
  if (Array.isArray(data)) return `${data.length} records.`;
  if (data && typeof data === "object") {
    const item = data as Record<string, unknown>;
    if (typeof item.num === "number")
      return `${"stage" in item ? "I" : "Z"}-${item.num} · ${item.stage ?? item.status ?? ""} · ${item.title ?? ""}`;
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

export function errorText(error: unknown) {
  const message = error instanceof Error ? error.message : "Operation failed.";
  const hint =
    error && typeof error === "object" && "hint" in error
      ? error.hint
      : undefined;
  return hint && !message.includes(String(hint))
    ? `${message} ${hint}`
    : message;
}

function properties(op: ManifestEntry) {
  return (op.input.properties ?? {}) as Fields;
}

function publicField(field: Field): Field {
  const variant =
    field.anyOf?.find((item) => item.type === "string") ??
    field.anyOf?.find((item) => item.type !== "null") ??
    field;
  const {
    type,
    enum: values,
    items,
    properties,
    required,
    additionalProperties,
  } = variant;
  return {
    type,
    enum: values,
    items: items ? publicField(items) : undefined,
    properties,
    required,
    additionalProperties,
    description: field.description ?? variant.description,
  };
}

function mergeFields(previous: Field, next: Field): Field {
  if (
    previous.type === "array" &&
    next.type === "array" &&
    previous.items &&
    next.items
  )
    return { ...previous, items: mergeFields(previous.items, next.items) };
  if (
    previous.type !== next.type ||
    (previous.type === "object" &&
      JSON.stringify(previous.properties) !== JSON.stringify(next.properties))
  ) {
    const variants = [
      ...(previous.anyOf ?? [previous]),
      ...(next.anyOf ?? [next]),
    ];
    return {
      anyOf: [
        ...new Map(
          variants.map((variant) => [JSON.stringify(variant), variant]),
        ).values(),
      ],
      description:
        [
          ...new Set(
            variants.flatMap(({ description }) =>
              description ? [description] : [],
            ),
          ),
        ].join(" ") || undefined,
    };
  }
  return {
    ...previous,
    enum:
      previous.enum && next.enum
        ? [...new Set([...previous.enum, ...next.enum])]
        : undefined,
  };
}

export type GroupedTool = {
  name: string;
  description: string;
  /** Flat JSON Schema advertised to clients; validated per action on resolve. */
  inputSchema: JsonSchemaType;
  readOnly: boolean;
  destructive: boolean;
  /** Maps tool arguments to one operation and its input, or throws a fix-it message. */
  resolve(
    args: Record<string, unknown>,
  ): Promise<{ op: ManifestEntry; input: Record<string, unknown> }>;
};

export function groupedTools(
  manifest: ManifestEntry[],
  include: (op: ManifestEntry) => boolean = () => true,
): GroupedTool[] {
  const tools: GroupedTool[] = [];
  const descriptions = new Map<string, string>(Object.entries(groups));
  for (const op of manifest) {
    const [group] = address(op.name);
    if (!descriptions.has(group)) descriptions.set(group, group);
  }
  for (const [group, description] of descriptions) {
    const actions = new Map(
      manifest.flatMap((op) => {
        const [family, action] = address(op.name);
        return family === group && include(op) ? [[action, op] as const] : [];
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
        fields[fieldKey] = previous ? mergeFields(previous, field) : field;
      }
    }
    if (nullable)
      fields.clear = {
        type: "array",
        items: { type: "string" },
        description: "Nullable fields to reset.",
      };

    const validators = new Map<Field, ReturnType<typeof fromJsonSchema>>();
    tools.push({
      name: `zack_${group}`,
      description: usage.length
        ? `${description}. Required: ${usage.join("; ")}.`
        : `${description}.`,
      inputSchema: {
        type: "object",
        properties: fields,
        required: ["action"],
      } as JsonSchemaType,
      readOnly: [...actions.values()].every((op) => op.kind === "read"),
      destructive: [...actions.values()].some(
        (op) => op.kind === "destructive",
      ),
      async resolve(args) {
        const { action, clear, ...input } = args;
        const op = typeof action === "string" ? actions.get(action) : undefined;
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
        if (errors.length)
          throw new OpError(
            "validation",
            errors.join(" "),
            operationHint(op.name),
          );
        return {
          op,
          input: Object.fromEntries(
            Object.entries(input).map(([key, value]) => [opKey(key), value]),
          ),
        };
      },
    });
  }
  return tools;
}
