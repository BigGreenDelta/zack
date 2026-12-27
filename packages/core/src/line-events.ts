import { z } from "zod";
import { scrubDraft } from "./credential.ts";
import {
  aboutMessage,
  aboutMessages,
  type Chat,
  chatOf,
  type LineContext,
  LineError,
  type Listener,
  lineOpen,
  linkOfChat,
  linkOfMember,
  ownAgents,
} from "./line.ts";
import {
  type ApprovalAnswer,
  approvalAnswer,
  approvalText,
  type LineApproval,
  lineApproval,
} from "./line-approval.ts";
import {
  type ListenerAsk,
  type ListenerReply,
  listenerAsk,
  listenerReply,
  replyData,
} from "./line-ask.ts";
import { type LineChoices, lineChoices } from "./line-model.ts";
import { scrubSecrets } from "./relay.ts";

export const eventsEnabled = () => process.env.ZACK_LINE_EVENTS !== "off";
export const instanceId = /^[A-Za-z0-9_-]{8,64}$/;
const instance = z.string();
const word = z.string().min(1).max(24);
const run = z.string();
const text = z.string().max(120);
export const step = z.union([
  z.object({
    name: z.string().min(1).max(48),
    text,
    said: z.never().optional(),
  }),
  z.object({ name: z.literal(""), text, said: z.literal(true) }),
]);

export const agentEventInput = z.union([
  z
    .object({ kind: z.literal("reply"), instance, ask: z.guid() })
    .and(listenerReply),
  z.object({
    kind: z.literal("state"),
    instance,
    seq: z.int().positive(),
    program: word,
    caps: z.array(word).max(16),
    choices: lineChoices.optional(),
    runs: z
      .array(
        z.object({
          id: run,
          startedAt: z.iso.datetime({ offset: true }),
          taken: z.array(z.guid()).max(32).optional(),
        }),
      )
      .max(8),
    approvals: z.array(lineApproval).max(8).optional(),
  }),
  z.object({
    kind: z.literal("live"),
    instance,
    run,
    text: z
      .string()
      .min(1)
      .max(4000)
      .regex(/^[^\p{Cs}]*$/u),
  }),
  z.object({
    kind: z.literal("steps"),
    instance,
    run,
    steps: z.array(step).min(1).max(8),
  }),
]);
export type AgentEvent = z.output<typeof agentEventInput>;
const recipient = z.object({
  chat: z.string(),
  linkId: z.string(),
  agent: z.string(),
});
export const botEventInput = z.union([
  recipient.extend({ kind: z.literal("stop"), run: z.string() }),
  recipient.extend(approvalAnswer.shape),
  recipient.and(listenerAsk),
]);
export type BotEvent = z.output<typeof botEventInput>;
export type ListenerEvent =
  | { kind: "stop"; run: string }
  | ApprovalAnswer
  | ListenerAsk;
type Reply = ListenerReply & { ask: string };
type Pending = {
  forward?: Forward;
  linkId: string;
  chat: string;
  what: ListenerAsk["what"];
  until: number;
};
export type EventResult = {
  sent: boolean;
  /** The connected bot cannot show the calls that wait. */
  approvals?: false;
};

type Destination = {
  chat: Chat;
  linkId: string;
  agent: { handle: string; name: string };
};
export type LineState = Destination & {
  program: string;
  caps: string[];
  choices?: LineChoices;
  runs: {
    id: string;
    ref: string | null;
    thread: string | null;
    startedAt: string;
    taken?: string[];
  }[];
  approvals?: LineApproval[];
};
export type LineSteps = Destination & {
  run: string;
  steps: z.output<typeof step>[];
};

type Steps = Pick<LineSteps, "run" | "steps"> | { run: string; text: string };
export type AgentFeed = {
  agentId: string;
  memberId: string;
  recent: number[];
  live?: Map<string, number>;
  asks?: Map<string, Pending>;
  /** The first answer to each call that still waits. */
  answered?: Map<string, string>;
  seq: number;
  state?: Omit<LineState, "chat" | "agent">;
  valid: () => Promise<boolean>;
  stop: (event: ListenerEvent, linkId?: string) => boolean;
};
export type Forward = (
  feed: AgentFeed,
  steps?: Steps,
  reply?: { body: Reply; pending: Pending },
) => Promise<boolean>;

const current = (feed: AgentFeed) =>
  lineOpen.agents.get(feed.agentId)?.feed === feed;
const running = (feed: AgentFeed, run: string) =>
  feed.state?.runs.some(({ id }) => id === run);

export function countEvent(feed: Pick<AgentFeed, "recent">) {
  const now = Date.now();
  feed.recent = feed.recent.filter((at) => now - at < 1000);
  if (feed.recent.length >= 10)
    throw new LineError("slow_down", "Too many events.");
  feed.recent.push(now);
  return now;
}

