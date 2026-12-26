import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { readAs } from "../src/acl/identity.ts";
import { textDraft } from "../src/db/schema-ours.ts";
import { getFile, storeFile } from "../src/files.ts";
import {
  type Actor,
  callOp,
  EventBus,
  type LiveEvent,
  type OpContext,
  type OpInput,
  schema as s,
} from "../src/index.ts";
import { realRules } from "./any-db.ts";

/** What hangs on a shared draft: its files, its page, its cards. */
let database: Awaited<ReturnType<typeof realRules>>;
let owner: Actor;
let person: Actor;
/** The owner's agent: nothing is closed to it. */
let bee: Actor;
/** The other person's agent. */
let pip: Actor;
let now = Date.parse("2026-11-12T10:00:00Z");
const day = 86_400_000;
const as = (actor: Actor, more: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  now: new Date(now++),
  via: actor.kind === "agent" ? "mcp" : "ui",
  ...more,
});
// Only the full role can set group rights, even in ZACK_ACL=always tests.
async function grant<
  N extends "group.create" | "group.member" | "group.project",
>(name: N, input: OpInput<N>) {
  vi.stubEnv("ZACK_ACL", undefined);
  try {
    await callOp(as(owner), name, input);
  } finally {
    vi.unstubAllEnvs();
  }
}
type Level = OpInput<"group.project">["level"];
const access = (level: Level, project = "open") =>
  grant("group.project", { group: "Team", project, level });

beforeAll(async () => {
  database = await realRules();
  const { db } = database;
  [owner, person] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Lee", handle: "lee" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  [bee, pip] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", name: "Bee", handle: "bee", ownerId: owner.id },
      { kind: "agent", name: "Pip", handle: "pip", ownerId: person.id },
    ])
    .returning();
  for (const slug of ["open", "closed"])
    await callOp(as(owner), "project.create", { slug, name: slug });
  await grant("group.create", { name: "Team" });
  await grant("group.member", { group: "Team", person: "pia", member: true });
});
afterAll(() => database.close());

type Target = { kind: "page" | "rules" | "task"; id?: string };
const page = async (slug: string, bodyMd?: string, title = slug) => {
  const { id } = await callOp(as(owner), "doc.create", {
    slug,
    title,
    bodyMd,
    project: "open",
  });
  return { kind: "page" as const, id };
};
const save = async (
  target: Target,
  text: string,
  more: Partial<OpInput<"draft.save">> = {},
  actor = owner,
) => {
  const { draft, published } = await callOp(as(owner), "draft.get", target);
  const result = await callOp(as(actor), "draft.save", {
    ...target,
    text,
    replaces: draft?.text ?? published,
    revision: draft?.revision ?? null,
    draftId: draft?.id,
    ...more,
  });
  if (result.status !== "saved") throw new Error("Expected a save.");
  return result.draft;
};
const upload = async (actor = owner) => {
  const { id } = await storeFile(as(actor), {
    name: "sketch.png",
    mime: "image/png",
    data: Buffer.from("abc"),
  });
  return { id, text: `![](/api/v1/files/${id})` };
};
/** Who can open the file, asked as the download route does. */
const readers = async (id: string) => {
  const open: string[] = [];
  for (const actor of [owner, person, bee, pip])
    await readAs(as(actor), (db) => getFile(as(actor, { db }), id)).then(
      () => open.push(actor.handle),
      (error) => expect(error).toMatchObject({ code: "not_found" }),
    );
  return open;
};

