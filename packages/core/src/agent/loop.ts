import type Anthropic from "@anthropic-ai/sdk";
import { and, eq, isNull } from "drizzle-orm";
import type { Extractor } from "../ai/index.ts";
import type { Db } from "../db/index.ts";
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
import { describeOp } from "./labels.ts";
import type { AgentModel, AgentToolSpec } from "./model.ts";
import {
  agentMayUse,
  type Decision,
  decide,
  needsTaskFacts,
  type PersonFacts,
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
    };
export type AgentTurnResult = {
  answer: string;
  cards: AgentCard[];
  stopped: boolean;
  steps: number;
};
export type AgentRuntime = { db: Db; bus?: EventBus; extractor?: Extractor };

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
      { ...runtime, actor: requester, via, now: new Date() },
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
  attachments?: AgentAttachment[];
  signal?: AbortSignal;
  maxSteps?: number;
  onProgress?: (progress: AgentProgress) => void | Promise<void>;
}): Promise<AgentTurnResult> {
  const { runtime, model, requester, via } = options;
  const { db } = runtime;
  const maxSteps = options.maxSteps ?? 8;
  let session = await loadSession(db, options.sessionId);
  const record = session.journal.turns[options.turnId];
  if (!record) throw new Error("Turn was not started.");
  if (record.done)
    return {
      answer: record.answer ?? "",
      cards: (record.cards ?? []) as AgentCard[],
      stopped: !!record.stopped,
      steps: 0,
    };
  const state = record as typeof record & {
    steps?: number;
    created?: number[];
    directWrites?: number;
  };
  const facts: TurnFacts = {
    request: options.request,
    requester: requester.handle,
    created: new Set(state.created ?? []),
    directWrites: state.directWrites ?? 0,
  };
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
  const save = async () => {
    state.created = [...facts.created];
    state.directWrites = facts.directWrites;
    state.cards = cards;
    await saveSession(db, session);
  };
  const stopped = async () => {
    if (options.signal?.aborted) return true;
    const [row] = await db
      .select({ at: s.agentSession.stopRequestedAt })
      .from(s.agentSession)
      .where(eq(s.agentSession.id, session.id));
    return !!row?.at;
  };
  const ctx = (actor: Actor): OpContext => ({
    db,
    bus: runtime.bus,
    extractor: runtime.extractor,
    actor,
    via,
    now: new Date(),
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
    };
  };

  async function act(
    mode: Decision["mode"],
    opName: string,
    input: Record<string, unknown>,
  ) {
    const label = describeOp(opName, input);
    if (mode === "direct") {
      const { data, events } = await invokeOpWithEvents(
        ctx(requester),
        opName,
        input,
      );
      facts.directWrites++;
      const item = data as { num?: number; status?: string } | null;
      if (opName === "task.create" && typeof item?.num === "number")
        facts.created.add(item.num);
      if (events?.length) {
        const undo = await createAction(db, {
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
    if (mode === "delegate") {
      const delegate = await ensureDelegate(runtime, requester, via);
      if (!delegate) return act("propose", opName, input);
      const { data } = await invokeOpWithEvents(ctx(delegate), opName, input);
      const item = data as {
        num?: number;
        title?: string;
        status?: string;
        suggestion?: { id: string } | null;
      };
      if (item?.status === "draft" && typeof item.num === "number") {
        await draftCard(item.num, item.title ?? "");
        return `Entwurf Z-${item.num} angelegt. Wartet auf Freigabe per Button.`;
      }
      if (item?.suggestion?.id) {
        const action = await createAction(db, {
          sessionId: session.id,
          kind: "suggestion",
          op: "suggestion.apply",
          input: { id: item.suggestion.id },
          declineOp: "suggestion.dismiss",
          declineInput: { id: item.suggestion.id },
          label: `Vorschlag für Z-${item.num}`,
        });
        cards.push({
          kind: "action",
          mode: "suggestion",
          action: action.id,
          label: `Vorschlag für Z-${item.num}`,
        });
        return `Als Vorschlag an Z-${item.num} gespeichert. Wartet auf Klick.`;
      }
      return `Als Zack-Agent gespeichert: ${resultText(data, label)}`;
    }
    const action = await createAction(db, {
      sessionId: session.id,
      kind: mode,
      actorId: requester.id,
      op: opName,
      input,
      label,
    });
    cards.push({
      kind: "action",
      mode: mode === "confirm" ? "confirm" : "propose",
      action: action.id,
      label,
    });
    return `Wartet auf Klick von @${requester.handle}: "${label}". Nicht erneut aufrufen.`;
  }

  async function draftCard(num: number, title: string) {
    if (cards.some((card) => card.kind === "draft" && card.num === num)) return;
    const action = await createAction(db, {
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

  async function extract(use: ToolUse) {
    const args = (use.input ?? {}) as Record<string, unknown>;
    const attachment = options.attachments?.find(
      (item) => item.id === args.attachment,
    );
    if (!attachment) throw new OpError("validation", "Unbekannter Anhang.");
    const source = (await invokeOp(ctx(requester), "source.ingest", {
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
    const deadline = Date.now() + 150_000;
    let status = source.status;
    let error: string | null = null;
    while (status === "processing" && Date.now() < deadline) {
      if (await stopped()) throw new Error("stopped");
      await new Promise((resolve) => setTimeout(resolve, 500));
      const [row] = await db
        .select({ status: s.source.status, error: s.source.error })
        .from(s.source)
        .where(eq(s.source.id, source.id));
      status = row.status;
      error = row.error;
    }
    if (status === "processing")
      return "Die Auswertung läuft noch. Die Entwürfe erscheinen im Posteingang.";
    if (status === "failed") throw new OpError("internal", error ?? "Fehler.");
    const drafts = await db
      .select({ num: s.task.num, title: s.task.title })
      .from(s.task)
      .where(and(eq(s.task.sourceId, source.id), isNull(s.task.trashedAt)))
      .orderBy(s.task.num);
    for (const draft of drafts) await draftCard(draft.num, draft.title);
    return drafts.length
      ? `Entwürfe: ${drafts.map((draft) => `Z-${draft.num} ${draft.title}`).join("; ")}`
      : "Keine neuen Aufgaben gefunden.";
  }

  async function execute(use: ToolUse): Promise<{ text: string; ok: boolean }> {
    if (use.name === extractTool.name) {
      titles.set(use.id, "Werte aus");
      await progress({ id: use.id, title: "Werte aus", status: "in_progress" });
      return { text: await extract(use), ok: true };
    }
    const tool = toolsByName.get(use.name);
    if (!tool) return { text: `Unknown tool ${use.name}.`, ok: false };
    const { op, input } = await tool
      .resolve((use.input ?? {}) as Record<string, unknown>)
      .catch((error: unknown) => {
        throw new OpError("validation", errorText(error));
      });
    let task: TaskFacts | undefined;
    if (needsTaskFacts(op.name) && input.id !== undefined) {
      const num = Number(String(input.id).replace(/^z-/i, ""));
      if (Number.isInteger(num) && num > 0)
        [task] = await db
          .select({
            num: s.task.num,
            weight: s.task.weight,
            status: s.task.status,
          })
          .from(s.task)
          .where(eq(s.task.num, num));
    }
    let assignee: PersonFacts | undefined;
    if (typeof input.assignee === "string")
      [assignee] = await db
        .select({ handle: s.actor.handle, name: s.actor.name })
        .from(s.actor)
        .where(eq(s.actor.handle, input.assignee));
    const decision = decide(op, input, facts, task, assignee);
    const title = describeOp(op.name, input);
    titles.set(use.id, title);
    await progress({ id: use.id, title, status: "in_progress" });
    if (decision.mode === "refuse") return { text: decision.reason, ok: false };
    if (decision.mode === "read") {
      const data = await invokeOp(ctx(requester), op.name, input);
      return { text: serialize(data), ok: true };
    }
    if (decision.mode === "propose" || decision.mode === "confirm")
      titles.set(use.id, `${title} · wartet auf Klick`);
    if (decision.mode === "delegate")
      titles.set(use.id, `${title} · als Entwurf`);
    return { text: await act(decision.mode, op.name, input), ok: true };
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
        // The process stopped mid-call: never run a write twice.
        results.push({
          type: "tool_result",
          tool_use_id: use.id,
          content:
            "Ergebnis unbekannt (Neustart). Prüfe den Stand mit einer Leseaktion, bevor du es erneut versuchst.",
          is_error: true,
        });
        continue;
      }
      session.journal.calls[use.id] = { status: "started" };
      await save();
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
