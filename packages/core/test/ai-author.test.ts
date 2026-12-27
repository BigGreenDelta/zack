import { expect, it } from "vitest";
import { agentIdFor, handleTaken } from "../src/agent-handles.ts";
import { writeTransaction } from "../src/db/index.ts";
import { actor, inboxItem } from "../src/db/schema.ts";
import { callOp } from "../src/index.ts";
import { systemWrite } from "../src/meetings/arrive.ts";
import { aiIdentity } from "../src/ops/ai-actor.ts";
import { finishModelWork } from "../src/ops/memory.ts";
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
        callOp(ctx, "access.limit", { agent: handle, projects: [] }),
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

it("shows current wiki change handles and keeps the stored handle for a missing agent", async () => {
  const { db, close } = await realRules();
  try {
    const [person] = await db
      .insert(actor)
      .values({
        kind: "human",
        role: "owner",
        name: "Anna",
        handle: "anna",
      })
      .returning();
    const ctx = {
      db,
      actor: person,
      via: "ui" as const,
      now: new Date(),
      readerLanguage: "en" as const,
    };
    const ai = await systemWrite(
      ctx,
      "meeting.process",
      async (run) => run.actor,
    );
    const agent = await callOp(ctx, "agent.create", { handle: "bob" });
    for (const [agentId, handle, current] of [
      [ai.id, "zack-ki", ai.handle],
      [agent.id, "old", agent.handle],
      [crypto.randomUUID(), "gone", "gone"],
    ]) {
      const [record] = await db
        .insert(inboxItem)
        .values({
          actorId: person.id,
          kind: "doc_change",
          title: "Old title",
          meta: { agentId, agent: handle, docTitle: "Notes" },
        })
        .returning();
      const rows = await callOp(ctx, "inbox.list", { includeAllKinds: true });
      const row = rows.find((r) => r.id === record.id);
      expect(row?.title).toContain(`@${current} edited`);
      expect(row?.meta?.agent).toBe(current);
    }
  } finally {
    await close();
  }
});

it("credits only the agent that worked on this suggestion, including after a rename", async () => {
  const { db, close } = await realRules();
  try {
    const [person] = await db
      .insert(actor)
      .values({ kind: "human", role: "owner", name: "Anna", handle: "anna" })
      .returning();
    const [agent] = await db
      .insert(actor)
      .values({
        kind: "agent",
        ownerId: person.id,
        name: "Bob",
        handle: "bob-anna",
      })
      .returning();
    const ctx = {
      db,
      actor: person,
      via: "ui" as const,
      now: new Date(),
      readerLanguage: "en" as const,
    };
    for (const slug of ["listener", "provider"]) {
      await callOp(ctx, "doc.create", { slug, title: slug });
      const doc = await db.query.doc.findFirst({
        where: (doc, { eq }) => eq(doc.slug, slug),
      });
      if (!doc) throw new Error("Missing page");
      const outcome = await writeTransaction(db, (tx) =>
        finishModelWork(
          tx,
          ctx,
          "2026-12-01",
          {
            doc,
            job: "stand_refresh",
            input: { ...doc, entries: [], standMaxChars: 1800 },
          },
          { standMd: "Open at noon.", standSources: [], reason: "New hours" },
          undefined,
          slug === "listener" ? agent : undefined,
        ),
      );
      expect(outcome).toBe("proposed");
    }
    await callOp(ctx, "doc.upkeep", {});
    await callOp(ctx, "actor.update", {
      handle: agent.handle,
      newHandle: "sky",
    });
    const read = async (doc: string) =>
      (await callOp(ctx, "suggestion.preview", { doc })).suggestions[0];
    expect(await read("listener")).toMatchObject({
      author: "zack-ai",
      listener: "sky-anna",
    });
    expect((await read("provider")).listener).toBeUndefined();
    const digest = (await callOp(ctx, "inbox.list", {})).find(
      (row) => row.kind === "memory_digest",
    );
    expect(digest?.digestSummary).toContain("Zack AI with @sky-anna");
    expect(
      digest?.digestLines?.find((line) => line.ref === "provider")?.label,
    ).not.toContain("sky-anna");
  } finally {
    await close();
  }
});
