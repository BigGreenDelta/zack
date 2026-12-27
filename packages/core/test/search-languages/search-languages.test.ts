import { eq } from "drizzle-orm";
import { afterAll, beforeAll, describe, expect, it } from "vitest";
import { createTestDb } from "../../src/db/testing.ts";
import { type Actor, callOp, schema as s } from "../../src/index.ts";
import { groups, placeOf, share, storePages } from "./measure.ts";
import { cases } from "./pages.ts";

// Search in English, Russian and German. Everything in here is invented.
let database: Awaited<ReturnType<typeof createTestDb>>;
let ada: Actor;
const ctx = () => ({
  db: database.db,
  actor: ada,
  via: "ui" as const,
  now: new Date("2026-10-02T08:00:00Z"),
});
const search = (query: string) => callOp(ctx(), "search", { query });
const pagesFor = async (query: string) =>
  (await search(query)).docs.map(({ slug }) => slug);
const tasksFor = async (query: string) =>
  (await search(query)).tasks.map(({ title }) => title);

beforeAll(async () => {
  database = await createTestDb();
  const db = database.db;
  [ada] = await db
    .insert(s.actor)
    .values([{ kind: "human", role: "owner", name: "Ada", handle: "ada" }])
    .returning();
  await storePages(db, ada.id);
  for (const [title, body] of [
    ["Order new tyres for the car", "Winter tyres, size 205."],
    ["Call the garage", "Ask when the tyres can be changed."],
    ["Купить корм для кошек", "Два пакета, с рыбой."],
    ["Fahrradschuppen streichen", "Farbe im Keller."],
  ])
    await callOp(ctx(), "task.create", { title, body, status: "todo" });
  await db.insert(s.source).values(
    [
      ["Chat one", "We looked at two sofas and took the green one."],
      ["Chat two", "Мы выбрали обои для спальни, светлые, с листьями."],
      ["Chat three", "Nothing but the weather."],
    ].map(([title, text]) => ({
      kind: "transcript" as const,
      title,
      text,
      status: "ready" as const,
      occurredAt: "2026-09-01T08:00:00Z",
      createdBy: ada.id,
      meta: { origin: "fast-save" },
    })),
  );
}, 60_000);
afterAll(() => database?.close());

describe("the right page is among the first three", () => {
  for (const kind of ["question", "keywords"] as const)
    for (const { language, aside, cases: some } of groups(cases))
      it(`${kind}, ${language}${aside ? ", kept aside" : ""}`, async () => {
        const places = [];
        for (const one of some)
          places.push({
            asked: one[kind],
            ...(await placeOf(database.db, ada, one[kind], one.page)),
          });
        expect(share(places), JSON.stringify(places)).toBeGreaterThanOrEqual(
          0.8,
        );
      });
});

it("matches word forms, and other spellings of ё", async () => {
  for (const query of ["cat", "cats"])
    expect(await pagesFor(query)).toContain("cheese-cats");
  for (const query of ["квартира", "квартиры", "квартирой"])
    expect((await pagesFor(query))[0]).toBe("kvartira-babushki");
  for (const query of ["кошка", "кошек", "кошкам"])
    expect((await pagesFor(query))[0]).toBe("rasteniya-koshki");
  for (const query of ["Озёрск", "озерск"])
    expect((await pagesFor(query))[0]).toBe("kvartira-babushki");
});

it("ignores small words, unless they are in quotes or all there is", async () => {
  expect((await search("Wann ist das")).passages).toEqual([]);
  expect(await pagesFor('"by the side door"')).toEqual(["nightpaw"]);
  // "once" is small in English, but alone it is looked for.
  expect(await pagesFor("once")).toContain("dr-sorrel");
});

it("counts the title and the summary for more than the text", async () => {
  // "landlord" stands four times in the rules and once in this title.
  expect((await pagesFor("landlord"))[0]).toBe("tobias-fenwick");
  expect((await pagesFor("boiler"))[0]).toBe("boiler");
});

