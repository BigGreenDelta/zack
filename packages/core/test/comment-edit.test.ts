import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import {
  callOp,
  getFile,
  invokeOpWithEvents,
  OpError,
  readAs,
  schema as s,
} from "../src/index.ts";
import * as w from "./hidden-projects/world.ts";

beforeAll(() => w.createWorld(), 300_000);
afterAll(() => w.database.close());
const project = "plan-kolibriwort";
const task = () => w.regular.values.number[0] as number;
const asTom = () => w.ctx(w.tom);
const change = (
  row: { id: string; body: string; editedAt: string | null },
  text: string,
) => ({
  id: row.id,
  replaces: row.body,
  editedAt: row.editedAt,
  text,
});
const signals = () =>
  w.database.db.select({ cursor: s.agentSignal.cursor }).from(s.agentSignal);
const forbidden = { code: "forbidden" };

it("edits in place, conflicts across tabs, mentions only new humans once and undoes without waking agents", async () => {
  const id = task();
  const row = await callOp(asTom(), "comment.add", {
    id,
    text: "oldnectarine @fee",
  });
  const input = change(row, "newnectarine @fee @boss @boss @agent-b");
  for (const ctx of [
    w.ctx(w.boss),
    w.ctx(w.founder),
    w.ctx(w.agentB),
    { ...asTom(), via: "api" as const },
  ])
    await expect(callOp(ctx, "comment.edit", input)).rejects.toMatchObject(
      forbidden,
    );
  const before = await signals();
  const edit = await invokeOpWithEvents(asTom(), "comment.edit", input);
  expect((edit.data as typeof row).editedAt).toBeTruthy();
  const list = await callOp(w.ctx(w.agentB), "comment.list", { id });
  expect(list.find((c) => c.id === row.id)).toMatchObject({
    body: input.text,
    canEdit: false,
  });
  await expect(
    callOp(asTom(), "comment.edit", { ...input, text: "my draft" }),
  ).rejects.toMatchObject({
    code: "conflict",
    details: {
      commentConflict: {
        current: input.text,
        editedAt: (edit.data as typeof row).editedAt,
        draft: "my draft",
      },
    },
  });
  expect(
    (await callOp(asTom(), "search", { query: "newnectarine" })).tasks,
  ).toHaveLength(1);
  expect(
    (await callOp(asTom(), "search", { query: "oldnectarine" })).tasks,
  ).toHaveLength(0);
  const entries = await callOp(asTom(), "history.list", { task: id });
  const event = entries.find((e) => e.id === edit.events?.[0]);
  expect(event?.before?.body).toBe(row.body);
  const undo = { id: event?.id ?? "" };
  await expect(
    callOp(w.ctx(w.boss), "history.revert", undo),
  ).rejects.toMatchObject(forbidden);
  await expect(
    callOp({ ...asTom(), via: "api" }, "history.revert", undo),
  ).rejects.toMatchObject(forbidden);
  await callOp(asTom(), "history.revert", undo);
  expect(
    (await callOp(asTom(), "comment.list", { id })).find((c) => c.id === row.id)
      ?.body,
  ).toBe(row.body);
  await callOp(asTom(), "comment.edit", input);
  const mentions = await w.database.db.query.inboxItem.findMany({
    where: eq(s.inboxItem.commentId, row.id),
  });
  expect(mentions.map((m) => m.actorId).sort()).toEqual(
    [w.founder.id, w.boss.id].sort(),
  );
  expect(await signals()).toEqual(before);
});

it("removes a retained mention when undoing the comment itself and restores both on redo", async () => {
  const added = await invokeOpWithEvents(asTom(), "comment.add", {
    id: task(),
    text: "First",
  });
  const row = added.data as typeof s.comment.$inferSelect;
  const edit = await invokeOpWithEvents(
    asTom(),
    "comment.edit",
    change(row, "First @fee"),
  );
  const undo = (id?: string) =>
    invokeOpWithEvents(asTom(), "history.revert", { id: id ?? "" });
  const cards = () =>
    w.database.db.query.inboxItem.findMany({
      where: eq(s.inboxItem.commentId, row.id),
    });
  await undo(edit.events?.[0]);
  const retained = await cards();
  expect(retained).toHaveLength(1);
  const removed = await undo(added.events?.[0]);
  expect(await cards()).toEqual([]);
  await undo(removed.events?.[0]);
  expect(await cards()).toEqual(retained);
});

it("edits an idea, including its search result and mention, and undoes", async () => {
  const idea = await callOp(w.ctx(w.founder), "idea.create", {
    title: "Workshop",
    project,
  });
  const id = idea.num;
  const row = await callOp(asTom(), "idea.comment.add", {
    id,
    text: "orangesword",
  });
  const input = change(row, "peachesword @fee @agent-b");
  await expect(
    callOp(w.ctx(w.boss), "idea.comment.edit", input),
  ).rejects.toMatchObject(forbidden);
  const result = await invokeOpWithEvents(
    { ...asTom(), via: "api", app: true },
    "idea.comment.edit",
    input,
  );
  expect((await callOp(asTom(), "idea.get", { id })).comments[0]).toMatchObject(
    { body: input.text, canEdit: true },
  );
  expect(
    (await callOp(asTom(), "search", { query: "peachesword" })).ideas,
  ).toHaveLength(1);
  expect(
    (await callOp(asTom(), "search", { query: "orangesword" })).ideas,
  ).toHaveLength(0);
  const mentions = await w.database.db.query.inboxItem.findMany({
    where: eq(s.inboxItem.ideaCommentId, row.id),
  });
  expect(mentions.map((m) => m.actorId)).toEqual([w.founder.id]);
  await callOp(asTom(), "history.revert", { id: result.events?.[0] ?? "" });
  expect((await callOp(asTom(), "idea.get", { id })).comments[0].body).toBe(
    row.body,
  );
});

