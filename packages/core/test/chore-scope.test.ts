import { afterAll, beforeAll, beforeEach, expect, it } from "vitest";
import { type Actor, callOp, schema as s } from "../src/index.ts";
import { realRules } from "./any-db.ts";

let database: Awaited<ReturnType<typeof realRules>>;
let owner: Actor, member: Actor;
const as = (actor: Actor) => ({
  db: database.db,
  actor,
  via: "ui" as const,
  now: new Date(),
});
const show = () => callOp(as(owner), "ai.chores", {});
const save = (picks: { agent: string; project: string | null }[]) =>
  callOp(as(owner), "ai.chore_picks", { picks });
const request = (projects: string[] | null) =>
  callOp(as(owner), "ai.chore_request", { agent: "finch", projects });
const decide = (id: string, allow = true, actor = member) =>
  callOp(as(actor), "ai.chore_decide", { id, allow });
const enabled = async (agent = "finch") =>
  (await show()).agents.find((a) => a.agent === agent)?.enabled;
const own = { agent: "wren", project: "workshop" };

beforeAll(async () => {
  database = await realRules();
  [owner, member] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "June", handle: "june" },
      { kind: "human", name: "May", handle: "may" },
    ])
    .returning();
  await callOp(as(owner), "agent.create", { handle: "wren" });
  await callOp(as(member), "agent.create", { handle: "finch" });
  for (const name of ["Workshop", "Studio", "Garden"]) {
    await callOp(as(owner), "project.create", {
      name,
      slug: name.toLowerCase(),
    });
  }
  await callOp(as(owner), "group.project", {
    group: "Everyone",
    project: "workshop",
    level: "edit",
    openToEveryone: true,
  });
});
beforeEach(async () => {
  await save([]);
  await callOp(as(owner), "ai.chore_switch", { agent: "wren", enabled: false });
  await callOp(as(member), "ai.chore_switch", {
    agent: "finch",
    enabled: false,
  });
});
afterAll(() => database.close());

it("saves my own offline agent and turns it on together, without a card", async () => {
  await expect(save([own, own])).rejects.toMatchObject({ code: "validation" });
  expect(await enabled("wren")).toBe(false);
  await save([own, { ...own, project: "studio" }]);
  expect((await show()).picks).toMatchObject([
    { ...own, enabled: true, online: false },
    { ...own, project: "studio", enabled: true },
  ]);
  expect(
    (await callOp(as(owner), "inbox.list", {})).filter(
      (i) => i.action === "chore-access",
    ),
  ).toEqual([]);
  await callOp(as(owner), "ai.chore_switch", { agent: "wren", enabled: false });
  await save([own]);
  expect(await enabled("wren")).toBe(false);
  await expect(
    callOp(as(owner), "ai.chore_request", { agent: "wren" }),
  ).rejects.toMatchObject({ code: "conflict" });
});

it("holds the requested order, skips deleted IDs and appends after later picks", async () => {
  await callOp(as(owner), "project.create", { name: "Ink", slug: "ink" });
  const projects = ["studio", "ink", "workshop"];
  const opened = await request(projects);
  expect(await request(projects)).toEqual(opened);
  await expect(request(null)).rejects.toMatchObject({ code: "conflict" });
  expect((await show()).requests).toContainEqual(
    expect.objectContaining({ id: opened.id, state: "requested" }),
  );
  const card = (await callOp(as(member), "inbox.list", {})).find(
    (i) => i.id === opened.cardId,
  );
  expect(card?.meta?.selected).toBe(true);
  expect(card?.meta?.projects).toBeUndefined();
  expect(card?.title).not.toContain("Studio");
  await save([own]);
  await callOp(as(owner), "project.delete", { slug: "ink" });
  await callOp(as(owner), "project.create", { name: "New Ink", slug: "ink" });
  expect((await decide(opened.id)).state).toBe("allowed");
  expect((await show()).picks).toMatchObject([
    { ...own, position: 0 },
    { agent: "finch", project: "studio", position: 1, enabled: true },
    { agent: "finch", project: "workshop", position: 2, enabled: true },
  ]);
  await expect(decide(opened.id)).rejects.toMatchObject({ code: "conflict" });
});

it("never widens a deleted last project to Everything", async () => {
  await callOp(as(owner), "project.create", { name: "Clay", slug: "clay" });
  const { id } = await request(["clay"]);
  await callOp(as(owner), "project.delete", { slug: "clay" });
  await decide(id);
  expect(await enabled()).toBe(true);
  expect((await show()).picks).toEqual([]);
});

it("lets only the recipient allow, supports cancellation and keeps decline harmless", async () => {
  const opened = await request(["workshop"]);
  const inbox = () => callOp(as(member), "inbox.list", {});
  expect(
    (await inbox()).find((i) => i.id === opened.cardId)?.meta?.projects,
  ).toHaveLength(1);
  await expect(decide(opened.id, true, owner)).rejects.toMatchObject({
    code: "conflict",
  });
  expect((await decide(opened.id, false, owner)).state).toBe("cancelled");
  expect((await inbox()).some((i) => i.id === opened.cardId)).toBe(false);
  await expect(decide(opened.id)).rejects.toMatchObject({ code: "conflict" });
  expect((await decide((await request(null)).id, false)).state).toBe(
    "declined",
  );
  expect(await enabled()).toBe(false);
  expect((await show()).picks).toEqual([]);
  await decide((await request(null)).id);
  expect((await show()).picks).toMatchObject([
    { agent: "finch", project: null, enabled: true },
  ]);
});

it("preserves the owner's manual choice while the card is open", async () => {
  const { id } = await request(["studio", "garden"]);
  await callOp(as(member), "ai.chore_switch", {
    agent: "finch",
    enabled: true,
  });
  const manual = { agent: "finch", project: "garden" };
  await save([manual, own]);
  await decide(id);
  expect((await show()).picks).toMatchObject([manual, own]);
});
