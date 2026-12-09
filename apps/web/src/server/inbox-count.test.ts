import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  provisionActor,
  schema,
} from "@zack/core";
import { waitingCards } from "@zack/core/inbox-cards";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import type { SlackConfig } from "./slack/config";
import { today, todayBlocks } from "./slack/notify";

/**
 * The number a person sees is the number of cards in their pile: the web
 * header, rail and badge, the push badge and Slack's digest all count the
 * same cards (packages/core/src/inbox-cards.ts).
 */

const now = new Date();
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let colleague: Actor;
let helper: Actor;
let theirAgent: Actor;
const send = vi.fn<NonNullable<OpContext["push"]>["send"]>();
const jobs: Promise<void>[] = [];
const context = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  via: "api",
  now,
  push: { publicKey: "test-key", origin: "https://zack.example.test", send },
  background: (job) => jobs.push(job),
});
const agent = async (handle: string, by: Actor) => {
  await callOp(context(by), "agent.create", { handle });
  const [row] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, handle));
  return row;
};
const config = { appUrl: "https://zack.example.test" } as SlackConfig;
const later = new Date(now.getTime() + 86_400_000).toISOString();
const question = (text: string) => ({
  activity: "Prüft die Exporte",
  blocker: "Ohne Entscheidung geht es nicht weiter",
  question: text,
  options: ["Ja", "Nein"],
  recommended: "Ja",
  reason: "Ja hält den Plan",
  fallback: "Ich nehme Ja",
});

beforeAll(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "owner", name: "Owner", email: "owner@example.test" },
      { id: "colleague", name: "Colleague", email: "colleague@example.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, first);
  colleague = await provisionActor(database.db, second);
  // The first person's sign-up sets the default areas; switch all on after.
  await enableTestAreas(database.db);
  helper = await agent("helper", owner);
  theirAgent = await agent("their-agent", colleague);
  await callOp(context(owner), "project.create", {
    name: "Export",
    tier: "firma",
  });
}, 30_000);
afterAll(async () => {
  await Promise.all(jobs.splice(0));
  await database?.close();
});

