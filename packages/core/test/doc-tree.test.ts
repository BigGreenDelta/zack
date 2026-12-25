import { randomUUID } from "node:crypto";
import { eq, sql } from "drizzle-orm";
import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  invokeOpWithEvents,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let robo: Actor;
let hours = 0;
const context = (actor = owner): OpContext => ({
  db: database.db,
  actor,
  via: actor.kind === "agent" ? "mcp" : "ui",
  // Hours apart: an agent may make only a few pages a day.
  now: new Date(Date.parse("2026-12-08T09:00:00Z") + ++hours * 3_600_000),
});
const op = <N extends OpName>(name: N, input: OpInput<N>, actor = owner) =>
  callOp(context(actor), name, input);
const move = async (input: OpInput<"doc.move">, actor = owner) => {
  const { data, events } = await invokeOpWithEvents(
    context(actor),
    "doc.move",
    input,
  );
  return { data: data as { pages: number }, event: events?.[0] ?? "", events };
};
const undo = (id: string, actor = owner) =>
  invokeOpWithEvents(context(actor), "history.revert", { id });
const project = (slug: string) => op("project.create", { slug, name: slug });
const page = (
  slug: string,
  more: Partial<OpInput<"doc.create">> = {},
  actor = owner,
) =>
  op(
    "doc.create",
    // An agent is stopped at a title much like another one.
    { slug, title: actor === owner ? slug : randomUUID(), ...more },
    actor,
  );

/** Project, parent, place and state of every page whose address starts so. */
const places = async (prefix: string) =>
  Object.fromEntries(
    (await op("doc.list", { archived: true, limit: 500 }))
      .filter(({ slug }) => slug.startsWith(prefix))
      .map(
        ({ slug, project, parentId, sort, draft, archivedAt, updatedAt }) => [
          slug,
          { project, parentId, sort, draft, archived: !!archivedAt, updatedAt },
        ],
      ),
  );
const projects = async (prefix: string) =>
  new Set(Object.values(await places(prefix)).map((row) => row.project));

/** A tree four deep, with an archived page and a draft in it. */
async function tree(prefix: string, slug: string | null) {
  await page(prefix, { project: slug });
  for (const [name, parent] of [
    ["a", ""],
    ["b", ""],
    ["a-1", "-a"],
    ["a-2", "-a"],
    ["a-1-x", "-a-1"],
    ["old", "-b"],
    ["old-x", "-old"],
  ])
    await page(`${prefix}-${name}`, { parent: `${prefix}${parent}` });
  await page(`${prefix}-draft`, { parent: `${prefix}-a-1-x` }, robo);
  await op("doc.archive", { slug: `${prefix}-old`, children: true });
  return places(prefix);
}

beforeAll(async () => {
  database = await createTestDb();
  [owner] = await database.db
    .insert(s.actor)
    .values({ kind: "human", role: "owner", handle: "olga", name: "Olga" })
    .returning();
  [robo] = await database.db
    .insert(s.actor)
    .values({ kind: "agent", ownerId: owner.id, handle: "robo", name: "Robo" })
    .returning();
  for (const slug of ["garden", "kitchen", "attic"]) await project(slug);
}, 60_000);
afterAll(() => database?.close());

it("takes every subpage along, and one undo brings all back", async () => {
  const before = await tree("ta", "garden");
  expect(Object.keys(before)).toHaveLength(9);
  await page("ta-target", { project: "kitchen" });
  const ways: OpInput<"doc.move">[] = [
    { slug: "ta", project: "kitchen" },
    { slug: "ta", parent: "ta-target" },
    { slug: "ta", after: "ta-target" },
    { slug: "ta", project: null },
  ];
  for (const input of ways) {
    const { data, event, events } = await move(input);
    expect(data.pages, JSON.stringify(input)).toBe(9);
    expect(events).toHaveLength(1);
    const after = await places("ta");
    delete after["ta-target"];
    const now = input.project === null ? null : "kitchen";
    for (const [slug, row] of Object.entries(after))
      if (slug !== "ta")
        expect(row, slug).toEqual({ ...before[slug], project: now });
    expect(after.ta.project).toBe(now);
    await undo(event);
    const back = await places("ta");
    delete back["ta-target"];
    expect(back).toEqual(before);
  }
});

it("goes from no project into one, and an undone move can be done again", async () => {
  const before = await tree("tb", null);
  const { event } = await move({ slug: "tb", project: "garden" });
  const moved = await places("tb");
  expect(await projects("tb")).toEqual(new Set(["garden"]));
  const undone = await undo(event);
  expect(await places("tb")).toEqual(before);
  await undo(undone.events?.[0] ?? "");
  expect(await places("tb")).toEqual(moved);
});

it("keeps one entry in the history, with the number of subpages", async () => {
  await tree("tc", "garden");
  const live: { op: string }[] = [];
  const { events } = await invokeOpWithEvents(
    {
      ...context(),
      bus: { publish: (some: { op: string }[]) => live.push(...some) } as never,
    },
    "doc.move",
    { slug: "tc", project: "kitchen" },
  );
  expect(live.filter((event) => event.op === "doc.move")).toHaveLength(1);
  const entries = (await op("history.list", { limit: 50 })).filter(
    ({ op, entityId }) =>
      op === "doc.move" && events?.includes(entityId) !== true,
  );
  expect(entries[0].after).toMatchObject({ slug: "tc", subpages: 8 });
  const [event] = await database.db
    .select()
    .from(s.event)
    .where(eq(s.event.id, events?.[0] ?? ""));
  // The texts of the subpages are not in it.
  expect(event.changes).toHaveLength(9);
  for (const change of event.changes.slice(1))
    expect(Object.keys(change.after ?? {}).sort()).toEqual(["id", "projectId"]);
});