// With "closed" at none something is hidden from Pia; at view nothing is.
it.each(["none", "view"] as const)(
  "opens a file of a draft only for who may read the draft (another project: %s)",
  async (other) => {
    await access(other, "closed");
    await access("edit");
    const task = await callOp(as(owner), "task.create", {
      title: "Plan",
      project: "open",
    });
    for (const target of [
      await page(`files-${other}`, "Hello"),
      { kind: "task" as const, id: task.id },
    ]) {
      const file = await upload();
      const draft = await save(target, `Hello\n\n${file.text}`);
      expect(await readers(file.id)).toEqual(["lee", "pia"]);
      await access("view");
      expect(await readers(file.id)).toEqual(["lee"]);
      await access("edit");
      const invite = (actor: Actor, agent: Actor) =>
        callOp(as(actor), "draft.ask", {
          ...target,
          revision: draft.revision,
          agent: agent.handle,
        });
      await invite(owner, bee);
      expect(await readers(file.id)).toEqual(["lee", "pia", "bee"]);
      await invite(person, pip);
      expect(await readers(file.id)).toEqual(["lee", "pia", "bee", "pip"]);
      await access("view");
      expect(await readers(file.id)).toEqual(["lee", "bee"]);
      await access("edit");
      // The downgrade ended only the invitation from the affected person.
      const last = await save(target, `Hello all\n\n${file.text}`);
      expect(await readers(file.id)).toEqual(["lee", "pia", "bee"]);
      await database.db
        .update(textDraft)
        .set({
          helpUntil: { [bee.id]: new Date(Date.now() - 1).toISOString() },
        })
        .where(eq(textDraft.id, last.id));
      expect(await readers(file.id)).toEqual(["lee", "pia"]);
      await callOp(as(owner), "draft.publish", {
        ...target,
        revision: last.revision,
      });
      await access("view");
      expect(await readers(file.id)).toEqual(["lee", "pia", "bee", "pip"]);
      // Published and in the next draft too: it stays open.
      await access("edit");
      await save(target, `Next\n\n${file.text}`);
      await access("view");
      expect(await readers(file.id)).toEqual(["lee", "pia", "bee", "pip"]);
      await access("edit");
    }
  },
);

it("opens a file of the rules draft for the owner alone, and for all once published", async () => {
  await access("edit");
  for (const other of ["none", "view"] as const) {
    await access(other, "closed");
    const target = { kind: "rules" as const };
    const file = await upload();
    const draft = await save(target, `See ${file.text}`);
    expect(await readers(file.id)).toEqual(["lee"]);
    await callOp(as(owner), "draft.publish", {
      ...target,
      revision: draft.revision,
    });
    expect(await readers(file.id)).toEqual(["lee", "pia", "bee", "pip"]);
    const next = await save(target, `Look at ${file.text}`);
    expect(await readers(file.id)).toEqual(["lee", "pia", "bee", "pip"]);
    await callOp(as(owner), "draft.discard", {
      ...target,
      revision: next.revision,
    });
  }
});

it("does not delete a file whose id a text writes in capitals, nor one in the published rules", async () => {
  await access("edit");
  const target = await page("loud-file", "Hello");
  const file = await upload(person);
  const remove = (actor: Actor) =>
    callOp(as(actor), "file.delete", { id: file.id });
  const refused = (what: string) =>
    Promise.all(
      [owner, person].map((actor) =>
        expect(remove(actor)).rejects.toMatchObject({
          code: "conflict",
          message: expect.stringContaining(what),
        }),
      ),
    );
  const loud = `![](/api/v1/files/${file.id.toUpperCase()})`;
  const draft = await save(target, loud);
  await refused("1 drafts (loud-file)");
  await callOp(as(owner), "draft.publish", {
    ...target,
    revision: draft.revision,
  });
  await refused("1 documents (loud-file)");
  await callOp(as(owner), "doc.update", { slug: "loud-file", bodyMd: "Gone" });
  for (const text of [file.text, loud]) {
    const rules = await save({ kind: "rules" }, text);
    await callOp(as(owner), "draft.publish", {
      kind: "rules",
      revision: rules.revision,
    });
    await refused("1 published texts (rules for agents)");
  }
  const empty = await save({ kind: "rules" }, "Be kind.");
  await callOp(as(owner), "draft.publish", {
    kind: "rules",
    revision: empty.revision,
  });
  expect(await remove(person)).toMatchObject({ dryRun: false });
});

