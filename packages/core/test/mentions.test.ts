import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { agentIdFor } from "../src/agent-handles.ts";
import { createCrmContact } from "../src/crm.ts";
import { writeTransaction } from "../src/db/index.ts";
import { agentAlias } from "../src/db/schema-ours.ts";
import { enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  invokeOpWithEvents,
  type OpContext,
  schema as s,
} from "../src/index.ts";
import { restore, rewrite } from "../src/mention-text.ts";
import { runInstructions } from "../src/ops/dispatch-policy.ts";
import { sendRelayMessage } from "../src/relay.ts";
import { realRules } from "./any-db.ts";

let test: Awaited<ReturnType<typeof realRules>>;
let owner: Actor, member: Actor, peer: Actor;
const as = (actor = owner): OpContext => ({
  db: test.db,
  actor,
  via: "ui",
  now: new Date(),
});
const rename = async (ctx: OpContext, handle: string, newHandle: string) => {
  await callOp(ctx, "agent.create", { handle });
  const actor = await callOp(ctx, "actor.update", { handle, newHandle });
  return { id: actor.id, handle: actor.handle };
};
beforeAll(async () => {
  test = await realRules();
  await enableTestAreas(test.db);
  [owner, member, peer] = await test.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Anna", handle: "anna" },
      { kind: "human", name: "Lee", handle: "lee" },
      { kind: "human", name: "Zoe", handle: "zoe" },
    ])
    .returning();
  await callOp(as(), "project.create", { slug: "garden", name: "Garden" });
}, 60000);
afterAll(() => test.close());

it("matches whole names in prose and leaves addresses and code verbatim", () => {
  const keep = [
    "a@bird.test @bird.test https://site.test/@bird?q=@bird @bird-lee @bird2 @bird_x @birdé ü@bird",
    "[see](https://site.test/@bird) `@bird`",
    "~~~ts\n@bird\n~~~",
    "> ```\n> @bird\n> ```",
    "    @bird",
  ].join("\n\n");
  const before = { body: `(@BiRd), **@bird** @bird- @new\r\n\r\n${keep}` };
  const result = rewrite(before, new Set(["bird"]), "new", new Set(["bird-"]));
  expect(result.values.body).toEqual(
    `(@new), **@new** @new- @new\r\n\r\n${keep}`,
  );
  expect(restore(result.values, result.patches, "new")).toEqual(before);
});

it("counts delivery spellings and keeps ambiguous names reserved", async () => {
  const ctx = as();
  const replace = await rename(ctx, "plum", "peach");
  const literals = [
    "`@plum` <code>@plum</code> [link](/@plum)",
    "me@plum.test example.test?q=@plum https://example.test/@plum?q=@plum",
    "~~~\n@plum\n~~~",
  ].join("\n\n");
  const body = [
    "cc @lee/@plum and @plum.Please",
    "if x<5 ask @PLUM or y>3",
    "<div>\n@plum\n</div>",
    literals,
  ].join("\n\n");
  const task = await callOp(ctx, "task.create", { title: "Fruit", body });
  const read = () =>
    test.db.query.task.findFirst({ where: eq(s.task.id, task.id) });
  expect(await callOp(ctx, "actor.mentions_preview", {})).toContainEqual(
    expect.objectContaining({
      id: replace.id,
      mentions: 4,
      places: 1,
      uncertain: 2,
    }),
  );
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.data).toMatchObject([
    { handles: ["plum"], replaced: 2, mentions: 2, uncertain: 2, places: 1 },
  ]);
  expect((await read())?.body).toBe(
    body
      .replace("@lee/@plum", "@lee/@peach-anna")
      .replace("@PLUM", "@peach-anna"),
  );
  expect(await agentIdFor(ctx.db, "plum")).toBe(replace.id);
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  expect((await read())?.body).toBe(body);
});

it.skipIf(!process.env.ZACK_TEST_POSTGRES_URL)(
  "previews on a separate connection while the write lock is held",
  async () => {
    const ctx = as(member);
    const agent = await rename(ctx, "owl", "snowy");
    await callOp(ctx, "task.create", { title: "Ask @owl" });
    await writeTransaction(ctx.db, async () => {
      const deadline = {
        signal: new AbortController().signal,
        expiresAt: performance.now() + 5000,
      };
      const preview = await callOp(
        { ...ctx, deadline },
        "actor.mentions_preview",
        {},
      );
      expect(preview).toContainEqual(
        expect.objectContaining({ id: agent.id, mentions: 1, replaced: 0 }),
      );
    });
    expect(await agentIdFor(ctx.db, "owl")).toBe(agent.id);
  },
);

