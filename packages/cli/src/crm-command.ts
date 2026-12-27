import { parseArgs, stripVTControlCharacters } from "node:util";
import {
  fetchApi,
  getCredentials,
  RemoteError,
  responseData,
} from "./client.ts";
import { Usage } from "./commands.ts";

export const crmUsage = `Usage:
  zack crm list [--project <slug>] [--stage <stage>] [--q <text>] [--json]
  zack crm add --project <slug> --name <name> [--company <company>] [--role <role>]
               [--email <email>] [--phone <phone>] [--stage <stage>] [--value <eur>]
               [--next <text>] [--next-on <YYYY-MM-DD>] [--notes <notes>] [--json]
  zack crm stage <contactId> <stage> [--next <text>] [--next-on <YYYY-MM-DD>] [--json]
  zack crm log <contactId> --title <title> [--kind meeting|call|email|note]
               [--summary <text>] [--next <text>] [--next-on <YYYY-MM-DD>] [--json]
  zack crm show <contactId> [--json]
Stages: lead, contacted, meeting, proposal, won, lost.
--next is a task for the contact's owner, else for you (an agent: its person).
After log it replaces the contact's next step.`;

const flags: Record<string, string[]> = {
  list: ["project", "stage", "q"],
  add: [
    "project",
    "name",
    "company",
    "role",
    "email",
    "phone",
    "stage",
    "value",
    "next",
    "next-on",
    "notes",
  ],
  stage: ["next", "next-on"],
  // --follow-up is the older word for --next here.
  log: ["title", "kind", "summary", "next", "next-on", "follow-up"],
  show: [],
};
function parse(action: string, args: string[]) {
  if (!Object.hasOwn(flags, action)) throw new Usage(crmUsage);
  const options: Record<string, { type: "string" }> = {};
  for (const name of flags[action]) options[name] = { type: "string" };
  try {
    const { positionals, values } = parseArgs({
      args,
      options: { ...options, json: { type: "boolean" } },
      allowPositionals: true,
    });
    const { json: _, ...fields } = values;
    return {
      positionals,
      fields: fields as Record<string, string | undefined>,
    };
  } catch {
    throw new Usage(crmUsage);
  }
}

function cents(value: string) {
  const match = /^(\d+)(?:[.,](\d{1,2}))?$/.exec(value);
  if (!match)
    throw new Usage(
      "Use a non-negative euro amount with at most two decimal places.",
    );
  const amount =
    Number(match[1]) * 100 + Number((match[2] ?? "").padEnd(2, "0"));
  if (amount > 2147483647)
    throw new Usage("The maximum value is 21474836.47 EUR.");
  return amount;
}

async function api<T>(path: string, body?: unknown) {
  const credentials = await getCredentials();
  if (!credentials)
    throw new RemoteError(
      "unauthorized",
      "Run zack login or zack connect first.",
    );
  const response = await fetchApi(
    credentials.url,
    `/api/v1/crm/${path}`,
    {
      method: body === undefined ? "GET" : "POST",
      headers: { "content-type": "application/json", "x-zack-via": "cli" },
      body: body === undefined ? undefined : JSON.stringify(body),
      signal: credentials.signal,
    },
    credentials,
  );
  return responseData<T>(response);
}

type Contact = {
  id: string;
  name: string;
  company: string | null;
  stage: string;
  project: { slug: string };
  nextStep: string | null;
  nextStepOn: string | null;
  nextStepTask?: number | null;
  nextStepKey?: string;
  valueCents: number | null;
  role: string | null;
  phone: string | null;
  email: string | null;
  notes: string | null;
  draftNotice?: string;
  owner: { handle: string } | null;
};
type Entry = {
  kind: string;
  title: string;
  summary: string | null;
  occurredAt: string;
  taskNum?: number | null;
  taskKey?: string;
};
// Normalize eight-bit OSC for Node's VT parser. Retain tabs and line breaks
// in notes, but never let stored values move the terminal cursor.
function terminalText(value: string) {
  return stripVTControlCharacters(value.replaceAll("\x9d", "\x1b]")).replace(
    /\p{Cc}/gu,
    (character) => (character === "\n" || character === "\t" ? character : ""),
  );
}