it("finds uppercase file ids in tasks, comments and timeline entries", async () => {
  const file = await upload();
  const body = `See /api/v1/files/${file.id.toUpperCase()} here`;
  const task = await callOp(as(owner), "task.create", {
    title: "Sketch",
    project: "open",
    body,
  });
  await callOp(as(owner), "comment.add", { id: task.num, text: body });
  await callOp(as(owner), "timeline.add", {
    title: "Sketch ready",
    project: "open",
    body,
  });
  await expect(
    callOp(as(owner), "file.delete", { id: file.id }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: expect.stringMatching(
      /1 tasks .*1 comments .*1 timeline entries /,
    ),
  });
});

async function chatAttachment(sender: Actor, recipient: Actor) {
  const file = await upload(person);
  const [message] = await database.db
    .insert(s.relayMessage)
    .values({
      senderId: sender.id,
      recipientId: recipient.id,
      channel: `dm:${[sender.id, recipient.id].sort().join(":")}`,
      body: `Private sketch /api/v1/files/${file.id.toUpperCase()}`,
    })
    .returning();
  return { file, message };
}

it("gives the uploader the same refusal inside and outside the chat", async () => {
  for (const [sender, recipient] of [
    [person, pip],
    [owner, bee],
  ]) {
    const { file } = await chatAttachment(sender, recipient);
    for (const dryRun of [true, false])
      await expect(
        callOp(as(person), "file.delete", { id: file.id, dryRun }),
      ).rejects.toMatchObject({
        code: "conflict",
        message: "This attachment is still used somewhere.",
        hint: "Ask a workspace owner to remove it.",
      });
  }
});

it("lets an owner delete a chat attachment without revealing the conversation", async () => {
  const { file, message } = await chatAttachment(person, pip);
  const remove = (dryRun: boolean) =>
    callOp(as(owner), "file.delete", { id: file.id, dryRun });
  await page("chat-sketch", file.text);
  await expect(remove(false)).rejects.toMatchObject({
    code: "conflict",
    message: expect.stringContaining("1 documents (chat-sketch)"),
  });
  await callOp(as(owner), "doc.update", {
    slug: "chat-sketch",
    bodyMd: "Gone",
  });
  for (const dryRun of [true, false]) {
    const result = await remove(dryRun);
    expect(result.irreversible).toEqual([
      "Chat messages keep their link, but it stops working.",
    ]);
    const output = JSON.stringify(result);
    expect(output).not.toContain(message.id);
    expect(output).not.toContain(message.channel);
    expect(output).not.toContain("Private sketch");
  }
  expect(await readers(file.id)).toEqual([]);
  expect(
    await database.db.query.relayMessage.findFirst({
      where: eq(s.relayMessage.id, message.id),
    }),
  ).toEqual(message);
});

it("does not delete a file that a draft uses, also one the uploader cannot read", async () => {
  await access("edit");
  const target = await page("kept-file", "Hello");
  const file = await upload(person);
  const draft = await save(target, `Hello\n\n${file.text}`);
  const remove = (actor: Actor) =>
    callOp(as(actor), "file.delete", { id: file.id });
  for (const actor of [owner, person])
    await expect(remove(actor)).rejects.toMatchObject({
      code: "conflict",
      message: expect.stringContaining("1 drafts (kept-file)"),
    });
  for (const other of ["none", "view"] as const) {
    await access(other, "closed");
    await access("view");
    await expect(remove(person)).rejects.toMatchObject({
      code: "conflict",
      message: "This attachment is still used where you cannot see it.",
    });
    await access("edit");
  }
  await callOp(as(owner), "draft.discard", {
    ...target,
    revision: draft.revision,
  });
  expect(await remove(person)).toMatchObject({ dryRun: false });
});

const pageRow = (id: string) =>
  database.db.query.doc.findFirst({ where: eq(s.doc.id, id) });