it("replaces 500 occurrences, keeps new ones and frees the old handle until undone", async () => {
  const ctx = as();
  const replace = await rename(ctx, "swift", "fast");
  const before = `${"@SWIFT ".repeat(499)}@fast-anna`;
  const task = await callOp(ctx, "task.create", {
    title: "Ask @swift",
    body: before,
  });
  const preview = await callOp(
    { ...ctx, readonly: true },
    "actor.mentions_preview",
    {},
  );
  expect(preview).toContainEqual(
    expect.objectContaining({ id: replace.id, places: 1, mentions: 500 }),
  );
  const result = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(result.events).toHaveLength(1);
  expect(result.data).toMatchObject([{ handles: [], replaced: 500 }]);
  expect(await agentIdFor(ctx.db, "swift")).toBeUndefined();
  const read = () =>
    test.db.query.task.findFirst({ where: eq(s.task.id, task.id) });
  expect(await read()).toMatchObject({
    title: "Ask @fast-anna",
    body: `${"@fast-anna ".repeat(499)}@fast-anna`,
  });
  const id = result.events?.[0] ?? "";
  await callOp(ctx, "history.revert", { id });
  expect(await read()).toMatchObject({ title: "Ask @swift", body: before });
  expect(await agentIdFor(ctx.db, "swift")).toBe(replace.id);
  await expect(callOp(ctx, "history.revert", { id })).rejects.toMatchObject({
    code: "conflict",
  });
  const again = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  const taker = await callOp(as(member), "agent.create", { handle: "swift" });
  await expect(
    callOp(ctx, "history.revert", { id: again.events?.[0] ?? "" }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect(await read()).toMatchObject({ title: "Ask @fast-anna" });
  expect(await agentIdFor(ctx.db, "swift")).toBe(taker.id);
});

it("retains only blocked aliases without disclosing hidden records and lets the workspace owner finish", async () => {
  const ctx = as(member);
  const first = await rename(ctx, "crow", "raven");
  const current = await callOp(ctx, "actor.update", {
    handle: first.handle,
    newHandle: "rook",
  });
  const replace = { id: first.id, handle: current.handle };
  const hidden = await callOp(as(), "task.create", {
    project: "garden",
    title: "Secret @crow",
  });
  const open = await callOp(ctx, "task.create", { title: "Public @raven-lee" });
  const typing = await callOp(ctx, "doc.create", {
    slug: "bird",
    title: "Bird",
    bodyMd: "@crow",
  });
  const busy = {
    ...ctx,
    typingAt: (kind: string, id: string) => kind === "doc" && id === typing.id,
  };
  await expect(
    callOp(as(peer), "actor.mentions", { replace }),
  ).rejects.toMatchObject({ code: "forbidden" });
  await expect(
    callOp({ ...ctx, via: "api" }, "actor.mentions", { replace }),
  ).rejects.toMatchObject({ code: "forbidden" });
  const result = await callOp(busy, "actor.mentions", { replace });
  expect(result).toMatchObject([
    {
      handles: ["crow"],
      denied: 1,
      typing: 1,
      mentions: 2,
      places: 2,
      replaced: 1,
    },
  ]);
  expect(JSON.stringify(result)).not.toContain("Secret");
  expect(JSON.stringify(result)).not.toContain(hidden.id);
  expect(
    await test.db.query.task.findFirst({ where: eq(s.task.id, open.id) }),
  ).toMatchObject({ title: "Public @rook-lee" });
  expect(
    await test.db.query.doc.findFirst({ where: eq(s.doc.id, typing.id) }),
  ).toMatchObject({ bodyMd: "@crow" });
  expect(await callOp(as(), "actor.mentions", { replace })).toMatchObject([
    { handles: [], replaced: 2 },
  ]);
  expect(
    await test.db.query.task.findFirst({ where: eq(s.task.id, hidden.id) }),
  ).toMatchObject({ title: "Secret @rook-lee" });
});

it("does not redeliver comments, change earlier versions, or leak drafts into one-step history", async () => {
  const ctx = as();
  const replace = await rename(ctx, "finch", "bird");
  const task = await callOp(ctx, "task.create", { title: "One" });
  const mine = await callOp(ctx, "comment.add", {
    id: task.num,
    text: "Ask @Finch",
  });
  const other = await callOp(as(member), "comment.add", {
    id: task.num,
    text: "Hello @finch",
  });
  await callOp(as(member), "task.status", {
    id: task.num,
    status: "done",
    note: "Finished @finch",
  });
  const doc = await callOp(ctx, "doc.create", {
    slug: "nest",
    title: "@finch",
    bodyMd: "Ask @finch",
    agentNotes: "@Finch",
  });
  const target = { kind: "page" as const, id: doc.id };
  await callOp(ctx, "draft.save", {
    ...target,
    replaces: "Ask @finch",
    text: "Ask @finch\n\nPrivate draft",
    revision: null,
  });
  const messages = () =>
    Promise.all([
      test.db.select().from(s.inboxItem),
      test.db.select().from(s.agentSignal),
    ]);
  const sent = await messages();
  const versions = () =>
    test.db
      .select()
      .from(s.docVersion)
      .where(eq(s.docVersion.docId, doc.id))
      .orderBy(s.docVersion.at);
  const old = await versions();
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.events).toHaveLength(1);
  expect(changed.data).toMatchObject([{ handles: [], replaced: 7, denied: 0 }]);
  expect(await messages()).toEqual(sent);
  expect(await versions()).toEqual([
    ...old,
    expect.objectContaining({
      title: "@bird-anna",
      bodyMd: "Ask @bird-anna",
      agentNotes: "@bird-anna",
    }),
  ]);
  const read = () => callOp(ctx, "draft.get", target);
  expect((await read()).draft).toMatchObject({
    text: "Ask @bird-anna\n\nPrivate draft",
    base: "Ask @bird-anna",
    clash: false,
  });
  const comments = () =>
    test.db.query.comment.findMany({ where: eq(s.comment.taskId, task.id) });
  expect(await comments()).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ id: mine.id, body: "Ask @bird-anna" }),
      expect.objectContaining({
        id: other.id,
        body: "Hello @bird-anna",
        editedAt: null,
      }),
      expect.objectContaining({ body: "Finished @bird-anna" }),
    ]),
  );
  const id = changed.events?.[0] ?? "";
  expect(
    JSON.stringify(
      await test.db.query.event.findFirst({ where: eq(s.event.id, id) }),
    ),
  ).not.toContain("Private draft");
  await callOp(ctx, "history.revert", { id });
  expect((await read()).draft).toMatchObject({
    text: "Ask @finch\n\nPrivate draft",
    base: "Ask @finch",
  });
  expect((await versions()).at(-1)).toMatchObject({
    title: "@finch",
    bodyMd: "Ask @finch",
    agentNotes: "@Finch",
  });
  expect(await messages()).toEqual(sent);
});

