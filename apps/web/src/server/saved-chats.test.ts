import { type Actor, callOp, resumeSources, schema as s } from "@zack/core";
import { eq, sql } from "drizzle-orm";
import { beforeEach, expect, it } from "vitest";
import { chore } from "../../../../packages/core/src/db/schema-ours";
import {
  createTestDb,
  hideProjects,
} from "../../../../packages/core/src/db/testing";

let database: Awaited<ReturnType<typeof createTestDb>>;
let ada: Actor, pia: Actor, bob: Actor;
const origin = "https://zack.example.test";
const ctx = (actor: Actor) => ({
  db: database.db,
  actor,
  via: actor.kind === "human" ? ("ui" as const) : ("cli" as const),
  now: new Date(),
  origin,
});
const save = (title: string, more: Record<string, unknown> = {}) =>
  callOp(ctx(bob), "source.ingest", {
    kind: "transcript",
    title,
    text: `We spoke about ${title} and the celadon recipe.`,
    extract: "agent",
    urgent: false,
    ...more,
  });
const set = (source: string, values: Partial<typeof chore.$inferInsert>) =>
  database.db
    .update(chore)
    .set(values)
    .where(sql`${chore.subject}->>'source' = ${source}`);
const listed = async (actor: Actor, more = {}) =>
  (await callOp(ctx(actor), "source.list", { saved: true, ...more })).map(
    ({ title, saved }) => [title, saved?.state],
  );

beforeEach(async () => {
  database = await createTestDb();
  [ada, pia] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Ada", handle: "ada" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  [bob] = await database.db
    .insert(s.actor)
    .values([{ kind: "agent", ownerId: ada.id, name: "Bob", handle: "bob" }])
    .returning();
  await callOp(ctx(ada), "doc.create", { slug: "kiln", title: "Kiln" });
});

it("lists stored chats as they are: waiting first, urgent on top, sorted last", async () => {
  const old = await save("Old");
  const done = await save("Done");
  const broken = await save("Broken");
  await save("New");
  await save("Hurry", { urgent: true, meta: { note: "before Friday" } });
  await callOp(ctx(bob), "source.ingest", {
    kind: "transcript",
    title: "Not a saved chat",
    text: "Filed by its agent.",
    extract: "agent",
  });
  await set(old.id, { state: "leased" });
  await set(done.id, { state: "done", finishedAt: new Date().toISOString() });
  await set(broken.id, { state: "failed" });
  const all = [
    ["Hurry", "waiting"],
    ["Old", "sorting"],
    ["New", "waiting"],
    ["Broken", "failed"],
    ["Done", "sorted"],
  ];
  expect(await listed(ada)).toEqual(all);
  expect(await listed(ada, { offset: 3, limit: 1 })).toEqual([all[3]]);
  const [first] = await callOp(ctx(ada), "source.list", { saved: true });
  expect(first.saved).toMatchObject({ urgent: true, note: "before Friday" });
});

it("also lists a chat from before its chore, and one filed without one", async () => {
  const meta = { origin: "fast-save", urgent: true };
  const { id } = await save("Earlier", { urgent: undefined, meta });
  expect(await listed(ada)).toEqual([["Earlier", "waiting"]]);
  await resumeSources({ db: database.db });
  expect(await listed(ada)).toEqual([["Earlier", "waiting"]]);
  await database.db.delete(chore);
  await database.db.update(s.source).set({ meta }).where(eq(s.source.id, id));
  expect(await listed(ada)).toEqual([["Earlier", "sorted"]]);
});

it("answers with the lasting address and names the pages it went into", async () => {
  const saved = await save("Glazes");
  expect(saved.url).toBe(`${origin}/wiki/saved/${saved.id}`);
  await callOp(ctx(bob), "doc.remember", {
    doc: "kiln",
    text: "The celadon recipe works.",
    source: `source:${saved.id}`,
  });
  const got = await callOp(ctx(ada), "source.get", { id: saved.id });
  expect(got).toMatchObject({
    url: saved.url,
    saved: { state: "waiting", urgent: false },
    pages: [{ slug: "kiln", title: "Kiln", draft: false }],
  });
  await database.db.update(s.doc).set({ draft: true });
  const { pages } = await callOp(ctx(ada), "source.get", { id: saved.id });
  expect(pages).toEqual([{ slug: "kiln", title: "Kiln", draft: true }]);
});

it("finds saved chats by their words and by id, and only those", async () => {
  const one = await save("Glazes");
  await save("Clay");
  await callOp(ctx(bob), "source.ingest", {
    kind: "transcript",
    title: "Meeting on glazes",
    text: "The celadon recipe again.",
    extract: "agent",
  });
  const find = async (actor: Actor, query: string) =>
    (await callOp(ctx(actor), "search", { query })).saved.map((x) => x.title);
  expect((await find(ada, "celadon recipe")).toSorted()).toEqual([
    "Clay",
    "Glazes",
  ]);
  // Every word has to be said.
  expect(await find(ada, "celadon glazes")).toEqual(["Glazes"]);
  expect(await find(ada, one.id)).toEqual(["Glazes"]);
  expect(await find(ada, `source:${one.id}`)).toEqual(["Glazes"]);
});

it("ranks a page before the chat it was filed from", async () => {
  await save("Notes", { text: "The celadon recipe needs iron." });
  await callOp(ctx(ada), "doc.create", {
    slug: "celadon",
    title: "Celadon",
    bodyMd: "The celadon recipe needs iron oxide.",
  });
  const { passages } = await callOp(ctx(ada), "search", {
    query: "celadon recipe iron",
  });
  expect(passages.map(({ type }) => type)).toEqual(["page", "source"]);
});

it("shows a chat of a closed project to nobody outside it", async () => {
  await callOp(ctx(ada), "project.create", {
    slug: "vault",
    name: "Vault",
    tier: "produkt",
  });
  const { id } = await save("Secret glaze", { project: "vault" });
  await hideProjects(database.db);
  expect(await listed(ada)).toHaveLength(1);
  expect(await listed(pia)).toEqual([]);
  for (const query of ["secret glaze", id])
    expect((await callOp(ctx(pia), "search", { query })).saved).toEqual([]);
  await expect(callOp(ctx(pia), "source.get", { id })).rejects.toMatchObject({
    code: "not_found",
  });
});
