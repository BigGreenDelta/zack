import { and, eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  invokeOpWithEvents,
  provisionActor,
  schema,
} from "../src/index.ts";
import type { OpContext } from "../src/ops/define.ts";
import * as visibility from "../src/ops/memory-visibility.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let anna: Actor;
let helper: Actor;
let clock = Date.UTC(2026, 5, 1, 8);
const tick = () => {
  clock += 60_000;
  return new Date(clock);
};
const jobs: Promise<void>[] = [];
const send = vi.fn<NonNullable<OpContext["push"]>["send"]>(async () => 201);

const ctx = (actor = owner) => ({
  db: database.db,
  actor,
  via: (actor.kind === "agent" ? "mcp" : "ui") as "mcp" | "ui",
  now: tick(),
  memoryModel: null,
  push: { publicKey: "test-key", origin: "https://zack.example.test", send },
  background: (job: Promise<void>) => {
    jobs.push(job);
  },
});
const settle = async () => {
  while (jobs.length) await jobs.shift();
};
const pushes = () =>
  send.mock.calls.map(([, payload]) => JSON.parse(payload).notification);
const cards = async (person: Actor, kind: string) =>
  (await callOp(ctx(person), "inbox.list", {})).filter(
    (row) => row.meta?.kind === kind,
  );
const pageCards = async (person: Actor, slug: string) =>
  (await cards(person, "doc_suggestions")).filter(
    (row) => row.meta?.doc === slug,
  );
const preview = (person: Actor, doc: string) =>
  callOp(ctx(person), "suggestion.preview", { doc });
const digestLines = async (person: Actor) => {
  clock += 86_400_000;
  await callOp(ctx(), "doc.upkeep", { force: true });
  await settle();
  const rows = await callOp(ctx(person), "inbox.list", {});
  return rows
    .flatMap((row) => row.digestLines ?? [])
    .filter((line) => line.kind === "doc_suggestion");
};
async function page(slug: string, bodyMd = "One\nTwo\nThree") {
  await callOp(ctx(anna), "doc.create", {
    slug,
    title: `Page ${slug}`,
    bodyMd,
  });
}
const suggest = (doc: string, change: Record<string, unknown>) =>
  callOp(ctx(helper), "doc.update", {
    slug: doc,
    reason: "The supplier changed it.",
    ...change,
  } as never);