it("can resume from the saved version even if another tab restored the original text", async () => {
  const row = await callOp(asTom(), "comment.add", {
    id: task(),
    text: "Monday",
  });
  const newer = await callOp(asTom(), "comment.edit", change(row, "Tuesday"));
  const restored = await callOp(
    asTom(),
    "comment.edit",
    change(newer, row.body),
  );
  const input = change(row, "Monday morning");
  const conflict = await callOp(asTom(), "comment.edit", input).then(
    () => undefined,
    (error) => error instanceof OpError && error.details?.commentConflict,
  );
  if (!conflict) throw new Error("Expected a stale edit to be refused");
  expect(conflict.editedAt).toBe(restored.editedAt);
  const saved = await callOp(asTom(), "comment.edit", {
    id: row.id,
    replaces: conflict.current,
    editedAt: conflict.editedAt,
    text: conflict.draft,
  });
  expect(saved.body).toBe(input.text);
});

it("rejects receipts and deleted comments", async () => {
  const id = task();
  const row = await callOp(asTom(), "comment.add", { id, text: "Before" });
  const input = change(row, "After");
  await w.database.db
    .update(s.event)
    .set({ op: "task.status" })
    .where(eq(s.event.entityId, row.id));
  await expect(callOp(asTom(), "comment.edit", input)).rejects.toMatchObject(
    forbidden,
  );
  await callOp(asTom(), "comment.delete", { id: row.id });
  await expect(callOp(asTom(), "comment.edit", input)).rejects.toMatchObject({
    code: "not_found",
  });
});

it("withdraws file access with the link and restores it on undo", async () => {
  const [file] = await w.database.db
    .insert(s.file)
    .values({
      name: "review.pdf",
      mime: "application/pdf",
      size: 1,
      data: Buffer.from("x"),
      createdBy: w.founder.id,
    })
    .returning();
  const row = await callOp(w.ctx(w.founder), "comment.add", {
    id: task(),
    text: `See /api/v1/files/${file.id}`,
  });
  const open = () =>
    readAs(asTom(), (db) => getFile({ ...asTom(), db }, file.id));
  expect(await open()).toBeTruthy();
  const result = await invokeOpWithEvents(
    w.ctx(w.founder),
    "comment.edit",
    change(row, "Link withdrawn"),
  );
  await expect(open()).rejects.toMatchObject({ code: "not_found" });
  await callOp(w.ctx(w.founder), "history.revert", {
    id: result.events?.[0] ?? "",
  });
  expect(await open()).toBeTruthy();
});

it("rejects special kinds and a task in the trash", async () => {
  const made = await callOp(asTom(), "task.create", {
    title: "Temporary task",
    project,
  });
  const row = await callOp(asTom(), "comment.add", {
    id: made.num,
    text: "Before",
  });
  for (const kind of ["answer", "suggestion", "blocker"] as const) {
    await w.database.db
      .update(s.comment)
      .set({ kind })
      .where(eq(s.comment.id, row.id));
    await expect(
      callOp(asTom(), "comment.edit", change(row, "After")),
    ).rejects.toMatchObject(forbidden);
  }
  await w.database.db
    .update(s.comment)
    .set({ kind: "comment" })
    .where(eq(s.comment.id, row.id));
  await w.database.db
    .update(s.task)
    .set({ status: "trash" })
    .where(eq(s.task.id, row.taskId));
  await expect(
    callOp(asTom(), "comment.edit", change(row, "After")),
  ).rejects.toMatchObject(forbidden);
});

it("rechecks view, hidden history and workspace removal under the write lock", async () => {
  const id = task();
  const row = await callOp(asTom(), "comment.add", {
    id,
    text: "restrictedword",
  });
  const input = change(row, "Changed");
  const edit = await invokeOpWithEvents(asTom(), "comment.edit", input);
  const again = change(edit.data as typeof row, "Again");
  const level = (level: "view" | "none" | "edit") =>
    w.rights("group.project", { group: "Team", project, level });
  await level("view");
  await expect(callOp(asTom(), "comment.edit", again)).rejects.toMatchObject(
    forbidden,
  );
  await expect(
    callOp(asTom(), "history.revert", { id: edit.events?.[0] ?? "" }),
  ).rejects.toMatchObject(forbidden);
  await level("none");
  await expect(callOp(asTom(), "comment.edit", again)).rejects.toMatchObject({
    code: "not_found",
  });
  expect(
    (await callOp(asTom(), "history.list", {})).some(
      (e) => e.id === edit.events?.[0],
    ),
  ).toBe(false);
  await level("edit");
  await w.database.db
    .update(s.actor)
    .set({
      disabledAt: new Date().toISOString(),
      removedAt: new Date().toISOString(),
    })
    .where(eq(s.actor.id, w.tom.id));
  await expect(callOp(asTom(), "comment.edit", again)).rejects.toMatchObject(
    forbidden,
  );
});
