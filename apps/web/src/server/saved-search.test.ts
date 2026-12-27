import { type Actor, callOp, schema as s } from "@zack/core";
import { sql } from "drizzle-orm";
import { beforeEach, expect, it, vi } from "vitest";
import { resultRows } from "../../../../packages/core/src/db/index";
import {
  createTestDb,
  hideProjects,
} from "../../../../packages/core/src/db/testing";

// Search with many long saved chats. All of them are invented.
let database: Awaited<ReturnType<typeof createTestDb>>;
let ada: Actor, pia: Actor, bob: Actor;
const ctx = (actor: Actor) => ({
  db: database.db,
  actor,
  via: actor.kind === "human" ? ("ui" as const) : ("cli" as const),
  now: new Date(),
  origin: "https://zack.example.test",
});
const search = (query: string, actor = ada) =>
  callOp(ctx(actor), "search", { query });
const half = (part: "records" | "saved", actor = ada) =>
  callOp(ctx(actor), "palette.search", { query: "kiln", part });
const found = async (query: string) =>
  (await search(query)).saved.map(({ title }) => title);
/** The newest first: chat 0 is from today, chat 1 from yesterday. */
const save = async (texts: string[], title = "Chat", age = 0) =>
  (
    await database.db
      .insert(s.source)
      .values(
        texts.map((text, index) => ({
          kind: "transcript" as const,
          title: `${title} ${index}`,
          text,
          status: "ready" as const,
          occurredAt: new Date(
            Date.now() - (age + index) * 864e5,
          ).toISOString(),
          createdBy: bob.id,
          meta: { origin: "fast-save" },
        })),
      )
      .returning({ id: s.source.id })
  ).map(({ id }) => id);
const often = "The kiln stands beside the shelf. ".repeat(40);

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
  await callOp(ctx(ada), "doc.create", {
    slug: "kiln",
    title: "Kiln",
    standMd: "The kiln runs on Thursdays.",
  });
});

it("finds the one chat with every word among many with some of them", async () => {
  await save(Array.from({ length: 60 }, () => often));
  await save(["We saw a wombat by the kiln shelf."], "Short", 400);
  for (const query of ["wombat", "wombat kiln", "kiln shelf wombat"])
    expect(await found(query)).toEqual(["Short 0"]);
  expect(await found("tenmoku kiln shelf wombat")).toEqual([]);
  // The passages come from it too, not only from the newest chats.
  const { passages } = await search("kiln shelf wombat");
  expect(passages[0]).toMatchObject({ type: "source", title: "Short 0" });
});

it("finds it too where sources that are no chats have every word", async () => {
  await save(["We saw a wombat by the kiln."], "Short", 400);
  await database.db.insert(s.source).values(
    Array.from({ length: 30 }, (_, index) => ({
      kind: "transcript" as const,
      title: `Wombat meeting ${index}`,
      text: "A wombat and a kiln.",
      status: "ready" as const,
      occurredAt: new Date().toISOString(),
      createdBy: bob.id,
    })),
  );
  expect(await found("wombat kiln")).toEqual(["Short 0"]);
});

it("takes every typed word as a word, also null and the signs of a list", async () => {
  await save(["The value was null, so the kiln stopped."], "Null");
  await save([often], "Plain");
  for (const query of [
    "null",
    "NULL",
    "null kiln",
    "{null}",
    '"null"',
    "null,kiln",
    "null\\",
    '{"null","kiln"}',
  ])
    expect([query, await found(query)]).toEqual([query, ["Null 0"]]);
  for (const query of ["kiln, , shelf", 'kiln "" shelf', "{kiln\\,shelf}"])
    expect([query, await found(query)]).toEqual([query, ["Plain 0"]]);
  // Nothing but signs is no search.
  for (const query of ["{}", '""', "\\", ","])
    expect([query, await found(query)]).toEqual([query, []]);
});

it("finds the words inside file names, links and mail addresses", async () => {
  await save(
    [
      `We changed docker-compose.yml, then packages/core/src/ops/search-passages.ts
      and read https://github.com/example/potter/pull/12?tab=glaze for the logs.
      Mail went to invoices@glazeshop.example.test. The setting is ZACK_FILE_ROOT,
      the page has <div class="celadon">, the note is in Заметки/новый-обжиг.txt.`,
    ],
    "Deploy",
  );
  await save(["Wombat."], "notes/slip-casting.md");
  await save([often], "Plain");
  for (const query of [
    "docker compose logs",
    "compose",
    "docker-compose.yml",
    "search passages logs",
    "github potter",
    "https://github.com/example/potter",
    "glaze logs",
    "glazeshop mail",
    "invoices@glazeshop.example.test",
    "file root setting",
    "celadon",
    "обжиг заметки",
  ])
    expect([query, await found(query)]).toEqual([query, ["Deploy 0"]]);
  expect(await found("casting wombat")).toEqual(["notes/slip-casting.md 0"]);
});

