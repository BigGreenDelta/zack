import {
  type Actor,
  callOp,
  EventBus,
  provisionActor,
  schema,
} from "@zack/core";
import { decideAction } from "@zack/core/agent";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import type { SlackConfig } from "./config";
import type { Runtime } from "./conversation";
import { type FakeSlack, startFakeSlack } from "./fake-slack";
import { runNotify, scanNotifications, today, todayBlocks } from "./notify";

let database: Awaited<ReturnType<typeof createTestDb>>;
let runtime: Runtime;
let slack: FakeSlack;
let config: SlackConfig;
let leo: Actor;
let jp: Actor;
let ada: Actor;
const as = (actor: Actor) => ({
  ...runtime,
  actor,
  via: "ui" as const,
  now: new Date(),
});
const users = {
  ULEO: { name: "Leo", email: "leo@example.test" },
  UJP: { name: "JP", email: "jp@example.test" },
  UADA: { name: "Ada", email: "ada@example.test" },
};
beforeAll(async () => {
  database = await createTestDb();
  runtime = { db: database.db, bus: new EventBus() };
  const accounts = await database.db
    .insert(schema.user)
    .values(
      Object.values(users).map((user) => ({
        ...user,
        id: user.name,
        emailVerified: true,
      })),
    )
    .returning();
  leo = await provisionActor(database.db, accounts[0]);
  await enableTestAreas(database.db);
  jp = await provisionActor(database.db, accounts[1]);
  ada = await provisionActor(database.db, accounts[2]);
  await callOp(as(jp), "language.set", { language: "de" });
  const token = "xoxb-test";
  slack = await startFakeSlack({ token, team: "T1", users });
  config = {
    token,
    signingSecret: "test",
    teamId: "T1",
    appId: undefined,
    appUrl: "https://zack.example.test",
    baseUrl: slack.url,
  };
}, 60_000);
afterAll(async () => {
  await slack?.close();
  await database?.close();
});

async function scanAndDeliver() {
  await scanNotifications(runtime);
  const jobs = await database.db.select().from(schema.slackJob);
  for (const job of jobs)
    if (job.payload?.kind === "notify")
      await runNotify(runtime, config, job, job.payload);
  return jobs;
}

it("sends JP exactly one German DM with the linked task and Leo's completion note", async () => {
  const task = await callOp(as(jp), "task.create", {
    title: "Rechnung prüfen",
    assignee: leo.handle,
  });
  await callOp(as(leo), "task.status", {
    id: task.num,
    status: "done",
    note: "Bezahlt <heute> & geprüft",
  });
  const [event] = await database.db
    .select()
    .from(schema.event)
    .where(eq(schema.event.op, "task.status"));
  const jobs = await scanAndDeliver();
  await scanAndDeliver();
  const key = `notify:event:${event.id}:creator`;
  expect(jobs.filter((j) => j.id === key)).toHaveLength(1);
  const url = `${config.appUrl}/?t=${task.num}`;
  expect(slack.replies("UJP")).toMatchObject([
    {
      text: `@leo hat <${url}|Z-${task.num}> Rechnung prüfen erledigt\n> Bezahlt &lt;heute&gt; &amp; geprüft`,
      metadata: { event_payload: { key } },
      blocks: [
        { type: "section" },
        {
          type: "actions",
          elements: [{ url, text: { text: "In Zack öffnen" } }],
        },
      ],
    },
  ]);
  expect(slack.replies("ULEO")).toHaveLength(0);
});

it("queues only the final unblock, with a working Starten action for the assignee", async () => {
  const task = await callOp(as(leo), "task.create", {
    title: "Angebot versenden",
    assignee: jp.handle,
  });
  const first = await callOp(as(leo), "task.create", {
    title: "Preise prüfen",
  });
  const last = await callOp(as(leo), "task.create", {
    title: "Lieferdatum prüfen",
  });
  for (const blocker of [first, last])
    await callOp(as(leo), "task.link", {
      id: blocker.num,
      to: task.num,
      kind: "blocks",
    });
  await callOp(as(leo), "task.status", { id: first.num, status: "done" });
  await scanNotifications(runtime);
  expect(
    (await database.db.select().from(schema.slackJob)).filter((j) =>
      j.id.endsWith(`:unblocked:${task.id}`),
    ),
  ).toHaveLength(0);
  await callOp(as(leo), "task.status", { id: last.num, status: "done" });
  const [event] = (
    await database.db
      .select()
      .from(schema.event)
      .where(eq(schema.event.entityId, last.id))
  ).filter((e) => e.op === "task.status");
  const jobs = await scanAndDeliver();
  const key = `notify:event:${event.id}:unblocked:${task.id}`;
  expect(
    jobs.filter((j) => j.id.endsWith(`:unblocked:${task.id}`)).map((j) => j.id),
  ).toEqual([key]);
  const messages = slack
    .replies("UJP")
    .filter((m) => m.metadata?.event_payload?.key === key);
  expect(messages).toHaveLength(1);
  expect(messages[0].blocks).toMatchObject([
    { text: { text: expect.stringContaining("Angebot versenden") } },
    { elements: [{ action_id: "zack:yes", text: { text: "Starten" } }] },
    { elements: [{ text: { text: "In Zack öffnen" } }] },
  ]);
  const row = messages[0].blocks?.[1] as { elements: { value: string }[] };
  const actionId = row.elements[0].value;
  expect(
    await decideAction(runtime, actionId, leo, true, "slack"),
  ).toMatchObject({ status: "forbidden" });
  await decideAction(runtime, actionId, jp, true, "slack");
  expect((await callOp(as(jp), "task.get", { id: task.num })).status).toBe(
    "doing",
  );
});