it("keeps phrases, beginnings and addresses as they were", async () => {
  expect(await pagesFor('"emergency vet"')).toEqual(["nightpaw"]);
  expect(await pagesFor('"vet emergency"')).toEqual([]);
  // A phrase in a fact of the page counts.
  expect(await pagesFor('"replace the boiler"')).toEqual(["tobias-fenwick"]);
  expect(await pagesFor("vet")).toContain("dr-sorrel");
  // A minus excludes nothing.
  expect((await pagesFor("cats -cheese"))[0]).toBe("cheese-cats");
  expect(await pagesFor("sourd")).toEqual(["sourdough"]);
  expect((await pagesFor("casa-olmo"))[0]).toBe("casa-olmo");
  expect((await pagesFor("our car"))[0]).toBe("corvid-kestrel");
  expect(await tasksFor("Fahrrad")).toEqual(["Fahrradschuppen streichen"]);
  expect(await tasksFor("Z-2")).toEqual(["Call the garage"]);
});

it("finds tasks, facts and saved chats by a whole question", async () => {
  expect((await tasksFor("When do we order the tyres for our car?"))[0]).toBe(
    "Order new tyres for the car",
  );
  expect(await tasksFor("Где купить корм кошке?")).toEqual([
    "Купить корм для кошек",
  ]);
  const { passages } = await search("Who will replace our boiler?");
  expect(passages[0]).toMatchObject({
    type: "entry",
    title: "Tobias Fenwick (Landlord)",
  });
  const saved = async (query: string) =>
    (await search(query)).saved.map(({ title }) => title);
  expect(await saved("Which green sofa did we take?")).toEqual(["Chat one"]);
  expect(await saved("Какие обои мы выбрали для спальни?")).toEqual([
    "Chat two",
  ]);
});

it("shows a paragraph that has the word, not a part of another one", async () => {
  const { passages } = await search("eat cheese");
  expect(passages[0].title).toBe("Is Cheese Safe for Cats?");
  expect(passages.map(({ passage }) => passage).join()).not.toMatch(/weather/);
});

it("puts a stale page with the answer above fresh ones with a part of it", async () => {
  const stale = (staleFlaggedAt: string | null) =>
    database.db
      .update(s.doc)
      .set({ staleFlaggedAt })
      .where(eq(s.doc.slug, "cheese-cats"));
  await stale("2026-10-01T08:00:00Z");
  expect((await pagesFor("Can my cats eat cheese?"))[0]).toBe("cheese-cats");
  await stale(null);
});

it("finds a saved chat by null and by a part of a name or an address", async () => {
  const texts = [
    "The logs name docker-compose.yml and kiln_shelf.ts. NULL again.",
    "Отчёт лежит в папке глазурь-печь.xlsx, пишите на mail@glazeshop.example. Там null.",
    "Siehe https://github.com/potter/ofen-regler/issues, der Wert war null.",
  ];
  await database.db.insert(s.source).values(
    texts.map((text, index) => ({
      kind: "transcript" as const,
      title: `Names ${index}`,
      text,
      status: "ready" as const,
      occurredAt: `2026-08-0${index + 1}T08:00:00Z`,
      createdBy: ada.id,
      meta: { origin: "fast-save" },
    })),
  );
  for (const [query, index] of [
    ["docker compose logs", 0],
    ["compose", 0],
    ["docker-compose.yml", 0],
    ["kiln_shelf.ts", 0],
    ["shelf null", 0],
    ["печи глазури", 1],
    ["glazeshop mail", 1],
    ["mail@glazeshop.example", 1],
    ["null отчет", 1],
    ["github potter", 2],
    ["Regler null Wert", 2],
  ] as const) {
    const { saved, passages } = await search(query);
    const title = `Names ${index}`;
    expect([query, ...saved.map((one) => one.title)]).toEqual([query, title]);
    expect(passages.map((one) => one.title)).toContain(title);
  }
  expect((await search("null")).saved).toHaveLength(3);
});

