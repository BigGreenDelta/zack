import { type Actor, callOp, schema as s } from "@zack/core";
import { eq } from "drizzle-orm";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { registerAiProvider } from "../../../../packages/core/src/ai/provider";
import { resumeWiki } from "../../../../packages/core/src/chores/wiki";
import { chore } from "../../../../packages/core/src/db/schema-ours";
import { realRules } from "../../../../packages/core/test/any-db";
import { createChoreHandler } from "./chores.server";

let database: Awaited<ReturnType<typeof realRules>>;
let owner: Actor, a: Actor, b: Actor;
const tokens = new Map<string, string>();
const pending: Promise<void>[] = [];
const ctx = (actor = owner) => ({
  db: database.db,
  actor,
  via: "ui" as const,
  now: new Date(),
  background: (job: Promise<void>) => pending.push(job),
});
const at = (time: string) => vi.setSystemTime(new Date(`2026-10-02T${time}Z`));
const server = () => createChoreHandler(async () => ({ db: database.db }));
let door = server();
async function post(actor: Actor, path: string, body: unknown, round?: number) {
  const response = await door(
    new Request(`https://example.test/api/v1/chores/${path}`, {
      method: "POST",
      headers: {
        authorization: `Bearer ${tokens.get(actor.id)}`,
        "content-type": "application/json",
        ...(round && { "x-zack-chore-round": String(round) }),
      },
      body: JSON.stringify(body),
    }),
    path,
  );
  return response.status === 200 ? response.json() : response.status;
}
const next = (actor: Actor) => post(actor, "next", { programs: ["claude"] });
const picks = (...actors: Actor[]) =>
  callOp(ctx(), "ai.chore_picks", {
    picks: actors.map((actor) => ({ agent: actor.handle, project: null })),
  });
const rows = () => database.db.select().from(chore);
/** What the history says about ended chores, newest first. */
const told = async (actor = owner, via: "ui" | "api" = "ui") =>
  (await callOp({ ...ctx(actor), via }, "history.list", {})).flatMap(
    ({ chore, actor, undoable }) =>
      chore ? [{ ...chore, actor, undoable }] : [],
  );
async function sweep() {
  await callOp({ ...ctx(), via: "system" }, "sweep", {});
  while (pending.length) await pending.shift();
}
async function queue(names = ["Kiln in hall"], project?: string) {
  for (const name of names)
    for (const n of [1, 2])
      await callOp(ctx(), "doc.create", {
        slug: `${name.toLowerCase().replaceAll(" ", "-")}-${n}`,
        title: `${name} ${n}`,
        project,
        standMd: `Installed in 202${n}.`,
        kind: "entity",
      });
  await sweep();
  expect((await rows()).map((row) => row.job)).toEqual(
    names.map(() => "memory.merge"),
  );
}
const invalid = {
  text: JSON.stringify({ standMd: "Draft", reason: "private".repeat(60) }),
};
const valid = {
  text: JSON.stringify({ standMd: null, reason: "Different machines." }),
};

beforeEach(async () => {
  database = await realRules();
  registerAiProvider(() => undefined);
  vi.useFakeTimers({ toFake: ["Date"] });
  at("02:00:00");
  [owner] = await database.db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", name: "Ada", handle: "ada" })
    .returning();
  [a, b] = await database.db
    .insert(s.actor)
    .values(
      ["blue", "red"].map((handle) => ({
        kind: "agent" as const,
        ownerId: owner.id,
        handle,
        name: handle,
      })),
    )
    .returning();
  for (const actor of [a, b]) {
    const token = await callOp(ctx(), "token.create", {
      actor: actor.handle,
      name: "Listener",
    });
    tokens.set(actor.id, token.token);
  }
  await picks(a, b);
});
afterEach(async () => {
  vi.useRealTimers();
  registerAiProvider(undefined);
  await database.close();
  tokens.clear();
});

it("finishes three checks across a handover, restart and lost correction response", async () => {
  await queue([
    "Kiln in hall",
    "Shipping labels for room",
    "Storage cabinet number",
  ]);
  at("02:03:51");
  const expired = await next(a);
  at("02:08:52");
  const held = await next(a);
  expect(held.id).not.toBe(expired.id);
  at("02:09:57");
  const first = await next(b);
  at("02:10:27");
  expect(await post(a, `${held.id}/failed`, { reason: "stopped" })).toEqual({
    state: "done",
  });
  expect(await post(a, `${held.id}/answer`, valid)).toBe(409);
  const path = `${first.id}/answer`;
  const note = await post(b, path, invalid, 1);
  expect(note.note).toMatch(/reason.*300/);
  expect(note.note).not.toContain("private");
  at("02:11:56");
  door = server();
  await resumeWiki(database.db);
  at("02:12:22");
  expect(await post(b, path, invalid, 1)).toEqual(note);
  expect(await post(b, path, valid, 2)).toEqual({ state: "done" });
  for (const time of ["02:12:45", "02:13:10"]) {
    at(time);
    const lease = await next(b);
    expect(await post(b, `${lease.id}/answer`, valid)).toEqual({
      state: "done",
    });
  }
  const finished = await rows();
  expect(finished.map((r) => r.state)).toEqual(["done", "done", "done"]);
  expect(finished.map((r) => r.attempts).sort()).toEqual([1, 1, 2]);
  expect(finished.every((r) => r.agentId === b.id && !r.request)).toBe(true);
});

