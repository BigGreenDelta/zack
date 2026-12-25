import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { inPerson } from "../src/acl/rights.ts";
import { tokenLimit } from "../src/db/schema-ours.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  authenticateToken,
  authenticateTokenRecord,
  callOp,
  invokeOp,
  type OpContext,
  OpError,
  type OpInput,
  operations,
  provisionActor,
  schema as s,
} from "../src/index.ts";

/** A limited token for a bot: only the inbox of its person, and it ends. */
const now = new Date("2026-12-08T10:00:00Z");
const deadline = "2026-12-08T12:00:00Z";
let database: Awaited<ReturnType<typeof createTestDb>>;
let mara: Actor;
let ben: Actor;
let agent: Actor;
let token: string;
let tokenId: string;

const as = (actor: Actor): OpContext => ({
  db: database.db,
  background: database.background,
  actor,
  via: "api",
  now,
});
/** The call as the web server makes it: signed in with the token. */
async function bot(at = now): Promise<OpContext> {
  const { db } = database;
  const record = await authenticateTokenRecord(db, token, at, true);
  if (!record) throw new Error("The token does not work.");
  return {
    ...as(record.actor),
    now: at,
    tokenLimit: record.tokenLimit,
    revalidateCredential: (tx) => authenticateToken(tx, token, null, true),
  };
}
const refusal = (promise: Promise<unknown>) =>
  promise.then(
    () => undefined,
    (error) => {
      if (error instanceof OpError) return error;
      throw error;
    },
  );
const refused = {
  code: "forbidden",
  message: expect.stringMatching(/^This token only covers the inbox of its /),
};
const question = {
  activity: "Preparing the fair.",
  blocker: "Two stands are free.",
  question: "Which stand do we take?",
  options: ["Corner", "Middle"],
  recommended: "Corner",
  reason: "More people pass there.",
  fallback: "I keep both.",
  deadline,
};

beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  const people = await db
    .insert(s.user)
    .values(
      ["mara", "ben"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  mara = await provisionActor(db, people[0]);
  ben = await provisionActor(db, people[1]);
  await enableTestAreas(db);
  await callOp(as(mara), "agent.create", { handle: "scout" });
  [agent] = await db.select().from(s.actor).where(eq(s.actor.handle, "scout"));
  const made = await callOp(as(mara), "token.create", {
    name: "Phone bot",
    only: "inbox",
  });
  ({ token, id: tokenId } = made);
}, 60_000);
afterAll(() => database.close());

it("ends after 90 days unless the person chooses, a year at most", async () => {
  const [listed] = await callOp(as(mara), "token.list", {});
  expect(listed).toMatchObject({
    name: "Phone bot",
    only: "inbox",
    expiresAt: "2027-03-08T10:00:00.000Z",
  });
  const create = (input: Partial<OpInput<"token.create">>, actor = mara) =>
    callOp(as(actor), "token.create", { name: "Another", ...input });
  expect(await create({ only: "inbox", days: 30 })).toMatchObject({
    expiresAt: "2027-01-07T10:00:00.000Z",
  });
  expect((await refusal(create({ only: "inbox", days: 366 })))?.code).toBe(
    "validation",
  );
  // An end without a limit would look safe and is not.
  expect((await refusal(create({ days: 30 })))?.code).toBe("validation");
  expect(await create({})).not.toHaveProperty("only");
  // Not for an agent, nor for somebody else, not even by the workspace owner.
  for (const actor of [agent.handle, ben.handle])
    expect((await refusal(create({ only: "inbox", actor })))?.code).toBe(
      "forbidden",
    );
});

it("tells the bot who it answers for, the preset and the end, no more", async () => {
  expect(await callOp(await bot(), "me", {})).toEqual({
    id: mara.id,
    handle: mara.handle,
    name: mara.name,
    token: { only: "inbox", expiresAt: "2027-03-08T10:00:00.000Z" },
  });
});

it("refuses every other operation", async () => {
  const ctx = await bot();
  const open: string[] = [];
  for (const { name } of operations) {
    const input = name === "request.list" ? { open: true } : {};
    const error = await refusal(invokeOp(ctx, name, input));
    if (!error?.message.startsWith("This token only covers the inbox"))
      open.push(name);
    else expect(error).toMatchObject(refused);
  }
  expect(open.sort()).toEqual([
    "inbox.clear",
    "inbox.list",
    "me",
    "request.answer",
    "request.list",
    "suggestion.apply",
    "suggestion.dismiss",
  ]);
  expect(inPerson(ctx)).toBe(false);
  expect(inPerson({ ...ctx, tokenLimit: undefined })).toBe(true);
}, 60_000);