export async function agentEvent(
  ctx: LineContext,
  { agent, person }: Listener,
  input: AgentEvent,
  feed?: AgentFeed,
): Promise<EventResult> {
  const open = lineOpen.agents.get(agent.id);
  if (
    !feed ||
    open?.instance !== input.instance ||
    open.feed !== feed ||
    feed.memberId !== person.id
  )
    return { sent: false };
  const now = countEvent(feed);

  if (input.kind === "reply") {
    const pending = feed.asks?.get(input.ask);
    const forward = pending?.forward;
    if (
      !pending ||
      !forward ||
      forward !== lineOpen.bot?.forward ||
      pending.until <= now ||
      pending.linkId !== feed.state?.linkId
    )
      return { sent: false };
    const data = input.ok
      ? replyData[pending.what].safeParse(input.data)
      : undefined;
    if (data && !data.success) throw new LineError("input", "Invalid reply.");
    const body: Reply = input.ok
      ? { ask: input.ask, ok: true, data: data?.data ?? {} }
      : { ask: input.ask, ok: false, reason: input.reason };
    // Claim once, before waiting for the stream. Keep no reply for replay.
    delete pending.forward;
    return { sent: await forward(feed, undefined, { body, pending }) };
  }
  if (input.kind === "live") {
    const { run, text } = input;
    const bot = lineOpen.bot;
    if (
      !feed.live ||
      !bot?.live ||
      !running(feed, run) ||
      now - (feed.live.get(run) ?? 0) < 1000
    )
      return { sent: false };
    feed.live.set(run, now);
    const clean = scrubDraft(text)
      .slice(0, 4000)
      .replace(/\p{Cs}/gu, "");
    if (!clean) return { sent: false };
    return { sent: (await bot.forward?.(feed, { run, text: clean })) ?? false };
  }
  if (input.kind === "steps") {
    const { run, steps } = input;
    if (!running(feed, run)) return { sent: false };
    const sent = await lineOpen.bot?.forward?.(feed, {
      run,
      steps: steps.map((step) => {
        const text = scrubSecrets(step.text).slice(0, 120);
        return step.said
          ? { ...step, text }
          : { name: scrubSecrets(step.name).slice(0, 48), text };
      }),
    });
    return { sent: sent ?? false };
  }

  const { seq, program, caps } = input;
  if (seq <= feed.seq) return { sent: false };
  const one = await linkOfMember(ctx, person.id);
  if (!one) return { sent: false };
  const runs: LineState["runs"] = [];
  const rows = await aboutMessages(
    ctx.db,
    one,
    input.runs.flatMap(({ id, taken }) => [id, ...(taken ?? [])]),
    agent.id,
  );
  const used = new Set(input.runs.map(({ id }) => id.toLowerCase()));
  for (const { id, startedAt, taken } of input.runs) {
    const about = rows.get(id.toLowerCase());
    if (!about || runs.some((run) => run.id === about.id)) continue;
    const additions = taken?.flatMap((value) => {
      const message = rows.get(value.toLowerCase());
      if (!message || message.thread !== about.thread || used.has(message.id))
        return [];
      used.add(message.id);
      return [message.id];
    });
    runs.push({
      id: about.id,
      ref: about.ref,
      thread: about.thread,
      startedAt,
      ...(additions && { taken: additions }),
    });
  }
  // A newer state or a replacement may have arrived during the reads.
  if (!current(feed) || seq <= feed.seq) return { sent: false };
  feed.seq = seq;
  if (feed.live)
    for (const id of feed.live.keys())
      if (!runs.some((run) => run.id === id)) feed.live.delete(id);
  for (const id of feed.answered?.keys() ?? [])
    if (!input.approvals?.some((approval) => approval.id === id))
      feed.answered?.delete(id);
  feed.state = {
    linkId: one.link.id,
    program,
    caps,
    choices: input.choices,
    runs,
    approvals: input.approvals?.flatMap((approval) => {
      const about = rows.get(approval.run.toLowerCase());
      return about &&
        runs.some(({ id }) => id === about.id) &&
        !feed.answered?.has(approval.id)
        ? [{ ...scrubApproval(approval), run: about.id }]
        : [];
    }),
  };
  const { bot } = lineOpen;
  return {
    sent: (await bot?.forward?.(feed)) ?? false,
    ...(input.approvals?.length &&
      bot &&
      !bot.approvals && { approvals: false }),
  };
}

function scrubApproval(approval: LineApproval): LineApproval {
  const text = scrubSecrets(approval.text)
    .slice(0, approvalText)
    .replace(/\p{Cs}/gu, "");
  return {
    ...approval,
    tool: scrubSecrets(approval.tool).slice(0, 128),
    text,
    ...(text !== approval.text && { partial: true }),
  };
}

