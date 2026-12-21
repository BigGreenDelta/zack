import { createHash } from "node:crypto";
import { callOp, schema } from "@zack/core";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { teamSkill } from "./team-skills.server";

vi.mock("./code-worker.server", () => ({ executeInWorker: vi.fn() }));
vi.mock("./runtime.server", () => ({ getRuntime: async () => database }));
vi.mock("./auth.server", () => ({
  getAuth: async () => ({}),
  sessionIdentity: async (headers: Headers) =>
    headers.get("cookie") === "session=test" ? { actor } : null,
}));

let database: Awaited<ReturnType<typeof createTestDb>>;
let actor: typeof schema.actor.$inferSelect;
const origin = "http://localhost:4310";
const token = `zk_${"t".repeat(43)}`;
const bearer = { authorization: `Bearer ${token}` };
const get = (path: string, headers: HeadersInit = {}) =>
  teamSkill(new Request(`${origin}/skills/team/${path}`, { headers }), path);
const ctx = () => ({
  db: database.db,
  actor,
  via: "api" as const,
  now: new Date(),
});
beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  database = await createTestDb();
  const { db } = database;
  await enableTestAreas(db);
  [actor] = await db
    .insert(schema.actor)
    .values({ kind: "human", role: "owner", handle: "tester", name: "Tester" })
    .returning();
  await db.insert(schema.apiToken).values({
    actorId: actor.id,
    name: "test",
    prefix: token.slice(0, 15),
    tokenHash: createHash("sha256").update(token).digest("hex"),
  });
  const authors = { createdBy: actor.id, updatedBy: actor.id };
  const [book] = await db
    .insert(schema.doc)
    .values([
      {
        ...authors,
        slug: "billing",
        title: "Billing",
        kind: "playbook",
        playbook: {
          purpose: "Verify totals",
          whenToUse: "Checking invoices",
          requires: ["Amount"],
          steps: [{ title: "Compare [[rates]] and [[expired]]" }],
        },
      },
      { ...authors, slug: "rates", title: "Rates", standMd: "Published rates" },
      {
        ...authors,
        slug: "expired",
        title: "Old rates",
        archivedAt: new Date().toISOString(),
      },
    ])
    .returning();
  await db.insert(schema.docEntry).values({
    docId: book.id,
    actorId: actor.id,
    at: new Date().toISOString(),
    text: "Case-specific exception",
    source: "Test case",
  });
}, 30000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

it("discovers and reads a team skill through existing docs operations", async () => {
  expect(await callOp(ctx(), "docs.list", {})).toContainEqual({
    section: "teamSkills",
    name: "team/billing",
    title: "Billing",
  });
  expect(
    (await callOp(ctx(), "docs.get", { name: "team/billing" })).markdown,
  ).toContain("Verify totals");
  expect(
    (await callOp(ctx(), "docs.get", { name: "team/billing/references/rates" }))
      .markdown,
  ).toContain("Published rates");
  await expect(
    callOp(ctx(), "docs.get", { name: "team/billing/references/expired" }),
  ).rejects.toMatchObject({ code: "not_found" });
});
it.each(["manifest.json", "billing/SKILL.md", "billing/references/rates.md"])(
  "requires sign-in for %s",
  async (path) => {
    expect((await get(path)).status).toBe(401);
    expect(
      (
        await get(path, {
          authorization: `Bearer zk_${"x".repeat(43)}`,
          cookie: "session=test",
        })
      ).status,
    ).toBe(401);
  },
);
it("serves private, uncached files with API tokens and browser sessions", async () => {
  const response = await get("manifest.json", bearer);
  expect(response.status).toBe(200);
  expect(response.headers.get("cache-control")).toContain("no-store");
  expect((await response.json()).skills).toMatchObject([
    { slug: "billing", files: ["SKILL.md", "references/rates.md"] },
  ]);
  const skill = await get("billing/SKILL.md", { cookie: "session=test" });
  expect(skill.status).toBe(200);
  const markdown = await skill.text();
  expect(markdown).toContain("references/rates.md");
  expect(markdown).not.toContain("Case-specific exception");
  expect(
    await (await get("billing/references/rates.md", bearer)).text(),
  ).toContain("Published rates");
});
it.each([
  "../billing/SKILL.md",
  "billing/references/../../secret.md",
  "billing/references/%2e%2e.md",
  "billing/references/expired.md",
])("rejects %s", async (path) => {
  expect((await get(path, bearer)).status).toBe(404);
});

it("respects a disabled Wiki in discovery and HTTP reads", async () => {
  await database.db.update(schema.workspaceArea).set({ enabled: false });
  try {
    expect(await callOp(ctx(), "docs.list", {})).not.toContainEqual(
      expect.objectContaining({ section: "teamSkills" }),
    );
    expect((await get("manifest.json", bearer)).status).toBe(403);
    expect((await get("billing/SKILL.md", bearer)).status).toBe(403);
  } finally {
    await enableTestAreas(database.db);
  }
});