beforeAll(async () => {
  database = await createTestDb();
  const [first, second] = await database.db
    .insert(schema.user)
    .values([
      { id: "review-owner", name: "Toni", email: "toni@example.test" },
      { id: "review-anna", name: "Anna", email: "anna@example.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, first);
  anna = await provisionActor(database.db, second);
  await callOp(ctx(), "agent.create", { handle: "helper" });
  helper = (await database.db.query.actor.findFirst({
    where: eq(schema.actor.handle, "helper"),
  })) as Actor;
  await callOp(ctx(anna), "push.subscribe", {
    endpoint: "https://fcm.googleapis.com/fcm/send/anna",
    p256dh: "A".repeat(87),
    auth: "B".repeat(22),
    device: "Phone",
  });
}, 30_000);

afterAll(async () => {
  await settle();
  await database?.close();
});

it("puts a suggestion in the page owner's inbox at once, one card and one push per page", async () => {
  await page("kiln");
  send.mockClear();
  const result = await suggest("kiln", {
    bodyMd: "One\nTwo and a half\nThree",
  });
  expect(result).toMatchObject({ suggested: true, recipient: anna.handle });
  expect((result as { message: string }).message).toContain("Inbox");
  for (let n = 0; n < 4; n++)
    await suggest("kiln", { title: `Kiln plan ${n}` });
  await settle();
  const [card, ...more] = await pageCards(anna, "kiln");
  expect(more).toEqual([]);
  expect(card).toMatchObject({ role: "blocker", kind: "notice" });
  expect(card.title).toContain("Page kiln");
  expect(pushes()).toHaveLength(1);
  expect(pushes()[0]).toMatchObject({
    title: card.title,
    body: "@helper: The supplier changed it.",
  });
  expect((await preview(anna, "kiln")).suggestions).toHaveLength(5);
  // Nobody else is told, and nobody else may read what waits.
  expect(await pageCards(owner, "kiln")).toEqual([]);
  expect((await preview(owner, "kiln")).suggestions).toEqual([]);
});

it("does not list a suggestion with a card in the digest again", async () => {
  expect(await digestLines(anna)).toEqual([]);
  // Put away without a decision, it does not come back through the digest.
  const [card] = await pageCards(anna, "kiln");
  await callOp(ctx(anna), "inbox.clear", { id: card.id });
  expect(await digestLines(anna)).toEqual([]);
  // The next suggestion is news again.
  await suggest("kiln", { title: "Kiln plan, new" });
  expect(await pageCards(anna, "kiln")).toHaveLength(1);
});

it("shows old and new and applies exactly that", async () => {
  await page("glaze");
  await suggest("glaze", { bodyMd: "One\n2\nThree", title: "Glazes" });
  const [first] = (await preview(anna, "glaze")).suggestions;
  expect(first).toMatchObject({
    author: "helper",
    pageChanged: false,
    reason: "The supplier changed it.",
    fields: [
      { field: "title", before: "Page glaze", after: "Glazes" },
      { field: "bodyMd", before: "One\nTwo\nThree", after: "One\n2\nThree" },
    ],
  });
  // The page changes while the person looks at the difference.
  await callOp(ctx(anna), "doc.update", {
    slug: "glaze",
    bodyMd: "One\nTwo\nThree\nFour",
  });
  await expect(
    callOp(ctx(anna), "suggestion.apply", { id: first.id, shown: first.shown }),
  ).rejects.toMatchObject({ code: "conflict" });
  // Apps that show no difference keep refusing a page that moved on.
  await expect(
    callOp(ctx(anna), "suggestion.apply", { id: first.id }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect((await callOp(ctx(anna), "doc.get", { slug: "glaze" })).bodyMd).toBe(
    "One\nTwo\nThree\nFour",
  );
  const [again] = (await preview(anna, "glaze")).suggestions;
  expect(again.pageChanged).toBe(true);
  expect(again.fields[1]).toEqual({
    field: "bodyMd",
    before: "One\nTwo\nThree\nFour",
    after: "One\n2\nThree",
  });
  // An edit elsewhere on the page does not touch what was shown.
  await callOp(ctx(anna), "doc.update", { slug: "glaze", standMd: "Current." });
  const { events } = await invokeOpWithEvents(ctx(anna), "suggestion.apply", {
    id: again.id,
    shown: again.shown,
  });
  expect(await callOp(ctx(anna), "doc.get", { slug: "glaze" })).toMatchObject({
    title: "Glazes",
    bodyMd: "One\n2\nThree",
    standMd: "Current.",
  });
  expect(await pageCards(anna, "glaze")).toEqual([]);
  // One undo brings the page, the suggestion and its card back.
  await callOp(ctx(anna), "history.revert", { id: events?.[0] ?? "" });
  expect((await preview(anna, "glaze")).suggestions).toHaveLength(1);
  expect(await pageCards(anna, "glaze")).toHaveLength(1);
});

it("keeps the card while a suggestion waits and drops it with the page", async () => {
  await page("clay");
  await suggest("clay", { title: "Clays" });
  await suggest("clay", { title: "All clays" });
  const [one, two] = (await preview(anna, "clay")).suggestions;
  await callOp(ctx(anna), "suggestion.dismiss", { id: one.id });
  expect(await pageCards(anna, "clay")).toHaveLength(1);
  await callOp(ctx(anna), "doc.archive", { slug: "clay" });
  expect(await pageCards(anna, "clay")).toEqual([]);
  await callOp(ctx(anna), "doc.restore", { slug: "clay" });
  expect(await pageCards(anna, "clay")).toHaveLength(1);
  await callOp(ctx(anna), "suggestion.dismiss", { id: two.id });
  expect(await pageCards(anna, "clay")).toEqual([]);
});

it("leaves suggestions to the digest for a person who wants them daily", async () => {
  expect(await callOp(ctx(anna), "inbox.settings", {})).toEqual({
    suggestions: "now",
  });
  await callOp(ctx(anna), "inbox.settings", { suggestions: "daily" });
  await page("tools");
  await settle();
  send.mockClear();
  const result = await suggest("tools", { title: "Tools and moulds" });
  expect((result as { message: string }).message).toContain("daily digest");
  await settle();
  expect(await pageCards(anna, "tools")).toEqual([]);
  expect(pushes()).toEqual([]);
  expect((await digestLines(anna)).map((line) => line.ref)).toEqual(["tools"]);
  await callOp(ctx(anna), "inbox.settings", { suggestions: "now" });
  await expect(callOp(ctx(helper), "inbox.settings", {})).rejects.toMatchObject(
    { code: "forbidden" },
  );
});

it("tells nobody about a page they may not read", async () => {
  await page("vault");
  const spy = vi
    .spyOn(visibility, "memoryVisibility")
    .mockImplementation(({ id }) => ({
      actorId: id,
      canSeeDoc: () => (id === anna.id ? sql`false` : sql`true`),
      canSeeProject: () => sql`true`,
      canSeeTask: () => sql`true`,
    }));
  try {
    await settle();
    send.mockClear();
    await suggest("vault", { title: "Vaults" });
    // The report goes to the next person who may read the page.
    expect(
      await callOp(ctx(helper), "doc.report", { doc: "vault", text: "Old." }),
    ).toMatchObject({ recipient: owner.handle });
    await settle();
    expect(pushes()).toEqual([]);
  } finally {
    spy.mockRestore();
  }
  expect(await pageCards(anna, "vault")).toEqual([]);
});

it("makes one card of a report, and counts the same report again", async () => {
  await settle();
  send.mockClear();
  const report = { doc: "kiln", text: "The firing times are missing." };
  expect(
    await callOp(ctx(helper), "doc.report", {
      ...report,
      looked: "search: firing times",
    }),
  ).toMatchObject({ doc: "kiln", recipient: anna.handle, count: 1 });
  expect(
    await callOp(ctx(owner), "doc.report", {
      doc: "kiln",
      text: "the firing times  are missing",
    }),
  ).toMatchObject({ count: 2 });
  await callOp(ctx(helper), "doc.report", {
    doc: "kiln",
    text: "The cone table is wrong.",
  });
  await settle();
  const found = await cards(anna, "doc_report");
  expect(found).toHaveLength(2);
  expect(found.find((row) => row.meta?.text === report.text)).toMatchObject({
    role: "blocker",
    meta: {
      doc: "kiln",
      looked: "search: firing times",
      count: 2,
      by: ["helper", owner.handle],
    },
  });
  expect(pushes().map(({ body }) => body)).toEqual([
    "@helper: The firing times are missing.",
    "@helper: The cone table is wrong.",
  ]);
  // Dismissed, the same report later is a new card.
  for (const { id } of found)
    await callOp(ctx(anna), "inbox.clear", { id, action: "dismissed" });
  expect(await callOp(ctx(helper), "doc.report", report)).toMatchObject({
    count: 1,
  });
});

it("sends a search that found nothing to the workspace owner, and keeps it out of others' history", async () => {
  await callOp(ctx(helper), "doc.report", {
    text: "Looked for the courier's phone number and found nothing.",
  });
  const card = (await cards(owner, "doc_report")).find((row) => !row.meta?.doc);
  if (!card) throw new Error("No report card");
  expect(card.meta).toMatchObject({ count: 1, by: ["helper"] });
  expect(card.meta).not.toHaveProperty("doc");
  const [event] = await database.db
    .select({ audience: schema.event.audience })
    .from(schema.event)
    .where(
      and(
        eq(schema.event.op, "doc.report"),
        eq(schema.event.entityId, card.id),
      ),
    );
  expect(event.audience).toEqual([owner.id]);
  await expect(
    callOp(ctx(helper), "doc.report", {
      text: `The key is ${"sk-ant-"}${"Ab3".repeat(12)}`,
    }),
  ).rejects.toMatchObject({ code: "validation" });
});

it("limits how many reports one agent files in a day", async () => {
  const [settings] = await database.db.select().from(schema.memorySettings);
  await callOp(ctx(), "doc.settings", { agentMaxSuggestionsPerDay: 1 });
  await expect(
    callOp(ctx(helper), "doc.report", { text: "One more thing." }),
  ).rejects.toMatchObject({ code: "conflict" });
  await callOp(ctx(), "doc.settings", {
    agentMaxSuggestionsPerDay: settings.agentMaxSuggestionsPerDay,
  });
});

it("lists a report while its page is there, and keeps every place somebody looked", async () => {
  await page("racks");
  const report = { doc: "racks", text: "The load limit is missing." };
  for (const looked of ["search: load", "search: load", "the shelf plan"])
    await callOp(ctx(helper), "doc.report", { ...report, looked });
  const found = async () =>
    (await cards(anna, "doc_report")).filter(
      (row) => row.meta?.doc === "racks",
    );
  expect((await found())[0].meta).toMatchObject({
    count: 3,
    looked: "search: load\nthe shelf plan",
  });
  await callOp(ctx(anna), "doc.archive", { slug: "racks" });
  expect(await found()).toEqual([]);
  await callOp(ctx(anna), "doc.restore", { slug: "racks" });
  expect(await found()).toHaveLength(1);
});

it("shows no page text while the wiki is switched off", async () => {
  await suggest("racks", { title: "Rack plan" });
  await callOp(ctx(), "area.set", { area: "wiki", enabled: false });
  await expect(preview(anna, "racks")).rejects.toMatchObject({
    code: "area_disabled",
  });
  await callOp(ctx(), "area.set", { area: "wiki", enabled: true });
  expect((await preview(anna, "racks")).suggestions).toHaveLength(1);
});