/** For each text a page, a fact of another page, a task and a saved chat that say it. */
async function storeWords(prefix: string, texts: string[]) {
  for (const [index, text] of texts.entries()) {
    const slug = `${prefix}-${index}`;
    const page = { createdBy: ada.id, updatedBy: ada.id };
    const [, holder] = await database.db
      .insert(s.doc)
      .values([
        { ...page, slug, title: `${prefix} page ${index}`, bodyMd: text },
        { ...page, slug: `${slug}-fact`, title: `${prefix} fact ${index}` },
      ])
      .returning();
    await database.db.insert(s.docEntry).values({
      docId: holder.id,
      at: "2026-09-01T08:00:00Z",
      text,
      source: "Kitchen table",
      actorId: ada.id,
    });
    await callOp(ctx(), "task.create", { title: slug, body: text });
    await database.db.insert(s.source).values({
      kind: "transcript",
      title: slug,
      text,
      status: "ready",
      occurredAt: "2026-09-01T08:00:00Z",
      createdBy: ada.id,
      meta: { origin: "fast-save" },
    });
  }
}
/** Which of those a query finds in each of the lists. */
async function wordsFound(prefix: string, query: string) {
  const { docs, tasks, saved } = await search(query);
  const only = (names: string[]) =>
    names.filter((name) => name.startsWith(`${prefix}-`)).sort();
  return {
    pages: only(docs.map(({ slug }) => slug)),
    tasks: only(tasks.map(({ title }) => title)),
    saved: only(saved.map(({ title }) => title)),
  };
}
const everywhere = (name: string) => ({
  pages: [name, `${name}-fact`],
  tasks: [name],
  saved: [name],
});

it("finds words with raised, lowered and fraction digits", async () => {
  await storeWords("digits", [
    "The H₂O tank is behind the shed.",
    "The outer wall loses 0.3 W/m²K in winter.",
    "Take the 2½zoll pipe, not the thin one.",
    "A CO₂ sensor hangs in the hall.",
    "The attic has 25m² under the roof.",
    "Old notes¹ about the chimneys² sweep.",
    "Written plainly: H2SO4 and 30m2.",
  ]);
  for (const [query, index] of [
    ["H₂O", 0],
    ["H2O", 0],
    ["h2o tank", 0],
    ["W/m²K", 1],
    ["W/m2K wall", 1],
    ["m²K", 1],
    ["2½zoll", 2],
    ["2½zoll pipe", 2],
    ["CO₂", 3],
    ["co2 sensor", 3],
    ["25m²", 4],
    ["25m2", 4],
    ["25m", 4],
    ["chimney", 5],
    ["H₂SO₄", 6],
    ["30m²", 6],
    ['"H₂O tank"', 0],
    ['"H2O tank"', 0],
    ['"CO₂ sensor"', 3],
  ] as const)
    expect([query, await wordsFound("digits", query)]).toEqual([
      query,
      everywhere(`digits-${index}`),
    ]);
  // The paragraph and the text under a page show where it is.
  const { docs, passages } = await search("H2O");
  expect(docs[0].snippet).toContain("H₂O");
  expect(passages[0].passage).toContain("H₂O");
  // A fraction alone is no word, and does not stand in the way of the others.
  expect(await wordsFound("digits", "½ sensor")).toEqual(
    everywhere("digits-3"),
  );
  expect((await search("½")).passages).toEqual([]);
});

