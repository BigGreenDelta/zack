import type Anthropic from "@anthropic-ai/sdk";
import { and, eq } from "drizzle-orm";
import type { Db } from "../db/index.ts";
import * as s from "../db/schema.ts";
import type { EventBus } from "../events.ts";
import type { Actor } from "../ops/define.ts";
import { invokeOpWithEvents, normalizeOpError } from "../ops/index.ts";

export type Session = typeof s.agentSession.$inferSelect;
export type AgentActionRow = typeof s.agentAction.$inferSelect;
type Message = Anthropic.MessageParam;

export async function openSession(
  db: Db,
  key: string,
  meta: Record<string, unknown> = {},
) {
  await db
    .insert(s.agentSession)
    .values({ key, meta })
    .onConflictDoNothing({ target: s.agentSession.key });
  const [session] = await db
    .select()
    .from(s.agentSession)
    .where(eq(s.agentSession.key, key));
  return session;
}

export async function findSession(db: Db, key: string) {
  const [session] = await db
    .select()
    .from(s.agentSession)
    .where(eq(s.agentSession.key, key));
  return session;
}

export async function loadSession(db: Db, id: string) {
  const [session] = await db
    .select()
    .from(s.agentSession)
    .where(eq(s.agentSession.id, id));
  return session;
}

/** Tool uses without results break the conversation; close them before continuing. */
export function repairMessages(messages: Message[]) {
  const last = messages.at(-1);
  if (last?.role !== "assistant" || !Array.isArray(last.content)) return;
  const open = last.content.filter((block) => block.type === "tool_use");
  if (open.length)
    messages.push({
      role: "user",
      content: open.map((block) => ({
        type: "tool_result" as const,
        tool_use_id: block.id,
        content: "Abgebrochen.",
        is_error: true,
      })),
    });
}

/**
 * Appends the requester's message once per turn id, so a retried job resumes
 * the same turn instead of asking twice.
 */
export async function startTurn(
  db: Db,
  sessionId: string,
  turnId: string,
  requesterId: string,
  content: string,
) {
  const session = await loadSession(db, sessionId);
  if (session.journal.turns[turnId]) return session;
  const messages = session.messages as Message[];
  repairMessages(messages);
  if (messages.at(-1)?.role === "user")
    messages.push({ role: "assistant", content: "(keine Antwort)" });
  messages.push({ role: "user", content: [{ type: "text", text: content }] });
  const journal = {
    ...session.journal,
    turns: {
      ...session.journal.turns,
      [turnId]: { start: messages.length - 1, requesterId },
    },
  };
  const [saved] = await db
    .update(s.agentSession)
    .set({ messages, journal, updatedAt: new Date().toISOString() })
    .where(eq(s.agentSession.id, sessionId))
    .returning();
  return saved;
}

export async function saveSession(
  db: Db,
  session: Pick<Session, "id" | "messages" | "journal">,
) {
  await db
    .update(s.agentSession)
    .set({
      messages: session.messages,
      journal: session.journal,
      updatedAt: new Date().toISOString(),
    })
    .where(eq(s.agentSession.id, session.id));
}

export async function resetSession(db: Db, id: string) {
  await db
    .update(s.agentSession)
    .set({
      messages: [],
      journal: { turns: {}, calls: {} },
      updatedAt: new Date().toISOString(),
    })
    .where(eq(s.agentSession.id, id));
}

export async function requestStop(db: Db, key: string) {
  const [session] = await db
    .update(s.agentSession)
    .set({ stopRequestedAt: new Date().toISOString() })
    .where(eq(s.agentSession.key, key))
    .returning();
  return session;
}

export async function createAction(
  db: Db,
  values: typeof s.agentAction.$inferInsert,
) {
  const [row] = await db.insert(s.agentAction).values(values).returning();
  return row;
}

export type ActionOutcome =
  | { status: "done" | "declined"; action: AgentActionRow; message: string }
  | { status: "failed"; action: AgentActionRow; message: string }
  | { status: "forbidden"; action: AgentActionRow; message: string }
  | { status: "already"; action: AgentActionRow; message: string }
  | { status: "missing"; message: string };

/**
 * A click on an action button is a direct human action: it runs as the person
 * who clicked, with their own permissions, exactly once.
 */
export async function decideAction(
  runtime: { db: Db; bus?: EventBus },
  id: string,
  decider: Actor,
  approve: boolean,
  via: (typeof s.via.enumValues)[number],
): Promise<ActionOutcome> {
  const { db } = runtime;
  const [current] = await db
    .select()
    .from(s.agentAction)
    .where(eq(s.agentAction.id, id));
  if (!current) return { status: "missing", message: "Unbekannte Aktion." };
  if (current.actorId && current.actorId !== decider.id)
    return {
      status: "forbidden",
      action: current,
      message: "Das kann nur die Person entscheiden, die gefragt hat.",
    };
  const [claimed] = await db
    .update(s.agentAction)
    .set({
      status: "running",
      decidedBy: decider.id,
      decidedAt: new Date().toISOString(),
    })
    // Only a pending action can be claimed; concurrent clicks lose here.
    .where(and(eq(s.agentAction.id, id), eq(s.agentAction.status, "pending")))
    .returning();
  if (!claimed)
    return {
      status: "already",
      action: current,
      message:
        current.status === "declined"
          ? "Bereits abgelehnt."
          : "Bereits erledigt.",
    };
  const op = approve ? claimed.op : claimed.declineOp;
  const input = approve ? claimed.input : claimed.declineInput;
  let status: "done" | "declined" | "failed" = approve ? "done" : "declined";
  let message = approve ? "Erledigt." : "Abgelehnt.";
  if (op) {
    try {
      await invokeOpWithEvents(
        { db, bus: runtime.bus, actor: decider, via, now: new Date() },
        op,
        input ?? {},
      );
    } catch (error) {
      status = "failed";
      message = normalizeOpError(error).message;
    }
  }
  const [action] = await db
    .update(s.agentAction)
    .set({ status, result: message })
    .where(eq(s.agentAction.id, id))
    .returning();
  return { status, action, message };
}
