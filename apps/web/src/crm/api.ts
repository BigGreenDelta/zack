import { type QueryClient, queryOptions } from "@tanstack/react-query";

/**
 * The project CRM over `/api/v1/crm/*`: contacts, their stage in the
 * pipeline and what happened with them (meetings, calls, mails, notes).
 * Every request names its path as a literal, so `bun run parity` can read
 * which endpoints the web uses; a query string is appended by `withQuery`
 * without widening that literal.
 */

export const crmStages = [
  "lead",
  "contacted",
  "meeting",
  "proposal",
  "won",
  "lost",
] as const;
export type CrmStage = (typeof crmStages)[number];

export const crmKinds = ["meeting", "call", "email", "note"] as const;
export type CrmKind = (typeof crmKinds)[number];

export type CrmContact = {
  id: string;
  projectId: string;
  name: string;
  company: string | null;
  role: string | null;
  email: string | null;
  phone: string | null;
  stage: CrmStage;
  valueCents: number | null;
  nextStep: string | null;
  nextStepOn: string | null;
  /** The open task the next step is; none for one typed before it became a task. */
  nextStepTask: number | null;
  ownerId: string | null;
  notes: string | null;
  sharedDraft?: boolean;
  createdAt: string;
  updatedAt: string;
  archivedAt: string | null;
  owner: { handle: string | null; name: string | null } | null;
  project: { slug: string; name: string; color: string | null };
  interactionCount: number;
  meetingCount: number;
  lastInteractionAt: string | null;
  lastInteractionTitle: string | null;
};

export type CrmPipeline = {
  byStage: Record<CrmStage, number>;
  totalValueCents: number;
  openCount: number;
  meetingCount: number;
};

export type CrmInteraction = {
  id: string;
  contactId: string;
  kind: CrmKind;
  title: string;
  summary: string | null;
  occurredAt: string;
  meetingId: string | null;
  meetingTitle: string | null;
  taskId: string | null;
  taskNum: number | null;
  author: {
    handle: string | null;
    name: string | null;
    kind: "human" | "agent" | null;
  } | null;
};

export type CrmMeeting = {
  id: string;
  title: string;
  startedAt: string | null;
  endedAt: string | null;
  provider: string | null;
};

export type CrmDossier = {
  contact: CrmContact;
  interactions: CrmInteraction[];
  meetings: CrmMeeting[];
};

export type ContactFields = {
  name: string;
  company?: string | null;
  role?: string | null;
  email?: string | null;
  phone?: string | null;
  stage?: CrmStage;
  valueCents?: number | null;
  nextStep?: string | null;
  nextStepOn?: string | null;
  owner?: string | null;
  notes?: string | null;
};

export type LogInput = {
  contactId: string;
  title: string;
  kind?: CrmKind;
  summary?: string;
  occurredAt?: string;
  meetingId?: string | null;
  advanceStage?: boolean;
  nextStep?: string;
  nextStepOn?: string;
};

export class CrmError extends Error {
  constructor(
    public code: string,
    message: string,
  ) {
    super(message);
  }
}

/**
 * `path` with its query string; the type stays the literal path so the
 * parity check still sees which endpoint is called.
 */
export function withQuery<P extends string>(
  path: P,
  params: Record<string, string | undefined>,
): P {
  const search = new URLSearchParams();
  for (const [key, value] of Object.entries(params))
    if (value !== undefined && value !== "") search.set(key, value);
  const query = search.toString();
  return (query ? `${path}?${query}` : path) as P;
}

async function envelope<T>(response: Response | null): Promise<T> {
  if (!response) throw new CrmError("offline", "offline");
  const result = await response.json().catch(() => null);
  if (!result?.ok)
    throw new CrmError(
      result?.error?.code ?? "internal",
      result?.error?.message ?? String(response.status),
    );
  return result.data as T;
}

const json = { accept: "application/json" };
const send = { ...json, "content-type": "application/json" };

export async function listContacts(project: string, includeArchived = false) {
  const response = await fetch(
    withQuery("/api/v1/crm/contacts", {
      project,
      includeArchived: includeArchived ? "true" : undefined,
    }),
    { headers: json },
  ).catch(() => null);
  return envelope<{ contacts: CrmContact[]; pipeline: CrmPipeline }>(response);
}

export async function getContact(id: string) {
  const response = await fetch(withQuery("/api/v1/crm/contact", { id }), {
    headers: json,
  }).catch(() => null);
  return envelope<CrmDossier>(response);
}

export async function createContact(
  input: ContactFields & { project: string },
) {
  const response = await fetch("/api/v1/crm/contacts", {
    method: "POST",
    headers: send,
    body: JSON.stringify(input),
  }).catch(() => null);
  return envelope<CrmContact>(response);
}