it("answers a question, and the history says through which token", async () => {
  const task = await callOp(as(mara), "task.create", {
    title: "Book the stand",
    assignee: agent.handle,
  });
  const other = await callOp(as(mara), "task.create", { title: "Payroll" });
  const asked = await callOp(as(agent), "request.ask", {
    ...question,
    task: task.num,
  });
  const ctx = await bot();
  expect(await callOp(ctx, "inbox.list", {})).toContainEqual(
    expect.objectContaining({ requestId: asked.id }),
  );
  expect(
    (await callOp(ctx, "request.list", { open: true })).requests,
  ).toContainEqual(expect.objectContaining({ id: asked.id, asksYou: true }));
  // The task of the question, by any spelling, and no other one.
  for (const id of [task.num, `Z-${task.num}`, `z-${task.num}`])
    expect(await callOp(ctx, "task.get", { id })).toMatchObject({
      title: "Book the stand",
    });
  for (const id of [other.num, 9999])
    expect(await refusal(callOp(ctx, "task.get", { id }))).toMatchObject(
      refused,
    );
  await callOp(ctx, "request.answer", { id: asked.id, reply: "Corner" });
  const history = await callOp(as(mara), "history.list", {});
  expect(
    history
      .filter(({ through }) => through)
      .map(({ op, actor, through }) => [op, actor, through]),
  ).toEqual([["request.answer", mara.handle, "Phone bot"]]);
  // Answered: the task is no longer the bot's business.
  expect(
    await refusal(callOp(ctx, "task.get", { id: task.num })),
  ).toMatchObject(refused);
});

it("reads only what is open, and sees that a card was answered elsewhere", async () => {
  const task = await callOp(as(mara), "task.create", {
    title: "Print the flyers",
    body: "Ask the old printer first.",
    assignee: agent.handle,
  });
  const { id } = await callOp(as(agent), "request.ask", {
    ...question,
    task: task.num,
  });
  const ctx = await bot();
  const cards = async () =>
    (await callOp(ctx, "inbox.list", {})).filter((c) => c.requestId === id);
  const asked = async () =>
    (await callOp(ctx, "request.list", { id, open: true })).requests;
  expect(await cards()).toHaveLength(1);
  expect(await asked()).toMatchObject([{ id, asksYou: true }]);
  // Mara answers in the browser: the card and the question are gone.
  await callOp(as(mara), "request.answer", { id, reply: "Middle" });
  expect(await cards()).toEqual([]);
  expect(await asked()).toEqual([]);
  expect(
    (await refusal(callOp(ctx, "request.answer", { id, reply: "Corner" })))
      ?.code,
  ).toBe("conflict");
  // What was there before stays closed, however it is asked for.
  for (const input of [
    { cleared: true },
    { cleared: true, limit: 500 },
    { cleared: 1 },
  ])
    expect(
      await refusal(invokeOp(ctx, "inbox.list", input)),
      JSON.stringify(input),
    ).toMatchObject(refused);
  for (const input of [
    {},
    { id },
    { open: false },
    { before: id },
    // Would tell which task numbers exist.
    { open: true, task: task.num },
    { open: true, task: 9999 },
    { open: true, outgoing: true },
    { open: true, available: true },
  ])
    expect(
      await refusal(invokeOp(ctx, "request.list", input)),
      JSON.stringify(input),
    ).toMatchObject(refused);
  expect(
    await callOp(ctx, "inbox.list", { cleared: false, includeSnoozed: true }),
  ).not.toContainEqual(expect.objectContaining({ requestId: id }));
  // An ordinary token of the same person still reads it.
  expect(
    (await callOp(as(mara), "request.list", { id })).requests,
  ).toHaveLength(1);
});