it("renames answer comments and blockers without losing a person's instructions", async () => {
  const ctx = as();
  const replace = await rename(ctx, "robin", "tern");
  const task = await callOp(ctx, "task.create", {
    title: "Choose",
    assignee: null,
    options: ["Ask @robin", "Wait"],
  });
  const id = task.num;
  await callOp(as(member), "task.answer", { id, answer: "Ask @robin" });
  await callOp(as(member), "task.block", { id, text: "Waiting @robin" });
  const read = () =>
    test.db.query.task.findFirst({ where: eq(s.task.id, task.id) });
  const comments = () =>
    test.db.query.comment.findMany({
      where: eq(s.comment.taskId, task.id),
      orderBy: s.comment.id,
    });
  const before = await comments();
  expect(await callOp(ctx, "actor.mentions_preview", {})).toContainEqual(
    expect.objectContaining({
      id: replace.id,
      mentions: 4,
      places: 4,
      uncertain: 1,
    }),
  );
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.data).toMatchObject([
    { handles: ["robin"], replaced: 3, uncertain: 1 },
  ]);
  const current = await read();
  if (!current) throw new Error("Missing task");
  expect(current).toMatchObject({
    answer: "Ask @robin",
    options: ["Ask @robin", "Wait"],
    blocker: "Waiting @tern-anna",
  });
  expect((await runInstructions(ctx, current)).answer).toBe("Ask @robin");
  expect(await comments()).toEqual(
    before.map((row) => ({
      ...row,
      body: row.body.replace("@robin", "@tern-anna"),
    })),
  );
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  expect(await comments()).toEqual(before);
  expect(await read()).toMatchObject({
    answer: "Ask @robin",
    options: ["Ask @robin", "Wait"],
    blocker: "Waiting @robin",
  });
});

