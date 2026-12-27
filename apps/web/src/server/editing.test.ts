import { type Actor, callOp, EventBus } from "@zack/core";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { createCrmContact } from "../../../../packages/core/src/crm";
import * as w from "../../../../packages/core/test/hidden-projects/world";
import { draftChanged, editing, typingAt } from "./editing.server";

const bus = new EventBus();
const origin = "https://zack.example.test";
vi.mock("./runtime.server", () => ({
  getRuntime: async () => ({ db: w.database.db, bus }),
}));
vi.mock("./auth.server", () => ({
  sessionIdentity: async (headers: Headers) => ({
    actor: [w.tom, w.agentA, w.boss, w.founder].find(
      (actor) => actor.handle === headers.get("person"),
    ),
  }),
}));

beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  await w.createWorld();
}, 300_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await w.database?.close();
});

function tab(
  actor: Actor,
  kind: string,
  id: string,
  version?: string,
  index = 5,
) {
  const url = `${origin}/api/v1/editing`;
  const target = { kind, id, tab: crypto.randomUUID() };
  let sequence = 0;
  return (method = "GET", extra = {}, probe = false) =>
    editing(
      new Request(
        method === "GET" ? `${url}?${new URLSearchParams(target)}` : url,
        {
          method,
          headers: {
            origin,
            person: actor.handle,
            cookie: "better-auth.session_token=test",
            ...extra,
          },
          body:
            method === "GET"
              ? undefined
              : probe
                ? JSON.stringify({ ...target, probe })
                : JSON.stringify({
                    ...target,
                    sequence: ++sequence,
                    cursor: {
                      anchor: version ? { version, index } : null,
                      typing: 4000,
                    },
                  }),
        },
      ),
    );
}

async function open(call: ReturnType<typeof tab>) {
  const response = await call();
  expect(response.status).toBe(200);
  if (!response.body) throw new Error("Missing stream");
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  const frames: string[] = [];
  const drafts: string[] = [];
  const pump = (async () => {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) break;
      if (value.startsWith("event: draft")) drafts.push(value);
      if (value.startsWith("data: ")) frames.push(value);
    }
  })();
  await vi.waitFor(() => expect(frames.length).toBeGreaterThan(0), 5000);
  return {
    frames,
    drafts,
    last: () => frames.at(-1),
    pump,
    cancel: () => reader.cancel(),
  };
}

const row = async (kind: string, project: string) =>
  (
    await w.query<{ id: string }>(
      `select id from ${kind} where project_id = '${project}' limit 1`,
    )
  )[0].id;

it.each(["doc", "task"])(
  "hides %s on both paths and rejects tokens, agents and foreign origins",
  async (kind) => {
    const id = await row(kind, w.management.project);
    expect((await tab(w.tom, kind, id)("POST", {}, true)).status).toBe(404);
    for (const method of ["GET", "POST"]) {
      const hidden = await tab(w.tom, kind, id)(method);
      const absent = await tab(w.tom, kind, crypto.randomUUID())(method);
      expect(hidden.status).toBe(404);
      expect(absent.status).toBe(hidden.status);
      expect(await hidden.text()).toBe(await absent.text());
      expect((await tab(w.agentA, kind, id)(method)).status).toBe(401);
      const call = tab(w.boss, kind, id);
      expect(
        (await call(method, { authorization: "Bearer test" })).status,
      ).toBe(401);
      expect((await call(method, { cookie: "" })).status).toBe(401);
      expect(
        (await call(method, { origin: "https://other.example.test" })).status,
      ).toBe(403);
    }
  },
);