it("undoes the move after a subpage was edited, added or deleted", async () => {
  await tree("td", "garden");
  const { event } = await move({ slug: "td", project: "kitchen" });
  await op("doc.update", { slug: "td-a", bodyMd: "Written later." });
  await page("td-new", { parent: "td-b" });
  await op("doc.delete", { slug: "td-old", children: true });
  await undo(event);
  expect(await projects("td")).toEqual(new Set(["garden"]));
  expect((await op("doc.get", { slug: "td-a" })).bodyMd).toBe("Written later.");
  expect(Object.keys(await places("td"))).toHaveLength(8);
});

it("does not undo the move once a subpage has left the tree", async () => {
  await tree("te", "garden");
  const { event } = await move({ slug: "te", project: "kitchen" });
  const { event: left } = await move({
    slug: "te-a",
    project: "attic",
    parent: null,
  });
  const before = await places("te");
  await expect(undo(event)).rejects.toMatchObject({ code: "conflict" });
  expect(await places("te")).toEqual(before);
  await undo(left);
  await undo(event);
  expect(await projects("te")).toEqual(new Set(["garden"]));
});

it("keeps links, pins, comments on the text, addresses and suggestions", async () => {
  await tree("tf", "garden");
  await op("doc.update", {
    slug: "tf-a",
    bodyMd: "See [B](/wiki/tf-b) and [[tf-a-1]].",
    aliases: ["former name"],
    fixed: true,
  });
  await op("doc.pin", { slug: "tf-a" });
  await op("doc.remember", {
    doc: "tf-a",
    text: "Decided on Monday.",
    source: "talk",
  } as OpInput<"doc.remember">);
  await op(
    "doc.update",
    { slug: "tf-a", standMd: "Proposed.", reason: "It is so." },
    robo,
  );
  const read = async () => {
    const doc = await op("doc.get", { slug: "tf-a" });
    return {
      ...doc,
      project: undefined,
      projectId: undefined,
    };
  };
  const before = await read();
  expect(before.links.length).toBeGreaterThan(0);
  await move({ slug: "tf", project: "kitchen" });
  expect(await read()).toEqual(before);
  expect(
    (
      await op("doc.get", { slug: "former-name" }).catch(() =>
        op("doc.get", { slug: "tf-a" }),
      )
    ).project,
  ).toBe("kitchen");
  expect(
    (await op("doc.backlinks", { slug: "tf-b" })).map(({ slug }) => slug),
  ).toEqual(["tf-a"]);
  // Moving is not an edit: an open editor saves on the base it has.
  await op("doc.update", {
    slug: "tf-a",
    bodyMd: "Saved.",
    expectedUpdatedAt: before.updatedAt,
  });
});

it("lets an agent take along its own drafts, nothing else", async () => {
  await page("tg", { project: "garden" }, robo);
  await page("tg-a", { parent: "tg" }, robo);
  await page("tg-b", { parent: "tg-a" }, robo);
  expect(
    (await move({ slug: "tg", project: "kitchen" }, robo)).data.pages,
  ).toBe(3);
  await page("tg-hers", { parent: "tg-b" });
  const before = await places("tg");
  await expect(
    move({ slug: "tg", project: "garden" }, robo),
  ).rejects.toMatchObject({ code: "forbidden" });
  expect(await places("tg")).toEqual(before);
  await tree("th", "garden");
  await expect(
    move({ slug: "th", project: "kitchen" }, robo),
  ).rejects.toMatchObject({ code: "forbidden" });
  expect(await projects("th")).toEqual(new Set(["garden"]));
});

it("says beforehand how many pages would move, and moves none", async () => {
  await tree("ti", "garden");
  const before = await places("ti");
  const { data, events } = await move({
    slug: "ti",
    project: "kitchen",
    dryRun: true,
  });
  expect(data).toMatchObject({ dryRun: true, pages: 9, readersChange: false });
  expect(events).toEqual([]);
  expect(await places("ti")).toEqual(before);
});

it("sends as many statements for 300 subpages as for 3", async () => {
  const sent = async (prefix: string, count: number) => {
    const root = await page(prefix, { project: "garden" });
    await database.db.execute(sql`insert into doc (slug, title, body_md, parent_id, project_id, updated_by, created_by)
      select ${prefix} || '-' || n, 'Page ' || n, 'See [one](/wiki/' || ${prefix}::text || '-1)', ${root.id}, ${root.projectId}, ${owner.id}, ${owner.id} from generate_series(1, ${count}::int) n`);
    let event = "";
    const there = await database.statements(async () => {
      event = (await move({ slug: prefix, project: "kitchen" })).event;
    });
    const back = await database.statements(() => undo(event));
    return [there.length, back.length];
  };
  expect(await sent("tk", 300)).toEqual(await sent("tj", 3));
});