it("asks the index which chats match and reads the text of twelve", async () => {
  await save(Array.from({ length: 60 }, () => often));
  await database.db.execute(sql`analyze source`);
  // Every chat has the word: this is where Postgres would leave the index.
  const scans = await database.db.transaction(async (tx) => {
    await tx.execute(sql`select * from ours_source_hits('{kiln,shelf}')`);
    const [row] = resultRows<{ rows: number; index: number }>(
      await tx.execute(
        sql`select seq_scan::int as rows, idx_scan::int as index from pg_stat_xact_user_tables where relname = 'source'`,
      ),
    );
    return row;
  });
  expect(scans.rows).toBe(0);
  expect(scans.index).toBeGreaterThan(0);

  const sent = await database.statements(() => search("kiln shelf"));
  const parsing = sent.filter((query) =>
    /to_tsvector\([^()]*\(?"source"\."(title" \|\||text")/.test(query),
  );
  expect(parsing).toEqual([]);
  const reading = sent.filter((query) => query.includes('"source"."text"'));
  expect(reading).toHaveLength(1);
  expect(reading[0].match(/in \(([^)]*)\)/)?.[1].split(",")).toHaveLength(12);
});

it("finds words anywhere in a long chat, also one with too many words to index", async () => {
  // The words stand where the text is cut into pieces.
  const long = `${"a ".repeat(49_996)}überraschung ${"b ".repeat(60_000)}wombat`;
  // 1.3 MB of codes: more words than one tsvector can hold.
  const codes = Array.from({ length: 80_000 }, (_, i) =>
    (i * 2_654_435_761).toString(36).padStart(14, "x"),
  ).join(" ");
  await save([long], "Long");
  await save([`Platypus ${codes} Quokka`], "Codes");
  await save([often], "Plain");
  expect(await found("überraschung wombat")).toEqual(["Long 0"]);
  expect(await found("quokka platypus")).toEqual(["Codes 0"]);
  expect(await found("kiln")).toEqual(["Plain 0"]);
});

it("answers an id without a word search, and in parts for the search window", async () => {
  const [id] = await save([often]);
  for (const query of [id, `source:${id}`]) {
    const sent = await database.statements(async () => {
      expect((await search(query)).saved.map((x) => x.id)).toEqual([id]);
    });
    expect(sent.filter((text) => /tsquery|ours_hits/.test(text))).toEqual([]);
  }

  const sent = await database.statements(async () => {
    const records = await half("records");
    expect(records.docs.map(({ slug }) => slug)).toEqual(["kiln"]);
    expect([records.saved, records.passages]).toEqual([[], []]);
  });
  expect(
    sent.filter((text) =>
      /from "source"|ours_hits\(\$\d+, .*source/.test(text),
    ),
  ).toEqual([]);
  const chats = await database.statements(async () => {
    const saved = await half("saved");
    expect(saved.saved.map((x) => x.id)).toEqual([id]);
    expect([saved.docs, saved.passages]).toEqual([[], []]);
  });
  expect(chats.filter((text) => text.includes('"source"."text"'))).toEqual([]);
});

/**
 * A limited caller has one connection for the whole search. While one step has
 * the server's rights, any other query on it would see what is hidden. Which
 * query is slow differs from day to day, so each one is the slow one here once.
 */
it("never has the server's rights while another query of the search runs", async () => {
  await callOp(ctx(ada), "project.create", {
    slug: "vault",
    name: "Kiln vault",
    tier: "produkt",
  });
  await save([often, often]);
  await hideProjects(database.db);
  type Query = {
    queryString: string;
    params: unknown[];
    execute(...args: unknown[]): Promise<unknown>;
  };
  const prepared = Object.getPrototypeOf(
    database.db.select().from(s.actor).prepare("one"),
  ) as Query;
  const execute = prepared.execute;
  let running = 0;
  let count = 0;
  let slow = -1;
  let server = false;
  let switches = 0;
  const together: string[] = [];
  const spy = vi.spyOn(prepared, "execute").mockImplementation(async function (
    this: Query,
    ...args
  ) {
    const role = this.queryString === "select set_config('role', $1, true)";
    if (role && this.params[0] === "none") {
      server = true;
      switches++;
    }
    if (server && running) together.push(this.queryString);
    const mine = count++;
    running++;
    try {
      if (mine === slow)
        await new Promise((resolve) => setTimeout(resolve, 30));
      return await execute.apply(this, args);
    } finally {
      running--;
      if (role && this.params[0] !== "none") server = false;
    }
  });
  try {
    for (const run of [() => search("kiln", pia), () => half("saved", pia)]) {
      let total = 1;
      for (slow = -1; slow < total; slow++) {
        count = 0;
        const { projects, saved } = await run();
        expect([projects, saved.length]).toEqual([[], 2]);
        total = count;
      }
      expect(total).toBeGreaterThan(5);
    }
  } finally {
    spy.mockRestore();
  }
  expect(switches).toBeGreaterThan(10);
  expect(together).toEqual([]);
});