it("returns live leases on switch or scope removal and counts a dead computer", async () => {
  await queue();
  const first = await next(a);
  await callOp(ctx(), "ai.chore_switch", { agent: a.handle, enabled: false });
  expect(await rows()).toMatchObject([{ state: "waiting", attempts: 0 }]);
  const second = await next(b);
  await picks(a);
  expect(await rows()).toMatchObject([{ state: "waiting", attempts: 0 }]);
  expect(await post(a, `${first.id}/answer`, valid)).toBe(409);
  expect(await post(b, `${second.id}/answer`, valid)).toBe(409);
  await picks(a, b);
  await next(b);
  at("02:05:01");
  await resumeWiki(database.db);
  expect(await rows()).toMatchObject([{ state: "waiting", attempts: 1 }]);
});

it("charges stops only after the first day and ends a restart loop", async () => {
  await queue();
  await database.db.update(chore).set({ createdAt: new Date().toISOString() });
  const stop = async () => {
    const lease = await next(a);
    expect(await post(a, `${lease.id}/failed`, { reason: "stopped" })).toEqual({
      state: "done",
    });
  };
  vi.setSystemTime(new Date("2026-10-03T02:00:00Z"));
  await stop();
  expect(await rows()).toMatchObject([{ state: "waiting", attempts: 0 }]);
  vi.setSystemTime(new Date("2026-10-03T02:00:01Z"));
  for (let i = 0; i < 3; i++) await stop();
  expect(await rows()).toMatchObject([
    { state: "failed", attempts: 3, reason: "timeout", request: null },
  ]);
  expect(await next(a)).toBe(204);
});

async function exhaust(reason: "program" | "timeout" | "format") {
  for (let count = 1; count <= 3; count++) {
    const lease = await next(a);
    if (reason === "format") {
      const path = `${lease.id}/answer`;
      expect(await post(a, path, invalid)).toMatchObject({ state: "again" });
      expect(await post(a, path, invalid)).toBe(409);
    } else
      expect(await post(a, `${lease.id}/failed`, { reason })).toEqual({
        state: "done",
      });
  }
}
it.each(["program", "timeout", "format"] as const)(
  "keeps only the %s code and try count on failure",
  async (reason) => {
    await queue();
    await exhaust(reason);
    expect(await rows()).toMatchObject([
      { state: "failed", attempts: 3, reason, request: null, answer: null },
    ]);
    expect((await callOp(ctx(), "ai.chores", {})).work).toEqual([]);
    const entries = await told();
    expect(entries).toMatchObject([
      {
        job: "memory.merge",
        failed: true,
        reason,
        tries: 3,
        actor: a.handle,
        title: null,
        undoable: false,
        pages: [{ slug: "kiln-in-hall-1" }, { slug: "kiln-in-hall-2" }],
      },
    ]);
    expect(JSON.stringify(entries)).not.toContain("private");
  },
);
it("discards a changed page without reporting a failure", async () => {
  await queue();
  const lease = await next(a);
  at("02:01:00");
  await database.db.update(s.doc).set({ updatedAt: new Date().toISOString() });
  expect(await post(a, `${lease.id}/answer`, valid)).toBe(409);
  expect(await rows()).toMatchObject([
    { state: "obsolete", reason: "changed", request: null },
  ]);
});

it("retires a pair when its pages no longer have the same readers", async () => {
  await callOp(ctx(), "project.create", { slug: "print", name: "Print" });
  await queue();
  const lease = await next(a);
  const [project] = await database.db.select().from(s.project);
  await database.db
    .update(s.doc)
    .set({ projectId: project.id })
    .where(eq(s.doc.slug, "kiln-in-hall-2"));
  expect(await post(a, `${lease.id}/answer`, valid)).toBe(409);
  expect(await rows()).toMatchObject([
    { state: "obsolete", reason: "changed", request: null },
  ]);
  // Not done and not failed: nobody needs to read about it.
  expect(await told()).toEqual([]);
});