it("shows one number for the pile everywhere", async () => {
  const db = database.db;
  // 1. A draft from another person's agent: waits for the owner.
  await callOp(context(theirAgent), "task.create", {
    title: "Review the export mapping",
    assignee: owner.handle,
  });
  // 2. A task with answer options: an assigned and an answer row, one card.
  await callOp(context(colleague), "task.create", {
    title: "Pick the export format",
    assignee: owner.handle,
    options: ["CSV", "XLSX"],
  });
  // 3. A standalone question: no task, still waits for the owner.
  await callOp(context(helper), "request.ask", {
    ...question("Soll der Export nachts laufen?"),
    deadline: later,
  });
  // 4. A terminal-only harness prompt: can only be acknowledged here.
  const [prompt] = await db
    .insert(schema.request)
    .values({
      requesterId: helper.id,
      ownerId: owner.id,
      question: question("Sitzung wartet im Terminal"),
      deadline: later,
      prompt: {
        harness: "claude",
        machine: "laptop",
        cwd: "/work",
        session: "s-1",
        interactive: false,
      },
    })
    .returning();
  // 5. A returned hand-over: answered, nothing left to decide.
  const [returned] = await db
    .insert(schema.request)
    .values({
      requesterId: helper.id,
      ownerId: owner.id,
      question: question("Übergabe an den Builder"),
      deadline: later,
      answer: "Kein Zugriff auf das Repo",
      answeredAt: now.toISOString(),
      handoff: {
        capability: null,
        evidenceNeeded: "Link zum Commit",
        form: "text",
        returnedAt: now.toISOString(),
        returnedBy: [helper.id],
      },
    })
    .returning();
  // 8. A harvest: a draft an agent extracted from a source.
  const [source] = await db
    .insert(schema.source)
    .values({
      kind: "manual",
      title: "Notizen",
      text: "Export prüfen.",
      occurredAt: now.toISOString(),
      createdBy: helper.id,
      status: "ready",
    })
    .returning();
  const [harvested] = await db
    .insert(schema.task)
    .values({
      title: "Export prüfen",
      status: "draft",
      creatorId: helper.id,
      sourceId: source.id,
    })
    .returning();
  // 9. The daily wiki digest: one with a suggestion still to settle waits,
  // yesterday's with every line settled is a record.
  const digestLine = (resolved: boolean) => ({
    id: crypto.randomUUID(),
    kind: "doc_suggestion" as const,
    label: "Vorschlag zu Export-Handbuch",
    ref: "export-handbuch",
    actionId: crypto.randomUUID(),
    ...(resolved ? { resolved: true, resolution: "applied" } : {}),
  });
  const [openDigest, settledDigest] = await db
    .insert(schema.memoryDigest)
    .values([
      {
        actorId: owner.id,
        dayBerlin: "2026-06-02",
        lines: [digestLine(false), digestLine(true)],
        summaryText: "• Vorschlag zu Export-Handbuch",
      },
      {
        actorId: owner.id,
        dayBerlin: "2026-06-01",
        lines: [digestLine(true)],
        summaryText: "• Vorschlag zu Export-Handbuch",
      },
    ])
    .returning();
  await db.insert(schema.inboxItem).values([
    {
      actorId: owner.id,
      kind: "memory_digest",
      memoryDigestId: openDigest.id,
      title: "Gedächtnis: 1 Punkt für dich",
    },
    {
      actorId: owner.id,
      kind: "memory_digest",
      memoryDigestId: settledDigest.id,
      title: "Gedächtnis: erledigt",
    },
    { actorId: owner.id, kind: "request", requestId: prompt.id },
    { actorId: owner.id, kind: "request", requestId: returned.id },
    // 6. An informational notice from the background AI.
    {
      actorId: owner.id,
      kind: "notice",
      title: "Das KI-Budget ist zu 80 % verbraucht.",
    },
    // 7. A time-budget notice.
    {
      actorId: owner.id,
      kind: "time_budget",
      title: "Export: 90 % des Budgets",
    },
    { actorId: owner.id, kind: "draft", taskId: harvested.id },
    // 8. An agent this person connected: told, nothing to decide.
    {
      actorId: owner.id,
      kind: "agent_connected",
      title: "Claude Code ist verbunden",
    },
  ]);

  // The web: the rows the Inbox loads, counted as header, rail and badge count.
  const rows = await callOp(context(owner), "inbox.list", {
    includeAllKinds: true,
  });
  const pile = waitingCards(rows);
  // The draft from another person's agent, the task with answers, the
  // standalone question, the harvest and the open digest wait; the rest is
  // Notiert.
  expect(pile).toHaveLength(5);
  const role = (match: (row: (typeof rows)[number]) => boolean) =>
    rows.find(match)?.role;
  expect(role((row) => row.requestId === prompt.id)).toBe("record");
  expect(role((row) => row.requestId === returned.id)).toBe("record");
  expect(role((row) => row.kind === "notice")).toBe("record");
  expect(role((row) => row.kind === "time_budget")).toBe("record");
  expect(role((row) => row.memoryDigestId === openDigest.id)).toBe("blocker");
  expect(role((row) => row.memoryDigestId === settledDigest.id)).toBe("record");
  expect(role((row) => row.kind === "agent_connected")).toBe("record");
  const answer = rows.filter((row) => row.title === "Pick the export format");
  expect(answer.map((row) => row.kind).sort()).toEqual(["answer", "assigned"]);
  expect(new Set(answer.map((row) => row.card)).size).toBe(1);

  // Push: the badge on the next notification.
  const device = await callOp(context(owner), "push.subscribe", {
    endpoint: "https://fcm.googleapis.com/fcm/send/owner",
    p256dh: "A".repeat(87),
    auth: "B".repeat(22),
    device: "owner",
  });
  await Promise.all(jobs.splice(0));
  send.mockClear();
  await callOp(context(owner), "push.test", { id: device.id });
  await Promise.all(jobs.splice(0));
  const [, payload] = send.mock.calls[0];
  expect(JSON.parse(payload).notification.app_badge).toBe(String(pile.length));

  // Slack: the waiting section lists exactly the cards of the pile.
  const data = await today({ db, bus: new EventBus() }, owner);
  const [, waiting] = todayBlocks(config, data);
  const text = (waiting as { text: { text: string } }).text.text;
  const [heading, ...lines] = text.split("\n");
  expect(heading).toBe(`*Wartet auf dich (${pile.length})*`);
  expect(lines).toHaveLength(pile.length);
  for (const card of pile) {
    const [first] = card.rows;
    const ref =
      first.task != null
        ? `Z-${first.task}>`
        : first.requestId
          ? `r=${first.requestId}`
          : `|${first.title}>`;
    expect(lines.filter((line) => line.includes(ref))).toHaveLength(1);
  }
  expect(waitingCards(data.inbox)).toHaveLength(pile.length);
});
