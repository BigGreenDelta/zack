import { type Actor, callOp, schema as s } from "@zack/core";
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
async function sweep() {
  await callOp({ ...ctx(), via: "system" }, "sweep", {});
  while (pending.length) await pending.shift();
}
async function queue(names = ["Kiln in hall"]) {
  for (const name of names)
    for (const n of [1, 2])
      await callOp(ctx(), "doc.create", {
        slug: `${name.toLowerCase().replaceAll(" ", "-")}-${n}`,
        title: `${name} ${n}`,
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