it("keeps the asking agent's answer cursor and original selections", async () => {
  const ctx = as();
  const replace = await rename(ctx, "puffin", "auk");
  const [agent] = await test.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, replace.id));
  const asker: OpContext = { ...as(agent), via: "cli" };
  const options = ["Ask @puffin", "Wait"];
  const task = await callOp(asker, "task.create", {
    title: "Choose",
    assignee: owner.handle,
    multiple: true,
    options,
  });
  const id = task.num;
  const selections = [options[0]];
  await callOp(ctx, "task.answer", { id, selections });
  const read = () => callOp(asker, "task.get", { id });
  const { answerCursor } = await read();
  expect(answerCursor).toBeGreaterThan(0);
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: ["puffin"], replaced: 1, uncertain: 1 },
  ]);
  expect(await read()).toMatchObject({
    answer: options[0],
    options,
    selections,
    answerCursor,
  });
});

it("keeps an option's mention working until the task is done", async () => {
  const ctx = as();
  const replace = await rename(ctx, "linnet", "redpoll");
  const options = ["Ask @linnet", `Ask @${replace.handle}`];
  const discarded = await callOp(ctx, "task.create", {
    title: "Discard",
    options,
  });
  await callOp(ctx, "task.status", { id: discarded.num, status: "trash" });
  const task = await callOp(ctx, "task.create", { title: "Pick", options });
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: ["linnet"], replaced: 0, mentions: 1, uncertain: 1, places: 1 },
  ]);
  const answered = await callOp(ctx, "task.answer", {
    id: task.num,
    answer: options[0],
  });
  expect(answered.options).toEqual(options);
  expect((await runInstructions(ctx, answered)).answer).toBe(options[0]);
  const signals = await test.db
    .select()
    .from(s.agentSignal)
    .where(eq(s.agentSignal.taskId, task.id));
  expect(signals).toContainEqual(
    expect.objectContaining({ kind: "mention", agentId: replace.id }),
  );
  await callOp(ctx, "task.status", { id: task.num, status: "done" });
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: [], replaced: 1, mentions: 0 },
  ]);
  expect(await agentIdFor(test.db, "linnet")).toBeUndefined();
});

it("leaves a colleague's blocker and card together while renaming the task", async () => {
  const ctx = as(member);
  const replace = await rename(ctx, "lark", "dove");
  const task = await callOp(ctx, "task.create", {
    title: "Ask @lark",
    assignee: member.handle,
  });
  const text = "Waiting for @lark";
  await callOp(as(), "task.block", { id: task.num, text });
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: ["lark"], replaced: 1, mentions: 2, places: 2, others: 2 },
  ]);
  expect(await callOp(ctx, "task.get", { id: task.num })).toMatchObject({
    title: "Ask @dove-lee",
    blocker: text,
  });
  expect(await callOp(ctx, "inbox.list", {})).toContainEqual(
    expect.objectContaining({
      task: task.num,
      commentKind: "blocker",
      comment: text,
    }),
  );
});

it("keeps the blocker card usable while someone types in the task", async () => {
  const ctx = as();
  const replace = await rename(ctx, "ibis", "stilt");
  const task = await callOp(ctx, "task.create", { title: "Waiting" });
  const id = task.num;
  const text = "Waiting for @ibis";
  await callOp(as(member), "task.block", { id, text });
  const busy: OpContext = {
    ...ctx,
    typingAt: (kind, key) => kind === "task" && key === task.id,
  };
  expect(await callOp(busy, "actor.mentions", { replace })).toMatchObject([
    { handles: ["ibis"], replaced: 0, typing: 2, mentions: 2, places: 2 },
  ]);
  const [comment] = await test.db
    .select()
    .from(s.comment)
    .where(eq(s.comment.taskId, task.id));
  expect(comment.body).toBe(text);
  expect((await callOp(ctx, "task.get", { id })).blocker).toBe(text);
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.data).toMatchObject([{ handles: [], replaced: 2 }]);
  const undo = { id: changed.events?.[0] ?? "" };
  await expect(callOp(busy, "history.revert", undo)).rejects.toMatchObject({
    code: "conflict",
  });
  await callOp(ctx, "history.revert", undo);
  expect(
    await callOp(ctx, "task.unblock", { id, comment: comment.id }),
  ).toMatchObject({ blocker: null });
});

