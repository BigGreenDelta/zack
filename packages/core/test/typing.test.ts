import { eq } from "drizzle-orm";
import { expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import { callOp, EventBus, type LiveEvent, schema as s } from "../src/index.ts";

it("keeps one reversible revision for a stretch of browser typing, with live updates and no extra notices or wakes", async () => {
  const database = await createTestDb();
  try {
    const { db, background } = database;
    const [actor, other] = await db
      .insert(s.actor)
      .values([
        { kind: "human", role: "owner", name: "River", handle: "river" },
        { kind: "human", role: "member", name: "Fern", handle: "fern" },
      ])
      .returning();
    const [agent] = await db
      .insert(s.actor)
      .values({ kind: "agent", name: "Pip", handle: "pip", ownerId: actor.id })
      .returning();
    const bus = new EventBus();
    const heard: LiveEvent[] = [];
    bus.subscribe((event) => heard.push(event));
    const ctx = {
      db,
      actor,
      background,
      bus,
      now: new Date(),
      via: "ui" as const,
    };
    const tick = (ms = 2000) => {
      ctx.now = new Date(ctx.now.getTime() + ms);
    };
    const { num: id } = await callOp(ctx, "task.create", {
      title: "List",
      body: "a",
      assignee: agent.handle,
    });
    const slug = "route";
    let { updatedAt } = await callOp(ctx, "doc.create", {
      slug,
      title: "Trip",
      bodyMd: "a",
    });
    const signals = async () => (await db.select().from(s.agentSignal)).length;
    const notices = async () => (await db.select().from(s.inboxItem)).length;
    const firstSignals = await signals();
    const firstNotices = await notices();
    const history = async (name: string) =>
      db.select().from(s.event).where(eq(s.event.op, name));
    const versions = async () => callOp(ctx, "doc.history", { slug });
    const initial = (await versions()).length;
    let body = "a";
    for (let n = 0; n < 10; n++) {
      tick();
      await callOp(ctx, "task.update", {
        id,
        expectedBody: body,
        body: `${body}b`,
      });
      body += "b";
      ({ updatedAt } = await callOp(ctx, "doc.update", {
        slug,
        expectedUpdatedAt: updatedAt,
        bodyMd: body,
      }));
    }
    expect(heard.filter((event) => event.op === "doc.update")).toHaveLength(10);
    expect(heard.filter((event) => event.op === "task.update")).toHaveLength(
      10,
    );
    expect(await signals()).toBe(firstSignals);
    expect(await notices()).toBe(firstNotices);
    const tasks = await history("task.update");
    expect(tasks).toHaveLength(1);
    expect(tasks[0]).toMatchObject({ before: { body: "a" }, after: { body } });
    const docs = await history("doc.update");
    expect(docs).toHaveLength(1);
    expect(await versions()).toHaveLength(initial + 1);
    expect(
      await callOp(ctx, "doc.version", {
        slug,
        version: (await versions())[0].id,
      }),
    ).toMatchObject({ bodyMd: body });
    tick();
    await callOp(ctx, "history.revert", { id: tasks[0].id });
    await callOp(ctx, "history.revert", { id: docs[0].id });
    expect((await callOp(ctx, "task.get", { id })).body).toBe("a");
    expect((await callOp(ctx, "doc.get", { slug })).bodyMd).toBe("a");
    tick();
    await callOp(ctx, "task.update", { id, body: "ab", expectedBody: "a" });
    tick(12000);
    await callOp(ctx, "task.update", { id, body: "abc", expectedBody: "ab" });
    tick();
    await callOp({ ...ctx, actor: other }, "task.update", {
      id,
      body: "abcd",
      expectedBody: "abc",
    });
    tick();
    await callOp(ctx, "task.update", {
      id,
      body: "abcde",
      expectedBody: "abcd",
    });
    tick();
    await callOp(ctx, "task.update", { id, body: "legacy" });
    expect(await history("task.update")).toHaveLength(6);
  } finally {
    await database.close();
  }
});
