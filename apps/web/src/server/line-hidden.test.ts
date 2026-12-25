import { type Actor, callOp, EventBus, schema } from "@zack/core";
import { inArray, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import * as w from "../../../../packages/core/test/hidden-projects/world";
import { chat, doorOf } from "./line-test";

/** A hidden project stays hidden for all that goes through the door. */
const state = vi.hoisted(() => ({ runtime: undefined as unknown }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));

const hidden = "quarzmond";
const bus = new EventBus();
const { post } = doorOf(() => ({ db: w.database.db, bus }));
let credential: string;
const chats = { fee: chat("700200100"), tom: chat("700200200") };

beforeAll(async () => {
  await w.createWorld();
  const { db } = w.database;
  state.runtime = { db, bus };
  const as = (actor: Actor) => ({ ...w.ctx(actor), now: new Date() });
  credential = (await callOp(as(w.boss), "line.credential", {})).secret;
  await post(credential, "bot", { username: "example_zack_bot" });
  for (const [actor, to] of [
    [w.founder, chats.fee],
    [w.tom, chats.tom],
  ] as const) {
    const { link } = await callOp(as(actor), "line.connect", {});
    const code = new URL(link).searchParams.get("start");
    const got = await post(credential, "link", { chat: to, code, name: "Me" });
    expect(got.status).toBe(200);
  }
  // Every task of both projects is planned, and one of each is Tom's:
  // assigned to them before the project was closed.
  await db.execute(sql`update task set planned_on = '2020-01-02'`);
  const titles = ["Call the bank quarzmond", "Call the bank kolibriwort"];
  await db
    .update(schema.task)
    .set({ assigneeId: w.tom.id })
    .where(inArray(schema.task.title, titles));
}, 300_000);
afterAll(() => w.database?.close());

const through = async (to: object) => ({
  today: await post(credential, "today", { chat: to }),
  cards: await post(credential, "cards", { chat: to }),
  agents: await post(credential, "agents", { chat: to }),
  settings: await post(credential, "settings", { chat: to }),
});

it("shows a member nothing of a project they may not see", async () => {
  const tom = await through(chats.tom);
  for (const [name, { status, data }] of Object.entries(tom)) {
    expect(status, name).toBe(200);
    expect(JSON.stringify(data), name).not.toContain(hidden);
  }
  expect(tom.today.data.tasks).toMatchObject([
    { title: "Call the bank kolibriwort" },
  ]);
  expect(tom.today.data.more).toBe(0);
  expect(tom.agents.data.agents).toEqual([]);
});

it("shows it to the member who may, so the word was there to find", async () => {
  const fee = await through(chats.fee);
  expect(JSON.stringify(fee.cards.data)).toContain(hidden);
});

it("lets nobody press a card of a project they may not see", async () => {
  const { cards } = await through(chats.fee);
  const rows = JSON.stringify(cards.data.rows);
  const pages = cards.data.pages as { suggestions: { id: string }[] }[];
  const ids = pages.flatMap(({ suggestions }) => suggestions.map((s) => s.id));
  expect(rows).toContain(hidden);
  expect(ids.length).toBeGreaterThan(0);
  for (const id of ids)
    for (const op of ["suggestion.apply", "suggestion.dismiss"]) {
      const got = await post(credential, "press", {
        chat: chats.tom,
        op,
        input: { id },
      });
      if (got.status === 200)
        // Only what Tom may see could be theirs to decide.
        expect(JSON.stringify(got.data)).not.toContain(hidden);
      else expect(JSON.stringify(got.error)).not.toContain(hidden);
    }
  const after = await through(chats.fee);
  const left = JSON.stringify(after.cards.data.pages);
  expect(left).toContain(hidden);
});
