import { gen, property } from "@anomaly/tear/pbt";
import { propTest } from "@anomaly/tear/pbt/vitest";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, vi } from "vitest";
import { createTestDb, enableTestAreas } from "../src/db/testing.ts";
import { parseFrontmatter } from "../src/docs.ts";
import {
  type Actor,
  callOp,
  invokeOpWithEvents,
  type OpContext,
  provisionActor,
  schema,
} from "../src/index.ts";
import { compileTeamSkill } from "../src/skills/team.ts";

const options = { seed: 8485, maxRuns: 10, timeout: 30000 };
const word = gen.string({
  charset: "alphanumeric",
  minLength: 1,
  maxLength: 12,
});
const phrase = gen.string({ charset: "ascii_printable", maxLength: 28 });
const start = Date.parse("2026-12-10T09:00:00Z");
let database: Awaited<ReturnType<typeof createTestDb>>;
let owner: Actor, agent: Actor;
const people: Actor[] = [];

beforeAll(async () => {
  vi.stubEnv(
    "ZACK_REQUEST_SECRET_KEY",
    Buffer.alloc(32, 15).toString("base64"),
  );
  database = await createTestDb();
  const { db } = database;
  const users = await db
    .insert(schema.user)
    .values(
      ["leo", "mara", "toni"].map((id) => ({
        id,
        name: id,
        email: `${id}@example.test`,
      })),
    )
    .returning();
  for (const user of users) people.push(await provisionActor(db, user));
  owner = people[0];
  await enableTestAreas(db);
  await callOp(
    { db, actor: owner, via: "api", now: new Date(start) },
    "agent.create",
    { handle: "helper" },
  );
  [agent] = await db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "helper"));
}, 30000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

// Each example, including a shrink, sees the same inbox, duplicate checks and rate limits.
type Context = (actor: Actor, ms?: number) => OpContext;
async function isolated(check: (ctx: Context) => Promise<void>) {
  const rollback = new Error("End of example");
  try {
    await database.db.transaction(async (db) => {
      await check((actor, ms = 0) => ({
        db,
        actor,
        via: "api",
        now: new Date(start + ms),
        deferred: [],
      }));
      throw rollback;
    });
  } catch (error) {
    if (error !== rollback) throw error;
  }
}

propTest(
  "agent drafts require human approval and human text survives suggestions",
  options,
  property(
    word,
    phrase,
    gen.int({ min: 1, max: 2 }),
    gen.constantFrom("todo", "backlog"),
    (suffix, detail, index, status) =>
      isolated(async (ctx) => {
        const recipient = people[index];
        const fields = {
          title: `Review ${suffix}`,
          body: `Details ${detail}.`,
        };
        const draft = await callOp(ctx(agent), "task.create", {
          ...fields,
          status,
          assignee: recipient.handle,
        });
        expect(draft, "initial draft").toMatchObject({
          status: "draft",
          assigneeId: recipient.id,
        });
        const id = draft.num;
        await expect(
          callOp(ctx(agent), "task.approve", { id }),
          "human approval required",
        ).rejects.toMatchObject({ code: "forbidden" });
        await expect(
          callOp(ctx(agent), "task.status", { id, status: "doing" }),
          "no direct start",
        ).rejects.toMatchObject({ code: "conflict" });
        expect(
          await callOp(ctx(recipient), "task.get", { id }),
          "persisted draft",
        ).toMatchObject({ status: "draft" });
        const original = {
          title: `Prepare ${suffix}`,
          body: `Original ${detail}.`,
        };
        const task = await callOp(ctx(recipient), "task.create", original);
        const edit = await callOp(ctx(agent, 1), "task.update", {
          id: task.num,
          ...fields,
        });
        expect(edit.suggestion, "reviewable patch").toMatchObject({
          kind: "suggestion",
          patch: fields,
        });
        expect(
          await callOp(ctx(recipient), "task.get", { id: task.num }),
          "preserve both fields",
        ).toMatchObject(original);
      }),
  ),
);

propTest(
  "key grants stop at revocation or expiry without exposing values",
  options,
  property(
    word,
    word,
    word,
    gen.int({ min: 1, max: 10080 }),
    gen.bool(),
    (suffix, value, job, minutes, revoke) =>
      isolated(async (ctx) => {
        const name = `APP_${suffix.toUpperCase()}`;
        const credential = `private-canary-${value}`;
        await callOp(ctx(owner), "key.set", { name, credential });
        const task = await callOp(ctx(owner), "task.create", {
          title: `Deploy ${job}`,
          assignee: agent.handle,
        });
        const order = await callOp(ctx(agent), "key.request", {
          task: task.num,
          name,
          minutes,
          reason: `Deploy ${job}`,
        });
        const item = order.items[0];
        if (!item.reviewId) throw new Error("Missing approval card");
        await callOp(ctx(owner), "request.answer", {
          id: item.reviewId,
          verdict: "yes",
        });
        const fetch = (ms: number) =>
          callOp(ctx(agent, ms), "key.fetch", { names: [name] });
        const end = revoke ? 1000 : minutes * 60000;
        expect((await fetch(end - 1)).values, "live grant").toEqual({
          [name]: credential,
        });
        if (revoke) await callOp(ctx(owner, end), "key.end", { id: item.id });
        await expect(fetch(end), "immediate cutoff").rejects.toMatchObject({
          code: "conflict",
          message: expect.stringContaining(revoke ? "ended" : "expired"),
        });
        const reader = ctx(owner, end);
        const tasks = await callOp(reader, "task.list", {});
        expect(tasks, "linked task is visible").toContainEqual(
          expect.objectContaining({ num: task.num }),
        );
        const publicData = [
          order,
          await reader.db.select().from(schema.event),
          tasks,
          await callOp(reader, "key.leases", {}),
        ];
        expect(
          JSON.stringify(publicData),
          "no plaintext outside pickup",
        ).not.toContain(credential);
      }),
  )
    .example(["A", "A", "A", 1, false])
    .example(["B", "B", "B", 10080, true]),
);