it("records loss of access on the last try without using the answer", async () => {
  await callOp(ctx(), "project.create", { slug: "print", name: "Print" });
  await queue(undefined, "print");
  for (let i = 0; i < 2; i++) {
    const lease = await next(a);
    await post(a, `${lease.id}/failed`, { reason: "program" });
  }
  const last = await next(a);
  await callOp(ctx(), "access.limit", { agent: a.handle, projects: [] });
  expect(await post(a, `${last.id}/answer`, valid)).toBe(409);
  expect(await rows()).toMatchObject([
    { state: "failed", reason: "access", request: null, attempts: 3 },
  ]);
});

it("reconsiders failed pairs the following night without a manual retry", async () => {
  await queue();
  await exhaust("format");
  vi.setSystemTime(new Date("2026-10-03T02:00:00Z"));
  await sweep();
  const jobs = await rows();
  expect(jobs.map((r) => r.state).sort()).toEqual(["failed", "waiting"]);
  expect(await told()).toMatchObject([{ failed: true, retryId: null }]);
  expect(jobs[0].subject).toMatchObject({ kind: "wiki" });
  expect(jobs[1].subject).toMatchObject({ kind: "wiki" });
  if (jobs[0].subject.kind === "wiki" && jobs[1].subject.kind === "wiki")
    expect(jobs[0].subject.pages).toEqual(jobs[1].subject.pages);
});

it("lets only the owner retry a failed check once from the current pages", async () => {
  await queue();
  await exhaust("program");
  const [old] = await rows();
  expect(await told()).toMatchObject([{ failed: true, retryId: old.id }]);
  // Only a person in the app starts it again.
  expect(await told(owner, "api")).toMatchObject([{ retryId: null }]);
  const [member] = await database.db
    .insert(s.actor)
    .values({ kind: "human", name: "May", handle: "may" })
    .returning();
  expect(await told(member)).toEqual([]);
  for (const actor of [a, member])
    await expect(
      callOp(ctx(actor), "ai.chore_retry", { id: old.id }),
    ).rejects.toMatchObject({ code: "forbidden" });
  await expect(
    callOp({ ...ctx(), via: "api" }, "ai.chore_retry", { id: old.id }),
  ).rejects.toMatchObject({ code: "forbidden" });
  at("02:04:00");
  await callOp(ctx(), "doc.update", {
    slug: "kiln-in-hall-1",
    standMd: "Now electric.",
  });
  const retry = () => callOp(ctx(), "ai.chore_retry", { id: old.id });
  expect(await retry()).toEqual({ queued: true });
  while (pending.length) await pending.shift();
  expect(await retry()).toEqual({ queued: false });
  expect(await rows()).toHaveLength(2);
  const lease = await next(a);
  expect(lease.prompt).toContain("Now electric.");
  expect(lease.prompt).not.toContain("Installed in 2021.");
  expect(await post(a, `${lease.id}/answer`, valid)).toEqual({ state: "done" });
  expect(await told()).toMatchObject([
    { failed: false, reason: null, tries: 4, retryId: null },
    { failed: true, tries: 3, retryId: null },
  ]);
});

it.each(["memory.check", "memory.stand"])(
  "rebuilds %s with current entries and leaves the night totals alone",
  async (job) => {
    await callOp(ctx(), "doc.create", {
      slug: "hours",
      title: "Opening hours",
      standMd: job === "memory.check" ? "Open Monday." : undefined,
    });
    const remember = (text: string) =>
      callOp(ctx(), "doc.remember", { doc: "hours", text, source: "Schedule" });
    for (let n = 1; n <= (job === "memory.check" ? 1 : 3); n++) {
      at(`02:00:0${n}`);
      await remember(`Open on day ${n}.`);
    }
    await sweep();
    expect(await rows()).toMatchObject([{ job }]);
    await exhaust("program");
    const [old] = await rows();
    at("02:05:00");
    await remember("Open Saturday.");
    const summary = async () =>
      (await database.db.select().from(s.memoryUpkeepRun))[0].summary;
    const before = await summary();
    expect(await callOp(ctx(), "ai.chore_retry", { id: old.id })).toEqual({
      queued: true,
    });
    while (pending.length) await pending.shift();
    const lease = await next(a);
    expect(lease.prompt).toContain("Open Saturday.");
    const data = JSON.parse(lease.prompt.split("\n")[1]);
    const answer =
      job === "memory.check"
        ? {
            verdict: "supported",
            passage: null,
            replacement: null,
            ref: null,
            quote: null,
            reason: "Confirmed.",
            unsupported: null,
          }
        : {
            standMd: "Open Saturday.",
            standSources: [data.entries[0].id],
            reason: "New hours.",
          };
    expect(
      await post(a, `${lease.id}/answer`, { text: JSON.stringify(answer) }),
    ).toEqual({ state: "done" });
    expect((await rows()).find((r) => r.retryOf === old.id)?.state).toBe(
      "done",
    );
    expect(await summary()).toEqual(before);
  },
);
