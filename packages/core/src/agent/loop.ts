import type Anthropic from "@anthropic-ai/sdk";
import { type Language, t } from "@zack/i18n";
import { and, eq, isNotNull, isNull, sql } from "drizzle-orm";
import { hidesFrom, readFor } from "../acl/recipients.ts";
import { actorHandle } from "../agent-handles.ts";
import { agentCandidate } from "../agent-name.ts";
import type { Extractor } from "../ai/index.ts";
import { AiUnavailable } from "../ai/problem.ts";
import {
  type AreaState,
  defaultAreaIds,
  listedArea,
  namespaceArea,
} from "../area-definitions.ts";
import {
  areaDisabled,
  isAreaOn,
  readAreas,
  visibleManifest,
} from "../areas.ts";
import { type Db, deferredTransaction } from "../db/index.ts";
import * as s from "../db/schema.ts";
import { OpError } from "../errors.ts";
import type { EventBus } from "../events.ts";
import { languageOfActor } from "../language.ts";
import type { Actor, OpContext } from "../ops/define.ts";
import {
  invokeOp,
  invokeOpWithEvents,
  manifest,
  normalizeOpError,
} from "../ops/index.ts";
import { taskIsRecord } from "../ops/records.ts";
import { keyOf, projectKey, taskLabels, taskNum } from "../task-keys.ts";
import { referencesIn } from "../task-text.ts";
import {
  errorText,
  type GroupedTool,
  groupedTools,
  resultText,
} from "../tools.ts";
import {
  type Authorization,
  type Authorizer,
  parseAuthorization,
} from "./authorize.ts";
import {
  actionLabel,
  describeChanges,
  describeOp,
  keyedInput,
} from "./labels.ts";
import type { AgentModel, AgentToolSpec } from "./model.ts";
import {
  agentMayUse,
  type Command,
  type Decision,
  decide,
  needsTaskFacts,
  noRefs,
  type Refs,
  stateful,
  type TaskFacts,
  type TurnFacts,
  verifyEntry,
} from "./policy.ts";
import { agentSystemPrompt } from "./prompt.ts";
import {
  claimLease,
  createAction,
  repairMessages,
  type Session,
  Superseded,
  saveSession,
  turnStopped,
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
  | { kind: "draft"; key?: string; num: number; title: string; action: string }
  | {
      kind: "action";
      mode: "confirm" | "propose" | "undo" | "suggestion";
      action: string;
      label: string;
      /** The stored target and changes, so the click decides on what will run. */
      detail?: string;
      /** The preview shortens or reflows a value: approve only from the full view. */
      full?: boolean;
      /** Too large even for the full view: no approval in Slack. */
      large?: boolean;
      /** The item in Zack ("task:12", "doc:slug"). */
      target?: string;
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
    "Extract draft tasks and timeline entries from a thread, transcript or voice message in <attachments>.",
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

function toolSpecs(tools: GroupedTool[]): AgentToolSpec[] {
  return [
    ...tools.map(({ name, description, inputSchema }) => {
      // The loop owns receipts and confirmation. Task duplicate acknowledgements
      // are a legacy client field with no effect on creation.
      const properties = { ...inputSchema.properties };
      delete properties.idempotencyKey;
      if (name === "zack_task") {
        delete properties.confirmed;
        delete properties.notDuplicateOf;
      }
      return {
        name,
        description,
        input_schema: { ...inputSchema, properties },
      };
    }),
    extractTool,
  ];
}

/** The default workspace catalog for callers without a session (e.g. evals). */
export const agentTools = toolSpecs(
  groupedTools(manifest, (op) => {
    const area = listedArea(op.name);
    return (
      agentMayUse(op) &&
      (area === "core" || defaultAreaIds.some((id) => id === area))
    );
  }),
);

const maxResult = 6_000;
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
function firstItems(items: unknown[], budget: number) {
  const preview = [];
  for (const item of items) {
    budget -= JSON.stringify(item).length + (preview.length ? 1 : 0);
    if (budget < 0) break;
    preview.push(item);
  }
  return preview;
}

function serialize(data: unknown) {
  const value = compact(data) ?? null;
  const text = JSON.stringify(value);
  if (value === null || text.length <= maxResult) return text;
  const summary = {
    truncated: true,
    totalBytes: Buffer.byteLength(text),
    count: Array.isArray(value)
      ? value.length
      : typeof value === "string"
        ? 1
        : Object.keys(value).length,
    hint: "Filter more narrowly or open one item by id/slug.",
  };
  if (Array.isArray(value)) {
    const budget =
      maxResult - JSON.stringify({ ...summary, preview: [] }).length;
    return JSON.stringify({ ...summary, preview: firstItems(value, budget) });
  }
  if (typeof value === "string")
    return JSON.stringify({
      ...summary,
      preview: value.slice(0, 900),
    });
  const keys = firstItems(Object.keys(value), 512);
  const preview: Record<string, unknown> = {};
  let budget = maxResult - JSON.stringify({ ...summary, keys, preview }).length;
  for (const [key, item] of Object.entries(value)) {
    const sample =
      typeof item === "string" && item.length > 2000
        ? `${item.slice(0, 2000)}…`
        : Array.isArray(item)
          ? firstItems(item, budget - JSON.stringify(key).length - 4)
          : item;
    const cost = JSON.stringify({ [key]: sample }).length - 1;
    if (cost > budget) continue;
    preview[key] = sample;
    budget -= cost;
  }
  return JSON.stringify({ ...summary, keys, preview });
}

const tagPattern =
  /<\/?(?=request_context|request|thread|attachments|attachment)/giu;
/** Keeps other people's text from closing or opening our tags. */
export function fence(text: string) {
  return text.replace(tagPattern, (match) => match.replace("<", "‹"));
}

export function composeUserMessage(input: {
  requester: Actor;
  language?: "en" | "de";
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
    `<request_context>\nPerson: ${input.requester.name} (@${input.requester.handle}), Rolle ${input.requester.role}\nRecipient language: ${input.language ?? input.requester.language ?? "en"}\nJetzt: ${day} (${tz})${input.place ? `\nOrt: ${fence(input.place)}` : ""}\n</request_context>`,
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
  const find = async (handle: string) =>
    (
      await runtime.db
        .select()
        .from(s.actor)
        .where(
          and(
            actorHandle(handle),
            eq(s.actor.kind, "agent"),
            eq(s.actor.ownerId, requester.id),
          ),
        )
    )[0];
  const handle = agentCandidate("zack", requester.handle);
  const existing = (await find(handleFor(requester))) ?? (await find(handle));
  if (existing) return existing.disabledAt ? undefined : existing;
  if (!handle) return undefined;
  try {
    await invokeOp(
      { ...runtime, actor: requester, via, now: new Date(), deferred },
      "agent.create",
      {
        handle,
        name: `Zack für ${requester.name.split(/\s+/)[0] || requester.handle}`,
      },
    );
  } catch (error) {
    // A concurrent turn may have created it; anything else means no delegate.
    if (!(error instanceof OpError && error.code === "conflict")) throw error;
  }
  const created = await find(handle);
  return created && !created.disabledAt ? created : undefined;
}

/** Weight and status of a task, read where the decision is taken. */
async function taskFacts(db: Db, id: unknown) {
  const num = await taskNum(db, String(id));
  if (!num) return undefined;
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
 * The buttons for one extraction result, as stored with the result itself
 * (the source processor writes them in the same transaction as the drafts).
 * Every caller (the turn, a replay, the late completion job) gets the same set.
 */
export async function sourceCards(
  db: Db,
  input: { sessionId: string; sourceId: string },
  /** The requester's: the cards are theirs to decide. */
  language: Language,
): Promise<AgentCard[]> {
  const actions = await db
    .select()
    .from(s.agentAction)
    .where(
      and(
        eq(s.agentAction.sessionId, input.sessionId),
        eq(s.agentAction.status, "pending"),
        sql`${s.agentAction.meta}->>'source' = ${input.sourceId}`,
      ),
    )
    .orderBy(s.agentAction.createdAt);
  const timeline: AgentCard[] = [];
  const drafts: AgentCard[] = [];
  for (const action of actions) {
    if (action.kind === "draft") {
      const [task] = await db
        .select({ num: s.task.num, title: s.task.title })
        .from(s.task)
        .where(eq(s.task.num, Number(action.input.id)));
      if (task)
        drafts.push({
          kind: "draft",
          ...task,
          key: await keyOf(db, task),
          action: action.id,
        });
    } else
      timeline.push({
        kind: "action",
        mode: "propose",
        action: action.id,
        label: actionLabel(action, language),
        ...describeChanges(action.op, action.input, language),
      });
  }
  return [...timeline, ...drafts];
}

function finalText(message: Message | undefined) {
  if (message?.role !== "assistant") return "";
  if (typeof message.content === "string") return message.content;
  return message.content
    .flatMap((block) => (block.type === "text" ? [block.text] : []))
    .join("\n")
    .trim();
}

// jsonb reorders object keys on reload. Send the same bytes for new and
// reloaded blocks, including nested tool inputs, without reordering arrays.
function ordered(value: unknown): unknown {
  if (Array.isArray(value)) return value.map(ordered);
  if (!value || typeof value !== "object") return value;
  return Object.fromEntries(
    Object.keys(value)
      .sort()
      .map((key) => [key, ordered((value as Record<string, unknown>)[key])]),
  );
}

/**
 * A thread has several people. What Zack looked up for one of them stays out
 * of the prompt for another from whom a project is hidden; what it answered is
 * in the thread for everyone.
 */
function withoutForeign(session: Session, requester: string): Session {
  const turns = Object.values(session.journal.turns).sort(
    (a, b) => a.start - b.start,
  );
  const foreign = (index: number) =>
    turns.findLast((turn) => turn.start <= index)?.requesterId !== requester;
  return {
    ...session,
    messages: (session.messages as Message[]).map((message, index) =>
      message.role !== "user" ||
      !Array.isArray(message.content) ||
      !foreign(index)
        ? message
        : {
            ...message,
            content: message.content.map((block) =>
              block.type === "tool_result"
                ? { ...block, content: "Read for someone else. Read again." }
                : block,
            ),
          },
    ),
  };
}

function windowed(session: Session) {
  const messages = session.messages as Message[];
  const starts = Object.values(session.journal.turns)
    .map((turn) => turn.start)
    .sort((a, b) => a - b);
  // Turns 1–9 append. At turn 10 keep six, then grow to nine again.
  if (starts.length <= 9) return messages;
  const dropped = 4 * Math.floor((starts.length - 6) / 4);
  const from = starts[dropped];
  // Compact only at a block boundary. Keep recent tool results and every
  // tool id, and omit thinking produced under the previous prefix.
  const recent = starts[dropped + 4];
  const boundary = starts[dropped + 5];
  return messages.slice(from).map((message, index) => {
    if (from + index >= boundary || !Array.isArray(message.content))
      return message;
    if (message.role === "user") {
      if (from + index >= recent) return message;
      return {
        ...message,
        content: message.content.map((block) =>
          block.type === "tool_result" &&
          typeof block.content === "string" &&
          block.content.length > 1_000
            ? {
                ...block,
                content: "Earlier result omitted. Read again if needed.",
              }
            : block,
        ),
      };
    }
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
  /** The requester's language, when the caller already read it. */
  language?: Language;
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
  /** This Zack instance's public URL: only its task links name a task. */
  appUrl?: string;
  onProgress?: (progress: AgentProgress) => void | Promise<void>;
}): Promise<AgentTurnResult> {
  const { runtime, model, requester, via } = options;
  const { db } = runtime;
  const maxSteps = options.maxSteps ?? 8;
  // This run takes the session: an older run still going is fenced off.
  let session = await claimLease(db, options.sessionId);
  if (!session) throw new Error("Unknown session.");
  const lease = session.lease;
  const record = session.journal.turns[options.turnId];
  if (!record) throw new Error("Turn was not started.");
  // The person first, before anything stored is handed out (also after a
  // Slack account was remapped to another Zack person).
  // Progress lines, card labels and buttons are the requester's to read.
  const language = options.language ?? (await languageOfActor(db, requester));
  if (record.requesterId !== requester.id)
    return {
      answer: t(language, "serverSlack.continueOwnOnly"),
      cards: [],
      stopped: false,
      steps: 0,
      pending: [],
    };
  const state = record as typeof record & {
    steps?: number;
    writes?: number;
    authorization?: Authorization;
    /** The verified commands, one per authorisation entry (null: none). */
    commands?: (Command | null)[];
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
    commands: state.commands ?? [],
    used: [],
    writes: state.writes ?? 0,
  };
  // A resumed turn belongs to one place in the transcript.
  const overtaken = Object.values(session.journal.turns).some(
    (turn) => turn.start > record.start,
  );
  const cards = (record.cards ?? []) as AgentCard[];
  const limited = await hidesFrom(db, requester.id);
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
    state.cards = cards;
  };
  const save = async () => {
    remember();
    await saveSession(db, { ...session, messages }, lease);
  };
  const isStopped = (row: {
    at: string | null;
    meta: Record<string, unknown> | null;
  }) =>
    // Stop belongs to the turn it was pressed on.
    !!options.signal?.aborted ||
    turnStopped({ stopRequestedAt: row.at, meta: row.meta }, options.turnId);
  const stopped = async () => {
    const [row] = await db
      .select({ at: s.agentSession.stopRequestedAt, meta: s.agentSession.meta })
      .from(s.agentSession)
      .where(eq(s.agentSession.id, session.id));
    return !row || isStopped(row);
  };
  /**
   * Admits a write: inside its transaction, the session row is locked (Stop
   * updates the same row, so it waits or is seen), the run must still hold the
   * lease, and Stop must not have been pressed.
   */
  async function admit(tx: Db) {
    const [row] = await tx
      .select({
        lease: s.agentSession.lease,
        at: s.agentSession.stopRequestedAt,
        meta: s.agentSession.meta,
      })
      .from(s.agentSession)
      .where(eq(s.agentSession.id, session.id))
      .for("update");
    if (!row || row.lease !== lease) throw new Superseded();
    if (isStopped(row)) throw new Error("stopped");
  }
  /**
   * Every change of a turn. Its receipt is inserted first, in the change's own
   * transaction: a second worker on the same call conflicts and gets the
   * stored outcome; a consumed authorisation entry is unique per turn. The
   * change, its receipt and the journal commit together; live events go out
   * only after that commit.
   */
  async function commit(
    useId: string,
    run: (
      tx: Db,
      deferred: Deferred,
    ) => Promise<{ text: string; entry?: number }>,
  ) {
    const before = {
      cards: cards.length,
      writes: facts.writes,
      pending: state.pending,
    };
    try {
      return await deferredTransaction(db, async (tx, deferred) => {
        await admit(tx);
        const receipt = and(
          eq(s.agentReceipt.sessionId, session.id),
          eq(s.agentReceipt.callId, useId),
        );
        const claimed = await tx
          .insert(s.agentReceipt)
          .values({
            sessionId: session.id,
            turnId: options.turnId,
            callId: useId,
          })
          .onConflictDoNothing()
          .returning();
        if (!claimed.length) {
          const [prior] = await tx
            .select({ result: s.agentReceipt.result })
            .from(s.agentReceipt)
            .where(receipt);
          return prior?.result ?? "";
        }
        facts.used = (
          await tx
            .select({ entry: s.agentReceipt.entry })
            .from(s.agentReceipt)
            .where(
              and(
                eq(s.agentReceipt.sessionId, session.id),
                eq(s.agentReceipt.turnId, options.turnId),
                isNotNull(s.agentReceipt.entry),
              ),
            )
        ).map((row) => Number(row.entry));
        const { text, entry } = await run(tx, deferred);
        await tx
          .update(s.agentReceipt)
          .set({ result: text, entry: entry ?? null })
          .where(receipt);
        session.journal.calls[useId] = { status: "done", result: text };
        remember();
        await saveSession(tx, { ...session, messages }, lease);
        return text;
      });
    } catch (error) {
      cards.length = before.cards;
      facts.writes = before.writes;
      state.pending = before.pending;
      delete session.journal.calls[useId];
      throw error;
    }
  }
  const authorize = async () => {
    if (state.commands) return;
    const today = new Intl.DateTimeFormat("en-CA", {
      timeZone: process.env.ZACK_TZ ?? "Europe/Berlin",
    }).format(new Date());
    // Whoever supplies the authoriser, its answer passes the strict schema,
    // and code checks every entry against the message before it counts. The
    // references are resolved here, once, and stored with the turn.
    state.authorization = parseAuthorization(
      await options.authorizer
        ?.authorize({ request: options.request, today }, options.signal)
        .catch(() => undefined),
    );
    const refs = await readFor(db, requester.id, refsFor);
    const tasks = await readFor(db, requester.id, (db) =>
      referencesIn(db, options.request),
    );
    state.commands = state.authorization.writes.map((entry) =>
      verifyEntry(entry, {
        request: options.request,
        requester: facts.requester,
        tasks,
        refs,
        appUrl: options.appUrl,
      }),
    );
    facts.commands = state.commands;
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

  if (overtaken) return finish(t(language, "slackThread.movedOn"), false);

  // Snapshot before the first model call, including across retries and workers.
  const journal = session.journal as Session["journal"] & {
    toolAreas?: AreaState;
  };
  if (!journal.toolAreas) {
    journal.toolAreas = await readAreas(db);
    await save();
  }
  const tools = groupedTools(
    visibleManifest(manifest, journal.toolAreas),
    agentMayUse,
  );
  const toolsByName = new Map(tools.map((tool) => [tool.name, tool]));
  const catalog = toolSpecs(tools);

  const addCards = (more: AgentCard[]) => {
    for (const card of more)
      if (!cards.some((item) => item.action === card.action)) cards.push(card);
  };

  async function displayInput(
    tx: Db,
    name: string,
    input: Record<string, unknown>,
  ) {
    if (!/^(task\.|comment\.|todo\.plan)/.test(name)) return input;
    const fields = ["id", "to"].flatMap((field) => {
      const match = /^(?:z-)?(\d+)$/i.exec(String(input[field]));
      return match ? [{ field, num: Number(match[1]) }] : [];
    });
    if (!fields.length) return input;
    const key = await readFor(tx, requester.id, (db) =>
      taskLabels(
        db,
        fields.map((f) => f.num),
      ),
    );
    return keyedInput(name, input, key);
  }

  /** Runs one write inside the commit transaction, after the final decision. */
  async function act(
    tx: Db,
    deferred: Deferred,
    decision: Decision,
    opName: string,
    input: Record<string, unknown>,
  ): Promise<string> {
    // The card and progress line are the requester's; the stored label and
    // the tool result keep their one wording whoever asked (`actionLabel`
    // words a stored label for a card).
    const shown = await displayInput(tx, opName, input);
    const label = describeOp(opName, shown, language);
    const stored = describeOp(opName, input, "de");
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
          label: stored,
        });
        cards.push({ kind: "action", mode: "undo", action: undo.id, label });
      }
      return `Ausgeführt für @${requester.handle}: ${resultText(data, describeOp(opName, shown, "de"), opName)}`;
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
        id?: string;
        num?: number;
        title?: string;
        status?: string;
        suggestion?: { id: string } | null;
      };
      const taskKey =
        typeof item?.num === "number"
          ? await readFor(tx, requester.id, (db) =>
              keyOf(db, { num: Number(item.num) }),
            )
          : undefined;
      if (
        item?.status === "draft" &&
        typeof item.num === "number" &&
        typeof item.id === "string"
      ) {
        // Ask records.ts, not the status: a record waits for nobody, and
        // only the person a draft waits for gets the approval button.
        const [task] = await tx
          .select()
          .from(s.task)
          .where(eq(s.task.id, item.id));
        if (task && (await taskIsRecord(tx, task)))
          return `Notiert als ${taskKey ?? `Z-${item.num}`}. Wartet auf niemanden.`;
        const [card] = await tx
          .select({ id: s.inboxItem.id })
          .from(s.inboxItem)
          .where(
            and(
              eq(s.inboxItem.taskId, item.id),
              eq(s.inboxItem.kind, "draft"),
              eq(s.inboxItem.actorId, requester.id),
              isNull(s.inboxItem.clearedAt),
            ),
          );
        if (!card)
          return `Entwurf ${taskKey ?? `Z-${item.num}`} angelegt. Er wartet auf die Person, für die er ist.`;
        await draftCard(item.num, item.title ?? "", tx);
        return `Entwurf ${taskKey ?? `Z-${item.num}`} angelegt. Wartet auf Freigabe per Button.`;
      }
      if (item?.suggestion?.id) {
        const num = { num: `Z-${item.num}` };
        const text = t(language, "serverSlack.suggestionLabel", {
          num: taskKey ?? num.num,
        });
        const action = await createAction(tx, {
          sessionId: session.id,
          kind: "suggestion",
          actorId: requester.id,
          op: "suggestion.apply",
          input: { id: item.suggestion.id },
          declineOp: "suggestion.dismiss",
          declineInput: { id: item.suggestion.id },
          label: t("de", "serverSlack.suggestionLabel", num),
        });
        cards.push({
          kind: "action",
          mode: "suggestion",
          action: action.id,
          label: text,
          ...describeChanges(opName, shown, language, input),
        });
        return `Als Vorschlag an ${taskKey ?? `Z-${item.num}`} gespeichert. Wartet auf Klick.`;
      }
      return `Als Zack-Agent gespeichert: ${resultText(item?.num ? { ...item, key: taskKey } : data, describeOp(opName, shown, "de"), opName)}`;
    }
    const mode = decision.mode === "confirm" ? "confirm" : "propose";
    // A click runs on the task as it is now, or not at all.
    const current = stateful.has(opName)
      ? await readFor(tx, requester.id, (db) => taskFacts(db, input.id))
      : undefined;
    const action = await createAction(tx, {
      sessionId: session.id,
      kind: mode,
      actorId: requester.id,
      op: opName,
      input,
      label: stored,
      meta: {
        ...(delegate ? { runAs: delegate.id } : {}),
        // The input is the verified command, built from the person's own words.
        ...(decision.mode === "confirm" && decision.entry !== undefined
          ? { verified: true }
          : {}),
        ...(current
          ? { expect: { num: current.num, status: current.status } }
          : {}),
      },
    });
    cards.push({
      kind: "action",
      mode,
      action: action.id,
      label,
      ...describeChanges(opName, shown, language, input),
    });
    return `Wartet auf Klick von @${requester.handle}: "${describeOp(opName, shown, "de")}". Nicht erneut aufrufen.`;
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
      meta: { expect: { num, status: "draft" } },
    });
    const key = await readFor(tx, requester.id, (db) => keyOf(db, { num }));
    if (key) cards.push({ kind: "draft", num, key, title, action: action.id });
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
      await admit(tx);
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
        meta: {
          slackJobId: `${session.id}:${use.id}`,
          // Its drafts and buttons commit with the result, unless this turn
          // was stopped by then.
          agent: {
            sessionId: session.id,
            turnId: options.turnId,
            requesterId: requester.id,
          },
        },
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
    if (status === "failed")
      // The same durable notice as a late failure: the surface reports it in
      // the thread, with a retry keyed to the source.
      return {
        text: await commit(use.id, async () => {
          state.pending = [...new Set([...(state.pending ?? []), source.id])];
          return {
            text: `Die Auswertung ist fehlgeschlagen (${error ?? "Fehler"}). Ein Hinweis mit „Nochmal versuchen“ kommt in den Thread.`,
          };
        }),
        ok: false,
      };
    if (status === "processing")
      // Delivered later, once, by the surface's completion job.
      return {
        text: await commit(use.id, async () => {
          state.pending = [...new Set([...(state.pending ?? []), source.id])];
          return {
            text: "Die Auswertung läuft noch. Die Entwürfe kommen hier, sobald sie fertig sind.",
          };
        }),
        ok: true,
      };
    // The cards and the receipt commit together; a replay finds the same cards.
    return {
      text: await commit(use.id, async (tx) => {
        const made = await readFor(tx, requester.id, (db) =>
          sourceCards(
            db,
            { sessionId: session.id, sourceId: source.id },
            language,
          ),
        );
        addCards(made);
        const drafts = made.filter((card) => card.kind === "draft");
        const timeline = made.length - drafts.length;
        const more = timeline
          ? ` ${timeline} Timeline-Einträge warten auf Klick.`
          : "";
        return {
          text: drafts.length
            ? `Entwürfe: ${drafts.map((draft) => (draft.kind === "draft" ? `${draft.key ?? `Z-${draft.num}`} ${draft.title}` : "")).join("; ")}.${more}`
            : `Keine neuen Aufgaben gefunden.${more}`,
        };
      }),
      ok: true,
    };
  }

  async function execute(use: ToolUse): Promise<{ text: string; ok: boolean }> {
    if (use.name === extractTool.name) {
      const title = t(language, "serverAgentLabels.analysing");
      titles.set(use.id, title);
      await progress({ id: use.id, title, status: "in_progress" });
      return extract(use);
    }
    const tool = toolsByName.get(use.name);
    if (!tool) return { text: `Unknown tool ${use.name}.`, ok: false };
    const { op, input } = await tool
      .resolve((use.input ?? {}) as Record<string, unknown>)
      .catch((error: unknown) => {
        throw new OpError("validation", errorText(error));
      });
    if (
      op.name.startsWith("task.") ||
      op.name.startsWith("comment.") ||
      op.name === "todo.plan"
    ) {
      for (const field of ["id", "to"]) {
        const ref = input[field];
        if (typeof ref !== "string" || !projectKey.test(ref)) continue;
        const num = await readFor(db, requester.id, (db) => taskNum(db, ref));
        if (!num) throw new OpError("not_found", "Task not found.");
        input[field] = num;
      }
    }
    const early = decide(op, input, facts);
    if (early.mode === "refuse") return { text: early.reason, ok: false };
    if (early.mode === "read") {
      const title = describeOp(
        op.name,
        await displayInput(db, op.name, input),
        language,
      );
      titles.set(use.id, title);
      await progress({ id: use.id, title, status: "in_progress" });
      const data = await invokeOp(ctx(requester), op.name, input);
      return { text: serialize(data), ok: true };
    }
    await authorize();
    const title = describeOp(
      op.name,
      await displayInput(db, op.name, input),
      language,
    );
    titles.set(use.id, title);
    await progress({ id: use.id, title, status: "in_progress" });
    // The final decision is taken inside the write transaction, on facts read
    // there: nothing that changed during the awaits above slips through.
    const text = await commit(use.id, async (tx, deferred) => {
      // Reads check live areas in invokeOp. A proposal only invokes the
      // operation on click, so check before creating its card too.
      const area = namespaceArea(op.name);
      if (area && area !== "core" && !(await isAreaOn(tx, area)))
        throw areaDisabled(area);
      const task = needsTaskFacts(op.name)
        ? await readFor(tx, requester.id, (db) => taskFacts(db, input.id))
        : undefined;
      const decision = decide(op, input, facts, task);
      const entry =
        decision.mode === "direct" || decision.mode === "confirm"
          ? decision.entry
          : undefined;
      const command = entry === undefined ? undefined : facts.commands[entry];
      // The verified command is the write; the model's arguments only chose it.
      const values: Record<string, unknown> = command
        ? structuredClone(command.input)
        : { ...input };
      if (!command && op.name === "task.create") {
        // Only the person's own words can make a task live: an inferred task is
        // always a draft, also when it waits for a click.
        delete values.confirmed;
        delete values.status;
      }
      // The evidence line of a close is set by code, never by the model.
      if (!command && op.name === "task.status") delete values.note;
      titles.set(
        use.id,
        decision.mode === "direct"
          ? title
          : t(
              language,
              decision.mode === "delegate"
                ? "serverAgentLabels.asDraft"
                : "serverAgentLabels.awaitingClick",
              { title },
            ),
      );
      return {
        text: await act(tx, deferred, decision, op.name, values),
        entry,
      };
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
      if (via === "slack" && !(await isAreaOn(db, "slack")))
        throw areaDisabled("slack");
      await runTools(uses);
      continue;
    }
    if (via === "slack" && !(await isAreaOn(db, "slack")))
      throw areaDisabled("slack");
    const steps = state.steps ?? 0;
    const finalStep = steps >= maxSteps - 1;
    const modelMessages = ordered(
      windowed(limited ? withoutForeign(session, requester.id) : session),
    ) as Message[];
    if (finalStep)
      modelMessages.push({
        role: "system",
        content:
          "Letzter Schritt: Werkzeuge sind aus. Antworte mit dem, was du hast, und sag, was fehlt.",
      });
    let reply: Awaited<ReturnType<AgentModel["respond"]>>;
    try {
      reply = await model.respond(
        {
          system: agentSystemPrompt,
          tools: catalog,
          messages: modelMessages,
          toolChoice: finalStep ? "none" : "auto",
          maxTokens: 8_000,
        },
        options.signal,
      );
    } catch (error) {
      if (options.signal?.aborted) continue;
      // No key, credit or budget: the turn ends here as a finished turn with
      // one plain sentence, keeping the cards and pending sources it has, so
      // a delivery retry replays the answer instead of calling the model.
      if (error instanceof AiUnavailable && error.persistent) {
        repairMessages(messages);
        messages.push({ role: "assistant", content: error.message });
        return finish(error.message, false);
      }
      throw error;
    }
    state.steps = steps + 1;
    if (reply.stopReason === "refusal") {
      // A declined turn is not replayed; the person gets one plain line.
      messages.push({
        role: "assistant",
        content: [
          {
            type: "text",
            text: t(language, "slackThread.chatRefusal"),
          },
        ],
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
        : [{ type: "text", text: t(language, "slackThread.tooLong") }],
    });
    await save();
  }
}