it("counts small words of German where the query is not German", async () => {
  await storeWords("small", [
    "She wore a red hat to the market.",
    "The red lamp is broken.",
    "These hinges are die cast.",
    "The cast on the arm comes off in May.",
    "The hat bin stands under the coats.",
    "The compost bin is full.",
    "A man cave with a dartboard.",
    "The cave near the beach is closed.",
    "The code has an MIT license.",
    "The fishing license runs out in June.",
    "The art print hangs in the hall.",
    "Купили шапку Red Hat на рынке.",
  ]);
  const first = async (query: string) =>
    (await pagesFor(query))
      .find((slug) => slug.startsWith("small-"))
      ?.replace("-fact", "");
  for (const [query, index] of [
    ["die cast", 2],
    ["hat bin", 4],
    ["man cave", 6],
    ["MIT license", 8],
    ["art print", 10],
    ["шапка red hat", 11],
  ] as const) {
    expect([query, await first(query)]).toEqual([query, `small-${index}`]);
    const { saved } = await search(query);
    expect([query, saved[0]?.title]).toEqual([query, `small-${index}`]);
  }
  expect((await wordsFound("small", "red hat")).saved).toEqual([
    "small-0",
    "small-11",
  ]);
  expect(["small-0", "small-11"]).toContain(await first("red hat"));
  // In quotes it is said exactly, in every list.
  expect(await wordsFound("small", '"red hat"')).toMatchObject({
    pages: ["small-0", "small-0-fact", "small-11", "small-11-fact"],
    tasks: ["small-0", "small-11"],
  });
  expect((await wordsFound("small", '"red lamp is"')).tasks).toEqual([
    "small-1",
  ]);
  expect((await wordsFound("small", '"lamp red"')).tasks).toEqual([]);
  // Alone each is looked for, whatever language it is small in.
  for (const [query, index] of [
    ["hat", 0],
    ["bin", 5],
    ["man", 6],
    ["art", 10],
    ["die", 2],
  ] as const)
    expect((await wordsFound("small", query)).saved).toContain(
      `small-${index}`,
    );
});

it("finds a command with its flag and a number below zero", async () => {
  await storeWords("minus", [
    "Never run rm -rf on the archive.",
    "docker compose up -d starts it again.",
    "The first time: git push -u origin main.",
    "Update everything with sudo pacman -Syu.",
    "find . -name notes lists them.",
    "Unpack it with tar -xzf file.tgz.",
    "ss -tlnp says who listens.",
    "psql -c runs one statement.",
    "The freezer holds -18 degrees.",
    "In january -7 was the lowest.",
  ]);
  for (const [index, query] of [
    "rm -rf",
    "docker compose up -d",
    "git push -u origin main",
    "pacman -Syu",
    "find . -name",
    "tar -xzf",
    "ss -tlnp",
    "psql -c",
    "freezer -18",
    "january -7",
  ].entries())
    expect([query, await wordsFound("minus", query)]).toEqual([
      query,
      everywhere(`minus-${index}`),
    ]);
});

