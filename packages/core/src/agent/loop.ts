import type Anthropic from "@anthropic-ai/sdk";
import { and, eq, isNull, sql } from "drizzle-orm";
import type { Extractor } from "../ai/index.ts";
import { type Db, deferredTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import type { EventBus } from "../events.ts";
import type { Actor, OpContext } from "../ops/define.ts";
import {
  invokeOp,
  invokeOpWithEvents,
  manifest,
  normalizeOpError,
} from "../ops/index.ts";
import { errorText, groupedTools, resultText } from "../tools.ts";
import {
  type Authorization,
  type Authorizer,
  nothingAuthorized,
  parseAuthorization,
} from "./authorize.ts";
import { describeChanges, describeOp } from "./labels.ts";
import type { AgentModel, AgentToolSpec } from "./model.ts";
import {
  agentMayUse,
  authorizedNote,
  type Decision,
  decide,
  needsTaskFacts,
  noRefs,
  type Refs,
  type TaskFacts,
  type TurnFacts,
} from "./policy.ts";
import { agentSystemPrompt } from "./prompt.ts";
import {
  createAction,
  loadSession,
  repairMessages,
  type Session,
  saveSession,
} from "./session.ts";

type Message = Anthropic.MessageParam;
type ToolUse = Anthropic.ToolUseBlock;
type Via = OpContext["via"];

export type AgentAttachment = {
  id: string;
  kind: "thread" | "transcript" | "voice";
  title: string;
  text: string;
  occurredAt?: string;
};
export type AgentProgress = {
  id: string;
  title: string;
  status: "in_progress" | "complete" | "error";
  output?: string;
};
export type AgentCard =
  | { kind: "draft"; num: number; title: string; action: string }
  | {
      kind: "action";
      mode: "confirm" | "propose" | "undo" | "suggestion";
      action: string;
      label: string;
      /** The stored target and changes, so the click decides on what will run. */
      detail?: string;
      /** The preview shortens or reflows a value: offer the full stored input. */
      full?: boolean;
    };
export type AgentTurnResult = {
  answer: string;
  cards: AgentCard[];
  stopped: boolean;
  steps: number;
  /** Sources still being extracted; the surface delivers their cards later. */
  pending: string[];
};
export type AgentRuntime = { db: Db; bus?: EventBus; extractor?: Extractor };
type Deferred = NonNullable<OpContext["deferred"]>;

export const extractTool: AgentToolSpec = {
  name: "zack_extract",
  description:
    "Turn an attachment listed in <attachments> (the current thread, an uploaded transcript, a voice message) into draft tasks and timeline entries. Required: attachment.",
  input_schema: {
    type: "object",
    properties: {
      attachment: { type: "string", description: "Attachment id." },
      instruction: {
        type: "string",
        description: "What to look for, in the requester's words.",
      },
      project: { type: "string", description: "Project slug, if known." },
    },
    required: ["attachment"],
  },
};

const tools = groupedTools(manifest, agentMayUse);
const toolsByName = new Map(tools.map((tool) => [tool.name, tool]));
/** Frozen tool list (with the system prompt, the cached prefix). */
export const agentTools: AgentToolSpec[] = [
  ...tools.map((tool) => ({
    name: tool.name,
    description: tool.description,
    input_schema: tool.inputSchema as Record<string, unknown>,
  })),
  extractTool,
];

const maxResult = 5_000;
function compact(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(compact);
  if (value && typeof value === "object")
    return Object.fromEntries(
      Object.entries(value)
        .filter(
          ([, item]) =>
            item !== null &&
            item !== undefined &&
            !(Array.isArray(item) && !item.length),
        )
        .map(([key, item]) => [key, compact(item)]),
    );
  return value;
}
function serialize(data: unknown) {
  const text = JSON.stringify(compact(data) ?? null);
  return text.length > maxResult
    ? `${text.slice(0, maxResult)}… (gekürzt, filtere genauer)`
    : text;
}

const tagPattern =
  /<\/?(?=request_context|request|thread|attachments|attachment)/giu;
/** Keeps other people's text from closing or opening our tags. */
export function fence(text: string) {
  return text.replace(tagPattern, (match) => match.replace("<", "‹"));
}

export function composeUserMessage(input: {
  requester: Actor;
  now: Date;
  tz?: string;
  place?: string;
  request: string;
  thread?: string;
  attachments?: Pick<AgentAttachment, "id" | "title" | "kind" | "text">[];
}) {
  const tz = input.tz ?? process.env.ZACK_TZ ?? "Europe/Berlin";
  const day = new Intl.DateTimeFormat("de-DE", {
    timeZone: tz,
    weekday: "long",
    year: "numeric",
    month: "2-digit",
    day: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  }).format(input.now);
  const parts = [
    `<request_context>\nPerson: ${input.requester.name} (@${input.requester.handle}), Rolle ${input.requester.role}\nJetzt: ${day} (${tz})${input.place ? `\nOrt: ${fence(input.place)}` : ""}\n</request_context>`,
  ];
  if (input.thread?.trim())
    parts.push(`<thread>\n${fence(input.thread.trim())}\n</thread>`);
  if (input.attachments?.length)
    parts.push(
      `<attachments>\n${input.attachments
        .map(
          (item) =>
            `- ${item.id}: ${fence(item.title)} (${item.kind}, ${item.text.length} Zeichen)`,
        )
        .join("\n")}\n</attachments>`,
    );
  parts.push(`<request>\n${fence(input.request.trim())}\n</request>`);
  return parts.join("\n");
}

const handleFor = (requester: Actor) =>
  `${requester.handle}-zack`.slice(0, 80).replace(/-+$/, "");

/** The requester's own agent actor. Inferred writes run as it, so server guards apply. */
export async function ensureDelegate(
  runtime: AgentRuntime,
  requester: Actor,
  via: Via,
  deferred?: Deferred,
) {
  const find = async () =>
    (
      await runtime.db
        .select()
        .from(s.actor)
        .where(
          and(
            eq(s.actor.handle, handleFor(requester)),
            eq(s.actor.kind, "agent"),
            eq(s.actor.ownerId, requester.id),
          ),
        )
    )[0];
  const existing = await find();
  if (existing) return existing.disabledAt ? undefined : existing;
  try {
    await invokeOp(
      { ...runtime, actor: requester, via, now: new Date(), deferred },
      "agent.create",
      {
        handle: handleFor(requester),
        name: `Zack für ${requester.name.split(/\s+/)[0] || requester.handle}`,
      },
    );
  } catch (error) {
    // A concurrent turn may have created it; anything else means no delegate.
    if (!(error instanceof OpError && error.code === "conflict")) throw error;
  }
  const created = await find();
  return created && !created.disabledAt ? created : undefined;
}

/** Weight and status of a task, read where the decision is taken. */
async function taskFacts(db: Db, id: unknown) {
  const num = Number(String(id ?? "").replace(/^z-/i, ""));
  if (!Number.isInteger(num) || num <= 0) return undefined;
  const [task] = await db
    .select({ num: s.task.num, weight: s.task.weight, status: s.task.status })
    .from(s.task)
    .where(eq(s.task.num, num));
  return task as TaskFacts | undefined;
}
/** Active people and projects: the canonical values authorised names resolve to. */
async function refsFor(db: Db): Promise<Refs> {
  const [people, projects] = await Promise.all([
    db
      .select({ handle: s.actor.handle, name: s.actor.name })
      .from(s.actor)
      .where(and(eq(s.actor.kind, "human"), isNull(s.actor.disabledAt))),
    db
      .select({ slug: s.project.slug, name: s.project.name })
      .from(s.project)
      .where(isNull(s.project.archivedAt)),
  ]);
  return people.length || projects.length ? { people, projects } : noRefs;
}

/**
 * The buttons for one extraction result: a proposal per suggested timeline
 * entry and an approve/decline row per draft. Keyed to the source, so every
 * caller (the turn, a replay, the late completion job) gets the same set once.
 */
export async function sourceCards(
  db: Db,
  input: { sessionId: string; requesterId: string; sourceId: string },
): Promise<AgentCard[]> {
  const [source] = await db
    .select({ meta: s.source.meta })
    .from(s.source)
    .where(eq(s.source.id, input.sourceId));
  if (!source) return [];
  const entries = (source.meta?.timelineSuggestions ?? []) as Record<
    string,
    unknown
  >[];
  const drafts = await db
    .select({ num: s.task.num, title: s.task.title })
    .from(s.task)
    .where(and(eq(s.task.sourceId, input.sourceId), isNull(s.task.trashedAt)))
    .orderBy(s.task.num);
  const existing = await db
    .select()
    .from(s.agentAction)
    .where(
      and(
        eq(s.agentAction.sessionId, input.sessionId),
        sql`${s.agentAction.meta}->>'source' = ${input.sourceId}`,
      ),
    );
  const byMarker = new Map(
    existing.map((action) => [String(action.meta?.marker), action]),
  );
  const ensure = async (
    marker: string,
    values: Omit<typeof s.agentAction.$inferInsert, "sessionId" | "meta">,
  ) =>
    byMarker.get(marker) ??
    (await createAction(db, {
      ...values,
      sessionId: input.sessionId,
      meta: { source: input.sourceId, marker },
    }));
  const cards: AgentCard[] = [];
  for (const [index, entry] of entries.entries()) {
    const label = describeOp("timeline.add", entry);
    const action = await ensure(`timeline:${index}`, {
      kind: "propose",
      actorId: input.requesterId,
      op: "timeline.add",
      input: entry,
      label,
    });
    cards.push({
      kind: "action",
      mode: "propose",
      action: action.id,
      label,
      ...describeChanges("timeline.add", entry),
    });
  }
  for (const draft of drafts) {
    const action = await ensure(`draft:${draft.num}`, {
      kind: "draft",
      op: "task.approve",
      input: { id: draft.num },
      declineOp: "task.reject",
      declineInput: { id: draft.num },
      label: `Z-${draft.num} ${draft.title}`,
    });
    cards.push({ kind: "draft", ...draft, action: action.id });
  }
  return cards;
}

function finalText(message: Message | undefined) {
  if (message?.role !== "assistant") return "";
  if (typeof message.content === "string") return message.content;
  return message.content
    .flatMap((block) => (block.type === "text" ? [block.text] : []))
    .join("\n")
    .trim();
}

function windowed(session: Session) {
  const messages = session.messages as Message[];
  const starts = Object.values(session.journal.turns)
    .map((turn) => turn.start)
    .sort((a, b) => a - b);
  // Keep the last six turns; every turn starts with a plain user message.
  const from = starts.length > 6 ? starts[starts.length - 6] : 0;
  if (!from) return messages;
  // Dropping turns changes the prefix the kept thinking blocks were produced
  // under, so they would no longer be valid: send the window without them.
  return messages.slice(from).map((message) => {
    if (message.role !== "assistant" || !Array.isArray(message.content))
      return message;
    const content = message.content.filter(
      (block) =>
        block.type !== "thinking" && block.type !== "redacted_thinking",
    );
    return {
      ...message,
      content: content.length
        ? content
        : [{ type: "text" as const, text: "…" }],
    };
  });
}

export async function runAgentTurn(options: {
  runtime: AgentRuntime;
  model: AgentModel;
  sessionId: string;
  turnId: string;
  requester: Actor;
  via: Via;
  /** The requester's own words in this turn: the only source of "explicit". */
  request: string;
  /**
   * Reads what the request explicitly authorises, from the request alone.
   * Missing or failing: nothing is authorised and every write takes the
   * inferred route (drafts, suggestions, buttons).
   */
  authorizer?: Authorizer;
  attachments?: AgentAttachment[];
  signal?: AbortSignal;
  maxSteps?: number;
  /** How long an extraction call waits before its results come later (ms). */
  extractionWait?: number;
  onProgress?: (progress: AgentProgress) => void | Promise<void>;
}): Promise<AgentTurnResult> {
  const { runtime, model, requester, via } = options;
  const { db } = runtime;
  const maxSteps = options.maxSteps ?? 8;
  let session = await loadSession(db, options.sessionId);
  const record = session.journal.turns[options.turnId];
  if (!record) throw new Error("Turn was not started.");
  // The person first, before anything stored is handed out (also after a
  // Slack account was remapped to another Zack person).
  if (record.requesterId !== requester.id)
    return {
      answer: "Das kann nur die Person fortsetzen, die gefragt hat.",
      cards: [],
      stopped: false,
      steps: 0,
      pending: [],
    };
  const state = record as typeof record & {
    steps?: number;
    writes?: number;
    authorization?: Authorization;
    used?: number[];
    /** The one extraction this request may run (tool call id). */
    extraction?: string;
    pending?: string[];
  };
  if (record.done)
    return {
      answer: record.answer ?? "",
      cards: (record.cards ?? []) as AgentCard[],
      stopped: !!record.stopped,
      steps: 0,
      pending: state.pending ?? [],
    };
  const facts: TurnFacts = {
    request: options.request,
    requester: { handle: requester.handle, name: requester.name },
    authorization: state.authorization ?? nothingAuthorized,
    used: [...(state.used ?? [])],
    writes: state.writes ?? 0,
  };
  // A resumed turn belongs to one place in the transcript.
  const overtaken = Object.values(session.journal.turns).some(
    (turn) => turn.start > record.start,
  );
  const cards = (record.cards ?? []) as AgentCard[];
  const messages = session.messages as Message[];
  const titles = new Map<string, string>();
  const progress = async (update: AgentProgress) => {
    try {
      await options.onProgress?.(update);
    } catch {
      // Progress is best effort; the answer is what counts.
    }
  };
  const remember = () => {
    state.writes = facts.writes;
    state.used = [...facts.used];
    state.cards = cards;
  };
  const save = async () => {
    remember();
    await saveSession(db, { ...session, messages });
  };
  const stopped = async (tx: Db = db) => {
    if (options.signal?.aborted) return true;
    const [row] = await tx
      .select({ at: s.agentSession.stopRequestedAt, meta: s.agentSession.meta })
      .from(s.agentSession)
      .where(eq(s.agentSession.id, session.id));
    // Stop belongs to the turn it was pressed on.
    return !!row?.at && row.meta?.stopTurn === options.turnId;
  };
  /**
   * Every change of a turn: Stop is checked inside the transaction, right
   * before the change; the change and its journal receipt commit together, and
   * its live events go out only after that commit. After a crash the call
   * either happened and its result is stored, or neither, and it may run again.
   */
  async function commit(
    useId: string,
    run: (tx: Db, deferred: Deferred) => Promise<string>,
  ) {
    const before = {
      cards: cards.length,
      writes: facts.writes,
      used: facts.used.length,
      pending: state.pending,
    };
    try {
      return await deferredTransaction(db, async (tx, deferred) => {
        if (await stopped(tx)) throw new Error("stopped");
        const text = await run(tx, deferred);
        session.journal.calls[useId] = { status: "done", result: text };
        remember();
        await saveSession(tx, { ...session, messages });
        return text;
      });
    } catch (error) {
      cards.length = before.cards;
      facts.writes = before.writes;
      facts.used.length = before.used;
      state.pending = before.pending;
      delete session.journal.calls[useId];
      throw error;
    }
  }
  const authorize = async () => {
    if (state.authorization) return;
    const today = new Intl.DateTimeFormat("en-CA", {
      timeZone: process.env.ZACK_TZ ?? "Europe/Berlin",
    }).format(new Date());
    // Whoever supplies the authoriser, its answer passes the strict schema.
    state.authorization = parseAuthorization(
      await options.authorizer
        ?.authorize(
          { request: options.request, requester: facts.requester, today },
          options.signal,
        )
        .catch(() => undefined),
    );
    facts.authorization = state.authorization;
    await save();
  };
  const ctx = (actor: Actor, tx: Db = db, deferred?: Deferred): OpContext => ({
    db: tx,
    bus: runtime.bus,
    extractor: runtime.extractor,
    actor,
    via,
    now: new Date(),
    deferred,
  });

  const finish = async (answer: string, wasStopped: boolean) => {
    const text = Array.from(answer.trim() || "Fertig.");
    const clipped =
      text.length > 3_000
        ? `${text.slice(0, 2_990).join("")} …`
        : text.join("");
    Object.assign(state, {
      done: true,
      stopped: wasStopped,
      answer: clipped,
    });
    await save();
    return {
      answer: clipped,
      cards,
      stopped: wasStopped,
      steps: state.steps ?? 0,
      pending: state.pending ?? [],
    };
  };

  if (overtaken)
    return finish(
      "Inzwischen ging es im Thread weiter. Frag bitte noch einmal.",
      false,
    );

  const addCards = (more: AgentCard[]) => {
    for (const card of more)
      if (!cards.some((item) => item.action === card.action)) cards.push(card);
  };

  /** Runs one write inside the commit transaction, after the final decision. */
  async function act(
    tx: Db,
    deferred: Deferred,
    decision: Decision,
    opName: string,
    input: Record<string, unknown>,
  ): Promise<string> {
    const label = describeOp(opName, input);
    if (decision.mode === "direct") {
      const { data, events } = await invokeOpWithEvents(
        ctx(requester, tx, deferred),
        opName,
        input,
      );
      facts.writes++;
      if (events?.length) {
        const undo = await createAction(tx, {
          sessionId: session.id,
          kind: "undo",
          actorId: requester.id,
          op: "history.revert",
          input: { id: events[0] },
          label,
        });
        cards.push({ kind: "action", mode: "undo", action: undo.id, label });
      }
      return `Ausgeführt für @${requester.handle}: ${resultText(data, label)}`;
    }
    // Inferred work runs as the agent actor, before or after a click; it never
    // becomes a write of the human.
    const inferred =
      decision.mode === "delegate" ||
      (decision.mode === "propose" && decision.asDelegate);
    const delegate = inferred
      ? await ensureDelegate({ ...runtime, db: tx }, requester, via, deferred)
      : undefined;
    if (inferred && !delegate)
      throw new OpError(
        "forbidden",
        "Dein Zack-Agent ist deaktiviert. Das geht gerade nur in Zack selbst.",
      );
    if (decision.mode === "delegate" && delegate) {
      const { data } = await invokeOpWithEvents(
        ctx(delegate, tx, deferred),
        opName,
        input,
      );
      facts.writes++;
      const item = data as {
        num?: number;
        title?: string;
        status?: string;
        suggestion?: { id: string } | null;
      };
      if (item?.status === "draft" && typeof item.num === "number") {
        await draftCard(item.num, item.title ?? "", tx);
        return `Entwurf Z-${item.num} angelegt. Wartet auf Freigabe per Button.`;
      }
      if (item?.suggestion?.id) {
        const text = `Vorschlag für Z-${item.num}`;
        const action = await createAction(tx, {
          sessionId: session.id,
          kind: "suggestion",
          actorId: requester.id,
          op: "suggestion.apply",
          input: { id: item.suggestion.id },
          declineOp: "suggestion.dismiss",
          declineInput: { id: item.suggestion.id },
          label: text,
        });
        cards.push({
          kind: "action",
          mode: "suggestion",
          action: action.id,
          label: text,
          ...describeChanges(opName, input),
        });
        return `Als Vorschlag an Z-${item.num} gespeichert. Wartet auf Klick.`;
      }
      return `Als Zack-Agent gespeichert: ${resultText(data, label)}`;
    }
    const mode = decision.mode === "confirm" ? "confirm" : "propose";
    const action = await createAction(tx, {
      sessionId: session.id,
      kind: mode,
      actorId: requester.id,
      op: opName,
      input,
      label,
      meta: delegate ? { runAs: delegate.id } : undefined,
    });
    cards.push({
      kind: "action",
      mode,
      action: action.id,
      label,
      ...describeChanges(opName, input),
    });
    return `Wartet auf Klick von @${requester.handle}: "${label}". Nicht erneut aufrufen.`;
  }

  async function draftCard(num: number, title: string, tx: Db) {
    if (cards.some((card) => card.kind === "draft" && card.num === num)) return;
    const action = await createAction(tx, {
      sessionId: session.id,
      kind: "draft",
      op: "task.approve",
      input: { id: num },
      declineOp: "task.reject",
      declineInput: { id: num },
      label: `Z-${num} ${title}`,
    });
    cards.push({ kind: "draft", num, title, action: action.id });
  }

  async function extract(use: ToolUse): Promise<{ text: string; ok: boolean }> {
    const args = (use.input ?? {}) as Record<string, unknown>;
    const attachment = options.attachments?.find(
      (item) => item.id === args.attachment,
    );
    if (!attachment) throw new OpError("validation", "Unbekannter Anhang.");
    // Its own budget: one extraction per request (up to seven drafts each).
    if (state.extraction && state.extraction !== use.id)
      return {
        text: "Pro Anfrage werte ich nur eine Quelle aus. Bitte für die nächste neu fragen.",
        ok: false,
      };
    if (!state.extraction) {
      state.extraction = use.id;
      await save();
    }
    // Inferred work: it runs as the requester's agent actor, so its drafts and
    // timeline entries wait for the requester's click. Idempotent per call.
    const source = await deferredTransaction(db, async (tx, deferred) => {
      if (await stopped(tx)) throw new Error("stopped");
      const delegate = await ensureDelegate(
        { ...runtime, db: tx },
        requester,
        via,
        deferred,
      );
      if (!delegate)
        throw new OpError("forbidden", "Dein Zack-Agent ist deaktiviert.");
      return (await invokeOp(ctx(delegate, tx, deferred), "source.ingest", {
        kind: attachment.kind === "thread" ? "slack" : "transcript",
        title: attachment.title.slice(0, 120),
        text: attachment.text,
        instruction:
          typeof args.instruction === "string"
            ? args.instruction.slice(0, 4000)
            : undefined,
        project: typeof args.project === "string" ? args.project : undefined,
        occurredAt: attachment.occurredAt,
        meta: { slackJobId: `${session.id}:${use.id}` },
      })) as { id: string; status: string };
    });
    const deadline = Date.now() + (options.extractionWait ?? 150_000);
    let status = source.status;
    let error: string | null = null;
    while (status === "processing" && Date.now() < deadline) {
      if (await stopped()) throw new Error("stopped");
      await new Promise((resolve) =>
        setTimeout(resolve, Math.min(500, options.extractionWait ?? 500)),
      );
      const [row] = await db
        .select({ status: s.source.status, error: s.source.error })
        .from(s.source)
        .where(eq(s.source.id, source.id));
      status = row.status;
      error = row.error;
    }
    if (status === "failed") throw new OpError("internal", error ?? "Fehler.");
    if (status === "processing")
      // Delivered later, once, by the surface's completion job.
      return {
        text: await commit(use.id, async () => {
          state.pending = [...new Set([...(state.pending ?? []), source.id])];
          return "Die Auswertung läuft noch. Die Entwürfe kommen hier, sobald sie fertig sind.";
        }),
        ok: true,
      };
    // The cards and the receipt commit together; a replay finds the same cards.
    return {
      text: await commit(use.id, async (tx) => {
        const made = await sourceCards(tx, {
          sessionId: session.id,
          requesterId: requester.id,
          sourceId: source.id,
        });
        addCards(made);
        const drafts = made.filter((card) => card.kind === "draft");
        const timeline = made.length - drafts.length;
        const more = timeline
          ? ` ${timeline} Timeline-Einträge warten auf Klick.`
          : "";
        return drafts.length
          ? `Entwürfe: ${drafts.map((draft) => (draft.kind === "draft" ? `Z-${draft.num} ${draft.title}` : "")).join("; ")}.${more}`
          : `Keine neuen Aufgaben gefunden.${more}`;
      }),
      ok: true,
    };
  }

  async function execute(use: ToolUse): Promise<{ text: string; ok: boolean }> {
    if (use.name === extractTool.name) {
      titles.set(use.id, "Werte aus");
      await progress({ id: use.id, title: "Werte aus", status: "in_progress" });
      return extract(use);
    }
    const tool = toolsByName.get(use.name);
    if (!tool) return { text: `Unknown tool ${use.name}.`, ok: false };
    const { op, input } = await tool
      .resolve((use.input ?? {}) as Record<string, unknown>)
      .catch((error: unknown) => {
        throw new OpError("validation", errorText(error));
      });
    const early = decide(op, input, facts);
    if (early.mode === "refuse") return { text: early.reason, ok: false };
    if (early.mode === "read") {
      const title = describeOp(op.name, input);
      titles.set(use.id, title);
      await progress({ id: use.id, title, status: "in_progress" });
      const data = await invokeOp(ctx(requester), op.name, input);
      return { text: serialize(data), ok: true };
    }
    await authorize();
    const title = describeOp(op.name, input);
    titles.set(use.id, title);
    await progress({ id: use.id, title, status: "in_progress" });
    // The final decision is taken inside the write transaction, on facts read
    // there: nothing that changed during the awaits above slips through.
    const text = await commit(use.id, async (tx, deferred) => {
      const task = needsTaskFacts(op.name)
        ? await taskFacts(tx, input.id)
        : undefined;
      const decision = decide(op, input, facts, task, await refsFor(tx));
      const entry =
        decision.mode === "direct" || decision.mode === "confirm"
          ? decision.entry
          : undefined;
      if (entry !== undefined) facts.used.push(entry);
      if (op.name === "task.create") {
        // Only the person's own words can make a task live: an inferred task is
        // always a draft, also when it waits for a click.
        delete input.confirmed;
        if (entry === undefined) delete input.status;
      }
      if (op.name === "task.status") {
        // The evidence line is the person's words or a plain record, never the model's.
        delete input.note;
        if (entry !== undefined && input.status === "done")
          input.note = authorizedNote(facts.authorization.writes[entry], facts);
      }
      titles.set(
        use.id,
        decision.mode === "direct"
          ? title
          : decision.mode === "delegate"
            ? `${title} · als Entwurf`
            : `${title} · wartet auf Klick`,
      );
      return act(tx, deferred, decision, op.name, input);
    });
    return { text, ok: true };
  }

  async function runTools(uses: ToolUse[]) {
    const results: Anthropic.ToolResultBlockParam[] = [];
    for (const use of uses) {
      if (await stopped()) {
        results.push({
          type: "tool_result",
          tool_use_id: use.id,
          content: "Angehalten.",
          is_error: true,
        });
        continue;
      }
      const journal = session.journal.calls[use.id];
      if (journal?.status === "done") {
        results.push({
          type: "tool_result",
          tool_use_id: use.id,
          content: journal.result ?? "",
        });
        continue;
      }
      if (journal?.status === "started") {
        // Written by older builds before a write; its outcome is unknown.
        results.push({
          type: "tool_result",
          tool_use_id: use.id,
          content:
            "Ergebnis unbekannt (Neustart). Prüfe den Stand mit einer Leseaktion, bevor du es erneut versuchst.",
          is_error: true,
        });
        continue;
      }
      let outcome: { text: string; ok: boolean };
      try {
        outcome = await execute(use);
      } catch (error) {
        if (error instanceof Error && error.message === "stopped")
          outcome = { text: "Angehalten.", ok: false };
        else {
          if (!(error instanceof OpError))
            console.error("Zack agent tool failed.", use.name);
          outcome = { text: errorText(normalizeOpError(error)), ok: false };
        }
      }
      await progress({
        id: use.id,
        title: titles.get(use.id) ?? use.name,
        status: outcome.ok ? "complete" : "error",
        output: outcome.ok ? undefined : outcome.text.slice(0, 200),
      });
      session.journal.calls[use.id] = { status: "done", result: outcome.text };
      results.push({
        type: "tool_result",
        tool_use_id: use.id,
        content: outcome.text,
        ...(outcome.ok ? {} : { is_error: true }),
      });
    }
    messages.push({ role: "user", content: results });
    await save();
  }

  for (;;) {
    session = { ...session, messages };
    const last = messages.at(-1);
    if (await stopped()) {
      repairMessages(messages);
      messages.push({ role: "assistant", content: "Angehalten." });
      return finish("Angehalten.", true);
    }
    if (last?.role === "assistant") {
      const uses =
        typeof last.content === "string"
          ? []
          : last.content.filter(
              (block): block is ToolUse => block.type === "tool_use",
            );
      if (!uses.length) return finish(finalText(last), false);
      await runTools(uses);
      continue;
    }
    const steps = state.steps ?? 0;
    let reply: Awaited<ReturnType<AgentModel["respond"]>>;
    try {
      reply = await model.respond(
        {
          system: agentSystemPrompt,
          tools: agentTools,
          messages: windowed({ ...session, messages }),
          toolChoice: steps >= maxSteps - 1 ? "none" : "auto",
          maxTokens: 8_000,
        },
        options.signal,
      );
    } catch (error) {
      if (options.signal?.aborted) continue;
      throw error;
    }
    state.steps = steps + 1;
    if (reply.stopReason === "refusal") {
      // A declined turn is not replayed; the person gets one plain line.
      messages.push({
        role: "assistant",
        content: [{ type: "text", text: "Dabei kann ich nicht helfen." }],
      });
      await save();
      continue;
    }
    const content = reply.content.length
      ? reply.content
      : [{ type: "text" as const, text: "Fertig.", citations: null }];
    // A cut-off tool call cannot be executed; keep only the text.
    const usable =
      reply.stopReason === "max_tokens"
        ? content.filter((block) => block.type === "text")
        : content;
    messages.push({
      role: "assistant",
      content: usable.length
        ? usable
        : [{ type: "text", text: "Das war zu lang. Frag bitte enger." }],
    });
    await save();
  }
}
