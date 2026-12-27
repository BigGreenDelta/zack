import { eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpInput,
  provisionActor,
  schema,
} from "../src/index.ts";

/**
 * New pages by a person's own agents, published at once when the person chose
 * that. Demo data only.
 */

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let anna: Actor;
let helper: Actor; // Anna's agent
let clock = Date.parse("2026-08-03T07:00:00Z");
const ctx = (actor: Actor) => {
  clock += 60_000;
  return {
    db: database.db,
    actor,
    via: (actor.kind === "agent" ? "mcp" : "ui") as "mcp" | "ui",
    now: new Date(clock),
    memoryModel: null,
  };
};
const fresh = async (actor: Actor) =>
  (await database.db.query.actor.findFirst({
    where: eq(schema.actor.id, actor.id),
  })) as Actor;
const choose = async (input: OpInput<"agent.autonomy">, person: Actor = anna) =>
  callOp(ctx(await fresh(person)), "agent.autonomy", input);
const page = async (slug: string) =>
  (await database.db.query.doc.findFirst({
    where: eq(schema.doc.slug, slug),
  })) as typeof schema.doc.$inferSelect;
const create = (slug: string, more: Partial<OpInput<"doc.create">> = {}) =>
  callOp(ctx(helper), "doc.create", { slug, title: slug, ...more });
const noted = async (slug: string, person: Actor = anna) =>
  (await callOp(ctx(person), "inbox.list", {})).filter(
    (row) => row.kind === "doc_change" && row.meta?.doc === slug,
  );
const finds = async (query: string, person: Actor = owner) =>
  (await callOp(ctx(person), "search", { query })).docs.map(
    (doc: { slug: string }) => doc.slug,
  );
const undo = (eventId: unknown, person: Actor = anna) =>
  callOp(ctx(person), "history.revert", { id: String(eventId) });
const limits = (values: Partial<typeof schema.memorySettings.$inferInsert>) =>
  database.db.update(schema.memorySettings).set(values);

beforeAll(async () => {
  database = await createTestDb();
  const [a, b] = await database.db
    .insert(schema.user)
    .values([
      { id: "pages-owner", name: "Ina", email: "ina@pages.test" },
      { id: "pages-anna", name: "Anna", email: "anna@pages.test" },
    ])
    .returning();
  owner = await provisionActor(database.db, a);
  anna = await provisionActor(database.db, b);
  await callOp(ctx(anna), "agent.create", { handle: "helper" });
  helper = (await database.db.query.actor.findFirst({
    where: eq(schema.actor.handle, "helper"),
  })) as Actor;
  await limits({ agentMaxPagesPerDay: 100, agentMaxSuggestionsPerDay: 100 });
}, 30_000);
afterAll(() => database?.close());

describe("the choice", () => {
  it("starts with drafts and belongs to the person, not to an agent", async () => {
    expect(await create("kiln-start", { standMd: "Zirconium glaze." })).toEqual(
      expect.objectContaining({ draft: true }),
    );
    expect(await finds("Zirconium")).toEqual([]);
    expect(await noted("kiln-start")).toEqual([]);
    await expect(
      callOp(ctx(helper), "agent.autonomy", { newPages: "publish" }),
    ).rejects.toMatchObject({ code: "forbidden" });
    await expect(choose({})).rejects.toMatchObject({ code: "validation" });
  });

  it("keeps the preset, and leaves pages that already wait as they are", async () => {
    await choose({ preset: "self" });
    expect(await choose({ newPages: "publish" })).toEqual({
      preset: "self",
      newPages: "publish",
    });
    expect(await choose({ preset: "safe" })).toEqual({
      preset: "safe",
      newPages: "publish",
    });
    expect(await page("kiln-start")).toMatchObject({ draft: true });
    // Its agent goes on writing it, and it still waits.
    await callOp(ctx(helper), "doc.remember", {
      doc: "kiln-start",
      text: "The kiln runs on Thursdays.",
      source: "Phone call",
    });
    expect(await page("kiln-start")).toMatchObject({ draft: true });
    expect(await finds("Zirconium")).toEqual([]);
  });

  it("counts for this person's agents only", async () => {
    await callOp(ctx(owner), "agent.create", { handle: "other-helper" });
    const other = (await database.db.query.actor.findFirst({
      where: eq(schema.actor.handle, "other-helper"),
    })) as Actor;
    const made = await callOp(ctx(other), "doc.create", {
      slug: "other-page",
      title: "Other page",
    });
    expect(made).toMatchObject({ draft: true });
  });

  it("is changed with the setting, never through history", async () => {
    const [entry] = await database.db
      .select()
      .from(schema.event)
      .where(eq(schema.event.op, "agent.autonomy"))
      .then((rows) =>
        rows.filter(
          (row) =>
            JSON.stringify(row.before?.capabilityProfile) !==
            JSON.stringify(row.after?.capabilityProfile),
        ),
      );
    await expect(undo(entry.id)).rejects.toMatchObject({ code: "conflict" });
  });
});

