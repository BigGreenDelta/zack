import { eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import { type Actor, callOp, provisionActor, schema } from "../src/index.ts";
import { formatResult } from "../src/output.ts";

// Invented workspace: a ceramics studio and its fictional customers.
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let agent: Actor;
const now = new Date("2026-06-10T08:00:00Z");
const ctx = (actor: Actor) => ({
  db: database.db,
  actor,
  via: (actor.kind === "agent" ? "mcp" : "ui") as "mcp" | "ui",
  now,
  tz: "UTC",
});
const daysAgo = (days: number) =>
  new Date(now.getTime() - days * 86_400_000).toISOString();

beforeAll(async () => {
  database = await createTestDb();
  const [user] = await database.db
    .insert(schema.user)
    .values({ id: "map-owner", name: "Mara Test", email: "mara@map.test" })
    .returning();
  owner = await provisionActor(database.db, user);
  await callOp(ctx(owner), "agent.create", { handle: "map-agent" });
  [agent] = await database.db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "map-agent"));
  const db = database.db;
  const [tonwerk, dormant] = await db
    .insert(schema.project)
    .values([
      { tier: "firma", slug: "tonwerk", name: "Tonwerk" },
      {
        tier: "firma",
        slug: "altlager",
        name: "Altlager",
        dormantAt: daysAgo(3),
      },
    ])
    .returning();
  const page = (
    slug: string,
    title: string,
    extra: Partial<typeof schema.doc.$inferInsert> = {},
  ) => ({
    slug,
    title,
    createdBy: owner.id,
    updatedBy: owner.id,
    ...extra,
  });
  const pages = await db
    .insert(schema.doc)
    .values([
      page("glasur-absprachen", "Absprachen Glasurlieferung", {
        projectId: tonwerk.id,
        updatedAt: daysAgo(5),
        standMd:
          "Die Glasurproben gehen jeden zweiten Mittwoch per Kurier an Moosbach.\n\nRechnungen kommen quartalsweise.",
        standSources: ["Call 03.06."],
        standUpdatedAt: daysAgo(7),
      }),
      page("brennplan", "Brennplan Ofen 2", {
        projectId: tonwerk.id,
        updatedAt: daysAgo(1),
        bodyMd: "Ofen 2 brennt dienstags.",
      }),
      page("kunde-moosbach", "Moosbach Keramikhandel", {
        entityType: "kunde",
        updatedAt: daysAgo(20),
      }),
      page("entwurf-preise", "Preisliste Entwurf", {
        draft: true,
        bodyMd: "Glasurproben kosten nichts.",
      }),
      page("alte-glasur", "Alte Glasurnotizen", {
        archivedAt: daysAgo(2),
        bodyMd: "Glasurproben gingen früher freitags an Moosbach.",
      }),
    ])
    .returning();
  const bySlug = new Map(pages.map((row) => [row.slug, row.id]));
  const idOf = (slug: string) => {
    const id = bySlug.get(slug);
    if (!id) throw new Error(`No page ${slug}.`);
    return id;
  };
  await db.insert(schema.docEntry).values([
    {
      docId: idOf("kunde-moosbach"),
      at: daysAgo(4),
      kind: "decision",
      text: "Moosbach bekommt die Glasurproben ab Juli als Paket statt per Kurier.",
      source: "Jour fixe 06.06.",
      saidBy: "Mara",
      actorId: owner.id,
    },
    {
      docId: idOf("alte-glasur"),
      at: daysAgo(40),
      kind: "note",
      text: "Glasurproben an Moosbach wurden einmal verschoben.",
      source: "Altes Protokoll",
      actorId: owner.id,
    },
  ]);
  const [meeting] = await db
    .insert(schema.source)
    .values({
      kind: "transcript",
      title: "Werkstattrunde",
      text: "Begrüßung und Kaffee.\n\nMara: Für die Glasurproben an Moosbach nehmen wir ab Juli das Paket, der Kurier ist zu teuer.\n\nSonst nichts.",
      occurredAt: daysAgo(4),
      projectId: tonwerk.id,
      createdBy: owner.id,
      status: "ready",
    })
    .returning();
  await db.insert(schema.timelineEntry).values([
    {
      projectId: tonwerk.id,
      at: daysAgo(4),
      kind: "meeting",
      title: "Werkstattrunde",
      body: "Glasurproben an Moosbach: ab Juli Paket.",
      sourceId: meeting.id,
      actorId: owner.id,
    },
    {
      projectId: dormant.id,
      at: daysAgo(30),
      kind: "meeting",
      title: "Lagerrunde",
      body: "Glasurproben für Moosbach lagern im Altlager.",
      actorId: owner.id,
    },
  ]);
}, 30_000);

