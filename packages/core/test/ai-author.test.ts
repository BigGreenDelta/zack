import { expect, it } from "vitest";
import { agentIdFor, handleTaken } from "../src/agent-handles.ts";
import { actor } from "../src/db/schema.ts";
import { callOp } from "../src/index.ts";
import { systemWrite } from "../src/meetings/arrive.ts";
import { aiIdentity } from "../src/ops/ai-actor.ts";
import { sendRelayMessage } from "../src/relay.ts";
import { realRules } from "./any-db.ts";

it("keeps a single author and reserves both names in the same write", async () => {
  const { db, close } = await realRules();
  try {
    const env = { db, now: new Date() };
    await expect(
      systemWrite(env, "meeting.process", async () => {
        throw new Error("interrupted");
      }),
    ).rejects.toThrow("interrupted");
    expect(await handleTaken(db, "zack-ki")).toBe(false);
    const get = () =>
      systemWrite(env, "meeting.process", async (ctx) => ctx.actor);
    const [ai, again] = await Promise.all([get(), get()]);
    expect(again.id).toBe(ai.id);
    expect(ai).toMatchObject({
      name: "Zack AI",
      handle: "zack-ai",
      ownerId: null,
    });
    expect(await agentIdFor(db, "zack-ki")).toBe(ai.id);
    expect(await db.select().from(actor).where(aiIdentity)).toEqual([ai]);
  } finally {
    await close();
  }
});

it("keeps a person's agent even with the preferred handle and name", async () => {
  const { db, close } = await realRules();
  try {
    const [owner] = await db
      .insert(actor)
      .values({ kind: "human", role: "owner", name: "Anna", handle: "anna" })
      .returning();
    const ctx = { db, now: new Date(), actor: owner, via: "ui" as const };
    const own = await callOp(ctx, "agent.create", {
      name: "Zack AI",
      handle: "zack-ai",
    });
    const ai = await systemWrite(
      ctx,
      "meeting.process",
      async (run) => run.actor,
    );
    expect(ai.handle).toMatch(/^zack-ai-/);
    expect(await agentIdFor(db, "zack-ai")).toBe(own.id);
    expect(
      (await callOp(ctx, "ai.chores", {})).agents.map((a) => a.id),
    ).toEqual([own.id]);
    const task = await callOp(ctx, "task.create", {
      title: "Check the proof",
      assignee: own.handle,
    });
    for (const handle of [ai.handle, "zack-ki"]) {
      await expect(
        callOp(ctx, "task.assign", { id: task.num, assignee: handle }),
      ).rejects.toMatchObject({ code: "not_found" });
      await expect(
        callOp(ctx, "token.create", { actor: handle, name: "Desk" }),
      ).rejects.toMatchObject({ code: "not_found" });
      await expect(
        callOp(ctx, "actor.update", { handle, name: "Other" }),
      ).rejects.toMatchObject({ code: "forbidden" });
      await expect(
        callOp(ctx, "agent.delete", { handle, dryRun: true }),
      ).rejects.toMatchObject({ code: "not_found" });
      await expect(
        sendRelayMessage(ctx, { to: handle, body: "Hello" }),
      ).rejects.toMatchObject({ code: "not_found" });
    }
    expect(await agentIdFor(db, "zack-ki")).toBe(ai.id);
    await expect(
      callOp(ctx, "agent.create", { handle: "zack-ki" }),
    ).rejects.toThrow();
  } finally {
    await close();
  }
});

it("recognises an old writer's first job even after migration", async () => {
  const { db, close } = await realRules();
  try {
    const [old] = await db
      .insert(actor)
      .values({ kind: "agent", name: "Zack KI", handle: "zack-ki" })
      .returning();
    const ai = await systemWrite(
      { db, now: new Date() },
      "meeting.process",
      async (ctx) => ctx.actor,
    );
    expect(ai).toMatchObject({
      id: old.id,
      name: "Zack AI",
      handle: "zack-ai",
    });
    expect(await agentIdFor(db, "zack-ki")).toBe(old.id);
  } finally {
    await close();
  }
});