// Use independent top-level write transactions here, never nested savepoints.
let batch = 0;
propTest(
  "parallel and sequential task retries create one row",
  options,
  property(word, gen.int({ min: 2, max: 6 }), async (key, width) => {
    const ctx: OpContext = {
      actor: owner,
      db: database.db,
      via: "api",
      now: new Date(start),
      background: database.background,
    };
    const idempotencyKey = `retry-${++batch}-${key}`;
    const title = `Sync ${idempotencyKey}`;
    const create = () => callOp(ctx, "task.create", { idempotencyKey, title });
    const results = await Promise.all(Array.from({ length: width }, create));
    results.push(await create());
    const rows = await database.db
      .select()
      .from(schema.task)
      .where(eq(schema.task.title, title));
    expect(rows, "one persisted task").toHaveLength(1);
    expect(
      results.map((r) => r.num),
      "stable receipt",
    ).toEqual(Array(width + 1).fill(rows[0].num));
  }),
);

for (const kind of ["task", "doc"] as const) {
  propTest(
    `${kind} revert preserves intervening human edits`,
    options,
    property(word, phrase, (suffix, text) =>
      isolated(async (ctx) => {
        const title = `Initial ${suffix}`;
        const ref =
          kind === "task"
            ? { id: (await callOp(ctx(owner), "task.create", { title })).num }
            : {
                slug: (
                  await callOp(ctx(owner), "doc.create", {
                    slug: "memo",
                    title,
                  })
                ).slug,
              };
        const edit = async (ms: number, title: string) => {
          const result = await invokeOpWithEvents(
            ctx(owner, ms),
            `${kind}.update`,
            { ...ref, title },
          );
          const id = result.events?.[0];
          if (!id) throw new Error("Missing change event");
          return id;
        };
        const read = async () =>
          ref.id !== undefined
            ? (await callOp(ctx(owner, 5), "task.get", ref)).title
            : (await callOp(ctx(owner, 5), "doc.get", ref)).title;
        const first = `Revision ${suffix}`;
        const last = `Final ${text}.`;
        const old = await edit(1, first);
        const recent = await edit(2, last);
        const revert = (id: string, ms: number) =>
          callOp(ctx(owner, ms), "history.revert", { id });
        await expect(revert(old, 3), "stale undo").rejects.toMatchObject({
          code: "conflict",
        });
        expect(await read(), "newer edit survives").toBe(last);
        await revert(recent, 4);
        expect(await read(), "untouched undo").toBe(first);
      }),
    ),
  );
}

propTest(
  "team skills keep quoted YAML, bounded instructions and safe paths",
  { ...options, maxRuns: 64 },
  property(
    word,
    phrase,
    gen.array(word, { minLength: 1, maxLength: 5 }),
    gen.int({ min: 1, max: 380 }),
    gen.constantFrom("../", "x/../../", "..\\", "/", "%2e%2e/"),
    (suffix, text, steps, count, prefix) => {
      const slug = `run-${suffix.toLowerCase()}`;
      const ref = `wiki-${suffix.toLowerCase()}`;
      const unsafe = prefix + ref;
      const title = `Guide: "${text}"\n---\nhooks: # notes`;
      const page: Parameters<typeof compileTeamSkill>[0] = {
        title,
        slug,
        kind: "playbook",
        updatedAt: new Date(start).toISOString(),
        verifiedAt: null,
        archivedAt: null,
        factFlag: null,
        aliases: [],
        agentNotes: null,
        standMd: "",
        bodyMd: `[[${ref}]] [[${unsafe}]]`,
        playbook: {
          purpose: title,
          whenToUse: title,
          requires: [],
          steps: steps.map((title) => ({
            title,
            body: "Check\n".repeat(count),
          })),
        },
      };
      const { files } = compileTeamSkill(page, [
        { ...page, slug: ref },
        { ...page, slug: unsafe },
      ]);
      const md = files["SKILL.md"];
      const lines = md.split("\n");
      expect(lines.length, "line budget").toBeLessThanOrEqual(350);
      const description = title.replace(/\s+/gu, " ").trim();
      expect(parseFrontmatter(md).meta, "only the two intended fields").toEqual(
        { name: slug, description },
      );
      expect(lines.slice(0, 4), "YAML subset with JSON quoted scalars").toEqual(
        [
          "---",
          `name: ${JSON.stringify(slug)}`,
          `description: ${JSON.stringify(description)}`,
          "---",
        ],
      );
      expect(Object.keys(files), "safe linked page").toContain(
        `references/${ref}.md`,
      );
      for (const path of Object.keys(files))
        expect(path, "safe generated path").toMatch(
          /^(SKILL\.md|references\/[a-z0-9-]+\.md)$/,
        );
      expect(
        () => compileTeamSkill({ ...page, slug: unsafe }, []),
        "unsafe root",
      ).toThrow(/slug/);
    },
  ).example(["a", "\\", ["a"], 1, "../"]),
);