it("leaves a page with an open draft alone in the nightly upkeep", async () => {
  await access("edit");
  const asked: string[] = [];
  const upkeep = async () => {
    now += 2 * day;
    const jobs: Promise<unknown>[] = [];
    const result = await callOp(
      as(owner, {
        memoryModel: async (job) => {
          asked.push(job);
          return { standMd: "Both.", reason: "The same topic." };
        },
        background: (job) => jobs.push(job),
      }),
      "doc.upkeep",
      { force: true },
    );
    await Promise.all(jobs);
    return result;
  };
  await page("storage-address", "Street 4", "Storage address");
  const fresh = await page("storage-addresses", undefined, "Storage addresses");
  const first = await save(fresh, "Not published yet", {
    firstPublication: true,
  });
  await page("opening-hours", "Nine to five", "Opening hours");
  const twin = await page("opening-hour", "Nine to five", "Opening hour");
  const second = await save(twin, "Ten to six");
  await page("price-list", "Old prices", "Price list");
  const offered = await page("price-lists", "New prices", "Price lists");
  const third = await save(offered, "Newest prices");
  expect((await upkeep()).lint?.nearDuplicates).toEqual([]);
  expect(asked).toEqual([]);
  for (const { id } of [fresh, twin, offered])
    expect(await pageRow(id)).toMatchObject({ archivedAt: null });
  expect((await callOp(as(owner), "draft.get", fresh)).draft?.text).toBe(
    "Not published yet",
  );
  // The same pages without their drafts are what it looks for.
  for (const [target, { revision }] of [
    [fresh, first],
    [twin, second],
    [offered, third],
  ] as const)
    await callOp(as(owner), "draft.discard", { ...target, revision });
  await upkeep();
  expect((await pageRow(fresh.id))?.archivedAt).toBeTruthy();
  expect((await pageRow(twin.id))?.archivedAt).toBeTruthy();
  expect(asked).toEqual(["merge_proposal"]);
  // A draft that began after the proposal stops the merge, not the page.
  const [proposal] = await database.db.query.docSuggestion.findMany({
    where: eq(s.docSuggestion.mergeDocId, offered.id),
  });
  const draft = await save(offered, "Newest prices");
  await expect(
    callOp(as(owner), "suggestion.apply", { id: proposal.id }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: expect.stringContaining(
      "Publishing the draft voids this proposal",
    ),
  });
  await callOp(as(owner), "draft.publish", {
    ...offered,
    revision: draft.revision,
  });
  await save(offered, "Still editing");
  await expect(
    callOp(as(owner), "suggestion.apply", { id: proposal.id }),
  ).rejects.toMatchObject({
    code: "conflict",
    message:
      "The duplicate page changed after this merge proposal was filed. This proposal is void. Dismiss it, copy what you want to keep to the other page by hand, then archive the duplicate.",
  });
  await callOp(as(owner), "suggestion.dismiss", { id: proposal.id });
  await callOp(as(owner), "doc.update", {
    slug: "price-list",
    bodyMd: "Newest prices",
  });
  await callOp(as(owner), "doc.archive", { slug: "price-lists" });
  expect((await callOp(as(owner), "draft.get", offered)).draft?.text).toBe(
    "Still editing",
  );
});

