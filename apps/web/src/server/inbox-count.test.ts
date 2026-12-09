import { randomBytes } from "node:crypto";
import {
  type Actor,
  callOp,
  EventBus,
  type OpContext,
  provisionActor,
  schema,
} from "@zack/core";
import { isBurstCard, waitingCards } from "@zack/core/inbox-cards";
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
  // Key bundles keep a data key sealed under the server key.
  vi.stubEnv("ZACK_REQUEST_SECRET_KEY", randomBytes(32).toString("base64"));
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
  vi.unstubAllEnvs();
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
  // 9. A key request from the owner's own agent: waits for the owner.
  await callOp(context(owner), "key.create", {
    bundle: "export-keys",
    purpose: "Export tests",
    variables: ["EXPORT_KEY"],
  });
  const keyRequest = await callOp(context(helper), "key.request", {
    name: "EXPORT_KEY",
    reason: "Export testen",
    minutes: 10,
  });
  await db.insert(schema.inboxItem).values([
    // 10. A grant that ended after its values were fetched: a note to read.
    {
      actorId: owner.id,
      kind: "key_ended",
      title: "Zugriff von @helper auf EXPORT_KEY beendet",
      meta: { bundle: "export-keys", fetched: ["EXPORT_KEY"] },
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
  // standalone question, the harvest and the key request wait; the rest is
  // Notiert.
  expect(pile).toHaveLength(5);
  const role = (match: (row: (typeof rows)[number]) => boolean) =>
    rows.find(match)?.role;
  expect(role((row) => row.requestId === prompt.id)).toBe("record");
  expect(role((row) => row.requestId === returned.id)).toBe("record");
  expect(role((row) => row.requestId === keyRequest.items[0].reviewId)).toBe(
    "blocker",
  );
  expect(role((row) => row.kind === "key_ended")).toBe("record");
  expect(role((row) => row.kind === "notice")).toBe("record");
  expect(role((row) => row.kind === "time_budget")).toBe("record");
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
      first.task != null ? `Z-${first.task}>` : `r=${first.requestId}`;
    expect(lines.filter((line) => line.includes(ref))).toHaveLength(1);
  }
  expect(waitingCards(data.inbox)).toHaveLength(pile.length);
});

it("counts a burst of drafts as one card on every surface", async () => {
  const before = waitingCards(
    await callOp(context(owner), "inbox.list", { includeAllKinds: true }),
  );
  // An agent turns a meeting into twelve drafts for the owner within moments.
  const burster = await agent("burster", colleague);
  for (let n = 1; n <= 12; n++)
    await callOp(context(burster), "task.create", {
      title: `Aus dem Meeting ${n}`,
      assignee: owner.handle,
    });
  const rows = await callOp(context(owner), "inbox.list", {
    includeAllKinds: true,
  });
  const burst = rows.filter((row) => row.title?.startsWith("Aus dem Meeting"));
  expect(burst).toHaveLength(12);
  expect(new Set(burst.map((row) => row.card)).size).toBe(1);
  expect(isBurstCard(burst[0].card)).toBe(true);
  const pile = waitingCards(rows);
  // Twelve rows, one card: the pile grows by exactly one.
  expect(pile).toHaveLength(before.length + 1);
  expect(pile.find((card) => card.key === burst[0].card)?.rows).toHaveLength(
    12,
  );

  const device = await callOp(context(owner), "push.subscribe", {
    endpoint: "https://fcm.googleapis.com/fcm/send/owner-burst",
    p256dh: "A".repeat(87),
    auth: "B".repeat(22),
    device: "owner-burst",
  });
  await Promise.all(jobs.splice(0));
  send.mockClear();
  await callOp(context(owner), "push.test", { id: device.id });
  await Promise.all(jobs.splice(0));
  const [, payload] = send.mock.calls[0];
  expect(JSON.parse(payload).notification.app_badge).toBe(String(pile.length));

  const data = await today({ db: database.db, bus: new EventBus() }, owner);
  expect(waitingCards(data.inbox)).toHaveLength(pile.length);
  const [, waiting] = todayBlocks(config, data);
  const [heading, ...lines] = (
    waiting as { text: { text: string } }
  ).text.text.split("\n");
  expect(heading).toBe(`*Wartet auf dich (${pile.length})*`);
  expect(lines).toHaveLength(pile.length);
  expect(lines.filter((line) => line.includes("12 Entwürfe"))).toHaveLength(1);
});

it("does not count what an agent put on its own person's list, on any surface", async () => {
  const before = waitingCards(
    await callOp(context(owner), "inbox.list", { includeAllKinds: true }),
  );
  // The owner's own agents put tasks on the owner's list: nothing waits.
  const second = await agent("second-helper", owner);
  await callOp(context(helper), "task.create", {
    title: "Eigene Notiz vom Helfer",
    assignee: owner.handle,
    confirmed: true,
  });
  await callOp(context(second), "task.create", {
    title: "Eigene Notiz vom zweiten Helfer",
    assignee: owner.handle,
    confirmed: true,
  });
  // A colleague and the colleague's agent give the owner work: that waits.
  await callOp(context(colleague), "task.create", {
    title: "Kollegin gibt Arbeit",
    assignee: owner.handle,
  });
  const stranger = await agent("stranger", colleague);
  await callOp(context(stranger), "task.create", {
    title: "Fremder Agent gibt Arbeit",
    assignee: owner.handle,
    confirmed: true,
  });

  const rows = await callOp(context(owner), "inbox.list", {
    includeAllKinds: true,
  });
  const roleOf = (title: string) =>
    rows.filter((row) => row.title === title).map((row) => row.role);
  expect(roleOf("Eigene Notiz vom Helfer")).not.toContain("blocker");
  expect(roleOf("Eigene Notiz vom zweiten Helfer")).not.toContain("blocker");
  expect(roleOf("Kollegin gibt Arbeit")).toContain("blocker");
  expect(roleOf("Fremder Agent gibt Arbeit")).toContain("blocker");
  expect(
    rows.filter((row) => row.title?.startsWith("Eigene Notiz")),
  ).not.toHaveLength(0);

  const pile = waitingCards(rows);
  expect(pile).toHaveLength(before.length + 2);

  const device = await callOp(context(owner), "push.subscribe", {
    endpoint: "https://fcm.googleapis.com/fcm/send/owner-own",
    p256dh: "A".repeat(87),
    auth: "B".repeat(22),
    device: "owner-own",
  });
  await Promise.all(jobs.splice(0));
  send.mockClear();
  await callOp(context(owner), "push.test", { id: device.id });
  await Promise.all(jobs.splice(0));
  const [, payload] = send.mock.calls[0];
  expect(JSON.parse(payload).notification.app_badge).toBe(String(pile.length));

  const data = await today({ db: database.db, bus: new EventBus() }, owner);
  expect(waitingCards(data.inbox)).toHaveLength(pile.length);
  const [, waiting] = todayBlocks(config, data);
  const [heading, ...lines] = (
    waiting as { text: { text: string } }
  ).text.text.split("\n");
  expect(heading).toBe(`*Wartet auf dich (${pile.length})*`);
  expect(lines).toHaveLength(pile.length);
  expect(lines.join("\n")).not.toContain("Eigene Notiz");

  // The agent briefing counts the same cards, kind by kind.
  const brief = await callOp(context(owner), "prime", {});
  const counted = Object.values(
    (brief as { inbox: Record<string, number> }).inbox,
  ).reduce((sum, count) => sum + count, 0);
  expect(counted).toBe(pile.length);
});