it("does not undo a rename onto a new blocker with the same words", async () => {
  const ctx = as();
  const replace = await rename(ctx, "oriole", "blackbird");
  const { num: id } = await callOp(ctx, "task.create", { title: "Waiting" });
  await callOp(ctx, "task.block", { id, text: "Ask @oriole" });
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  const text = `Ask @${replace.handle}`;
  await callOp(as(), "task.block", { id, text });
  await expect(
    callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect((await callOp(ctx, "task.get", { id })).blocker).toBe(text);
});

it("renames ordinary comments by author and preserves metadata in the trash", async () => {
  const ctx = as(member);
  const replace = await rename(ctx, "stork", "egret");
  const [agent] = await test.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.id, replace.id));
  const task = await callOp(ctx, "task.create", { title: "Bin @stork" });
  const add = (actor: Actor) =>
    callOp(
      actor.kind === "agent" ? { ...as(actor), via: "api" } : as(actor),
      "comment.add",
      { id: task.num, text: "Hi @stork" },
    );
  const mine = await add(member);
  await add(agent);
  await add(peer);
  const stamp = new Date().toISOString();
  await test.db
    .update(s.comment)
    .set({ resolvedAt: stamp, editedAt: stamp })
    .where(eq(s.comment.id, mine.id));
  const idea = await callOp(ctx, "idea.create", { title: "Pond" });
  const comment = await callOp(as(peer), "idea.comment.add", {
    id: idea.num,
    text: "Ask @stork",
  });
  await test.db
    .update(s.ideaComment)
    .set({ resolvedAt: stamp })
    .where(eq(s.ideaComment.id, comment.id));
  await callOp(ctx, "task.status", { id: task.num, status: "trash" });
  const comments = () =>
    test.db
      .select()
      .from(s.comment)
      .where(eq(s.comment.taskId, task.id))
      .orderBy(s.comment.id);
  const ideaComment = () =>
    test.db.query.ideaComment.findFirst({
      where: eq(s.ideaComment.id, comment.id),
    });
  const trashed = () =>
    test.db.query.task.findFirst({ where: eq(s.task.id, task.id) });
  const before = await comments();
  const ideaBefore = await ideaComment();
  const first = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(first.data).toMatchObject([
    { handles: ["stork"], replaced: 3, mentions: 2, others: 2, denied: 0 },
  ]);
  const renamed = before.map((row) => ({ ...row, body: "Hi @egret-lee" }));
  const partial = renamed.map((row, i) =>
    row.authorId === peer.id ? before[i] : row,
  );
  expect(await comments()).toEqual(partial);
  expect(await ideaComment()).toEqual(ideaBefore);
  expect(await trashed()).toMatchObject({
    title: "Bin @egret-lee",
    status: "trash",
  });
  const last = await invokeOpWithEvents(as(), "actor.mentions", { replace });
  expect(last.data).toMatchObject([{ handles: [], replaced: 2, others: 0 }]);
  expect(await comments()).toEqual(renamed);
  expect(await ideaComment()).toEqual({
    ...ideaBefore,
    body: "Ask @egret-lee",
  });
  await callOp(as(), "history.revert", { id: last.events?.[0] ?? "" });
  expect(await comments()).toEqual(partial);
  expect(await ideaComment()).toEqual(ideaBefore);
  await callOp(ctx, "history.revert", { id: first.events?.[0] ?? "" });
  expect(await comments()).toEqual(before);
  expect(await trashed()).toMatchObject({
    title: "Bin @stork",
    status: "trash",
  });
});

it("only reports the general access count for hidden comments", async () => {
  const ctx = as(member);
  const replace = await rename(ctx, "cranelet", "egretlet");
  const idea = await callOp(as(), "idea.create", {
    title: "Hidden",
    project: "garden",
  });
  await callOp(as(), "idea.comment.add", {
    id: idea.num,
    text: "Ask @cranelet and @cranelet.Please",
  });
  const preview = await callOp(ctx, "actor.mentions_preview", {});
  const result = await callOp(ctx, "actor.mentions", { replace });
  expect(preview.find((row) => row.id === replace.id)).toEqual(result[0]);
  expect(result).toMatchObject([
    {
      handles: ["cranelet"],
      mentions: 2,
      denied: 2,
      others: 0,
      uncertain: 0,
      replaced: 0,
    },
  ]);
  expect(JSON.stringify(result)).not.toContain(idea.id);
});