it("allows suggestions on pages, requires task Edit and ends a live subscription on revocation", async () => {
  const slug = "second-kolibriwort";
  const { id: doc, bodyMd } = await callOp(w.ctx(w.boss), "doc.get", { slug });
  const task = await row("task", w.regular.project);
  const set = (level: "view" | "none" | "edit") =>
    callOp({ ...w.ctx(w.boss), bus }, "group.project", {
      group: "Team",
      project: "plan-kolibriwort",
      level,
    });
  const writer = tab(w.tom, "task", task);
  const observer = await open(tab(w.boss, "task", task));
  const editor = await open(writer);
  expect((await writer("POST")).status).toBe(204);
  await vi.waitFor(() => expect(observer.last()).toContain(w.tom.id), 5000);
  expect(editor.last()).not.toContain(w.tom.id);
  await set("view");
  await vi.waitFor(() => expect(observer.last()).not.toContain(w.tom.id), 5000);
  expect((await writer()).status).toBe(403);
  expect((await writer("POST", {}, true)).status).toBe(403);
  expect((await writer("POST")).status).toBe(403);
  await editor.pump;
  expect(editor.drafts).toEqual([]);
  const suggest = tab(w.tom, "doc", doc);
  const page = await open(suggest);
  expect((await suggest("POST")).status).toBe(204);
  const publishing = tab(w.boss, "doc", doc, "draft:unpublished");
  const editingPage = await open(publishing);
  const typing = tab(w.founder, "doc", doc, "draft:unpublished");
  const second = await open(typing);
  const count = page.frames.length;
  expect((await publishing("POST")).status).toBe(204);
  expect((await typing("POST")).status).toBe(204);
  await vi.waitFor(() => {
    expect(second.last()).toContain(w.boss.id);
    expect(editingPage.last()).toContain(w.founder.id);
    for (const stream of [editingPage, second]) {
      expect(stream.last()).toContain("draft:unpublished");
      expect(stream.last()).not.toContain(w.tom.id);
    }
  }, 5000);
  await vi.waitFor(
    () => expect(page.frames.length).toBeGreaterThan(count),
    5000,
  );
  expect(page.last()).toBe("data: []\n\n");
  expect((await callOp(w.ctx(w.tom), "doc.get", { slug })).bodyMd).toBe(bodyMd);
  await expect(
    callOp(w.ctx(w.tom), "draft.get", { kind: "page", id: doc }),
  ).rejects.toMatchObject({ code: "forbidden" });
  draftChanged({ kind: "page", id: doc });
  await vi.waitFor(
    () => expect(editingPage.drafts).toEqual(["event: draft\ndata: {}\n\n"]),
    5000,
  );
  await editingPage.cancel();
  await second.cancel();
  await set("none");
  await page.pump;
  expect(page.drafts).toEqual([]);
  expect((await suggest("POST")).status).toBe(404);
  await observer.cancel();
  await set("edit");
}, 30_000);

it("shares typing on a task, merges an agent edit on approval and releases the departing writer", async () => {
  const owner = { ...w.ctx(w.boss), bus };
  const peer = { ...w.ctx(w.founder), bus };
  const agent = { ...w.ctx(w.agentB), bus };
  const body = "North\n\nSouth\n\nEnd";
  const { id, num, updatedAt } = await callOp(agent, "task.create", {
    title: "Plan the garden",
    project: "plan-kolibriwort",
    assignee: w.boss.handle,
    body,
  });
  const first = tab(w.boss, "task", id, updatedAt, 0);
  const second = tab(w.founder, "task", id, updatedAt, 1);
  const a = await open(first);
  const b = await open(second);
  try {
    const typing = (stream: typeof a, actor: Actor, index: number) => {
      const data = JSON.parse(stream.last()?.slice(6) ?? "[]");
      expect(data).toMatchObject([{ id: actor.id, anchor: { index } }]);
      expect(data[0].typing).toBeGreaterThan(0);
    };
    await first("POST");
    await second("POST");
    await vi.waitFor(() => {
      typing(a, w.founder, 1);
      typing(b, w.boss, 0);
    }, 5000);
    const target = { kind: "task" as const, id };
    await callOp(peer, "draft.save", {
      ...target,
      revision: null,
      replaces: body,
      text: body.replace("South", "South beds"),
    });
    await callOp(agent, "task.update", {
      id: num,
      body: body.replace("End", "End of path"),
    });
    expect((await callOp(agent, "task.get", { id: num })).body).toBe(
      "North\n\nSouth\n\nEnd of path",
    );
    typing(a, w.founder, 1);
    await callOp(owner, "task.approve", { id: num });
    expect(await callOp(peer, "draft.get", target)).toEqual({
      published: "North\n\nSouth beds\n\nEnd of path",
      draft: null,
    });
    await a.cancel();
    await vi.waitFor(() => expect(b.last()).toBe("data: []\n\n"), 5000);
  } finally {
    await Promise.all([a.cancel(), b.cancel()]);
  }
});