it("refuses an id no record can have before it reaches the database", async () => {
  const ctx = await bot();
  for (const bad of ["a\0b", { toString: 1 }]) {
    for (const [name, input] of [
      ["request.answer", { id: bad, verdict: "yes" }],
      ["task.get", { id: bad }],
      ["doc.get", { slug: bad }],
    ] as const)
      expect(
        await refusal(invokeOp(ctx, name, input)),
        `${name} ${JSON.stringify(bad)}`,
      ).toBeInstanceOf(OpError);
  }
});

it("says in the history that a new token is limited, and until when", async () => {
  const made = (await callOp(as(mara), "history.list", { limit: 200 })).filter(
    ({ op }) => op === "token.create",
  );
  const ends = (id: string) => made.find((e) => e.entityId === id)?.tokenEnds;
  expect(ends(tokenId)).toBe("2027-03-08T10:00:00.000Z");
  const plain = await callOp(as(mara), "token.create", { name: "Script" });
  const [entry] = await callOp(as(mara), "history.list", {
    entityId: plain.id,
  });
  expect(entry.op).toBe("token.create");
  expect(entry).not.toHaveProperty("tokenEnds");
});

it("shows a page only while the inbox is about it", async () => {
  for (const slug of ["opening-hours", "salaries"])
    await callOp(as(mara), "doc.create", { slug, title: slug, bodyMd: "Text" });
  const [digest] = await database.db
    .insert(s.memoryDigest)
    .values({
      actorId: mara.id,
      dayBerlin: "2026-12-08",
      summaryText: "One page may be out of date.",
      lines: [
        {
          id: "1",
          kind: "stale_doc",
          label: "opening-hours",
          ref: "opening-hours",
          actionId: "opening-hours",
        },
      ],
    } as typeof s.memoryDigest.$inferInsert)
    .returning();
  const [item] = await database.db
    .insert(s.inboxItem)
    .values({
      actorId: mara.id,
      kind: "memory_digest",
      memoryDigestId: digest.id,
    } as typeof s.inboxItem.$inferInsert)
    .returning();
  const ctx = await bot();
  expect(await callOp(ctx, "doc.get", { slug: "opening-hours" })).toMatchObject(
    { slug: "opening-hours" },
  );
  for (const slug of ["salaries", "nowhere"])
    expect(await refusal(callOp(ctx, "doc.get", { slug }))).toMatchObject(
      refused,
    );
  await callOp(ctx, "inbox.clear", { id: item.id });
  expect(
    await refusal(callOp(ctx, "doc.get", { slug: "opening-hours" })),
  ).toMatchObject(refused);
});

it("shows and decides a suggestion on a page while its card is open", async () => {
  await callOp(as(mara), "doc.create", {
    slug: "parcels",
    title: "Parcels",
    bodyMd: "One\nTwo",
  });
  const ctx = await bot();
  const reads = [
    () => callOp(ctx, "suggestion.preview", { doc: "parcels" }),
    () => callOp(ctx, "doc.get", { slug: "parcels" }),
  ];
  for (const read of reads)
    expect(await refusal(read())).toMatchObject(refused);
  await callOp(as(agent), "doc.update", {
    slug: "parcels",
    kind: "entity",
    reason: "It is about one thing.",
  });
  expect(await callOp(ctx, "inbox.list", {})).toContainEqual(
    expect.objectContaining({
      meta: expect.objectContaining({ kind: "doc_suggestions" }),
    }),
  );
  await reads[1]();
  // Another open card about the page does not show what waits on it.
  const setKind = (kind: string) =>
    database.db
      .update(s.inboxItem)
      .set({
        meta: sql`${s.inboxItem.meta} || ${JSON.stringify({ kind })}::jsonb`,
      })
      .where(sql`${s.inboxItem.meta}->>'doc' = 'parcels'`);
  await setKind("doc_change");
  await reads[1]();
  expect(await refusal(reads[0]())).toMatchObject(refused);
  await setKind("doc_suggestions");
  const preview = await callOp(ctx, "suggestion.preview", { doc: "parcels" });
  const [{ id, shown }] = preview.suggestions;
  await callOp(ctx, "suggestion.apply", { id, shown });
  // Decided: the card is done, and the page closed to the bot again.
  for (const read of reads)
    expect(await refusal(read())).toMatchObject(refused);
});

