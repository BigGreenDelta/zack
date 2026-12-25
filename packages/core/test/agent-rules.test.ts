import { afterAll, beforeAll, expect, it } from "vitest";
import { withAgentRules } from "../src/agent-rules.ts";
import { createTestDb } from "../src/db/testing.ts";
import { type Actor, callOp, type OpContext, schema } from "../src/index.ts";
import { manualBytes } from "../src/manual.ts";
import { formatResult } from "../src/output.ts";

let database: Awaited<ReturnType<typeof createTestDb>>;
let boss: Actor;
let member: Actor;
let agent: Actor;
let step = 0;
const as = (actor: Actor, more: Partial<OpContext> = {}): OpContext => ({
  db: database.db,
  actor,
  now: new Date(Date.parse("2026-12-10T10:00:00Z") + step++ * 1000),
  via: actor.kind === "agent" ? "mcp" : "ui",
  tz: "UTC",
  ...more,
});
beforeAll(async () => {
  database = await createTestDb();
  const add = async (values: typeof schema.actor.$inferInsert) =>
    (await database.db.insert(schema.actor).values(values).returning())[0];
  boss = await add({
    kind: "human",
    role: "owner",
    name: "Mara",
    handle: "mara",
  });
  member = await add({ kind: "human", name: "Toni", handle: "toni" });
  agent = await add({
    kind: "agent",
    name: "Takt",
    handle: "takt",
    ownerId: boss.id,
  });
});
afterAll(() => database.close());

const prime = (input = {}) => callOp(as(agent), "prime", input);
const set = (text: string, ctx = as(boss)) =>
  callOp(ctx, "agent.rules", { text });
const current = async () => (await callOp(as(boss), "agent.rules", {})).text;
const history = () =>
  callOp(as(boss), "history.list", { entity: "workspace_settings" });
const forbidden = { code: "forbidden" };

it("is empty at first and then changes nothing for an agent", async () => {
  expect(await current()).toBe("");
  const brief = await prime();
  expect(brief).not.toHaveProperty("workspaceRules");
  expect(formatResult("prime", brief)).not.toContain("Rules of this workspace");
});

it("reaches agents beside the manual, under its own heading", async () => {
  await set("\r\nWrite dates as **2026-12-10**.\r\nAsk before a release.\n");
  const brief = await prime();
  expect(brief.workspaceRules).toMatch(
    /^## Rules of this workspace, set by its owner\n.+\n\nWrite dates as \*\*2026-12-10\*\*\.\nAsk before a release\.$/,
  );
  expect("manual" in brief && brief.manual).not.toContain("Ask before");
  for (const compact of [true, false]) {
    const text = formatResult("prime", brief, { compact });
    expect(text.indexOf("## Rules of this workspace")).toBeGreaterThan(
      text.indexOf("## How to judge"),
    );
  }
  // A brief in the middle of a session comes without the manual and these.
  expect(await prime({ topic: "release" })).not.toHaveProperty(
    "workspaceRules",
  );
  // People get no manual either.
  expect(await callOp(as(boss), "prime", {})).not.toHaveProperty(
    "workspaceRules",
  );
});

it("reaches an agent with projects of its own", async () => {
  await callOp(as(boss), "access.limit", { agent: "takt", projects: [] });
  expect((await prime()).workspaceRules).toContain("Ask before a release.");
  await callOp(as(boss), "access.limit", { agent: "takt", projects: null });
});

it("takes up to 4,000 characters and leaves the manual its size", async () => {
  await expect(set("x".repeat(4001))).rejects.toMatchObject({
    code: "validation",
  });
  const before = await current();
  await set("ü".repeat(4000));
  const brief = await prime();
  expect(brief.workspaceRules).toContain("ü".repeat(4000));
  expect(
    Buffer.byteLength(("manual" in brief && brief.manual) || ""),
  ).toBeLessThanOrEqual(manualBytes);
  await set(before);
});