describe("a page published at once", () => {
  it("is found right away, belongs to the person and is noted with one undo", async () => {
    const made = await create("glaze-plan", {
      title: "Glaze plan",
      standMd: "Celadon needs a slow cooldown.",
    });
    expect(made).toMatchObject({
      draft: false,
      ownerId: anna.id,
      createdBy: helper.id,
      verifiedAt: null,
      verifiedBy: null,
    });
    expect(await finds("Celadon")).toEqual(["glaze-plan"]);
    const [record, ...more] = await noted("glaze-plan");
    expect(more).toEqual([]);
    expect(record).toMatchObject({
      role: "record",
      title: "@helper published the new page “Glaze plan”",
      meta: { created: true, after: "Celadon needs a slow cooldown." },
    });
    expect(record.meta).not.toHaveProperty("before");
    // Its agent writes on: as with every page of its person.
    await callOp(ctx(helper), "doc.update", {
      slug: "glaze-plan",
      standMd: "Celadon needs a very slow cooldown.",
      expectedUpdatedAt: (await page("glaze-plan")).updatedAt,
    });

    await expect(undo(record.meta?.eventId, helper)).rejects.toMatchObject({
      code: "forbidden",
    });
    const taken = await undo(record.meta?.eventId);
    expect((await page("glaze-plan")).archivedAt).not.toBeNull();
    expect(await finds("Celadon")).toEqual([]);
    await expect(undo(record.meta?.eventId)).rejects.toMatchObject({
      code: "conflict",
    });
    // Taking it back can be undone too, with the later text.
    await undo(taken.id);
    expect(await page("glaze-plan")).toMatchObject({
      archivedAt: null,
      standMd: "Celadon needs a very slow cooldown.",
    });
    expect(await finds("Celadon")).toEqual(["glaze-plan"]);
  });

  it("keeps its first fact through undo and restore", async () => {
    const result = await callOp(ctx(helper), "doc.remember", {
      title: "Clay supplier",
      text: "Stoneware arrives on Mondays.",
      source: "Mail from the supplier",
      quote: "We deliver on Mondays.",
    });
    expect(result).toMatchObject({ outcome: "verlauf", draft: false });
    expect(await finds("Clay supplier")).toContain(result.doc);
    const [record] = await noted(result.doc);
    expect(record.meta).toMatchObject({
      created: true,
      source: "Mail from the supplier",
      quote: "We deliver on Mondays.",
    });
    await undo(record.meta?.eventId);
    expect(await finds("Clay supplier")).toEqual([]);
    await callOp(ctx(anna), "doc.restore", { slug: result.doc });
    const back = await callOp(ctx(anna), "doc.get", { slug: result.doc });
    expect(back.verlauf.map((entry) => entry.text)).toEqual([
      "Stoneware arrives on Mondays.",
    ]);
  });

  it("settles the record when the page is in the archive already", async () => {
    await create("short-lived");
    const [record] = await noted("short-lived");
    await callOp(ctx(anna), "doc.archive", { slug: "short-lived" });
    const { archivedAt } = await page("short-lived");
    await undo(record.meta?.eventId);
    expect((await page("short-lived")).archivedAt).toBe(archivedAt);
  });

  it("is taken back by its person or the workspace owner, nobody else", async () => {
    const [user] = await database.db
      .insert(schema.user)
      .values({ id: "pages-tom", name: "Tom", email: "tom@pages.test" })
      .returning();
    const tom = await provisionActor(database.db, user);
    await create("studio-hours");
    const [record] = await noted("studio-hours");
    await expect(undo(record.meta?.eventId, tom)).rejects.toMatchObject({
      code: "forbidden",
    });
    await undo(record.meta?.eventId, owner);
    expect((await page("studio-hours")).archivedAt).not.toBeNull();
  });
});