it("keeps a faded page marked for review after replacement and undo", async () => {
  const ctx = as();
  const replace = await rename(ctx, "kite", "glider");
  const doc = await callOp(ctx, "doc.create", {
    slug: "old-page",
    title: "Old page",
    bodyMd: "Ask @kite",
  });
  const where = eq(s.doc.id, doc.id);
  await test.db
    .update(s.doc)
    .set({
      fadedAt: "2025-02-03T00:00:00Z",
      staleFlaggedAt: "2025-01-02T00:00:00Z",
    })
    .where(where);
  const read = () =>
    test.db.query.doc.findFirst({
      columns: { bodyMd: true, fadedAt: true, staleFlaggedAt: true },
      where,
    });
  const before = await read();
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(await read()).toEqual({ ...before, bodyMd: "Ask @glider-anna" });
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  expect(await read()).toEqual(before);
  expect(await callOp(ctx, "doc.list", {})).not.toContainEqual(
    expect.objectContaining({ slug: "old-page" }),
  );
});

it("covers notes, routine templates, both playbooks, rules and shared drafts", async () => {
  const ctx = as(),
    project = "garden";
  const replace = await rename(ctx, "jay", "blue");
  const body = "@jay",
    title = "Explore";
  const idea = await callOp(ctx, "idea.create", {
    title,
    project,
    notesMd: body,
  });
  const contact = await createCrmContact(ctx, {
    project,
    name: title,
    notes: body,
  });
  const asset = await callOp(ctx, "asset.create", {
    title,
    project,
    kind: "produkt",
    notes: body,
  });
  const routine = await callOp(ctx, "routine.create", {
    title: body,
    project,
    body,
    assignee: owner.handle,
    time: "11:00",
  });
  await callOp(ctx, "agent.rules", { text: body });
  const steps = [
    {
      title: body,
      body,
      weight: "easy" as const,
      dayOffset: 1,
      defaultAssignee: "agent" as const,
    },
  ];
  await callOp(ctx, "playbook.create", {
    slug: "fly",
    name: title,
    whenToUse: body,
    hypothesisTemplate: body,
    metric: "Distance",
    defaultThreshold: "50",
    typicalDurationDays: 7,
    steps,
  });
  await callOp(ctx, "doc.create", { slug: "trip", title, kind: "playbook" });
  await callOp(ctx, "doc.playbook", {
    slug: "trip",
    playbook: { purpose: body, whenToUse: body, requires: [body], steps },
  });
  const targets = [
    { kind: "idea", id: idea.id },
    { kind: "contact", id: contact.id },
    { kind: "asset", id: asset.id },
    { kind: "routine", id: routine.id },
    { kind: "rules" },
  ] as const;
  for (const target of targets)
    await callOp(ctx, "draft.save", {
      ...target,
      replaces: body,
      text: "Next @jay",
      revision: null,
    });
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.data).toMatchObject([{ handles: [], replaced: 20 }]);
  for (const target of targets)
    expect(await callOp(ctx, "draft.get", target)).toMatchObject({
      published: "@blue-anna",
      draft: { text: "Next @blue-anna", base: "@blue-anna" },
    });
  expect(
    (await callOp(ctx, "playbook.get", { slug: "fly" })).steps[0].body,
  ).toBe("@blue-anna");
  expect(
    (await test.db.query.doc.findFirst({ where: eq(s.doc.slug, "trip") }))
      ?.playbook?.steps[0].body,
  ).toBe("@blue-anna");
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  for (const target of targets)
    expect(await callOp(ctx, "draft.get", target)).toMatchObject({
      published: body,
      draft: { text: "Next @jay", base: body },
    });
});