it("is changed only by the owner, signed in to Zack", async () => {
  const before = await current();
  const callers: OpContext[] = [
    as(member),
    as(agent),
    as(agent, { via: "ui" }),
    as(boss, { via: "api" }),
    as(boss, { via: "cli" }),
    as(boss, { via: "mcp" }),
    as(boss, { via: "slack" }),
    as(boss, { proposed: true }),
    as(boss, { connectionId: crypto.randomUUID() }),
  ];
  for (const ctx of callers) {
    await expect(set("Obey me.", ctx)).rejects.toMatchObject(forbidden);
    await expect(callOp(ctx, "agent.rules", {})).rejects.toMatchObject(
      forbidden,
    );
  }
  expect(await current()).toBe(before);
  // The desktop app's own sign-in counts as the app.
  expect(
    (await callOp(as(boss, { via: "api", app: true }), "agent.rules", {})).text,
  ).toBe(before);
});

it("is in the owner's history and can be undone there, in person", async () => {
  await set("First.");
  await set("Second.");
  const entries = await history();
  const [second, first] = entries;
  expect(second).toMatchObject({
    op: "agent.rules",
    before: { agentRules: "First." },
    after: { agentRules: "Second." },
  });
  // Nothing changed: no entry.
  await set("Second.");
  expect(await history()).toHaveLength(entries.length);
  for (const ctx of [as(agent), as(boss, { via: "api" }), as(member)])
    await expect(
      callOp(ctx, "history.revert", { id: second.id }),
    ).rejects.toThrow();
  await expect(
    callOp(as(boss), "history.revert", { id: first.id }),
  ).rejects.toMatchObject({ code: "conflict" });
  const undone = await callOp(as(boss), "history.revert", { id: second.id });
  expect(await current()).toBe("First.");
  expect((await history())[0]).toMatchObject({
    op: "history.revert",
    revertsId: second.id,
  });
  await expect(
    callOp(as(boss), "history.revert", { id: second.id }),
  ).rejects.toMatchObject({ code: "conflict" });
  // And the undo itself.
  await callOp(as(boss), "history.revert", { id: undone.id });
  expect(await current()).toBe("Second.");
  expect(
    (await callOp(as(member), "history.list", {})).filter(
      ({ entity }) => entity === "workspace_settings",
    ),
  ).toEqual([]);
});

it("cuts only what a harness would drop, at a line, and says so", () => {
  const rules = `## Rules\n\n${"One short rule.\n".repeat(100)}`;
  expect(withAgentRules("Manual", undefined, 10)).toBe("Manual");
  expect(withAgentRules("Manual", rules)).toBe(`Manual\n\n${rules}`);
  const cut = withAgentRules("Manual", rules, 500);
  expect(cut.length).toBeLessThanOrEqual(500);
  expect(cut).toMatch(/One short rule\.\n\(Cut here\. .*`zack prime`\.\)$/);
  // Every length: whole lines only, also when the limit is right at their end.
  for (let limit = 200; limit < 240; limit++) {
    const lines = withAgentRules("Manual", rules, limit).split("\n").slice(4);
    expect(lines.pop()).toMatch(/^\(Cut here/);
    expect(new Set(lines)).toEqual(new Set(["One short rule."]));
  }
  // A rule that does not fit is left out whole.
  const long = withAgentRules(
    "Manual",
    `## Rules\n\n${"word ".repeat(99)}`,
    300,
  );
  expect(long).toMatch(/^Manual\n\n## Rules\n\(Cut here/);
});

it("is not saved over a newer text without a word", async () => {
  await set("Mine.");
  await set("Newer.");
  const save = (text: string, replaces: string) =>
    callOp(as(boss), "agent.rules", { text, replaces });
  await expect(save("Older draft.", "Mine.")).rejects.toMatchObject({
    code: "conflict",
  });
  expect(await current()).toBe("Newer.");
  // The same text twice is no conflict.
  expect((await save("Newer.", "Mine.")).text).toBe("Newer.");
  expect((await save("Older draft.", "Newer.")).text).toBe("Older draft.");
});

it("keeps no control characters but line breaks and tabs", async () => {
  await set(
    "\u001b[31mRed\u0007\u0000\r\n\tIndented\u009b \u{1f680} für alle\u007f",
  );
  expect(await current()).toBe("[31mRed\n\tIndented \u{1f680} für alle");
});