/** Called inside the bot's ordered stream, including on a reconnect. */
export async function forBot(
  ctx: LineContext,
  feed: AgentFeed,
  steps?: Steps,
  replyLink?: string,
) {
  const { state, memberId, agentId } = feed;
  if (!state || !current(feed)) return;
  const agent = (await ownAgents(ctx.db, memberId)).find(
    (a) => a.id === agentId,
  );
  if (!agent || !(await feed.valid())) return;
  const one = await linkOfMember(ctx, memberId);
  if (
    one?.link.id !== state.linkId ||
    !current(feed) ||
    (replyLink
      ? state.linkId !== replyLink || feed.state?.linkId !== replyLink
      : feed.state !== state) ||
    (steps && !running(feed, steps.run))
  )
    return;
  const destination = {
    chat: chatOf(one.link),
    linkId: one.link.id,
    agent: { handle: agent.handle, name: agent.name },
  };
  if (steps && "text" in steps)
    return { name: "live", data: { ...destination, ...steps } };
  if (steps)
    return {
      name: "steps",
      data: { ...destination, ...steps } satisfies LineSteps,
    };
  const data: LineState = { ...destination, ...state };
  if (!lineOpen.bot?.approvals) delete data.approvals;
  return { name: "state", data };
}

const unknown = () => new LineError("unknown", "Message not found.");

/** The first answer counts. The same one again only repeats its receipt. */
function answerApproval(
  feed: AgentFeed,
  { id, answer, linkId }: ApprovalAnswer & { linkId: string },
) {
  const { state } = feed;
  if (state?.linkId !== linkId) return false;
  const before = feed.answered?.get(id);
  if (before !== undefined) return before === answer;
  if (
    !state.approvals?.some((approval) => approval.id === id) ||
    !feed.stop({ kind: "approve", id, answer }, linkId)
  )
    return false;
  feed.answered ??= new Map<string, string>();
  feed.answered.set(id, answer);
  // A bot that comes back must not offer it again. A new object here would
  // drop a state that is on its way.
  state.approvals = state.approvals.filter((approval) => approval.id !== id);
  return true;
}

export async function botEvent(
  ctx: LineContext,
  input: BotEvent,
  forward?: Forward,
): Promise<EventResult> {
  const one = await linkOfChat(ctx, { kind: "private", id: input.chat }).catch(
    (error) => {
      if (error instanceof LineError && error.reason === "not_linked")
        throw unknown();
      throw error;
    },
  );
  if (one.link.id !== input.linkId) throw unknown();
  const agent = (await ownAgents(ctx.db, one.member.id)).find(
    (a) => a.handle === input.agent,
  );
  if (!agent) throw unknown();
  const about =
    input.kind === "stop"
      ? await aboutMessage(ctx.db, one, input.run, true, agent.id)
      : undefined;
  if (input.kind === "stop" && !about) throw unknown();
  const feed = lineOpen.agents.get(agent.id)?.feed;
  if (!feed || feed.memberId !== one.member.id || !(await feed.valid()))
    return { sent: false };
  if ((await linkOfMember(ctx, one.member.id))?.link.id !== one.link.id)
    throw unknown();
  if (about)
    return {
      sent: current(feed) && feed.stop({ kind: "stop", run: about.id }),
    };
  if (input.kind === "approve")
    return { sent: current(feed) && answerApproval(feed, input) };
  if (
    input.kind !== "ask" ||
    !current(feed) ||
    !forward ||
    forward !== lineOpen.bot?.forward ||
    feed.state?.linkId !== input.linkId ||
    !feed.state.caps.includes("sessions") ||
    (["projects", "project", "bind"].includes(input.what) &&
      !feed.state.caps.includes("projects")) ||
    (["folders", "folder"].includes(input.what) &&
      !feed.state.caps.includes("folders"))
  )
    return { sent: false };
  const now = Date.now();
  feed.asks ??= new Map<string, Pending>();
  const asks = feed.asks;
  let open = 0;
  for (const [id, entry] of asks) {
    if (entry.until <= now) asks.delete(id);
    else if (entry.forward === forward && entry.linkId === input.linkId) open++;
  }
  const prior = asks.get(input.ask);
  if (prior)
    return { sent: prior.forward === forward && prior.linkId === input.linkId };
  if (open >= 32 || asks.size >= 512)
    throw new LineError("slow_down", "Too many requests.");
  if (!feed.stop(listenerAsk.parse(input), input.linkId))
    return { sent: false };
  const pending = {
    forward,
    linkId: input.linkId,
    chat: input.chat,
    what: input.what,
    until: now + 30_000,
  };
  asks.set(input.ask, pending);
  setTimeout(() => {
    if (asks.get(input.ask) === pending) asks.delete(input.ask);
  }, 30_000).unref?.();
  return { sent: true };
}