it("does not let the private meetings of others change a result", async () => {
  const { db } = database;
  const [pia, dot, bob] = await db
    .insert(s.actor)
    .values([
      { kind: "human", name: "Pia", handle: "pia" },
      { kind: "agent", name: "Dot", handle: "dot" },
      { kind: "agent", name: "Bob", handle: "bob", ownerId: ada.id },
    ])
    .returning();
  await db
    .update(s.actor)
    .set({ ownerId: pia.id })
    .where(eq(s.actor.id, dot.id));
  const chat = (title: string, text: string, day: number) => ({
    kind: "transcript" as const,
    title,
    text,
    status: "ready" as const,
    occurredAt: `2026-08-0${day}T08:00:00Z`,
    createdBy: ada.id,
    meta: { origin: "fast-save" },
  });
  const note = (title: string, body: string, day: number) => ({
    at: `2026-07-0${day}T08:00:00Z`,
    kind: "note" as const,
    title,
    body,
    actorId: ada.id,
  });
  await db
    .insert(s.source)
    .values([
      chat("Open lemur chat", "The lemur sat there.", 1),
      chat("Open gnu chat", "A gnu came by.", 2),
    ]);
  await db
    .insert(s.timelineEntry)
    .values([
      note("Lemur note", "The lemur was fed.", 1),
      note("Gnu note", "The gnu was fed.", 2),
    ]);
  const seen = async (actor: Actor) => {
    const { saved, passages } = await callOp({ ...ctx(), actor }, "search", {
      query: "lemur gnu",
    });
    return {
      saved: saved.map(({ title }) => title),
      passages: passages.map(({ title }) => title),
    };
  };
  const others = [pia, { ...dot, ownerId: pia.id }];
  const before = {
    saved: [],
    passages: ["Gnu note", "Lemur note", "Open gnu chat", "Open lemur chat"],
  };
  for (const actor of others) expect(await seen(actor)).toEqual(before);

  const sources = await db
    .insert(s.source)
    .values(
      Array.from({ length: 8 }, (_, n) =>
        chat(`Private ${n}`, "A gnu behind closed doors.", 3),
      ),
    )
    .returning();
  const meetings = sources.map(({ id, title }) => ({
    provider: "upload" as const,
    externalId: title,
    title,
    startedAt: "2026-08-03T08:00:00Z",
    ownerId: ada.id,
    sourceId: id,
  }));
  await db.insert(s.meeting).values(meetings);
  for (const actor of others) expect(await seen(actor)).toEqual(before);
  for (const actor of [ada, bob])
    expect((await seen(actor)).passages.join()).toContain("Private");

  // The same for timeline entries that point at such a meeting.
  await db.delete(s.source).where(eq(s.source.title, "Open lemur chat"));
  await db.delete(s.source).where(eq(s.source.title, "Open gnu chat"));
  const notes = { saved: [], passages: ["Gnu note", "Lemur note"] };
  for (const actor of others) expect(await seen(actor)).toEqual(notes);
  await db.insert(s.timelineEntry).values(
    sources.map(({ id }, n) => ({
      ...note(`Private note ${n}`, "The gnu again.", 3),
      sourceId: id,
    })),
  );
  for (const actor of others) expect(await seen(actor)).toEqual(notes);
  for (const actor of [ada, bob]) {
    const { passages } = await callOp({ ...ctx(), actor }, "search", {
      query: "gnu again",
    });
    expect(passages[0].title).toMatch(/^Private note/);
  }

  // Once shared they are everybody's.
  await db.update(s.meeting).set({ sharedAt: "2026-08-04T08:00:00Z" });
  for (const actor of others)
    expect((await seen(actor)).passages.join()).toContain("Private");
});

it("finds small words when there are no others", async () => {
  await storeWords("only", [
    "The Who is on in May, the tickets are in the drawer.",
    "To be or not to be, she said on the stairs.",
    "The baker is not in.",
  ]);
  for (const [query, index] of [
    ["the who", 0],
    ["who is who", 0],
    ["to be or not to be", 1],
  ] as const) {
    expect([query, await wordsFound("only", query)]).toEqual([
      query,
      everywhere(`only-${index}`),
    ]);
    const { passages } = await search(query);
    expect(passages[0].title).toMatch(/^only/);
  }
  // A small word as a part of a name: "or" in "Dr Sorrel".
  expect(await pagesFor("or")).toContain("dr-sorrel");
});

it("takes words joined by a sign as words of their own", async () => {
  await storeWords("joined", [
    "The mail goes out on Tuesdays.",
    "The boiler hums at 1.4 bar.",
  ]);
  for (const [query, index] of [
    ["e-mail tuesdays", 0],
    ["boiler/hums", 1],
    ["boiler/bar", 1],
  ] as const)
    expect([query, await wordsFound("joined", query)]).toEqual([
      query,
      everywhere(`joined-${index}`),
    ]);
  // One in the title, the other in the text.
  await database.db.insert(s.source).values({
    kind: "transcript",
    title: "joined-valve",
    text: "It leaks since Monday.",
    status: "ready",
    occurredAt: "2026-09-01T08:00:00Z",
    createdBy: ada.id,
    meta: { origin: "fast-save" },
  });
  expect((await search("valve/monday")).saved[0]?.title).toBe("joined-valve");
  // The form in which a result names its page.
  const { passages } = await search("wiki:boiler");
  expect(passages.map(({ ref }) => ref)).toContain("wiki:boiler");
});