it("approves and dismisses a suggestion", async () => {
  const asset = await callOp(as(mara), "asset.create", {
    title: "Leaflet",
    kind: "produkt",
    status: "aktiv",
  });
  for (const [op, title] of [
    ["suggestion.dismiss", "Leaflet"],
    ["suggestion.apply", "Folded leaflet"],
  ] as const) {
    const edit = await callOp(as(agent), "asset.update", {
      id: asset.id,
      title: "Folded leaflet",
    });
    if (!("suggestionId" in edit)) throw new Error("No suggestion was made.");
    await callOp(await bot(), op, { id: edit.suggestionId });
    const row = await database.db.query.asset.findFirst({
      where: eq(s.asset.id, asset.id),
    });
    expect(row?.title).toBe(title);
  }
});

it("never hands over a credential or releases a key", async () => {
  const answer = async (input: OpInput<"request.answer">) =>
    refusal(callOp(await bot(), "request.answer", input));
  const { id } = await callOp(as(agent), "request.ask", question);
  expect(await answer({ id, credential: "invented-value" })).toMatchObject(
    refused,
  );
  expect(
    await answer({ id, verdict: "yes", approvedKeys: ["workshop/TOKEN"] }),
  ).toMatchObject(refused);
  await callOp(as(mara), "agent.action-policy", {
    agent: agent.handle,
    actionKind: "move-money",
    mode: "approval",
  });
  const ask = () =>
    callOp(as(agent), "request.approval", {
      payload: {
        kind: "move-money",
        target: "Fair office",
        values: [{ name: "amount", value: "100" }],
      },
      deadline,
    } as OpInput<"request.approval">);
  // A plain yes to one of these would release every key on the card.
  for (const more of [
    { resource: "key-review", review: { keys: ["workshop/TOKEN"] } },
    { resource: "ssh" },
  ]) {
    const { id } = await ask();
    const [row] = await database.db
      .select()
      .from(s.request)
      .where(eq(s.request.id, id));
    await database.db
      .update(s.request)
      .set({ approval: { ...row.approval, ...more } as typeof row.approval })
      .where(eq(s.request.id, id));
    expect(await answer({ id, verdict: "yes" })).toMatchObject(refused);
    expect(
      await answer({ id: id.toUpperCase(), verdict: "yes" }),
    ).toMatchObject(refused);
    await database.db
      .update(s.request)
      .set({ approval: row.approval, closedAt: now.toISOString() })
      .where(eq(s.request.id, id));
  }
  expect(
    (await answer({ id: crypto.randomUUID(), verdict: "yes" }))?.code,
  ).toBe("not_found");
  // An ordinary approval is what the bot is for.
  expect(await answer({ id: (await ask()).id, verdict: "yes" })).toBe(
    undefined,
  );
});

it("works only where the limit is checked, and until its end", async () => {
  const { db } = database;
  for (const check of [authenticateToken, authenticateTokenRecord])
    expect(await refusal(check(db, token, now))).toMatchObject(refused);
  const end = new Date("2027-03-08T10:00:00Z");
  expect(
    await authenticateTokenRecord(db, token, new Date(+end - 1), true),
  ).not.toBeNull();
  for (const limited of [true, false])
    expect(await authenticateToken(db, token, end, limited)).toBeNull();
  // It ends between sign-in and the write: the write does not happen.
  const ctx = await bot();
  const [item] = await db
    .insert(s.inboxItem)
    .values({ actorId: mara.id, kind: "mention", title: "Late" })
    .returning();
  ctx.revalidateCredential = (tx) => authenticateToken(tx, token, end, true);
  expect(
    (await refusal(callOp(ctx, "inbox.clear", { id: item.id })))?.code,
  ).toBe("unauthorized");
  // Without its limit it is no ordinary token, but none at all. A server from
  // before limits knows only 43 characters after the prefix.
  expect(token).toMatch(/^zk_[A-Za-z0-9_-]{44}$/);
  await db
    .transaction(async (tx) => {
      await tx.delete(tokenLimit);
      expect(await authenticateToken(tx, token, now, true)).toBeNull();
      throw new Error("take back");
    })
    .catch((error) => expect(error.message).toBe("take back"));
  // One click ends it for good.
  const open = await bot();
  await callOp(as(mara), "token.revoke", { id: tokenId });
  expect(await authenticateToken(db, token, now, true)).toBeNull();
  expect(
    (await refusal(callOp(open, "inbox.clear", { id: item.id })))?.code,
  ).toBe("unauthorized");
});