it("does not let an agent's page expire while a person writes on it", async () => {
  await access("edit");
  const write = async (slug: string) => {
    const { id } = await callOp(as(owner), "doc.create", {
      slug,
      title: `${slug} by an agent`,
      bodyMd: "Proposed",
      project: "open",
    });
    await database.db
      .update(s.doc)
      .set({ draft: true, ownerId: null })
      .where(eq(s.doc.id, id));
    return { kind: "page" as const, id };
  };
  const target = await write("harbour");
  const other = await write("meadow");
  const { revision } = await save(target, "Checked");
  now += 400 * day;
  await callOp(as(owner, { memoryModel: null }), "doc.upkeep", { force: true });
  expect((await pageRow(other.id))?.archivedAt).toBeTruthy();
  expect(await pageRow(target.id)).toMatchObject({ archivedAt: null });
  // Publishing it is the review: its line in the digest is settled.
  const line = {
    id: "1",
    kind: "doc_draft" as const,
    label: "Harbour",
    ref: "harbour",
    actionId: "harbour",
  };
  const [digest] = await database.db
    .insert(s.memoryDigest)
    .values({
      actorId: owner.id,
      dayBerlin: "2020-01-01",
      lines: [line],
      summaryText: "",
    })
    .returning();
  const [card] = await database.db
    .insert(s.inboxItem)
    .values({
      actorId: owner.id,
      kind: "memory_digest",
      title: "Digest",
      memoryDigestId: digest.id,
    })
    .returning();
  await callOp(as(owner), "draft.publish", { ...target, revision });
  expect(await pageRow(target.id)).toMatchObject({
    draft: false,
    ownerId: owner.id,
    bodyMd: "Checked",
  });
  expect(
    (
      await database.db.query.memoryDigest.findFirst({
        where: eq(s.memoryDigest.id, digest.id),
      })
    )?.lines,
  ).toEqual([{ ...line, resolved: true, resolution: "approved" }]);
  expect(
    (
      await database.db.query.inboxItem.findFirst({
        where: eq(s.inboxItem.id, card.id),
      })
    )?.clearedAt,
  ).toBeTruthy();
});

it("names the draft before a deletion, and undo brings back the published text only", async () => {
  await access("edit");
  const target = await page("leaving", "Hello");
  const secret = "copperfalcon";
  await save(target, `Hello\n\n${secret}`);
  await callOp(as(owner), "doc.archive", { slug: "leaving" });
  const lost = {
    deleted: expect.arrayContaining([
      { kind: "draft", count: 1, examples: ["leaving"] },
    ]),
    irreversible: [
      "Undo restores the published text only. Unpublished drafts are lost: leaving.",
    ],
  };
  const remove = (dryRun: boolean) =>
    callOp(as(owner), "doc.delete", { slug: "leaving", dryRun });
  const preview = await remove(true);
  expect(preview).toMatchObject(lost);
  expect(JSON.stringify(preview)).not.toContain(secret);
  const done = await remove(false);
  expect(done).toMatchObject(lost);
  await callOp(as(owner), "history.revert", { id: String(done.eventId) });
  expect(await callOp(as(owner), "draft.get", target)).toEqual({
    published: "Hello",
    draft: null,
  });
  expect(
    JSON.stringify(
      await callOp(as(owner), "history.list", { entityId: target.id }),
    ),
  ).not.toContain(secret);
});

it.each([false, true])(
  "keeps a draft when a comment also blocks undoing creation (published: %s)",
  async (published) => {
    const task = await callOp(as(owner), "task.create", {
      title: "Check notes",
      project: "open",
    });
    const target = { kind: "task" as const, id: task.id };
    const [created] = await callOp(as(owner), "history.list", {
      entityId: task.id,
    });
    const undo = () => callOp(as(owner), "history.revert", { id: created.id });
    if (published) {
      const { revision } = await save(target, "First description");
      await callOp(as(owner), "draft.publish", { ...target, revision });
    }
    await save(target, "Unfinished");
    await callOp(as(owner), "comment.add", { id: task.num, text: "Keep this" });
    await expect(undo()).rejects.toMatchObject({
      code: "conflict",
      hint: "Move the task to the trash. Its unpublished draft will stay with it.",
    });
    await callOp(as(owner), "task.status", { id: task.num, status: "trash" });
    expect((await callOp(as(owner), "draft.get", target)).draft?.text).toBe(
      "Unfinished",
    );
  },
);