const line = (row: Contact) =>
  [
    row.id,
    row.name,
    row.company,
    row.project.slug,
    row.stage,
    row.valueCents === null ? null : `${(row.valueCents / 100).toFixed(2)} EUR`,
    row.nextStep,
    row.nextStepOn,
    row.nextStepTask && (row.nextStepKey ?? `Z-${row.nextStepTask}`),
  ]
    .filter(Boolean)
    .join(" · ") + (row.draftNotice ? `\n  ${row.draftNotice}` : "");

function terminalData(value: unknown): unknown {
  if (typeof value === "string") return terminalText(value);
  if (Array.isArray(value)) return value.map(terminalData);
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value).map(([key, field]) => [key, terminalData(field)]),
    );
  return value;
}

function flagsBeforeDelimiter(argv: readonly string[]) {
  const stop = argv.indexOf("--");
  return stop === -1 ? argv : argv.slice(0, stop);
}

export async function runCrmCommand(
  args: string[],
  options?: { json?: boolean },
) {
  const result = await crmCommand(args);
  // Global --select is consumed before dispatch and prints data directly.
  const rawHead = flagsBeforeDelimiter(process.argv.slice(2));
  const argHead = flagsBeforeDelimiter(args);
  const selected = rawHead.some(
    (arg) => arg === "--select" || arg.startsWith("--select="),
  );
  const json =
    options?.json ?? (rawHead.includes("--json") || argHead.includes("--json"));
  return {
    ...result,
    text: terminalText(result.text),
    data: selected && !json ? terminalData(result.data) : result.data,
  };
}

async function crmCommand([action, ...args]: string[]) {
  const { positionals, fields } = parse(action, args);
  const [id, stage] = positionals;
  const expected =
    action === "stage" ? 2 : action === "show" || action === "log" ? 1 : 0;
  if (positionals.length !== expected || positionals.some((v) => !v.trim()))
    throw new Usage(crmUsage);
  if (action === "list") {
    const query = new URLSearchParams();
    for (const [key, value] of Object.entries(fields))
      if (value !== undefined) query.set(key, value);
    const data = await api<{ contacts: Contact[] }>(
      `contacts${query.size ? `?${query}` : ""}`,
    );
    return {
      data,
      summary: `${data.contacts.length} contacts`,
      text: data.contacts.map(line).join("\n") || "No contacts.",
    };
  }
  if (action === "show") {
    const data = await api<{ contact: Contact; interactions: Entry[] }>(
      `contact?${new URLSearchParams({ id })}`,
    );
    const c = data.contact;
    const text = [
      line(c),
      c.role,
      c.email,
      c.phone,
      c.owner && `@${c.owner.handle}`,
      c.notes,
      ...data.interactions.map((e) =>
        [
          `${e.occurredAt} · ${e.kind} · ${e.title}`,
          e.taskNum && (e.taskKey ?? `Z-${e.taskNum}`),
          e.summary,
        ]
          .filter(Boolean)
          .join(" · "),
      ),
    ]
      .filter(Boolean)
      .join("\n");
    return { data, summary: c.name, text };
  }
  if (action === "log") {
    if (!fields.title) throw new Usage(crmUsage);
    const { title, kind, summary, "follow-up": follow } = fields;
    const data = await api<{
      interaction: Entry;
      task?: { num: number; key?: string };
    }>("interaction", {
      contactId: id,
      title,
      kind,
      summary,
      nextStep: fields.next,
      nextStepOn: fields["next-on"],
      createFollowUpTask: follow === undefined ? undefined : { title: follow },
    });
    const text = `${data.interaction.kind} · ${data.interaction.title}${data.task ? ` · ${data.task.key ?? `Z-${data.task.num}`}` : ""}`;
    return { data, summary: text, text };
  }
  if (action === "add" && (!fields.name || !fields.project))
    throw new Usage(crmUsage);
  const { value, next: nextStep, "next-on": nextStepOn, ...rest } = fields;
  const data =
    action === "add"
      ? await api<Contact>("contacts", {
          ...rest,
          nextStep,
          nextStepOn,
          valueCents: value === undefined ? undefined : cents(value),
        })
      : await api<Contact>("contact-update", {
          id,
          stage,
          nextStep,
          nextStepOn,
        });
  return { data, summary: data.name, text: line(data) };
}
