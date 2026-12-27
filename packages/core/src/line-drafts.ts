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
import { type DraftAnswer, type DraftTurn, draftTurn } from "./line-draft.ts";

const lifetime = 120_000;
/** Why there is no draft, as a word for the bot and a sentence for the person. */
const sentences = {
  replaced: "A newer draft replaced this one.",
  changed: "The connection or the chosen agent changed.",
  offline: "Your listener went offline.",
  timeout: "Claude took too long.",
  unsafe:
    "Claude Code on your computer does not start as expected, so it was not trusted with this chat.",
  failed: "Claude gave no usable draft.",
  sign_in: "Claude Code on your computer has no sign-in for drafts.",
  missing: "Claude Code was not found on your computer.",
};
type Reason = keyof typeof sentences;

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
const refuse = (turn: Pending, reason: Reason) =>
  turn.bot.send("workAnswer", {
    ...turn.route,
    reason,
    message: sentences[reason],
  });
const gone = () => new LineError("unknown", "This draft is no longer open.");

function end(turn: Pending, reason?: Reason) {
  if (pending.get(turn.member) !== turn) return;
  pending.delete(turn.member);
  clearTimeout(turn.timer);
  turn.listener.send("workStop", { run: turn.route.run });
  if (reason) refuse(turn, reason);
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
  input: Omit<DraftTurn, "run"> & Target,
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
  const run = randomUUID();
  // A hidden secret can make a text longer than the listener takes.
  const work = draftTurn.safeParse({
    kind,
    run,
    key,
    link,
    prompt: scrubSecrets(input.prompt),
    text: scrubSecrets(input.text),
    ...(input.instruction && { instruction: scrubSecrets(input.instruction) }),
  });
  if (!work.success) throw new LineError("input", "Invalid work request.");
  if (old) end(old, "replaced");
  const expires = Date.now() + lifetime;
  const turn: Pending = {
    member,
    agentId,
    bot,
    listener,
    expires,
    route: { kind, run, key, chat, link, agent },
  };
  pending.set(member, turn);
  turn.timer = setTimeout(() => end(turn, "timeout"), lifetime);
  turn.timer.unref?.();
  listener.send("work", work.data);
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
  if ("reason" in answer) refuse(turn, answer.reason);
  else
    turn.bot.send("workAnswer", {
      ...turn.route,
      text: scrubSecrets(answer.text),
    });
  return { accepted: true };
}