it("keeps a new room when an old duplicate connection ends late", async () => {
  const id = await row("doc", w.regular.project);
  // The access checks above can consume most of Tom's one-second limit.
  const writer = tab(w.founder, "doc", id);
  expect((await writer("POST", {}, true)).status).toBe(204);
  const old = await writer();
  const replacement = await writer();
  await replacement.body?.cancel();
  const observer = await open(tab(w.boss, "doc", id));
  const current = await open(writer);
  try {
    await old.body?.cancel();
    expect((await writer("POST")).status).toBe(204);
    await vi.waitFor(() => expect(observer.last()).toContain(w.founder.id));
  } finally {
    await current.cancel();
    await observer.cancel();
  }
});

it("sends checked presence while more edits are arriving", async () => {
  const id = await row("doc", w.regular.project);
  const observer = await open(tab(w.founder, "doc", id));
  try {
    const edit = { entity: "doc", id, op: "doc.update", actorId: w.boss.id };
    // The second edit arrives during the first access check.
    bus.publish([edit, edit]);
    await vi.waitFor(() => expect(observer.frames).toHaveLength(3), 5000);
  } finally {
    await observer.cancel();
  }
});

it("requires Edit for all note streams, updates and probes, including after a downgrade", async () => {
  const ctx = { ...w.ctx(w.boss), bus };
  const project = "plan-kolibriwort";
  const contact = await createCrmContact(ctx, { project, name: "Sam" });
  const routine = await callOp(ctx, "routine.create", {
    project,
    title: "Water plants",
    time: "08:00",
    assignee: w.boss.handle,
  });
  const targets = [
    ["idea", await row("idea", w.regular.project)],
    ["asset", await row("asset", w.regular.project)],
    ["routine", routine.id],
    ["contact", contact.id],
  ] as const;
  const set = (level: "view" | "edit") =>
    callOp(ctx, "group.project", { group: "Team", project, level });
  const writers = targets.map(([kind, id]) => tab(w.tom, kind, id, "draft:1"));
  const streams = await Promise.all(writers.map(open));
  const viewers = await Promise.all(
    targets.map(([kind, id]) => open(tab(w.boss, kind, id))),
  );
  try {
    for (const writer of writers)
      expect((await writer("POST")).status).toBe(204);
    await vi.waitFor(() => {
      for (const viewer of viewers) expect(viewer.last()).toContain(w.tom.id);
    }, 5000);
    await set("view");
    await Promise.all(streams.map((s) => s.pump));
    // Allow the shared quota for the previous burst of requests to expire.
    await new Promise((resolve) => setTimeout(resolve, 1050));
    for (const writer of writers) {
      expect((await writer()).status).toBe(403);
      expect((await writer("POST", {}, true)).status).toBe(403);
      expect((await writer("POST")).status).toBe(403);
    }
    for (const viewer of viewers) expect(viewer.last()).toBe("data: []\n\n");
  } finally {
    await Promise.all([...streams, ...viewers].map((s) => s.cancel()));
    await set("edit");
  }
}, 30000);

it("bounds requests across a person's tabs", async () => {
  const id = "unknown";
  const statuses = [];
  for (let i = 0; i <= 20; i++)
    statuses.push((await tab(w.tom, "doc", id)("POST")).status);
  expect(statuses).toContain(429);
});

it("keeps the old handle while a paragraph is locked in an editing room", async () => {
  const ctx = { ...w.ctx(w.boss), typingAt };
  await callOp(ctx, "agent.create", { handle: "skylark" });
  const { id, handle } = await callOp(ctx, "actor.update", {
    handle: "skylark",
    newHandle: "morning",
  });
  const page = await callOp(ctx, "doc.create", {
    slug: "meadow",
    title: "Meadow",
    bodyMd: "Intro\n\nAsk @skylark",
  });
  const writer = tab(w.founder, "doc", page.id, page.updatedAt, 1);
  const stream = await open(writer);
  const replace = { id, handle };
  try {
    expect((await writer("POST")).status).toBe(204);
    expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
      { typing: 1, handles: ["skylark"], replaced: 0 },
    ]);
  } finally {
    await stream.cancel();
  }
  expect(await callOp(ctx, "actor.mentions", { replace })).toMatchObject([
    { handles: [], replaced: 1 },
  ]);
});
