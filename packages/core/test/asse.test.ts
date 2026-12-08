import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  invokeOp,
  type OpContext,
  schema,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let agent: Actor;
function context(actor = owner, at = "2026-03-27T09:00:00Z"): OpContext {
  return { db: database.db, actor, via: "api", now: new Date(at) };
}
beforeAll(async () => {
  database = await createTestDb();
  [owner] = await database.db
    .insert(schema.actor)
    .values({ handle: "team", name: "Team", kind: "human", role: "owner" })
    .returning();
  [agent] = await database.db
    .insert(schema.actor)
    .values({
      handle: "helper",
      name: "Helper",
      kind: "agent",
      ownerId: owner.id,
    })
    .returning();
}, 30_000);
afterAll(async () => {
  await database?.close();
});

it("validates states and keeps human text intact until its author approves a proposal", async () => {
  const operation = (name: string, input: unknown, author = owner) =>
    invokeOp(context(author), name, input);
  await expect(
    operation("asset.create", {
      kind: "produkt",
      title: "Viadukt",
      status: "automatisiert",
    }),
  ).rejects.toMatchObject({ code: "validation" });
  const product = (await operation("asset.create", {
    kind: "produkt",
    title: "Viadukt",
  })) as { id: string };
  const proposal = (await operation(
    "asset.update",
    { id: product.id, title: "Viadukt Plus" },
    agent,
  )) as { suggestionId: string };
  expect(await operation("asset.get", { id: product.id })).toMatchObject({
    title: "Viadukt",
    kind: "produkt",
    status: "aktiv",
  });
  expect(await callOp(context(), "inbox.list", {})).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ portfolioSuggestionId: proposal.suggestionId }),
    ]),
  );
  await expect(
    operation("suggestion.apply", { id: proposal.suggestionId }, agent),
  ).rejects.toMatchObject({ code: "forbidden" });
  await operation("suggestion.apply", { id: proposal.suggestionId });
  expect(await operation("asset.get", { id: product.id })).toMatchObject({
    title: "Viadukt Plus",
    agentWritten: true,
  });
});

it("connects evidence, filters the wall, and reports a same-metric trend", async () => {
  const ctx = context();
  const product = await callOp(ctx, "asset.create", {
    kind: "produkt",
    title: "Lichtspur",
    tags: ["sync"],
  });
  const contact = await callOp(context(agent), "asset.create", {
    kind: "kontakt",
    title: "Nebelwerk",
    confidence: 5,
  });
  const lever = await callOp(ctx, "asset.create", {
    kind: "hebel",
    title: "Partnerbrief",
    status: "automatisiert",
  });
  const productRef = `asset:${product.id}`;
  expect(contact.agentWritten).toBe(true);
  await expect(
    callOp(context(agent), "asset.archive", { id: product.id }),
  ).rejects.toMatchObject({ code: "conflict" });
  await expect(
    callOp(ctx, "link.add", {
      from: productRef,
      to: `idea:${crypto.randomUUID()}`,
      label: "gehört zu",
    }),
  ).rejects.toMatchObject({ code: "validation" });
  const connection = await callOp(ctx, "link.add", {
    from: `asset:${contact.id}`,
    to: productRef,
    label: "öffnet die Tür",
  });
  await callOp(ctx, "link.add", {
    from: `asset:${lever.id}`,
    to: productRef,
    label: "verbreitet",
  });
  expect(
    (await callOp(ctx, "asset.map", { focus: productRef })).nodes,
  ).toHaveLength(3);
  const win = await callOp(ctx, "win.add", {
    sentence: "Erster Kunde bezahlt",
    kind: "zahlender-kunde",
    of: productRef,
    contactId: contact.id,
    pinned: true,
  });
  await callOp(ctx, "asset.metric", {
    id: product.id,
    label: "Kunden",
    value: 2,
    at: "2026-03-20",
  });
  await callOp(ctx, "asset.metric", {
    id: product.id,
    label: "Umsatz",
    value: 40,
    at: "2026-03-22",
  });
  await callOp(ctx, "asset.metric", {
    id: product.id,
    label: "Kunden",
    value: 3,
    at: "2026-03-27",
  });
  expect(
    await callOp(ctx, "asset.list", { tag: "sync", query: "licht" }),
  ).toEqual([expect.objectContaining({ id: product.id })]);
  expect(
    await callOp(ctx, "win.list", {
      kind: "zahlender-kunde",
      from: "2026-03-26",
      to: "2026-03-27",
      pinned: true,
    }),
  ).toEqual([expect.objectContaining({ id: win.id, contact: "Nebelwerk" })]);
  expect((await callOp(ctx, "asset.overview", {})).products).toContainEqual(
    expect.objectContaining({
      id: product.id,
      latest: expect.objectContaining({ value: 3 }),
      trend: 1,
    }),
  );
  expect(await callOp(ctx, "search", { query: "bezahlt" })).toMatchObject({
    wins: [expect.objectContaining({ id: win.id })],
  });
  await callOp(ctx, "link.remove", { id: connection.id });
  const [event] = await callOp(ctx, "history.list", {
    entity: "portfolio_link",
    entityId: connection.id,
    limit: 1,
  });
  await callOp(ctx, "history.revert", { id: event.id });
  expect(
    (await callOp(ctx, "asset.get", { id: product.id })).links,
  ).toContainEqual(expect.objectContaining({ id: connection.id }));
});

it("runs at Berlin wall time across DST, skips open work and keeps agent dispatch human-authorized", async () => {
  const friday = context(owner, "2026-03-27T09:00:00Z");
  await callOp(friday, "project.create", {
    slug: "newsletter",
    name: "Newsletter",
    tier: "firma",
  });
  const routine = (await invokeOp(friday, "routine.create", {
    title: "Wochenbrief vorbereiten",
    project: "newsletter",
    assignee: agent.handle,
    time: "02:30",
    weekdays: [7, 1],
  })) as { id: string };
  const morning = (at: string) => context(owner, at);
  const runs = () => invokeOp(friday, "routine.runs", { id: routine.id });
  await callOp(morning("2026-03-29T01:15:00Z"), "sweep", {});
  expect(await runs()).toEqual([]);
  await callOp(morning("2026-03-29T01:30:00Z"), "sweep", {});
  expect(await runs()).toMatchObject([
    { scheduledOn: "2026-03-29", taskStatus: "todo" },
  ]);
  expect(
    await callOp(context(agent), "task.list", { dispatchable: true }),
  ).toContainEqual(
    expect.objectContaining({ title: "Wochenbrief vorbereiten" }),
  );
  await callOp(morning("2026-03-30T00:31:00Z"), "sweep", {});
  await callOp(morning("2026-03-30T01:10:00Z"), "sweep", {});
  expect(await runs()).toMatchObject([
    { scheduledOn: "2026-03-30", skipped: "previous-open" },
    { scheduledOn: "2026-03-29" },
  ]);
  await invokeOp(morning("2026-03-30T01:10:00Z"), "routine.pause", {
    id: routine.id,
  });
  await callOp(morning("2026-04-05T00:31:00Z"), "sweep", {});
  expect(await runs()).toHaveLength(2);
});