afterAll(async () => {
  await database?.close();
});

describe("passages in search", () => {
  it("answers a question with the paragraph, its source and date", async () => {
    const result = await callOp(ctx(agent), "search", {
      query: "Wann schicken wir eigentlich die Glasurproben an Moosbach?",
    });
    const { passages } = result;
    expect(passages.length).toBeGreaterThan(0);
    expect(passages.length).toBeLessThanOrEqual(5);
    const types = new Set(passages.map((hit) => hit.type));
    for (const type of ["page", "entry", "timeline", "source"] as const)
      expect(types).toContain(type);
    const stand = passages.find((hit) => hit.type === "page");
    expect(stand).toMatchObject({
      passage:
        "Die Glasurproben gehen jeden zweiten Mittwoch per Kurier an Moosbach.",
      source: "Call 03.06.",
      date: daysAgo(7).slice(0, 10),
      ref: "wiki:glasur-absprachen",
      open: "doc.get glasur-absprachen",
    });
    const entry = passages.find((hit) => hit.type === "entry");
    expect(entry?.source).toBe("said by Mara · Jour fixe 06.06.");
    expect(entry?.ref).toMatch(/^entry:/);
    const source = passages.find((hit) => hit.type === "source");
    // Only the paragraph that answers, not the whole transcript.
    expect(source?.passage).toBe(
      "Mara: Für die Glasurproben an Moosbach nehmen wir ab Juli das Paket, der Kurier ist zu teuer.",
    );
    expect(source?.open).toMatch(/^source\.get .+ --text$/);
    const text = formatResult("search", result, { compact: true });
    expect(text).toContain(
      '"Die Glasurproben gehen jeden zweiten Mittwoch per Kurier an Moosbach."',
    );
    expect(text).toContain("source: Call 03.06. · wiki:glasur-absprachen");
    // Ours: a whole question names the pages too, by its telling words.
    expect(result.docs.map((doc) => doc.slug).sort()).toEqual([
      "glasur-absprachen",
      "kunde-moosbach",
    ]);
    const words = await callOp(ctx(agent), "search", {
      query: "Glasurproben Moosbach",
    });
    expect(words.docs.map((doc) => doc.slug)).toContain("glasur-absprachen");
  });

  it("stays within what the caller may read now", async () => {
    const query = "Glasurproben Moosbach";
    const live = await callOp(ctx(agent), "search", { query });
    const text = JSON.stringify(live.passages);
    // Drafts, archived pages and their Verlauf, a dormant project's timeline.
    expect(text).not.toMatch(/kosten nichts|freitags|verschoben|Altlager/);
    const all = await callOp(ctx(agent), "search", {
      query,
      includeArchived: true,
    });
    expect(JSON.stringify(all.passages)).toMatch(/Altlager|freitags/);
    expect(JSON.stringify(all.passages)).not.toContain("kosten nichts");

    await callOp(ctx(owner), "area.set", { area: "wiki", enabled: false });
    try {
      const off = await callOp(ctx(agent), "search", { query });
      expect(
        off.passages.filter((hit) => ["page", "entry"].includes(hit.type)),
      ).toEqual([]);
      expect(off.passages.map((hit) => hit.type)).toContain("source");
    } finally {
      await callOp(ctx(owner), "area.set", { area: "wiki", enabled: true });
    }
  });

  it("gives a private meeting's passage to its owner and their agent only", async () => {
    const db = database.db;
    const users = await db
      .insert(schema.user)
      .values([
        { id: "map-nela", name: "Nela Test", email: "nela@map.test" },
        { id: "map-jon", name: "Jon Test", email: "jon@map.test" },
      ])
      .returning();
    const [nela, jon] = await Promise.all(
      users.map((user) => provisionActor(db, user)),
    );
    await callOp(ctx(nela), "agent.create", { handle: "nela-agent" });
    const [nelasAgent] = await db
      .select()
      .from(schema.actor)
      .where(eq(schema.actor.handle, "nela-agent"));
    const [source] = await db
      .insert(schema.source)
      .values({
        kind: "transcript",
        title: "Einzelgespräch",
        text: "Nela: Die Zimtglanz-Glasur bekommt Moosbach erst im Herbst.",
        occurredAt: daysAgo(1),
        createdBy: nela.id,
        status: "ready",
      })
      .returning();
    const [meeting] = await db
      .insert(schema.meeting)
      .values({
        provider: "upload",
        externalId: "zimtglanz-1",
        title: "Einzelgespräch",
        startedAt: daysAgo(1),
        ownerId: nela.id,
        sourceId: source.id,
      })
      .returning();
    // A timeline entry that points at the meeting's source stays private too.
    await db.insert(schema.timelineEntry).values({
      at: daysAgo(1),
      kind: "note",
      title: "Notiz zum Einzelgespräch",
      body: "Zimtglanz erst im Herbst.",
      sourceId: source.id,
      actorId: nela.id,
    });
    const reaches = async (actor: Actor) =>
      JSON.stringify(
        (await callOp(ctx(actor), "search", { query: "Zimtglanz Herbst" }))
          .passages,
      ).includes("Zimtglanz");
    expect(await reaches(nela)).toBe(true);
    expect(await reaches(nelasAgent)).toBe(true);
    expect(await reaches(jon)).toBe(false);
    expect(await reaches(owner)).toBe(false); // the workspace owner
    expect(await reaches(agent)).toBe(false); // the workspace owner's agent
    // Shared by its owner, it is the team's.
    await db
      .update(schema.meeting)
      .set({ sharedAt: daysAgo(0) })
      .where(eq(schema.meeting.id, meeting.id));
    expect(await reaches(jon)).toBe(true);
  });

  it("answers a page's name with its first paragraph", async () => {
    const result = await callOp(ctx(agent), "search", { query: "Brennplan" });
    expect(result.passages[0]).toMatchObject({
      type: "page",
      passage: "Ofen 2 brennt dienstags.",
      ref: "wiki:brennplan",
    });
  });

  it("returns none for a query of only question words", async () => {
    const result = await callOp(ctx(agent), "search", {
      query: "Wann ist das",
    });
    expect(result.passages).toEqual([]);
  });

  it("clips around inflected matches and ranks coverage over an earlier single hit", async () => {
    const bodyMd = `Die Häuser.\n\n${"Vorrede ".repeat(80)}Die Häuser haben Gärten. ${"Nachrede ".repeat(80)}`;
    await callOp(ctx(owner), "doc.create", {
      slug: "landschaft",
      title: "Landschaft",
      bodyMd,
    });
    const {
      passages: [best],
    } = await callOp(ctx(agent), "search", { query: "Haus Garten" });
    expect(best.passage).toContain("Häuser haben Gärten");
    expect(best.passage.length).toBeLessThanOrEqual(420);
    expect(best.passage.startsWith("…")).toBe(true);
  });
});

