import { eq } from "drizzle-orm";
import { expect, it, vi } from "vitest";
import { latestSignal } from "../src/agent-signals.ts";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";
import { countWaitingInbox } from "../src/ops/collaboration.ts";

it("one Stripe approval lets two agents finish and tomorrow's agent recover the proof", async () => {
  const database = await createTestDb();
  const { db, background } = database;
  vi.stubEnv(
    "ZACK_REQUEST_SECRET_KEY",
    Buffer.alloc(32, 42).toString("base64"),
  );
  try {
    const [user] = await db
      .insert(schema.user)
      .values({ id: "leo", name: "Leo", email: "leo@example.test" })
      .returning();
    const leo = await provisionActor(db, user);
    await enableTestAreas(db);
    let time = Date.parse("2026-12-01T10:00:00Z");
    const ctx = (actor: Actor): OpContext => {
      time += 1000;
      return {
        db,
        background,
        actor,
        via: "api",
        now: new Date(time),
        memoryModel: null,
      };
    };
    const connect = async (handle: string) => {
      await callOp(ctx(leo), "agent.create", { handle });
      const [agent] = await db
        .select()
        .from(schema.actor)
        .where(eq(schema.actor.handle, handle));
      return agent;
    };
    const server = await connect("codex-server");
    const mac = await connect("claude-mac");
    await callOp(ctx(leo), "agent.autonomy", { preset: "safe" });
    await callOp(ctx(leo), "agent.profile", {
      agent: mac.handle,
      description: "Stripe dashboard on Mac",
      tags: ["browser"],
      allowed: ["browser"],
    });
    // Routing checks recent authenticated activity, normally updated by the transport.
    await callOp(ctx(leo), "token.create", {
      actor: mac.handle,
      name: "Mac CLI",
    });
    await db
      .update(schema.apiToken)
      .set({ lastUsedAt: new Date(time).toISOString() })
      .where(eq(schema.apiToken.actorId, mac.id));
    const project = await callOp(ctx(leo), "project.create", {
      name: "Checkout",
      tier: "produkt",
    });
    const slug = "stripe-webhook";
    const initial = "Stripe needs a browser login and an API delivery check.";
    await callOp(ctx(leo), "doc.create", {
      slug,
      title: "Stripe webhook",
      project: project.slug,
      standMd: initial,
    });
    const task = await callOp(ctx(leo), "task.create", {
      title: "Set up Stripe webhook",
      project: project.slug,
      weight: "easy",
      assignee: null,
    });
    const id = task.num;
    const name = "STRIPE_API_KEY";
    const credential = "synthetic-stripe-canary-15194";
    await callOp(ctx(leo), "key.set", { name, credential });
    expect(await callOp(ctx(server), "task.claim", { id })).toMatchObject({
      status: "doing",
      assigneeId: server.id,
    });
    expect(
      await callOp(ctx(server), "history.list", { task: id }),
    ).toContainEqual(
      expect.objectContaining({ op: "task.create", actorId: leo.id }),
    );
    const page = await callOp(ctx(server), "doc.get", { slug });
    expect(page.standMd).toBe(initial);
    const stand = {
      goal: "Enable Stripe webhooks",
      done: "Checked the Checkout route",
      where: "/api/stripe",
      next: "Mac registers the endpoint, server verifies delivery",
      open: "Temporary Stripe API access",
    };
    await callOp(ctx(server), "task.stand", { id, ...stand });
    const machine = "checkout-server";
    const order = await callOp(ctx(server), "key.request", {
      task: id,
      name,
      minutes: 10,
      machine,
      reason: "Verify Stripe webhook delivery",
    });
    const handoff = await callOp(ctx(server), "request.handoff", {
      task: id,
      target: mac.handle,
      capability: "browser",
      form: "text",
      need: "Register /api/stripe in the Stripe dashboard",
      why: "Only the Mac has the browser session",
      done: "Return the endpoint ID",
      deadline: new Date(time + 3600000).toISOString(),
    });
    expect(handoff).toMatchObject({ targetId: mac.id, decision: "standing" });
    expect((await callOp(ctx(mac), "prime", {})).handoffs).toContainEqual(
      expect.objectContaining({ id: handoff.id }),
    );
    const blockers = async () =>
      (await callOp(ctx(leo), "inbox.list", { includeAllKinds: true })).filter(
        (row) => row.role === "blocker",
      );
    const waiting = await blockers();
    expect(await countWaitingInbox(ctx(leo))).toBe(1);
    expect(waiting).toEqual([
      expect.objectContaining({ requestId: order.items[0].reviewId }),
    ]);
    expect(JSON.stringify(waiting)).toContain(name);
    const review = waiting[0].requestId;
    if (!review) throw new Error("Missing key approval");
    const pickup = (actor: Actor) =>
      callOp(ctx(actor), "key.fetch", { names: [name], machine });
    await expect(pickup(server)).rejects.toThrow(/waits/);
    const cursor = await latestSignal(db, server.id);
    await callOp(ctx(leo), "request.answer", { id: review, verdict: "yes" });
    expect(
      await callOp(ctx(server), "request.wait", { since: cursor, seconds: 0 }),
    ).toMatchObject({ events: [{ kind: "outcome", requestId: order.id }] });
    await expect(pickup(mac)).rejects.toThrow(/No grant|no access/);
    await expect(
      callOp(ctx(server), "key.fetch", { names: [name], machine: "elsewhere" }),
    ).rejects.toThrow(/No grant|machine/);
    expect((await pickup(server)).values).toEqual({ [name]: credential });
    const endpoint = "we_checkout";
    await callOp(ctx(mac), "request.deliver", {
      id: handoff.id,
      result: endpoint,
      evidence: "Dashboard shows endpoint enabled",
    });
    expect(
      await callOp(ctx(server), "request.wait", { id: handoff.id, seconds: 0 }),
    ).toMatchObject({ state: "answered", answer: endpoint });
    const proof =
      "Stripe event evt_checkout reached /api/stripe with HTTP 200.";
    await callOp(ctx(server), "task.status", {
      id,
      status: "done",
      note: proof,
    });
    const standMd = `Stripe webhook ${endpoint} is live. ${proof}`;
    await callOp(ctx(server), "doc.remember", {
      doc: slug,
      text: proof,
      standMd,
      source: `Z-${id}`,
      expectedUpdatedAt: page.updatedAt,
    });
    expect(await blockers()).toEqual([]);
    expect(await countWaitingInbox(ctx(leo))).toBe(0);
    time += 86400000;
    const fresh = await connect("gemini-fresh");
    const brief = await callOp(ctx(fresh), "prime", { topic: "Stripe" });
    expect(JSON.stringify(brief)).toContain("Stripe");
    const found = await callOp(ctx(fresh), "search", { query: "Stripe" });
    const hit = found.tasks.find((row) => row.title === task.title);
    const doc = found.docs.find((row) => row.slug === slug);
    if (!hit || !doc)
      throw new Error("Stripe search must recover the task and project page");
    const recovered = await callOp(ctx(fresh), "task.get", { id: hit.num });
    expect(recovered).toMatchObject({
      num: id,
      status: "done",
      stand,
      comments: [
        { body: proof, author: server.handle },
        { kind: "answer", author: mac.handle },
      ],
    });
    const wiki = await callOp(ctx(fresh), "doc.get", { slug: doc.slug });
    expect(wiki.standMd).toBe(standMd);
    await expect(pickup(server)).rejects.toThrow(/expired/);
    expect(await db.select().from(schema.task)).toEqual([
      expect.objectContaining({ num: id, status: "done" }),
    ]);
    expect(
      JSON.stringify([
        waiting,
        brief,
        found,
        recovered,
        wiki,
        await db.select().from(schema.comment),
        await db.select().from(schema.event),
      ]),
    ).not.toContain(credential);
  } finally {
    vi.unstubAllEnvs();
    await database.close();
  }
}, 30000);