describe("what still waits or is refused", () => {
  it("a playbook, also when it is made from a draft", async () => {
    expect(await create("firing-steps", { kind: "playbook" })).toMatchObject({
      draft: true,
    });
    await create("firing-notes");
    const steps = await callOp(ctx(helper), "doc.playbook", {
      slug: "firing-notes",
      playbook: {
        purpose: "Fire a kiln",
        whenToUse: "Every week",
        requires: [],
        steps: [{ title: "Load the kiln" }],
      },
    });
    expect(steps.page).toMatchObject({ suggested: true });
    expect(await page("firing-notes")).toMatchObject({ kind: "note" });
  });

  it("an imported page, which has its own review", async () => {
    const { pages } = await callOp(ctx(helper), "doc.import", {
      label: "Notes",
      items: [{ title: "Wheel care", text: "Oil it.", source: "notes.md" }],
    } as OpInput<"doc.import">);
    expect(pages).toMatchObject([{ draft: true }]);
  });

  it("everything while the person approves everything", async () => {
    await choose({ preset: "approval" });
    expect(await create("quiet-page")).toMatchObject({ draft: true });
    await choose({ preset: "safe" });
    expect(await page("quiet-page")).toMatchObject({ draft: true });
  });

  it("the page for agents, a similar page and a secret", async () => {
    await expect(create("fuer-agenten")).rejects.toMatchObject({
      code: "forbidden",
    });
    await expect(
      create("team-rules", { aliases: ["fuer-agenten"] }),
    ).rejects.toMatchObject({ code: "forbidden" });
    await create("raku-firing", { title: "Raku firing at night" });
    await expect(
      create("raku-firing-2", { title: "Raku firing at night" }),
    ).rejects.toMatchObject({ code: "conflict" });
    await expect(
      create("shop-login", { bodyMd: "password: hunter2hunter2" }),
    ).rejects.toMatchObject({ code: "validation" });
  });

  it("a page others keep: a fixed one is still proposed", async () => {
    await create("fixed-page", { standMd: "Old." });
    await callOp(ctx(anna), "doc.update", { slug: "fixed-page", fixed: true });
    const result = await callOp(ctx(helper), "doc.update", {
      slug: "fixed-page",
      standMd: "New.",
      expectedUpdatedAt: (await page("fixed-page")).updatedAt,
    });
    expect(result).toMatchObject({ suggested: true });
  });

  it("the page after the day's last one", async () => {
    clock += 86_400_000;
    await limits({ agentMaxPagesPerDay: 2 });
    await create("day-one");
    const [record] = await noted("day-one");
    // Taking a page back does not free its place.
    await undo(record.meta?.eventId);
    await create("day-two");
    await expect(create("day-three")).rejects.toMatchObject({
      code: "conflict",
    });
    await limits({ agentMaxPagesPerDay: 100 });
  });
});

describe("in a project", () => {
  const level = (level: "view" | "edit") =>
    callOp(ctx(owner), "group.project", {
      group: "Everyone",
      project: "studio",
      level,
    });

  it("follows the choice where the person may write", async () => {
    await callOp(ctx(owner), "project.create", {
      slug: "studio",
      name: "Studio",
    });
    expect(
      await create("studio-tour", { project: "studio", standMd: "Majolica." }),
    ).toMatchObject({ draft: false });
    expect(await finds("Majolica")).toEqual(["studio-tour"]);
  });

  it("publishes nothing where the person may only read", async () => {
    await level("view");
    // An agent never may more than its person, so it cannot even draft there.
    await expect(
      create("studio-secret", { project: "studio" }),
    ).rejects.toMatchObject({ code: "forbidden" });
    expect(await page("studio-secret")).toBeUndefined();
    await level("edit");
  });
});

it("goes back to drafts when it is switched off", async () => {
  expect(await choose({ newPages: "draft" })).toMatchObject({
    newPages: "draft",
  });
  expect((await fresh(anna)).capabilityProfile).not.toHaveProperty("newPages");
  expect(await create("last-page")).toMatchObject({ draft: true });
});