it("ranks the newer decision over a title-only bonus and finds a page by its team's vocabulary", async () => {
  const search = async (query: string) =>
    (await callOp(ctx(agent), "search", { query })).passages;
  expect((await search("Moosbach Lieferung"))[0]?.passage).toContain("ab Juli");
  await database.db
    .update(schema.doc)
    .set({ aliases: ["kiln schedule"] })
    .where(eq(schema.doc.slug, "brennplan"));
  expect((await search("kiln schedule"))[0]).toMatchObject({
    ref: "wiki:brennplan",
    passage: "Ofen 2 brennt dienstags.",
  });
  expect(await search("unrelated astronaut")).toEqual([]);
});

it("builds the project outlook from open work, actual deadlines, milestones and visible knowledge", async () => {
  const person = ctx(owner);
  const view = () =>
    callOp(person, "project.get", { slug: "tonwerk", brief: true });
  const project = await callOp(person, "project.get", { slug: "tonwerk" });
  expect(project).not.toHaveProperty("brief");
  const [scheduled, due] = await database.db
    .insert(schema.task)
    .values([
      {
        title: "Messestand aufbauen",
        projectId: project.id,
        creatorId: owner.id,
        assigneeId: owner.id,
        plannedOn: "2026-06-11",
        status: "doing",
      },
      {
        title: "Auftrag ausliefern",
        projectId: project.id,
        creatorId: owner.id,
        assigneeId: agent.id,
        dueOn: "2026-06-13",
        status: "todo",
      },
      {
        title: "Unbestätigt",
        projectId: project.id,
        creatorId: owner.id,
        status: "draft",
        dueOn: "2026-06-10",
      },
    ])
    .returning();
  await database.db.insert(schema.timelineEntry).values({
    projectId: project.id,
    at: daysAgo(-2),
    kind: "milestone",
    title: "Messe",
    actorId: owner.id,
  });
  const overview = await view();
  expect(overview.brief?.pages?.map((p) => p.slug)).toContain("brennplan");
  expect(overview.roadmap?.map((r) => [r.title, r.date])).toEqual([
    ["Messe", "2026-06-12"],
    [due.title, due.dueOn],
    [scheduled.title, null],
  ]);
  await database.db
    .update(schema.task)
    .set({ status: "done" })
    .where(eq(schema.task.id, due.id));
  expect((await view()).roadmap?.map((r) => r.title)).toEqual([
    "Messe",
    scheduled.title,
  ]);
});