it("reserves a person's old name until cleanup and rejects stale undo", async () => {
  const ctx = as(peer);
  const task = await callOp(ctx, "task.create", { title: "Ask @zoe" });
  const actor = await callOp(ctx, "actor.update", {
    handle: "zoe",
    newHandle: "ivy",
  });
  const replace = { id: actor.id, handle: actor.handle };
  await expect(
    callOp(as(), "agent.create", { handle: "zoe" }),
  ).rejects.toMatchObject({ code: "conflict" });
  await expect(
    callOp(as(), "actor.mentions", { replace }),
  ).rejects.toMatchObject({ code: "forbidden" });
  const result = await invokeOpWithEvents(
    { ...ctx, via: "api", app: true },
    "actor.mentions",
    { replace },
  );
  expect(result.data).toMatchObject([{ replaced: 1, handles: [] }]);
  await callOp(ctx, "task.update", { id: task.num, title: "Different" });
  await expect(
    callOp(ctx, "history.revert", { id: result.events?.[0] ?? "" }),
  ).rejects.toMatchObject({ code: "conflict" });
  expect(
    await test.db.select().from(agentAlias).where(eq(agentAlias.handle, "zoe")),
  ).toHaveLength(0);
  await callOp(as(), "agent.create", { handle: "zoe" });
});

it("releases unused aliases without touching delivered messages or a previous history entry", async () => {
  const ctx = as();
  const replace = await rename(ctx, "wren", "wheels");
  const sent = await sendRelayMessage(ctx, { to: "lee", body: "Ask @wren" });
  const history = await test.db.select().from(s.event).orderBy(s.event.id);
  expect(await callOp(ctx, "actor.mentions_preview", {})).toContainEqual(
    expect.objectContaining({ id: replace.id, mentions: 0, places: 0 }),
  );
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.events).toHaveLength(1);
  expect(await agentIdFor(ctx.db, "wren")).toBeUndefined();
  expect(
    await test.db.query.relayMessage.findFirst({
      where: eq(s.relayMessage.id, sent.id),
    }),
  ).toMatchObject({ body: "Ask @wren" });
  const all = await test.db.select().from(s.event).orderBy(s.event.id);
  expect(all.filter((entry) => entry.id !== changed.events?.[0])).toEqual(
    history,
  );
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  expect(await agentIdFor(ctx.db, "wren")).toBe(replace.id);
});

it("checks project and client notes, idea comments and text limits", async () => {
  const ctx = as();
  const replace = await rename(ctx, "tern", "seabird");
  await callOp(ctx, "project.update", { slug: "garden", note: "Ask @tern" });
  const client = await callOp(ctx, "client.create", {
    name: "Trees",
    note: "Call @tern",
  });
  const idea = await callOp(ctx, "idea.create", { title: "Plants" });
  const comment = await callOp(ctx, "idea.comment.add", {
    id: idea.num,
    text: "Ping @tern",
  });
  const full = `@tern ${"a".repeat(3994)}`;
  await callOp(ctx, "agent.rules", { text: full });
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: ["tern"], replaced: 3, mentions: 1, tooLong: 1 },
  ]);
  expect((await callOp(ctx, "agent.rules", {})).text).toBe(full);
  expect((await callOp(ctx, "project.get", { slug: "garden" })).note).toBe(
    "Ask @seabird-anna",
  );
  expect(
    (
      await test.db.query.client.findFirst({
        where: eq(s.client.id, client.id),
      })
    )?.note,
  ).toBe("Call @seabird-anna");
  expect(
    (
      await test.db.query.ideaComment.findFirst({
        where: eq(s.ideaComment.id, comment.id),
      })
    )?.body,
  ).toBe("Ping @seabird-anna");
});

it("scans past the usual list limit and undoes 500 separate changes together", async () => {
  const ctx = as();
  const replace = await rename(ctx, "heron", "crane");
  await ctx.db.insert(s.task).values(
    Array.from({ length: 500 }, (_, i) => ({
      title: `Item ${i} @heron`,
      creatorId: owner.id,
      status: "todo" as const,
    })),
  );
  const changed = await invokeOpWithEvents(ctx, "actor.mentions", { replace });
  expect(changed.events).toHaveLength(1);
  expect(changed.data).toMatchObject([{ handles: [], replaced: 500 }]);
  await callOp(ctx, "history.revert", { id: changed.events?.[0] ?? "" });
  expect(await callOp(ctx, "actor.mentions_preview", {})).toContainEqual(
    expect.objectContaining({ id: replace.id, mentions: 500, places: 500 }),
  );
}, 60000);
