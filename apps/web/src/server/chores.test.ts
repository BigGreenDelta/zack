import {
  type Actor,
  callOp,
  resumeSources,
  schema as s,
  storeFile,
} from "@zack/core";
import { eq, sql } from "drizzle-orm";
import { afterEach, beforeEach, expect, it } from "vitest";
import {
  FakeAiProvider,
  registerAiProvider,
  textReply,
} from "../../../../packages/core/src/ai/provider";
import {
  chore,
  choreAgent,
  chorePick,
} from "../../../../packages/core/src/db/schema-ours";
import {
  createTestDb,
  hideProjects,
} from "../../../../packages/core/src/db/testing";
import { testModels } from "../../../../packages/core/test/ai-models";
import { createChoreHandler } from "./chores.server";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor, person: Actor, first: Actor, second: Actor, other: Actor;
const tokens = new Map<string, string>();
const jobs: Promise<void>[] = [];
const ctx = (actor: Actor) => ({
  db: database.db,
  actor,
  via: "ui" as const,
  now: new Date("2026-10-02T12:00:00Z"),
  background: (p: Promise<void>) => jobs.push(p),
});
const settle = async () => {
  while (jobs.length) await jobs.shift();
};
const door = createChoreHandler(async () => ({ db: database.db }));
async function post(
  actor: Actor,
  path: string,
  body: unknown,
  readonly = false,
) {
  const response = await door(
    new Request(`https://example.test/api/v1/chores/${path}`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${tokens.get(actor.id)}`,
        "content-type": "application/json",
        ...(readonly ? { "x-zack-via": "mcp-readonly" } : {}),
      },
      body: JSON.stringify(body),
    }),
    path,
  );
  return {
    status: response.status,
    data: response.status === 200 ? await response.json() : null,
  };
}
const poll = { programs: ["claude"], wait: 0 };
const next = (actor: Actor) => post(actor, "next", poll);
const answer = (actor: Actor, id: string, value: unknown) =>
  post(actor, `${id}/answer`, { text: JSON.stringify(value) });
const supported = {
  verdict: "supported",
  reason: "Confirmed.",
  passage: null,
  replacement: null,
  ref: null,
  quote: null,
  unsupported: null,
};
beforeEach(async () => {
  database = await createTestDb();
  const { db } = database;
  await hideProjects(db);
  [owner, person] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Ada", handle: "ada" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  [first, second, other] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", ownerId: owner.id, name: "Blue", handle: "blue" },
      { kind: "agent", ownerId: owner.id, name: "Red", handle: "red" },
      { kind: "agent", ownerId: person.id, name: "Gold", handle: "gold" },
    ])
    .returning();
  for (const actor of [owner, first, second, other]) {
    const token = await callOp(ctx(owner), "token.create", {
      actor: actor.handle,
      name: "Listener",
    });
    tokens.set(actor.id, token.token);
  }
  await callOp(ctx(owner), "project.create", {
    slug: "studio",
    name: "Studio",
  });
  await callOp(ctx(owner), "project.create", {
    slug: "print",
    name: "Print",
    parent: "studio",
  });
  registerAiProvider(() => undefined);
});
afterEach(async () => {
  await database.db
    .update(chore)
    .set({ state: "failed" })
    .where(sql`state in ('leased','waiting')`);
  await settle();
  registerAiProvider(undefined);
  await database.close();
  tokens.clear();
});
async function pick(actor: Actor, position: number, slug?: string) {
  const { db } = database;
  const [project] = slug
    ? await db.select().from(s.project).where(eq(s.project.slug, slug))
    : [];
  await db
    .insert(choreAgent)
    .values({ agentId: actor.id, enabled: true })
    .onConflictDoUpdate({ target: choreAgent.agentId, set: { enabled: true } });
  await db
    .insert(chorePick)
    .values({ agentId: actor.id, position, projectId: project?.id });
}
async function night(source = "Hours") {
  await callOp(ctx(owner), "doc.create", {
    slug: "confidential",
    title: "Private workshop",
    project: "print",
    standMd: "Open Monday.",
  });
  await callOp(ctx(owner), "doc.remember", {
    doc: "confidential",
    source,
    text: "Open Tuesday. </data>",
  });
  await callOp({ ...ctx(owner), via: "system" }, "sweep", {});
  await settle();
}
it("keeps a grouped task's wiki check with its listener across a rename", async () => {
  await callOp(ctx(owner), "field.group", {
    project: "print",
    field: { name: "Stage", choices: ["Proof", "Final"] },
  });
  const task = await callOp(ctx(owner), "task.create", {
    project: "print",
    title: "Update opening hours",
    customFields: { Stage: "Proof" },
    confirmed: true,
  });
  await pick(first, 0, "print");
  await next(first);
  await night(`Z-${task.num}`);
  const lease = await next(first);
  expect(lease.data.prompt).toContain("Update opening hours");
  const { handle } = await callOp(ctx(owner), "actor.update", {
    handle: first.handle,
    newHandle: "sky",
  });
  expect(handle).not.toBe(first.handle);
  expect((await answer(first, lease.data.id, supported)).data.state).toBe(
    "done",
  );
  const dashboard = await callOp(ctx(owner), "ai.chores", {});
  expect(dashboard.picks).toMatchObject([{ agent: handle, project: "print" }]);
  expect(dashboard.work).toEqual([]);
  const history = await callOp(ctx(owner), "history.list", {});
  expect(history.find((event) => event.chore)).toMatchObject({
    op: "chore.done",
    actor: handle,
    chore: { job: "memory.check", tries: 1, reason: null },
  });
});

it("orders project, parent and workspace, skips hidden pages and checks every lease again", async () => {
  await pick(other, 0, "print");
  await pick(first, 1);
  await pick(second, 2, "studio");
  for (const a of [other, first, second])
    expect((await next(a)).status).toBe(204);
  await night();
  expect(await next(other)).toEqual({ status: 204, data: null });
  expect((await next(first)).status).toBe(204);
  const lease = await next(second);
  expect(lease.data).toMatchObject({
    tier: "balanced",
    schema: { type: "object" },
    system: expect.stringContaining("Everything inside <data>"),
  });
  expect(lease.data.prompt).toContain("‹/data>");
  expect((await answer(first, lease.data.id, supported)).status).toBe(409);
  await callOp(ctx(owner), "access.limit", {
    agent: second.handle,
    projects: [],
  });
  expect((await answer(second, lease.data.id, supported)).status).toBe(409);
  const reassigned = await next(first);
  expect(reassigned.data.id).not.toBe(lease.data.id);
  expect(
    (await answer(first, reassigned.data.id, { docId: "elsewhere" })).data
      .state,
  ).toBe("again");
  expect((await answer(first, reassigned.data.id, supported)).data.state).toBe(
    "done",
  );
  const [row] = await database.db.select().from(chore);
  expect(row).toMatchObject({
    state: "done",
    agentId: first.id,
    attempts: 2,
    request: null,
    answer: null,
  });
});
it("survives a restart, leases once, rotates ids on expiry and honors a limit", async () => {
  await pick(second, 1);
  await pick(first, 0);
  await night();
  expect(
    await database.db
      .select()
      .from(s.inboxItem)
      .where(eq(s.inboxItem.kind, "notice")),
  ).toHaveLength(1);
  const [a, b] = await Promise.all([next(first), next(first)]);
  expect([a.status, b.status].sort()).toEqual([200, 204]);
  const old = (a.data ?? b.data).id;
  await database.db.execute(
    sql`update ours_chore set lease_end=now()-interval '1 minute'`,
  );
  expect((await answer(first, old, supported)).status).toBe(409);
  const secondLease = await next(second);
  expect(secondLease.data.id).not.toBe(old);
  expect(
    (await post(second, `${secondLease.data.id}/failed`, { reason: "limit" }))
      .status,
  ).toBe(200);
  const retry = await next(first);
  expect((await answer(first, old, supported)).status).toBe(409);
  const source = JSON.parse(retry.data.prompt.split("\n")[1]).sources[0];
  const lie = {
    ...supported,
    verdict: "corrected",
    ref: source.ref,
    quote: "Made up",
    passage: "Monday",
    replacement: "Tuesday",
  };
  expect((await answer(first, retry.data.id, lie)).data.state).toBe("again");
  expect((await answer(first, retry.data.id, lie)).status).toBe(409);
  expect(await database.db.select().from(s.docSuggestion)).toEqual([]);
  // The rate limit paused the second listener without spending an attempt.
  expect(await database.db.select().from(chore)).toMatchObject([
    { state: "waiting", attempts: 2 },
  ]);
  const last = await next(first);
  await post(first, `${last.data.id}/failed`, { reason: "program" });
  expect(await database.db.select().from(chore)).toMatchObject([
    { state: "failed", request: null, attempts: 3 },
  ]);
});
it("uses the configured provider for an offline pick and keeps the budget path", async () => {
  const provider = new FakeAiProvider(testModels, async (p) =>
    textReply(JSON.stringify(supported), p.model),
  );
  registerAiProvider(() => provider);
  await pick(first, 0);
  await night();
  expect(provider.calls).toHaveLength(1);
  expect(await database.db.select().from(chore)).toMatchObject([
    { state: "done", request: null, agentId: null },
  ]);
});
it("keeps personal work with its uploader without a switch or a provider", async () => {
  await pick(first, 0);
  await next(first);
  expect((await next(owner)).status).toBe(403);
  expect((await post(other, "next", poll, true)).data).toEqual({
    idle: true,
    again: 600,
  });
  await next(other);
  const source = await callOp(ctx(person), "source.ingest", {
    kind: "transcript",
    title: "Private notes",
    text: "Order red paper.",
  });
  expect(source.status).toBe("processing");
  const lease = await post(other, "next", { ...poll, wait: 10 });
  expect(lease.data.prompt).toContain("Order red paper.");
  expect((await next(first)).status).toBe(204);
  expect(
    (await answer(first, lease.data.id, { tasks: [], timeline: [] })).status,
  ).toBe(409);
  expect(
    (
      await answer(other, lease.data.id, {
        tasks: [{ title: "Missing evidence" }],
        timeline: [],
      })
    ).data.state,
  ).toBe("again");
  expect(
    (
      await answer(other, lease.data.id, {
        tasks: [
          { title: "Order paper", evidence: "red paper", project: "unknown" },
          { title: "Other", evidence: "invented" },
        ],
        timeline: [],
      })
    ).data.state,
  ).toBe("done");
  await settle();
  expect(await database.db.select().from(s.task)).toMatchObject([
    { title: "Order paper", status: "draft", projectId: null },
  ]);
  expect(await callOp(ctx(person), "inbox.list", {})).toContainEqual(
    expect.objectContaining({ kind: "draft", listener: other.handle }),
  );
  expect(await database.db.select().from(chore)).toMatchObject([
    { state: "done", agentId: other.id, request: null, answer: null },
  ]);
  const told = async (actor: Actor) =>
    (await callOp(ctx(actor), "history.list", {})).filter((e) => e.chore);
  expect(await told(person)).toMatchObject([
    {
      actor: other.handle,
      undoable: false,
      chore: { job: "source.extract", failed: false, title: "Private notes" },
    },
  ]);
  expect(await told(owner)).toEqual([]);
});

it("credits only the extracted draft when another agent reuses a transcript", async () => {
  await callOp(ctx(owner), "area.set", { area: "ideas", enabled: true });
  const [silver] = await database.db
    .insert(s.actor)
    .values({
      kind: "agent",
      ownerId: person.id,
      name: "Silver",
      handle: "silver",
    })
    .returning();
  await next(other);
  const source = await callOp(ctx(person), "source.ingest", {
    kind: "transcript",
    title: "Orders",
    text: "Order red paper.",
  });
  const lease = await post(other, "next", { ...poll, wait: 10 });
  await answer(other, lease.data.id, {
    tasks: [{ title: "Order paper", evidence: "red paper" }],
    timeline: [],
  });
  await settle();
  const inbox = () => callOp(ctx(person), "inbox.list", {});
  const draft = (await inbox()).find((r) => r.kind === "draft");
  expect(draft?.listener).toBe(other.handle);
  const agent = { ...ctx(silver), via: "mcp" as const };
  const idea = await callOp(agent, "idea.create", { title: "Reuse paper" });
  await database.db
    .update(s.idea)
    .set({ sourceId: source.id })
    .where(eq(s.idea.id, idea.id));
  const proposed = (await inbox()).find((r) => r.ideaId === idea.id);
  expect(proposed?.kind).toBe("idea_draft");
  expect(proposed?.sourceId).toBe(source.id);
  expect(proposed?.listener).toBeUndefined();
  await callOp(agent, "doc.import", {
    label: "Orders",
    sourceId: source.id,
    tasks: [{ title: "Buy ink" }],
  });
  const imported = (await inbox()).find(
    (r) => r.kind === "draft" && r.from === silver.handle,
  );
  expect(imported?.sourceId).toBe(source.id);
  expect(imported?.listener).toBeUndefined();
  if (!draft?.task) throw new Error("Expected an extracted task");
  await callOp(ctx(person), "task.approve", { id: draft.task });
  await callOp(agent, "task.update", {
    id: draft.task,
    title: "Order red paper",
  });
  const edit = (await inbox()).find(
    (r) => r.kind === "suggestion" && r.from === silver.handle,
  );
  expect(edit?.sourceId).toBe(source.id);
  expect(edit?.listener).toBeUndefined();
});

it.each(["silent", "stopped", "handover"])(
  "finishes a transcript across a listener restart (%s)",
  async (how) => {
    await next(first);
    await callOp(ctx(owner), "source.ingest", {
      kind: "transcript",
      title: "Notes",
      text: "Order red paper.",
    });
    const lease = await post(first, "next", { ...poll, wait: 10 });
    if (how === "handover") await next(second);
    if (how !== "silent")
      expect(
        (await post(first, `${lease.data.id}/failed`, { reason: "stopped" }))
          .status,
      ).toBe(200);
    if (how === "handover") expect((await next(first)).status).toBe(204);
    else {
      // Let the source worker recheck presence while the listener restarts.
      await new Promise((resolve) => setTimeout(resolve, 6000));
      if (how === "silent")
        await database.db.execute(
          sql`update ours_chore set lease_end=now()-interval '1 second'`,
        );
    }
    const agent = how === "handover" ? second : first;
    const again = await next(agent);
    expect(again.status).toBe(200);
    expect(again.data.id).not.toBe(lease.data.id);
    await answer(agent, again.data.id, {
      tasks: [{ title: "Order paper", evidence: "red paper" }],
      timeline: [],
    });
    await settle();
    expect(await database.db.select().from(s.source)).toMatchObject([
      { status: "ready" },
    ]);
    expect(await database.db.select().from(chore)).toMatchObject([
      { state: "done", agentId: agent.id, attempts: how === "silent" ? 2 : 1 },
    ]);
  },
  30_000,
);

it.each(["timeout", "changed"])(
  "reports %s when a personal job loses its listener or its original input",
  async (reason) => {
    await next(other);
    await callOp(ctx(person), "source.ingest", {
      kind: "transcript",
      title: "Notes",
      text: "Order red paper.",
    });
    const lease = await post(other, "next", { ...poll, wait: 10 });
    expect(lease.status).toBe(200);
    if (reason === "timeout") {
      await database.db.update(choreAgent).set({ seenAt: null });
      await database.db.execute(
        sql`update ours_chore set lease_end=now()-interval '1 second'`,
      );
    } else {
      await database.db.update(s.source).set({ title: "Revised notes" });
      expect(
        (await answer(other, lease.data.id, { tasks: [], timeline: [] }))
          .status,
      ).toBe(409);
    }
    await settle();
    expect(await database.db.select().from(chore)).toMatchObject([
      {
        state: reason === "timeout" ? "failed" : "obsolete",
        reason,
        attempts: 1,
      },
    ]);
  },
);

it("runs a meeting and a voice note through only the person's agent", async () => {
  await callOp(ctx(owner), "area.set", { area: "meetings", enabled: true });
  await pick(first, 0);
  await next(first);
  await next(other);
  const meeting = await callOp(ctx(person), "meeting.add", {
    title: "One to one",
    text: "We chose lime paper.",
  });
  const lease = await post(other, "next", { ...poll, wait: 10 });
  expect(lease.data.prompt).toContain("We chose lime paper.");
  expect((await next(first)).status).toBe(204);
  expect(
    (
      await answer(other, lease.data.id, {
        tasks: [],
        timeline: [],
        meeting: {
          decisions: [{ text: "Lime", evidence: "lime paper" }],
          open: [],
        },
      })
    ).data.state,
  ).toBe("done");
  await settle();
  expect(
    await database.db
      .select()
      .from(s.meeting)
      .where(eq(s.meeting.id, meeting.id)),
  ).toMatchObject([{ state: "ready", ownerId: person.id }]);
  expect(await callOp(ctx(person), "inbox.list", {})).toContainEqual(
    expect.objectContaining({ meetingId: meeting.id, listener: other.handle }),
  );
  const file = await storeFile(ctx(person), {
    name: "memo.webm",
    mime: "audio/webm;codecs=opus",
    data: Buffer.from([0x1a, 0x45, 0xdf, 0xa3]),
  });
  const task = await callOp(
    {
      ...ctx(person),
      transcriber: { transcribe: async () => "Buy blue paper." },
    },
    "source.voice",
    { fileId: file.id, assignee: null },
  );
  const voice = await post(other, "next", { ...poll, wait: 10 });
  expect(voice.data.tier).toBe("fast");
  expect(voice.data.prompt).toContain("Buy blue paper.");
  expect(
    (
      await answer(other, voice.data.id, {
        tasks: [{ title: "Buy paper", evidence: "blue paper" }],
        timeline: [],
      })
    ).data.state,
  ).toBe("done");
  await settle();
  expect(
    await database.db.select().from(s.task).where(eq(s.task.id, task.id)),
  ).toMatchObject([{ title: "Buy paper" }]);
});

it("recovers a personal answer after the original source worker disappeared", async () => {
  const { db } = database;
  await next(other);
  const [source] = await db
    .insert(s.source)
    .values({
      createdBy: person.id,
      kind: "slack",
      occurredAt: ctx(person).now.toISOString(),
      text: "Read the draft.",
      title: "Thread",
      meta: {
        processingAttempt: "retry",
        processingStartedAt: ctx(person).now.toISOString(),
      },
    })
    .returning();
  const { createExtractor } = await import(
    "../../../../packages/core/src/ai/index"
  );
  const initial = createExtractor(db).extract({
    source,
    uploader: person.handle,
    projects: [],
    actors: [],
    openTasks: [],
    recentDoneTasks: [],
  });
  const lease = await post(other, "next", { ...poll, wait: 10 });
  expect(
    (
      await answer(other, lease.data.id, {
        tasks: [{ title: "Read draft", evidence: "Read the draft" }],
        timeline: [],
      })
    ).status,
  ).toBe(200);
  await initial;
  // No finish() from this worker. The minute scan reconstructs its work.
  await resumeSources({ db });
  expect(await db.select().from(s.task)).toMatchObject([
    { title: "Read draft" },
  ]);
  expect(await db.select().from(chore)).toMatchObject([
    { state: "done", request: null, answer: null, attempts: 1 },
  ]);
});

it("prefers a live pick over the key, then refuses disabled and removed picks", async () => {
  const provider = new FakeAiProvider(testModels, async (p) =>
    textReply(JSON.stringify(supported), p.model),
  );
  registerAiProvider(() => provider);
  await pick(first, 0);
  await pick(second, 1);
  await next(first);
  await next(second);
  await night();
  expect(provider.calls).toHaveLength(0);
  const [a, b] = await Promise.all([next(first), next(second)]);
  expect(a.status).toBe(200);
  expect(b.status).toBe(204);
  await callOp(ctx(owner), "ai.chore_switch", {
    agent: first.handle,
    enabled: false,
  });
  expect((await answer(first, a.data.id, supported)).status).toBe(409);
  const lease = await next(second);
  await callOp(ctx(owner), "ai.chore_picks", { picks: [] });
  expect((await answer(second, lease.data.id, supported)).status).toBe(409);
  await resumeSources({ db: database.db });
  expect(provider.calls).toHaveLength(1);
});

it("routes both wiki suggestions and rejects an entry outside the Stand request", async () => {
  await pick(first, 0);
  await next(first);
  await pick(second, 1, "studio");
  await next(second);
  await callOp(ctx(owner), "group.project", {
    group: "Everyone",
    project: "studio",
    level: "edit",
    openToEveryone: true,
  });
  await callOp(ctx(owner), "doc.create", {
    slug: "planting",
    title: "Planting dates",
  });
  for (const day of [1, 2, 3]) {
    await callOp(
      { ...ctx(owner), now: new Date(+ctx(owner).now + day * 1000) },
      "doc.remember",
      { doc: "planting", text: `Plant on July ${day}.`, source: "Plan" },
    );
  }
  for (const [slug, title, standMd, project] of [
    ["kiln-hall-one", "Kiln in hall 1", "Electric, 1200 degrees.", "studio"],
    ["kiln-hall-two", "Kiln in hall 2", "Gas, bought in 2019.", "print"],
  ]) {
    await callOp(ctx(owner), "doc.create", {
      slug,
      title,
      standMd,
      project,
      kind: "entity",
    });
  }
  await callOp({ ...ctx(owner), via: "system" }, "sweep", {});
  await settle();
  const jobs = await database.db.select().from(chore);
  expect(jobs.map((r) => r.job).sort()).toEqual([
    "memory.merge",
    "memory.stand",
  ]);
  // Even the common parent doesn't qualify for a cross-project proposal.
  expect(jobs.find((r) => r.job === "memory.merge")?.projects).toHaveLength(2);
  expect((await next(second)).status).toBe(204);
  for (const _job of jobs) {
    const lease = await next(first);
    const input = JSON.parse(lease.data.prompt.split("\n")[1]);
    if (input.entries) {
      const proposal = {
        standMd: "Plant in July.",
        standSources: ["unrelated"],
        reason: "Plan",
      };
      expect((await answer(first, lease.data.id, proposal)).data.state).toBe(
        "again",
      );
      expect(
        (
          await answer(first, lease.data.id, {
            ...proposal,
            standSources: [input.entries[0].id],
          })
        ).data.state,
      ).toBe("done");
    } else {
      expect(input.secondary).toBeDefined();
      expect(
        (
          await answer(first, lease.data.id, {
            standMd: "Two kilns",
            reason: "Shared workshop",
          })
        ).data.state,
      ).toBe("done");
    }
  }
  const suggestions = await database.db.select().from(s.docSuggestion);
  expect(suggestions).toHaveLength(2);
  const [ai] = await database.db
    .select()
    .from(s.actor)
    .where(eq(s.actor.handle, "zack-ai"));
  expect(suggestions.every((r) => r.authorId === ai.id)).toBe(true);
  expect(suggestions.some((r) => !!r.mergeDocId)).toBe(true);
  expect(
    (await callOp(ctx(owner), "suggestion.preview", { doc: "planting" }))
      .suggestions,
  ).toMatchObject([{ author: ai.handle, listener: first.handle }]);
});

it("keeps one owner notice across new jobs while earlier checks still wait", async () => {
  await pick(first, 0);
  await night();
  const notices = () =>
    database.db
      .select()
      .from(s.inboxItem)
      .where(eq(s.inboxItem.kind, "notice"));
  const [notice] = await notices();
  expect(notice.actorId).toBe(owner.id);
  await callOp(ctx(owner), "inbox.clear", { id: notice.id, action: "read" });
  await callOp(ctx(owner), "doc.create", {
    slug: "ferry",
    title: "Ferry times",
    standMd: "Departs at noon.",
  });
  await callOp(ctx(owner), "doc.remember", {
    doc: "ferry",
    source: "New timetable",
    text: "Departs at 1pm.",
  });
  await callOp(
    { ...ctx(owner), via: "system", now: new Date("2026-10-03T12:00:00Z") },
    "sweep",
    {},
  );
  await settle();
  expect(await database.db.select().from(chore)).toHaveLength(2);
  expect(await notices()).toHaveLength(1);
});

it("waits for a busy pick even when its last poll was over two minutes ago", async () => {
  const { db } = database;
  const provider = new FakeAiProvider(testModels, async (p) =>
    textReply(JSON.stringify(supported), p.model),
  );
  registerAiProvider(() => provider);
  await pick(first, 0);
  await next(first);
  await callOp(ctx(owner), "doc.create", {
    slug: "garden",
    title: "Garden",
    standMd: "Open Monday.",
  });
  await callOp(ctx(owner), "doc.remember", {
    doc: "garden",
    source: "Hours",
    text: "Open Tuesday.",
  });
  await night();
  const lease = await next(first);
  expect((await next(first)).status).toBe(204);
  await db.execute(
    sql`update ours_chore_agent set seen_at=now()-interval '3 minutes'`,
  );
  await resumeSources({ db });
  expect(provider.calls).toHaveLength(0);
  expect((await answer(first, lease.data.id, supported)).data.state).toBe(
    "done",
  );
  // The next pass can run before the listener polls again.
  await resumeSources({ db });
  expect(provider.calls).toHaveLength(0);
  expect((await next(first)).status).toBe(200);
});

it("queues another transcript while the person's listener is working", async () => {
  const { db } = database;
  await next(other);
  const ingest = (text: string) =>
    callOp(ctx(person), "source.ingest", {
      kind: "transcript",
      title: text,
      text,
    });
  await ingest("Buy paper.");
  const lease = await post(other, "next", { ...poll, wait: 10 });
  await db.execute(
    sql`update ours_chore_agent set seen_at=now()-interval '3 minutes'`,
  );
  await ingest("Buy pencils.");
  await expect
    .poll(
      async () =>
        (await db.select().from(chore)).map((row) => row.state).sort(),
      { timeout: 5000 },
    )
    .toEqual(["leased", "waiting"]);
  const empty = { tasks: [], timeline: [] };
  expect((await answer(other, lease.data.id, empty)).data.state).toBe("done");
  const secondLease = await next(other);
  expect(secondLease.data.prompt).toContain("Buy pencils.");
  expect((await answer(other, secondLease.data.id, empty)).data.state).toBe(
    "done",
  );
  await settle();
  expect((await db.select().from(s.source)).map((row) => row.status)).toEqual([
    "ready",
    "ready",
  ]);
});

it("skips scheduled AI work without a key or an enabled pick", async () => {
  const { db } = database;
  await next(first);
  await night();
  expect(await db.select().from(chore)).toEqual([]);
  expect(
    await db.select().from(s.inboxItem).where(eq(s.inboxItem.kind, "notice")),
  ).toEqual([]);
  const result = await callOp(ctx(owner), "doc.upkeep", { force: true });
  expect(result.factCheck?.handedToAgents).toBe(1);
});

it("lets a manual run replace waiting checks but protects active leases", async () => {
  const { db } = database;
  await pick(first, 0);
  await night();
  expect(await db.select().from(chore)).toMatchObject([{ state: "waiting" }]);
  const force = () => callOp(ctx(owner), "doc.upkeep", { force: true });
  const lease = await next(first);
  await expect(force()).rejects.toMatchObject({ code: "conflict" });
  await post(first, `${lease.data.id}/failed`, { reason: "limit" });
  expect((await force()).factCheck?.handedToAgents).toBe(1);
  expect(await db.select().from(chore)).toMatchObject([
    { state: "obsolete", reason: "changed", request: null },
  ]);
});

it("credits the listener in history without using its correction as evidence", async () => {
  const { db } = database;
  await pick(first, 0);
  await next(first);
  await night();
  const lease = await next(first);
  const { ref } = JSON.parse(lease.data.prompt.split("\n")[1]).sources[0];
  const reason = "Invented explanation for opening hours";
  expect(
    (
      await answer(first, lease.data.id, {
        ...supported,
        verdict: "corrected",
        reason,
        ref,
        quote: "Open Tuesday.",
        passage: "Monday",
        replacement: "Tuesday",
      })
    ).data.state,
  ).toBe("done");
  const [suggestion] = await db.select().from(s.docSuggestion);
  const preview = await callOp(ctx(owner), "suggestion.preview", {
    doc: "confidential",
  });
  expect(preview.suggestions).toMatchObject([
    { author: "zack-ai", listener: first.handle },
  ]);
  const history = await callOp(ctx(owner), "history.list", {
    entityId: suggestion.id,
  });
  expect(history).toMatchObject([
    { actor: first.handle, after: { authorId: suggestion.authorId } },
  ]);
  await callOp(
    { ...ctx(owner), via: "system", now: new Date("2026-10-03T12:00:00Z") },
    "sweep",
    {},
  );
  for (const [readerLanguage, credit] of [
    ["en", "Zack AI with @blue"],
    ["de", "Zack AI mit @blue"],
  ] as const) {
    const inbox = await callOp(
      { ...ctx(owner), readerLanguage },
      "inbox.list",
      {},
    );
    const digest = inbox.find((row) => row.kind === "memory_digest");
    expect(digest?.digestSummary).toContain(credit);
    expect(
      digest?.digestLines?.find((line) => line.actionId === suggestion.id)
        ?.label,
    ).toContain(credit);
  }
  const events = await db
    .select()
    .from(s.event)
    .where(eq(s.event.op, "doc.upkeep"));
  expect(
    events.some(
      (e) =>
        e.actorId === first.id && e.changes.some((c) => c.id === suggestion.id),
    ),
  ).toBe(true);
  await callOp(ctx(owner), "suggestion.apply", { id: suggestion.id });
  const { factSources } = await import(
    "../../../../packages/core/src/ops/memory"
  );
  const [doc] = await db
    .select()
    .from(s.doc)
    .where(eq(s.doc.slug, "confidential"));
  expect(JSON.stringify(await factSources(ctx(owner), doc))).not.toContain(
    reason,
  );
});

it("accepts a personal answer after unrelated catalog edits", async () => {
  const { db } = database;
  await next(first);
  await callOp(ctx(owner), "task.create", {
    title: "Old title",
    confirmed: true,
  });
  await callOp(ctx(owner), "source.ingest", {
    kind: "transcript",
    title: "Notes",
    text: "Order red paper.",
  });
  const lease = await post(first, "next", { ...poll, wait: 10 });
  expect(lease.data.prompt).toContain("Old title");
  expect(lease.data.prompt).toContain("studio");
  await db.update(s.project).set({ statusText: "Changed status" });
  await db.update(s.task).set({ title: "New title" });
  expect(
    (await answer(first, lease.data.id, { tasks: [], timeline: [] })).status,
  ).toBe(200);
  await settle();
  expect(await db.select().from(s.source)).toMatchObject([{ status: "ready" }]);
});

it("still rejects a personal answer if a catalog task became hidden", async () => {
  const { db } = database;
  await next(other);
  await callOp(ctx(person), "task.create", {
    title: "Visible task",
    confirmed: true,
  });
  await callOp(ctx(person), "source.ingest", {
    kind: "transcript",
    title: "Notes",
    text: "Order red paper.",
  });
  const lease = await post(other, "next", { ...poll, wait: 10 });
  expect(lease.data.prompt).toContain("Visible task");
  const [hidden] = await db
    .select()
    .from(s.project)
    .where(eq(s.project.slug, "studio"));
  await db.update(s.task).set({ projectId: hidden.id });
  expect(
    (await answer(other, lease.data.id, { tasks: [], timeline: [] })).status,
  ).toBe(409);
  await settle();
  expect(await db.select().from(chore)).toMatchObject([
    { state: "failed", reason: "access" },
  ]);
});

it("does not take the global write lock to poll another agent's queue", async () => {
  await pick(first, 0);
  await night();
  const queries = await database.statements(async () => {
    expect((await next(second)).status).toBe(204);
  });
  expect(
    queries.filter((query) => query.includes("pg_advisory_xact_lock")),
  ).toEqual([]);
});

it("offers a wiki check to the next pick after two unusable answers", async () => {
  await pick(first, 0);
  await pick(second, 1);
  await next(first);
  await next(second);
  await night();
  const lease = await next(first);
  expect((await answer(first, lease.data.id, {})).data.state).toBe("again");
  expect((await answer(first, lease.data.id, {})).status).toBe(409);
  expect((await next(first)).status).toBe(204);
  const retry = await next(second);
  expect((await answer(second, retry.data.id, supported)).data.state).toBe(
    "done",
  );
});

it("pauses for an hour when the reported usage reset is stale", async () => {
  await pick(first, 0);
  await next(first);
  await night();
  const lease = await next(first);
  const start = Date.now();
  await post(first, `${lease.data.id}/failed`, {
    reason: "limit",
    until: new Date(start - 1000).toISOString(),
  });
  const [agent] = await database.db.select().from(choreAgent);
  const reset = Date.parse(agent.pauseUntil ?? "");
  expect(reset).toBeGreaterThanOrEqual(start + 3600_000);
  expect(reset).toBeLessThanOrEqual(Date.now() + 3600_000);
  await resumeSources({ db: database.db });
  const [notice] = await database.db
    .select()
    .from(s.inboxItem)
    .where(eq(s.inboxItem.kind, "notice"));
  expect(notice.meta?.notices).toContainEqual({ kind: "chores_paused" });
  expect((await next(first)).status).toBe(204);
});

it("ends the earlier long poll when the same agent polls again", async () => {
  const earlier = post(first, "next", { ...poll, wait: 10 });
  await expect
    .poll(async () => (await database.db.select().from(choreAgent)).length)
    .toBe(1);
  expect((await next(first)).status).toBe(204);
  expect((await earlier).data).toEqual({ idle: true, again: 10 });
}, 5000);