it("files a text too long for the search index and still finds it", async () => {
  // One just inside the index's limit, all distinct words, and one past it.
  const long = `Der Zinnoberton kommt aus Lüttich.\n\n${Array.from({ length: 24_000 }, (_, i) => `w${(i * 7919).toString(36)}q`).join(" ")}`;
  expect(Buffer.byteLength(long)).toBeLessThan(250_000);
  const longer = `Der Kobaltton kommt aus Namur.\n\n${"weiter so ".repeat(30_000)}`;
  expect(Buffer.byteLength(longer)).toBeGreaterThan(250_000);
  await database.db.insert(schema.source).values(
    [long, longer].map((text, i) => ({
      kind: "transcript" as const,
      title: `Tonprobe ${i}`,
      text,
      occurredAt: daysAgo(1),
      createdBy: owner.id,
      status: "ready" as const,
    })),
  );
  await database.db.insert(schema.timelineEntry).values({
    at: daysAgo(1),
    kind: "note",
    title: "Nachtrag",
    body: longer.replace("Kobaltton", "Umbraton"),
    actorId: owner.id,
  });
  for (const [query, type] of [
    ["Zinnoberton", "source"],
    ["Kobaltton", "source"],
    ["Umbraton", "timeline"],
  ]) {
    const { passages } = await callOp(ctx(owner), "search", { query });
    expect(passages).toMatchObject([
      { type, passage: expect.stringContaining(query) },
    ]);
  }
});
