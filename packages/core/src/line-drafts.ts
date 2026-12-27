import { randomUUID } from "node:crypto";
import { scrubSecrets } from "./credential.ts";
import type { Db } from "./db/index.ts";
import {
  answering,
  type Chat,
  type DraftStream,
  LineError,
  type Listener,
  lineOpen,
  linkOfChat,
  ownAgents,
} from "./line.ts";
import type { DraftAnswer, DraftTurn } from "./line-draft.ts";

// Only addresses live through the turn. There is no queue, transcript or replay.
type Pending = {
  bot: DraftStream;
  listener: DraftStream;
  member: string;
  agentId: string;
  route: Pick<DraftTurn, "kind" | "run" | "key" | "link"> & {
    chat: Chat;
    agent: string;
  };
  expires: number;
  timer?: ReturnType<typeof setTimeout>;
};
const pending = new Map<string, Pending>();
const gone = () => new LineError("unknown", "This draft is no longer open.");

function end(turn: Pending, reason?: string) {
  if (pending.get(turn.member) !== turn) return;
  pending.delete(turn.member);
  clearTimeout(turn.timer);
  turn.listener.send("workStop", { run: turn.route.run });
  if (reason) turn.bot.send("workAnswer", { ...turn.route, reason });
}

export function closeDrafts(stream?: DraftStream) {
  if (!stream) return;
  for (const turn of pending.values()) {
    if (turn.bot === stream) end(turn);
    else if (turn.listener === stream) end(turn, "offline");
  }
}

export function cancelDraft(run: string) {
  for (const turn of pending.values()) {
    if (turn.route.run !== run.toLowerCase()) continue;
    end(turn);
    return true;
  }
  return false;
}

type Target = { chat: Chat; link: string; agent: string };

async function target(db: Db, input: Target) {
  const { member, link } = await linkOfChat(
    { db, now: new Date() },
    input.chat,
  );
  const agent = answering(await ownAgents(db, member.id), link.agentId);
  if (!agent) throw new LineError("no_agent", "Start your listener to draft.");
  if (link.id !== input.link || agent.handle !== input.agent)
    throw new LineError(
      "not_yours",
      "Check the private link and selected agent.",
    );
  return { member: member.id, agentId: agent.id };
}

async function current(db: Db, turn: Pending) {
  const found = await target(db, turn.route).catch(() => undefined);
  return (
    found?.member === turn.member &&
    found.agentId === turn.agentId &&
    (await turn.bot.valid(db)) &&
    (await turn.listener.valid(db)) &&
    lineOpen.bot?.drafts === turn.bot &&
    lineOpen.agents.get(turn.agentId)?.drafts === turn.listener &&
    Date.now() < turn.expires &&
    pending.get(turn.member) === turn
  );
}

export function checkDrafts(db: Db, member?: string) {
  for (const turn of pending.values()) {
    if (member && member !== turn.member) continue;
    void current(db, turn).then((ok) => {
      if (!ok) end(turn, "changed");
    });
  }
}

export async function sendDraft(
  db: Db,
  input: Omit<DraftTurn, "run" | "expiresAt"> & Target,
) {
  const bot = lineOpen.bot?.drafts;
  if (!bot)
    throw new LineError("drafts_off", "Reconnect the bot with draft support.");
  const { kind, chat, link, key } = input;
  const agent = input.agent.replace(/^@/, "").toLowerCase();
  const { member, agentId } = await target(db, { chat, link, agent });
  const stream = lineOpen.agents.get(agentId);
  if (!stream) throw new LineError("no_agent", "Start your listener to draft.");
  const listener = stream.drafts;
  if (!listener)
    throw new LineError(
      "drafts_off",
      "Start an updated Claude Code listener with work enabled.",
    );
  if (
    !(await bot.valid(db)) ||
    !(await listener.valid(db)) ||
    lineOpen.bot?.drafts !== bot ||
    lineOpen.agents.get(agentId)?.drafts !== listener
  )
    throw gone();

  const old = pending.get(member);
  if (old?.route.key === key)
    throw new LineError("input", "Use a new draft key.");
  if (old) end(old, "replaced");
  const run = randomUUID();
  const expires = Date.now() + 120_000;
  const turn: Pending = {
    member,
    agentId,
    bot,
    listener,
    expires,
    route: { kind, run, key, chat, link, agent },
  };
  pending.set(member, turn);
  turn.timer = setTimeout(() => end(turn, "timeout"), 120_000);
  turn.timer.unref?.();
  listener.send("work", {
    kind,
    run,
    key,
    link,
    expiresAt: new Date(expires).toISOString(),
    prompt: scrubSecrets(input.prompt),
    text: scrubSecrets(input.text),
    ...(input.instruction && { instruction: scrubSecrets(input.instruction) }),
  } satisfies DraftTurn);
  return { data: { run, online: true } };
}

export async function answerDraft(db: Db, who: Listener, answer: DraftAnswer) {
  const turn = pending.get(who.person.id);
  if (
    !turn ||
    turn.agentId !== who.agent.id ||
    turn.route.run !== answer.run ||
    turn.route.key !== answer.key
  )
    throw gone();
  if (!(await current(db, turn))) {
    end(turn, "changed");
    throw gone();
  }
  pending.delete(turn.member);
  clearTimeout(turn.timer);
  turn.bot.send("workAnswer", {
    ...turn.route,
    ...("text" in answer
      ? { text: scrubSecrets(answer.text) }
      : { reason: answer.reason }),
  });
  return { accepted: true };
}