it("keeps the draft when a task's creation is undone or its agent drops it", async () => {
  await access("edit");
  const task = await callOp(as(bee), "task.create", {
    title: "Proposed work",
    project: "open",
  });
  await database.db
    .update(s.task)
    .set({ status: "draft" })
    .where(eq(s.task.id, task.id));
  const description = { kind: "task" as const, id: task.id };
  const draft = await save(description, "What a person wrote");
  const drop = () =>
    callOp(as(bee), "task.delete", { id: task.num, dryRun: true });
  await expect(drop()).rejects.toMatchObject({
    code: "forbidden",
    message: `Z-${task.num} has an unpublished draft of its description, which a person is writing.`,
    hint: expect.stringContaining("Ask your person to publish or discard"),
  });
  const [created] = await callOp(as(owner), "history.list", {
    entityId: task.id,
  });
  await expect(
    callOp(as(owner), "history.revert", { id: created.id }),
  ).rejects.toMatchObject({
    code: "conflict",
    message: `Z-${task.num} has an unpublished draft, which undo would delete.`,
    hint: expect.stringContaining("Move the task to the trash"),
  });
  await callOp(as(owner), "draft.discard", {
    ...description,
    revision: draft.revision,
  });
  expect(await drop()).toMatchObject({ irreversible: [] });
  // The other way the refusal names.
  const { revision } = await save(description, "What a person wrote");
  await callOp(as(owner), "draft.publish", { ...description, revision });
  expect(await drop()).toMatchObject({ irreversible: [] });
  // Not even with the publication undone before it.
  const undo = (id: string) => callOp(as(owner), "history.revert", { id });
  const [publication] = await callOp(as(owner), "history.list", {
    entityId: task.id,
  });
  await undo(publication.id);
  await database.db
    .update(s.task)
    .set({ status: task.status })
    .where(eq(s.task.id, task.id));
  await expect(undo(created.id)).rejects.toMatchObject({ code: "conflict" });
  const id = task.num;
  await callOp(as(owner), "task.status", { id, status: "trash" });
  expect(
    await callOp(as(owner), "task.delete", { id, dryRun: true }),
  ).toMatchObject({ irreversible: [] });
});

it("tells the inbox of the one person when the reminder comes and goes", async () => {
  await access("edit");
  const bus = new EventBus();
  let live: LiveEvent[] = [];
  bus.subscribe((event) => live.push(event));
  const news = () => {
    const seen = live.filter(
      ({ op, audience }) =>
        op === "inbox.changed" && audience?.includes(person.id),
    );
    live = [];
    return seen;
  };
  const changed = {
    entity: "inbox_item",
    id: "",
    op: "inbox.changed",
    actorId: null,
    audience: [person.id],
  };
  const target = await page("late-text", "Hello");
  const remind = async () => {
    const draft = await save(target, `Hello ${now}`, {}, person);
    now += 2 * day;
    await callOp(
      as(owner, { via: "system", bus, memoryModel: null }),
      "sweep",
      {},
    );
    expect(news()).toEqual([changed]);
    return { ...target, revision: draft.revision, draftId: draft.id };
  };
  const read = async () => {
    const { draft } = await callOp(as(owner), "draft.get", target);
    return draft?.text ?? "";
  };
  const reminded = await remind();
  const write = async (revision: string, text: string) => {
    const saved = await callOp(as(owner, { bus }), "draft.save", {
      ...reminded,
      revision,
      text,
      replaces: await read(),
    });
    if (saved.status !== "saved") throw new Error("Expected a save.");
    return saved.draft.revision;
  };
  const revision = await write(reminded.revision, "Hello again");
  expect(news()).toEqual([changed]);
  // No card any more, so nothing to tell.
  await write(revision, "Hello again, all");
  expect(news()).toEqual([]);
  for (const name of ["draft.discard", "draft.publish"] as const) {
    const { draftId: _, ...input } = await remind();
    await callOp(as(owner, { bus }), name, input);
    expect(news()).toEqual([changed]);
  }
});
