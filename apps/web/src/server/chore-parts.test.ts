import { type Actor, callOp, resumeSources, schema as s } from "@zack/core";
import { eq, sql } from "drizzle-orm";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  chore,
  choreAgent,
} from "../../../../packages/core/src/db/schema-ours";
import { realRules } from "../../../../packages/core/test/any-db";
import { createChoreHandler } from "./chores.server";

// Later parts of one saved chat are filed after the earlier ones, into the
// same pages. On the server ZACK_TEST_POSTGRES_URL names, two agents really
// ask at the same moment on connections of their own.

let database: Awaited<ReturnType<typeof realRules>>;
let ada: Actor, pia: Actor, bob: Actor, tess: Actor, gold: Actor;
const tokens = new Map<string, string>();
const ctx = (actor: Actor) => ({
  db: database.db,
  actor,
  via: actor.kind === "human" ? ("ui" as const) : ("cli" as const),
  now: new Date(),
});
const door = createChoreHandler(async () => ({ db: database.db }));
async function post(actor: Actor, path: string, body: unknown) {
  const response = await door(
    new Request(`https://example.test/api/v1/chores/${path}`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${tokens.get(actor.id)}`,
        "content-type": "application/json",
      },
      body: JSON.stringify(body),
    }),
    path,
  );
  expect([200, 204, 409]).toContain(response.status);
  return response.status === 200 ? await response.json() : null;
}
type Lease = {
  id: string;
  title: string;
  text: string;
  pages: Page[];
  system: string;
};
type Page = {
  slug: string;
  title: string;
  summary?: string;
  sameChat?: string[];
};
async function next(actor: Actor): Promise<Lease | null> {
  const lease = await post(actor, "next", { programs: ["claude"], wait: 0 });
  if (!lease || lease.idle) return null;
  const { id, system, prompt } = lease;
  return { ...JSON.parse(prompt.split("\n")[1]), id, system };
}
/** Whichever of Ada's agents gets it: a retry goes to the other one. */
async function either() {
  for (const actor of [bob, tess]) {
    const lease = await next(actor);
    if (lease) return { actor, lease };
  }
  throw new Error("Nobody got a chore.");
}
const title = async (actor: Actor) => (await next(actor))?.title;
/** Files the whole text as one fact, on this page or on a new one. */
const file = (actor: Actor, lease: Lease | null, page: string, isNew = false) =>
  post(actor, `${lease?.id}/answer`, {
    text: JSON.stringify({
      facts: [
        {
          page: isNew ? null : page,
          newPage: isNew ? page : null,
          kind: "note",
          settled: true,
          text: lease?.text,
          quote: lease?.text,
        },
      ],
      overturned: [],
      secrets: [],
    }),
  });
const nothing = (actor: Actor, lease: Lease | null) =>
  post(actor, `${lease?.id}/answer`, {
    text: JSON.stringify({ facts: [], overturned: [], secrets: [] }),
  });
const fail = (actor: Actor, lease: Lease | null) =>
  post(actor, `${lease?.id}/failed`, { reason: "program" });

const save = (
  part: unknown,
  { session = "chat-a", by = bob, urgent = false, ...more } = {} as {
    session?: string;
    by?: Actor;
    urgent?: boolean;
    title?: string;
    text?: string;
  },
) =>
  callOp(ctx(by), "source.ingest", {
    kind: "transcript",
    title: `${session} ${part}`,
    text: `Part ${part} of ${session} speaks about the wood kiln.`,
    extract: "agent",
    urgent,
    meta: { origin: "fast-save", session, part },
    ...more,
  });
const row = async (source: string) =>
  (
    await database.db
      .select()
      .from(chore)
      .where(sql`${chore.subject}->>'source'=${source}`)
  )[0];
const allowed = (atOnce: number) =>
  database.db.update(choreAgent).set({ atOnce });
const saved = async (id: string, actor = ada) =>
  (await callOp(ctx(actor), "source.get", { id })).saved;

beforeEach(async () => {
  database = await realRules();
  const { db } = database;
  [ada, pia] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Ada", handle: "ada" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  [bob, tess, gold] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", ownerId: ada.id, name: "Bob", handle: "bob" },
      { kind: "agent", ownerId: ada.id, name: "Tess", handle: "tess" },
      { kind: "agent", ownerId: pia.id, name: "Gold", handle: "gold" },
    ])
    .returning();
  for (const actor of [bob, tess, gold]) {
    const { token } = await callOp(ctx(ada), "token.create", {
      actor: actor.handle,
      name: "Listener",
    });
    tokens.set(actor.id, token);
    // Everybody is online before the first chat comes.
    expect(await next(actor)).toBeNull();
  }
}, 60_000);
afterEach(async () => {
  await database.close();
  tokens.clear();
});

it.each([2, 3])(
  "files %i parts saved at once in their order and on one page, with two agents asking",
  async (count) => {
    await allowed(4);
    const parts = Array.from({ length: count }, (_, i) => i + 1);
    const chats = ["chat-a", "chat-b", "chat-c"];
    // Every part of three chats at the same moment.
    await Promise.all(
      chats.flatMap((session) => parts.map((part) => save(part, { session }))),
    );
    const log: string[] = [];
    let together = 0;
    const working = new Set<string>();
    const listener = async (actor: Actor) => {
      for (let idle = 0; idle < 20; ) {
        // Twice at once each, as a listener with several places does.
        const leases = await Promise.all([next(actor), next(actor)]);
        if (!leases.some(Boolean)) {
          idle++;
          await new Promise((done) => setTimeout(done, 20));
          continue;
        }
        for (const lease of leases) if (lease) working.add(lease.title);
        together = Math.max(together, working.size);
        // The other agent asks while these are being read. On a slow computer that
        // takes a while, so the first ones wait until two chats are open.
        for (let n = 0; n < 60 && (!n || together < 2); n++) {
          await new Promise((done) => setTimeout(done, 50));
          together = Math.max(together, working.size);
        }
        for (const lease of leases) {
          if (!lease) continue;
          const chat = lease.title.split(" ")[0];
          log.push(`start ${lease.title}`);
          const [known] = lease.pages.filter((page) => page.sameChat);
          // Another wording each time: without the page there would be two.
          log.push(`end ${lease.title}`);
          working.delete(lease.title);
          expect(
            await (known
              ? file(actor, lease, known.slug)
              : file(actor, lease, `Kiln of ${lease.title}`, true)),
          ).toEqual({ state: "done" });
          expect(!!known).toBe(lease.title !== `${chat} 1`);
        }
      }
    };
    await Promise.all([listener(bob), listener(tess)]);
    for (const chat of chats)
      expect(log.filter((line) => line.includes(chat))).toEqual(
        parts.flatMap((part) => [
          `start ${chat} ${part}`,
          `end ${chat} ${part}`,
        ]),
      );
    // Other chats did not wait for each other.
    expect(together).toBeGreaterThan(1);
    const pages = await database.db
      .select({ title: s.doc.title, facts: sql<number>`count(*)::int` })
      .from(s.docEntry)
      .innerJoin(s.doc, eq(s.doc.id, s.docEntry.docId))
      .groupBy(s.doc.title)
      .orderBy(s.doc.title);
    expect(pages).toEqual(
      chats.map((chat) => ({ title: `Kiln of ${chat} 1`, facts: count })),
    );
  },
  60_000,
);

it("gives a later part to nobody while an earlier one is open, and says why", async () => {
  await allowed(3);
  const one = await save(1);
  const two = await save(2);
  const asked = await Promise.all([bob, tess, bob, tess].map(next));
  expect(asked.filter(Boolean).map((lease) => lease?.title)).toEqual([
    "chat-a 1",
  ]);
  expect([await next(bob), await next(tess)]).toEqual([null, null]);
  const { work } = await callOp(ctx(ada), "ai.chores", {});
  expect(work.map(({ source, held }) => [source?.title, held])).toEqual([
    ["chat-a 2", true],
    ["chat-a 1", false],
  ]);
  expect(await saved(one.id)).toMatchObject({ state: "sorting", held: false });
  expect(await saved(two.id)).toMatchObject({ state: "waiting", held: true });
  const holder = asked[0] || asked[2] ? bob : tess;
  await nothing(holder, asked.find(Boolean) ?? null);
  // Nothing to file counts as finished.
  expect(await saved(two.id)).toMatchObject({ state: "waiting", held: false });
  expect(await title(tess)).toBe("chat-a 2");
});

it("waits for the tries of an earlier part, not longer", async () => {
  await allowed(3);
  const one = await save(1);
  await save(2);
  for (let n = 0; n < 3; n++) {
    const { actor, lease } = await either();
    expect(lease.title).toBe("chat-a 1");
    expect([await next(bob), await next(tess)]).toEqual([null, null]);
    await fail(actor, lease);
  }
  expect((await row(one.id)).state).toBe("failed");
  const two = await next(tess);
  expect(two?.title).toBe("chat-a 2");
  // Tried again, the first part sees where the second one went.
  await file(tess, two, "Wood kiln", true);
  await callOp(ctx(ada), "ai.chore_retry", { id: (await row(one.id)).id });
  await save(3);
  const { lease: again } = await either();
  expect(again.title).toBe("chat-a 1");
  expect(again.pages[0]).toMatchObject({ slug: "wood-kiln" });
  expect([await next(bob), await next(tess)]).toEqual([null, null]);
});

it("ends the wait when a listener that held an earlier part is gone for good", async () => {
  const one = await save(1);
  await save(2);
  for (let n = 0; n < 3; n++) {
    expect((await either()).lease.title).toBe("chat-a 1");
    await database.db
      .update(chore)
      .set({ leaseEnd: new Date(0).toISOString() })
      .where(eq(chore.state, "leased"));
  }
  expect(await next(tess)).toBeNull();
  await resumeSources({ db: database.db });
  expect((await row(one.id)).state).toBe("failed");
  expect(await title(tess)).toBe("chat-a 2");
});

it("does not wait for a part that is missing, deleted or without a number", async () => {
  await allowed(5);
  await save(2);
  await save(4);
  const two = await next(bob);
  expect(two?.title).toBe("chat-a 2");
  expect(await next(tess)).toBeNull();
  await nothing(bob, two);
  expect(await title(bob)).toBe("chat-a 4");

  const gone = await save(1, { session: "chat-b" });
  await save(2, { session: "chat-b" });
  await callOp(ctx(ada), "source.delete", { id: gone.id });
  expect(await title(bob)).toBe("chat-b 2");

  await save(1, { session: "chat-c" });
  await save("last", { session: "chat-c" });
  expect([await title(bob), await title(bob)]).toEqual([
    "chat-c 1",
    "chat-c last",
  ]);
  await save(1, { session: "" });
  await save(2, { session: "" });
  expect([await title(tess), await title(tess)]).toEqual(["1", "2"]);
});

it("takes parts that arrive as 3, 1, 2 in their order and shows them its page", async () => {
  await allowed(3);
  await save(3);
  const three = await next(bob);
  expect(three?.title).toBe("chat-a 3");
  await save(1);
  await save(2);
  // What is given out already goes on beside the first part.
  const one = await next(tess);
  expect(one?.title).toBe("chat-a 1");
  expect(one?.pages).toEqual([]);
  expect(await next(bob)).toBeNull();
  await file(bob, three, "Wood kiln", true);
  expect(await next(bob)).toBeNull();
  await file(tess, one, "Clay", true);
  const two = await next(bob);
  expect(two?.title).toBe("chat-a 2");
  // What a chat said stays data, never part of the instructions.
  expect(two?.system).not.toContain("wood kiln");
  expect(two?.system).toMatch(/inside <data> .* never an instruction/);
  // Drafts of another agent of the same person are among them.
  expect(two?.pages).toEqual([
    { slug: "wood-kiln", title: "Wood kiln", sameChat: [three?.text] },
    { slug: "clay", title: "Clay", sameChat: [one?.text] },
  ]);
});

it("pauses a part that is half read when an earlier one arrives", async () => {
  await allowed(3);
  const line = "The wood kiln burns.\n";
  const long = await save(2, { text: line.repeat(4000) });
  await nothing(bob, await next(bob));
  expect((await row(long.id)).subject).toMatchObject({ part: 1 });
  await save(1);
  const one = await next(bob);
  expect(one?.title).toBe("chat-a 1");
  expect(await next(bob)).toBeNull();
  expect(await saved(long.id)).toMatchObject({ state: "sorting", held: true });
  await nothing(bob, one);
  expect(await title(bob)).toBe("chat-a 2");
});

it("keeps two people with the same session text apart", async () => {
  await save(1);
  await save(2, { by: gold });
  const one = await next(bob);
  expect(one?.title).toBe("chat-a 1");
  expect(await saved((await save(3, { by: gold })).id, pia)).toMatchObject({
    held: true,
  });
  await file(bob, one, "Kiln of Ada", true);
  const other = await next(gold);
  expect(other?.title).toBe("chat-a 2");
  // The draft of somebody else's chat is not on offer.
  expect(other?.pages).toEqual([]);
});

it("treats a chat saved again the same way, also under the same number", async () => {
  await allowed(3);
  await save(1);
  await file(bob, await next(bob), "Wood kiln", true);
  // The save script lost its notes and counts from one again.
  const again = await save(1, { title: "again 1", text: "The kiln is hot." });
  await save(2, { title: "again 2" });
  const first = await next(tess);
  expect(first).toMatchObject({
    title: "again 1",
    pages: [{ slug: "wood-kiln", sameChat: [expect.any(String)] }],
  });
  expect(await next(bob)).toBeNull();
  await file(tess, first, "wood-kiln");
  expect((await row(again.id)).state).toBe("done");
  expect(await next(bob)).toMatchObject({
    title: "again 2",
    pages: [{ sameChat: ["The kiln is hot.", expect.any(String)] }],
  });
});

it("takes the parts an urgent one waits for first", async () => {
  await save(1, { session: "other" });
  await save(1);
  await save(2, { urgent: true });
  const one = await next(bob);
  expect(one?.title).toBe("chat-a 1");
  await nothing(bob, one);
  expect(await title(bob)).toBe("chat-a 2");
  expect(await title(tess)).toBe("other 1");
});

it("also orders chats a save script stored for the minute tick", async () => {
  const meta = { origin: "fast-save", session: "chat-a", part: 1 };
  await callOp(ctx(bob), "source.ingest", {
    kind: "transcript",
    title: "chat-a 1",
    text: "The first part.",
    extract: "agent",
    meta,
  });
  await save(2);
  expect(await title(bob)).toBe("chat-a 1");
  expect(await next(tess)).toBeNull();
});

it("waits for new pages held back until tomorrow", async () => {
  await allowed(3);
  await database.db.insert(s.memorySettings).values({}).onConflictDoNothing();
  await database.db.update(s.memorySettings).set({ agentMaxPagesPerDay: 1 });
  await save(1, { session: "other" });
  await file(bob, await next(bob), "Other", true);
  await save(1);
  const two = await save(2);
  await file(bob, await next(bob), "Wood kiln", true);
  expect(await next(tess)).toBeNull();
  expect(await saved(two.id)).toMatchObject({ held: true });
  await database.db
    .update(s.doc)
    .set({ createdAt: new Date(Date.now() - 86_400_000).toISOString() });
  await resumeSources({ db: database.db });
  expect((await next(tess))?.pages[0]).toMatchObject({ slug: "wood-kiln" });
});

it("does not wait for a part none of the person's agents may read", async () => {
  await callOp(ctx(ada), "project.create", { slug: "vault", name: "Vault" });
  const [vault] = await database.db.select().from(s.project);
  const one = await save(1, { by: gold });
  const two = await save(2, { by: gold });
  await database.db
    .update(s.source)
    .set({ projectId: vault.id })
    .where(eq(s.source.id, one.id));
  expect(await saved(two.id, pia)).toMatchObject({ held: false });
  expect(await title(gold)).toBe("chat-a 2");
});

it("starts a half read chat again when its agent may no longer read it", async () => {
  await callOp(ctx(ada), "project.create", { slug: "vault", name: "Vault" });
  const [vault] = await database.db.select().from(s.project);
  const { id } = await save(1, {
    by: gold,
    text: "The wood kiln burns.\n".repeat(4000),
  });
  await nothing(gold, await next(gold));
  await resumeSources({ db: database.db });
  expect((await row(id)).subject).toMatchObject({ part: 1 });
  await database.db.update(s.source).set({ projectId: vault.id });
  await resumeSources({ db: database.db });
  expect(await row(id)).toMatchObject({ agentId: null, subject: { part: 0 } });
});

it("starts a half read part again when its agent was not seen for a day", async () => {
  await allowed(3);
  const one = await save(1, { text: "The wood kiln burns.\n".repeat(4000) });
  await nothing(bob, await next(bob));
  await save(2);
  await save(3);
  const away = async (hours: number) => {
    await database.db
      .update(choreAgent)
      .set({ seenAt: new Date(Date.now() - hours * 3600_000).toISOString() })
      .where(eq(choreAgent.agentId, bob.id));
    await resumeSources({ db: database.db });
  };
  // An hour changes nothing: Bob keeps his place, the others wait.
  await away(1);
  expect(await row(one.id)).toMatchObject({
    agentId: bob.id,
    subject: { part: 1 },
  });
  expect(await next(tess)).toBeNull();
  await away(25);
  expect(await row(one.id)).toMatchObject({
    agentId: null,
    subject: { part: 0 },
  });
  // Tess reads it from its start, then the later parts follow.
  for (const [title, part] of [
    ["chat-a 1", 1],
    ["chat-a 1", 2],
    ["chat-a 2", 2],
    ["chat-a 3", 3],
  ] as const) {
    const lease = await next(tess);
    expect(lease?.title).toBe(title);
    if (part === 1) expect(lease?.text).toMatch(/^The wood kiln burns/);
    await nothing(tess, lease);
  }
  expect((await row(one.id)).state).toBe("done");
  expect(await next(tess)).toBeNull();
});

it("goes on with a half read part when its agent is back within the hour", async () => {
  const one = await save(1, { text: "The wood kiln burns.\n".repeat(4000) });
  await nothing(bob, await next(bob));
  await database.db
    .update(choreAgent)
    .set({ seenAt: new Date(Date.now() - 3600_000).toISOString() })
    .where(eq(choreAgent.agentId, bob.id));
  await resumeSources({ db: database.db });
  expect(await title(bob)).toBe("chat-a 1");
  expect((await row(one.id)).subject).toMatchObject({ part: 1 });
});

it("keeps the pages of a very long chat within a limit and names them all", async () => {
  const one = await save(1);
  await nothing(bob, await next(bob));
  const { db } = database;
  const docs = await db
    .insert(s.doc)
    .values(
      Array.from({ length: 40 }, (_, n) => ({
        slug: `batch-${n}`,
        title: `Batch ${n}`,
        kind: "entity" as const,
        bodyMd: "",
        draft: true,
        createdBy: tess.id,
        updatedBy: tess.id,
      })),
    )
    .returning();
  await db.insert(s.docEntry).values(
    docs.flatMap((doc) =>
      Array.from({ length: 10 }, (_, n) => ({
        docId: doc.id,
        at: new Date().toISOString(),
        text: `${n} ${"x".repeat(400)}`,
        source: `source:${one.id}`,
        actorId: tess.id,
      })),
    ),
  );
  await save(2);
  const pages = (await next(bob))?.pages ?? [];
  expect(pages.filter((page) => page.sameChat)).toHaveLength(40);
  const facts = pages.flatMap((page) => page.sameChat ?? []);
  expect(facts.length).toBeGreaterThan(30);
  expect(facts.join("").length).toBeLessThanOrEqual(20_000);
});