it("notifies both readers in their language while the mention DM owns its copy", async () => {
  const task = await callOp(as(jp), "task.create", {
    title: "Review",
    assignee: leo.handle,
  });
  await callOp(as(ada), "comment.add", { id: task.num, text: "Feedback 123" });
  await callOp(as(ada), "comment.add", {
    id: task.num,
    text: "@jp Feedback 456",
  });
  await scanAndDeliver();
  await scanAndDeliver();
  for (const user of ["UJP", "ULEO"]) {
    const notes = slack
      .replies(user)
      .filter((m) => m.text?.includes("Feedback"));
    expect(notes).toHaveLength(2);
    expect(notes.filter((m) => m.text?.includes("123"))[0].text).toContain(
      user === "UJP" ? "kommentiert" : "commented on",
    );
    expect(notes.filter((m) => m.text?.includes("456"))).toHaveLength(1);
  }
  expect(slack.replies("UADA")).toHaveLength(0);
});

it("delivers an agent's direct reply, excluding subsequent status updates", async () => {
  const created = await callOp(as(leo), "agent.create", { handle: "helper" });
  const [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.id, created.id));
  const task = await callOp(as(jp), "task.create", {
    title: "Review queue",
    assignee: agent.handle,
  });
  await callOp(as(jp), "comment.add", { id: task.num, text: "Is it ready?" });
  await callOp(as(agent), "comment.add", {
    id: task.num,
    text: "Review results are ready.",
  });
  await callOp(as(agent), "comment.add", {
    id: task.num,
    text: "Review results archived.",
  });
  await scanAndDeliver();
  const replies = slack
    .replies("UJP")
    .filter((m) => m.text?.includes("Review results"));
  expect(replies).toHaveLength(1);
  expect(replies[0].text).toContain("Review results are ready.");
});

it("tells of what an own agent took from one conversation once, by its title", async () => {
  await callOp(as(jp), "agent.create", { handle: "listener" });
  const [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "listener"));
  const source = await callOp(as(agent), "source.ingest", {
    kind: "transcript",
    title: "Telefonat Hafenblick",
    text: "JP schickt Angebot, Plan und Termine.",
    extract: "agent",
  });
  const file = (titles: string[]) =>
    callOp(as(agent), "doc.import", {
      label: "Hafenblick",
      sourceId: source.id,
      tasks: titles.map((title) => ({ title })),
    });
  await file(["Angebot schicken", "Plan schicken"]);
  await scanAndDeliver();
  // What joins the waiting card later is not told of again.
  await file(["Termine schicken"]);
  await scanAndDeliver();
  const notes = slack
    .replies("UJP")
    .filter((m) => m.text?.includes("schicken"));
  expect(notes).toHaveLength(1);
  const line = (count: number) =>
    `${count} Vorschläge: <${config.appUrl}/inbox|Telefonat Hafenblick>`;
  expect(notes[0].text).toBe(`${line(2)}\n• Angebot schicken\n• Plan schicken`);

  const [, waiting] = todayBlocks(config, await today(runtime, jp), "de");
  const lines = (waiting as { text: { text: string } }).text.text
    .split("\n")
    .filter((line) => line.includes("Hafenblick"));
  expect(lines).toEqual([`• ${line(3)}`]);
});

it("sends no message for the page suggestions of a bulk import", async () => {
  for (const slug of ["regal", "lager"])
    await callOp(as(jp), "doc.create", { slug, title: `Seite ${slug}` });
  const before = slack.replies("UJP").length;
  await callOp(as(leo), "doc.import", {
    label: "Ordner",
    standSuggestions: ["regal", "lager"].map((doc) => ({
      doc,
      standMd: "Neu sortiert.",
    })),
  });
  await scanAndDeliver();
  expect(slack.replies("UJP")).toHaveLength(before);
  // The cards are there, and a suggestion made by hand is still told of.
  const cards = (await callOp(as(jp), "inbox.list", {})).filter(
    (row) => row.meta?.kind === "doc_suggestions",
  );
  expect(cards).toHaveLength(2);
  await callOp(as(jp), "doc.create", { slug: "ofen", title: "Seite ofen" });
  await callOp(as(leo), "agent.create", { handle: "scribe" });
  const [scribe] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "scribe"));
  await callOp(as(scribe), "doc.update", { slug: "ofen", title: "Ofen" });
  await scanAndDeliver();
  const after = slack.replies("UJP").slice(before);
  expect(after).toHaveLength(1);
  expect(after[0].text).toContain("Seite ofen");
});

it("uses the current sign-in name when delivering a lost connection", async () => {
  const agent = await callOp(as(leo), "agent.create", { handle: "fern" });
  const clientId = "maple";
  const client = "Codex on maple";
  const db = database.db;
  await db.insert(schema.oauthClient).values({
    id: clientId,
    clientId,
    name: client,
    redirectUris: [],
  });
  const [connection] = await db
    .insert(schema.agentConnection)
    .values({
      clientId,
      agentId: agent.id,
      ownerId: leo.id,
      scopes: [],
      issuedAt: new Date().toISOString(),
    })
    .returning();
  await db.insert(schema.inboxItem).values({
    actorId: leo.id,
    kind: "agent_connected",
    action: "reconnect",
    title: client,
    meta: {
      kind: "lost",
      connectionId: connection.id,
      client,
      agentHandle: agent.handle,
      since: new Date().toISOString(),
    },
  });
  await callOp(as(leo), "connection.update", {
    id: connection.id,
    signInName: "Evening shift",
  });
  await scanAndDeliver();
  expect(slack.replies("ULEO").at(-1)?.text).toContain("Evening shift (@fern)");
});
