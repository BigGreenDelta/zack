import { randomUUID } from "node:crypto";
import { afterAll, beforeAll, expect, it } from "vitest";
import { createTestDb } from "../src/db/testing.ts";
import {
  type Actor,
  callOp,
  type OpContext,
  type OpInput,
  type OpName,
  schema as s,
} from "../src/index.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor;
let other: Actor;
let second = 0;
const context = (actor = owner): OpContext => ({
  db: database.db,
  actor,
  via: "ui",
  now: new Date(Date.parse("2026-12-08T09:00:00Z") + ++second * 1000),
});
const op = <N extends OpName>(name: N, input: OpInput<N>, actor = owner) =>
  callOp(context(actor), name, input);
const tree = (input: OpInput<"doc.tree"> = {}, actor = owner) =>
  op("doc.tree", input, actor);

/** 1,400 pages, six levels deep: page 3 to 5 are below page 0, and so on. */
const total = 1400;
const ids = Array.from({ length: total }, () => randomUUID());

beforeAll(async () => {
  database = await createTestDb();
  [owner, other] = await database.db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", handle: "lea", name: "Lea" },
      { kind: "human", handle: "tom", name: "Tom" },
    ])
    .returning();
  await op("project.create", { slug: "field-notes", name: "Field notes" });
  await op("project.create", { slug: "archive-box", name: "Archive box" });
  const [project] = await database.db.query.project.findMany({
    where: (row, { eq }) => eq(row.slug, "field-notes"),
  });
  await database.db.insert(s.doc).values(
    ids.map((id, i) => ({
      id,
      slug: `p-${i}`,
      title: `Page ${String((i * 577) % total).padStart(4, "0")}`,
      projectId: project.id,
      parentId: i < 3 ? null : ids[Math.floor(i / 3) - 1],
      createdBy: owner.id,
      updatedBy: owner.id,
    })),
  );
}, 60_000);
afterAll(() => database.close());

it("gives every page with its parent, without text", async () => {
  const { pages, changed, gone } = await tree();
  expect([changed, gone]).toEqual([null, null]);
  expect(pages).toHaveLength(total);
  const byId = new Map(pages?.map((page) => [page.id, page]));
  const depth = (id: string | null): number =>
    id ? 1 + depth(byId.get(id)?.parentId ?? null) : 0;
  expect(Math.max(...ids.map(depth))).toBeGreaterThanOrEqual(6);
  expect(
    pages?.filter(({ parentId }) => parentId && !byId.has(parentId)),
  ).toEqual([]);
  expect(Object.keys(pages?.[0] ?? {})).not.toContain("bodyMd");
  // In the order of doc.list.
  const list = await op("doc.list", { limit: 500 });
  expect(pages?.slice(0, 500).map(({ id }) => id)).toEqual(
    list.map(({ id }) => id),
  );
});

it("sends only what changed since the list one has", async () => {
  const first = await tree();
  const known = first.stamp;
  expect(await tree({ known })).toEqual({
    stamp: known,
    pages: null,
    changed: [],
    gone: [],
  });
  await op("doc.update", { slug: "p-1390", title: "Aaa first" });
  await op("doc.create", { slug: "p-new", title: "Zzz last", bodyMd: "" });
  await op("doc.archive", { slug: "p-1391" });
  const next = await tree({ known });
  expect(next.pages).toBe(null);
  expect(next.gone).toEqual([ids[1391]]);
  expect(next.changed?.map(({ slug }) => slug)).toEqual(["p-1390", "p-new"]);
  expect(next.changed?.[0].after).toBe(null);
  // A stamp of somebody else, or one never handed out, gets the whole list.
  expect((await tree({ known }, other)).pages).toHaveLength(total);
  expect((await tree({ known: "never" })).pages).toHaveLength(total);
});

it("sends a list that changed as a whole once", async () => {
  const { stamp: known } = await tree();
  for (const slug of ["p-0", "p-1", "p-2"])
    await op("doc.move", { slug, parent: null, project: "archive-box" });
  const moved = await tree({ known });
  expect(moved.pages).toHaveLength(total);
  expect(
    moved.pages?.filter(({ project }) => project === "archive-box").length,
  ).toBe(total - 1);
  expect(await tree({ known: moved.stamp })).toMatchObject({
    pages: null,
    changed: [],
  });
});

it("has the archived pages and the resting ones apart, however many", async () => {
  await op("doc.archive", { slug: "p-0", children: true });
  const { pages } = await tree({ show: "archived" });
  expect(pages?.length).toBeGreaterThan(450);
  expect(pages?.every(({ archivedAt }) => archivedAt)).toBe(true);
  expect((await tree({ show: "resting" })).pages).toEqual([]);
  await op("doc.create", { slug: "p-draft", title: "A draft", bodyMd: "" });
  await database.db
    .update(s.doc)
    .set({ draft: true })
    .where((await import("drizzle-orm")).eq(s.doc.slug, "p-draft"));
  expect(
    (await tree({ show: "resting" })).pages?.map(({ slug }) => slug),
  ).toEqual(["p-draft"]);
});
