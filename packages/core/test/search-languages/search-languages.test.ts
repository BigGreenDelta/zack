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

it("ignores small words, unless one stands alone or in quotes", async () => {
  expect((await search("Wann ist das")).passages).toEqual([]);
  expect((await search("what is it for")).passages).toEqual([]);
  expect((await search("что это у нас")).passages).toEqual([]);
  expect(await pagesFor('"by the side door"')).toEqual(["nightpaw"]);
  // "once" is small in English, but alone it is looked for.
  expect(await pagesFor("once")).toContain("dr-sorrel");
});

it("counts the title and the summary for more than the text", async () => {
  // "landlord" stands four times in the rules and once in this title.
  expect((await pagesFor("landlord"))[0]).toBe("tobias-fenwick");
  expect((await pagesFor("boiler"))[0]).toBe("boiler");
});

it("keeps phrases, exclusions, beginnings and addresses as they were", async () => {
  expect(await pagesFor('"emergency vet"')).toEqual(["nightpaw"]);
  expect(await pagesFor('"vet emergency"')).toEqual([]);
  // A phrase in a fact of the page counts.
  expect(await pagesFor('"replace the boiler"')).toEqual(["tobias-fenwick"]);
  expect(await pagesFor("vet")).toContain("dr-sorrel");
  const others = await pagesFor("cats -cheese");
  expect(others).toContain("cat-food");
  expect(others).not.toContain("cheese-cats");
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