export async function updateContact(id: string, patch: Partial<ContactFields>) {
  const response = await fetch("/api/v1/crm/contact-update", {
    method: "POST",
    headers: send,
    body: JSON.stringify({ id, ...patch }),
  }).catch(() => null);
  return envelope<CrmContact>(response);
}

export async function archiveContact(id: string, archived: boolean) {
  const response = await fetch("/api/v1/crm/contact-archive", {
    method: "POST",
    headers: send,
    body: JSON.stringify({ id, archived }),
  }).catch(() => null);
  return envelope<CrmContact>(response);
}

export async function logInteraction(input: LogInput) {
  const response = await fetch("/api/v1/crm/interaction", {
    method: "POST",
    headers: send,
    body: JSON.stringify(input),
  }).catch(() => null);
  return envelope<{
    interaction: CrmInteraction;
    task?: { id: string; num: number; title: string };
  }>(response);
}

export const crmKeys = {
  all: ["crm"] as const,
  contacts: (project: string, archived: boolean) =>
    ["crm", "contacts", project, archived] as const,
  contact: (id: string) => ["crm", "contact", id] as const,
};

export const contactsQuery = (project: string, archived = false) =>
  queryOptions({
    queryKey: crmKeys.contacts(project, archived),
    queryFn: () => listContacts(project, archived),
    staleTime: 15_000,
  });

export const contactQuery = (id: string) =>
  queryOptions({
    queryKey: crmKeys.contact(id),
    queryFn: () => getContact(id),
    staleTime: 10_000,
  });

/** Writes the changed contact into every cached list and its dossier. */
export function patchCached(
  client: QueryClient,
  id: string,
  patch: (contact: CrmContact) => CrmContact,
) {
  client.setQueriesData<{ contacts: CrmContact[]; pipeline: CrmPipeline }>(
    { queryKey: ["crm", "contacts"] },
    (data) =>
      data && {
        ...data,
        contacts: data.contacts.map((c) => (c.id === id ? patch(c) : c)),
        pipeline: pipelineOf(
          data.contacts.map((c) => (c.id === id ? patch(c) : c)),
        ),
      },
  );
  client.setQueryData<CrmDossier>(
    crmKeys.contact(id),
    (data) => data && { ...data, contact: patch(data.contact) },
  );
}

/** The same summary the server computes, for an optimistic list. */
export function pipelineOf(contacts: CrmContact[]): CrmPipeline {
  const pipeline: CrmPipeline = {
    byStage: {
      lead: 0,
      contacted: 0,
      meeting: 0,
      proposal: 0,
      won: 0,
      lost: 0,
    },
    totalValueCents: 0,
    openCount: 0,
    meetingCount: 0,
  };
  for (const c of contacts) {
    pipeline.byStage[c.stage]++;
    pipeline.totalValueCents += c.valueCents ?? 0;
    if (c.stage !== "won" && c.stage !== "lost") pipeline.openCount++;
    pipeline.meetingCount += c.meetingCount;
  }
  return pipeline;
}

/**
 * Euros as typed ("24.500", "1.200,50", "1200.5", "3k") to cents; empty is
 * null, anything unreadable is undefined.
 */
export function parseEuros(text: string): number | null | undefined {
  const raw = text.trim().replace(/[€\s]/g, "").toLowerCase();
  if (!raw) return null;
  const thousand = raw.endsWith("k");
  let digits = thousand ? raw.slice(0, -1) : raw;
  const comma = digits.lastIndexOf(",");
  const dot = digits.lastIndexOf(".");
  if (comma > -1 && dot > -1)
    digits =
      comma > dot
        ? digits.replaceAll(".", "").replace(",", ".")
        : digits.replaceAll(",", "");
  else if (comma > -1)
    digits =
      digits.length - comma === 4 && digits.split(",").length === 2
        ? digits.replace(",", "")
        : digits.replaceAll(",", ".");
  else if (dot > -1 && /^\d{1,3}(\.\d{3})+$/.test(digits))
    digits = digits.replaceAll(".", "");
  if (!/^\d+(\.\d{1,2})?$/.test(digits)) return undefined;
  const cents = Math.round(Number(digits) * (thousand ? 1000 : 1) * 100);
  return Number.isSafeInteger(cents) && cents <= 2147483647 ? cents : undefined;
}

/** Matches a contact against a search across what a person would type. */
export function matchesSearch(contact: CrmContact, query: string) {
  const words = query.trim().toLocaleLowerCase().split(/\s+/).filter(Boolean);
  if (!words.length) return true;
  const hay = [
    contact.name,
    contact.company,
    contact.role,
    contact.email,
    contact.phone,
    contact.nextStep,
    contact.lastInteractionTitle,
  ]
    .filter(Boolean)
    .join(" ")
    .toLocaleLowerCase();
  return words.every((word) => hay.includes(word));
}
