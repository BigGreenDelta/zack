import {
  type Actor,
  callOp,
  EventBus,
  mintAppSession,
  type OpContext,
  type OpInput,
  schema as s,
} from "@zack/core";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { realRules } from "../../../../packages/core/test/any-db";
import { download, postOp, upload } from "./http.server";

/**
 * A file that is only in a shared draft, asked for over HTTP beside the text of
 * that draft: with every kind of sign-in both answer the same.
 */
const state = vi.hoisted(() => ({
  runtime: null as unknown,
  people: new Map<string, unknown>(),
}));
vi.mock("./runtime.server", () => ({ getRuntime: async () => state.runtime }));
// The browser's cookie and the agent's OAuth token, by the handle of the actor.
vi.mock("./auth.server", async (load) => ({
  ...(await load<typeof import("./auth.server")>()),
  sessionIdentity: async (headers: Headers) => {
    const actor = state.people.get(headers.get("cookie") ?? "");
    return actor ? { actor, revalidateCredential: async () => actor } : null;
  },
}));
vi.mock("./oauth.server", async (load) => ({
  ...(await load<typeof import("./oauth.server")>()),
  // Asked again under the write lock.
  connectedAgent: async () => ({ scopes: ["zack:work"] }),
  oauthActor: async (request: Request) => {
    const [handle, scope] = (request.headers.get("authorization") ?? "")
      .replace("Bearer oauth.", "")
      .split(".");
    const actor = state.people.get(handle);
    return actor
      ? { actor, scopes: [scope], connectionId: crypto.randomUUID() }
      : null;
  },
}));

const origin = "https://zack.example.test";
let database: Awaited<ReturnType<typeof realRules>>;
let owner: Actor;
let person: Actor;
/** The owner's agent: nothing is closed to it. */
let bee: Actor;
/** The other person's agent, limited to one project. */
let pip: Actor;
const tokens: Record<string, string> = {};
const apps: Record<string, string> = {};

const as = (actor: Actor): OpContext => ({
  db: database.db,
  actor,
  now: new Date(),
  via: actor.kind === "agent" ? "mcp" : "ui",
});
// Only the full role can set rights, even in ZACK_ACL=always tests.
async function grant<
  N extends "group.create" | "group.member" | "group.project" | "access.limit",
>(name: N, input: OpInput<N>) {
  vi.stubEnv("ZACK_ACL", undefined);
  try {
    await callOp(as(owner), name, input);
  } finally {
    vi.stubEnv("ZACK_ACL", acl);
  }
}
const acl = process.env.ZACK_ACL;

beforeAll(async () => {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  vi.stubEnv("BETTER_AUTH_SECRET", "test-secret-test-secret-test-secret");
  database = await realRules();
  const { db } = database;
  state.runtime = { db, bus: new EventBus() };
  await db.insert(s.user).values(
    ["lee", "pia"].map((id) => ({
      id,
      name: id,
      email: `${id}@example.test`,
      emailVerified: true,
    })),
  );
  [owner, person] = await db
    .insert(s.actor)
    .values([
      { kind: "human", role: "owner", name: "Lee", handle: "lee" },
      { kind: "human", name: "Pia", handle: "pia" },
    ])
    .returning();
  for (const { id, handle } of [owner, person])
    await db.update(s.actor).set({ userId: handle }).where(eq(s.actor.id, id));
  [bee, pip] = await db
    .insert(s.actor)
    .values([
      { kind: "agent", name: "Bee", handle: "bee", ownerId: owner.id },
      { kind: "agent", name: "Pip", handle: "pip", ownerId: person.id },
    ])
    .returning();
  for (const actor of [owner, person, bee, pip])
    state.people.set(actor.handle, actor);
  for (const slug of ["open", "closed"])
    await callOp(as(owner), "project.create", { slug, name: slug });
  await grant("group.create", { name: "Team" });
  await grant("group.member", { group: "Team", person: "pia", member: true });
  await grant("group.project", {
    group: "Team",
    project: "open",
    level: "edit",
  });
  await grant("access.limit", {
    agent: "pip",
    projects: [{ project: "open", level: "edit" }],
  });
  for (const actor of [owner, person]) {
    const { token } = await callOp(as(actor), "token.create", {
      name: "Script",
      actor: actor.handle,
    });
    tokens[actor.handle] = token;
    apps[actor.handle] = (await mintAppSession(db, actor.handle, "Desk")).token;
  }
}, 120_000);
afterAll(async () => {
  vi.unstubAllEnvs();
  await database?.close();
});

type SignIn = Record<string, string>;
const browser = ({ handle }: Actor): SignIn => ({ cookie: handle });
const script = ({ handle }: Actor): SignIn => ({
  authorization: `Bearer ${tokens[handle]}`,
});
const desktop = ({ handle }: Actor): SignIn => ({
  authorization: `Bearer ${apps[handle]}`,
});
const connected = ({ handle }: Actor, scope: string): SignIn => ({
  authorization: `Bearer oauth.${handle}.${scope}`,
});

const file = async (signIn: SignIn, id: string) =>
  (
    await download(
      new Request(`${origin}/api/v1/files/${id}`, { headers: signIn }),
      id,
    )
  ).status;
async function op(signIn: SignIn, name: string, input: object) {
  const response = await postOp(
    new Request(`${origin}/api/v1/op/${name}`, {
      method: "POST",
      headers: { "content-type": "application/json", ...signIn },
      body: JSON.stringify(input),
    }),
    name,
  );
  return { status: response.status, body: await response.json() };
}
async function send(signIn: SignIn): Promise<string> {
  const body = new FormData();
  body.set("file", new File(["abc"], "sketch.png", { type: "image/png" }));
  const response = await upload(
    new Request(`${origin}/api/v1/files`, {
      method: "POST",
      headers: signIn,
      body,
    }),
  );
  expect(response.status).toBe(201);
  return (await response.json()).data.id;
}

type Target = { kind: "page" | "rules" | "task"; id?: string };
async function drafted(target: Target, published: string, id: string) {
  const saved = await callOp(as(owner), "draft.save", {
    ...target,
    text: `${published}\n\n![](/api/v1/files/${id})`,
    replaces: published,
    revision: null,
  });
  if (saved.status !== "saved") throw new Error("Expected a save.");
  return saved.draft.revision;
}
/** A page and a task, each with a draft that holds the only use of a file. */
async function records(name: string) {
  const page = await callOp(as(owner), "doc.create", {
    slug: name,
    title: name,
    bodyMd: "Hello",
    project: "open",
  });
  const task = await callOp(as(owner), "task.create", {
    title: name,
    body: "Hello",
    project: "open",
  });
  const make = async (
    target: Target,
    read: readonly [name: string, input: object],
  ) => {
    const id = await send(browser(owner));
    return { target, read, id, revision: await drafted(target, "Hello", id) };
  };
  return [
    await make({ kind: "page", id: page.id }, ["doc.get", { slug: name }]),
    await make({ kind: "task", id: task.id }, ["task.get", { id: task.num }]),
  ];
}

it("opens the file for an agent only where it opens the text of the draft", async () => {
  for (const { target, read, id, revision } of await records("agents")) {
    const both = async (signIn: SignIn) => {
      const [name, input] = read;
      const text = await op(signIn, name, { ...input, draftHelp: true });
      // The record itself is open to this agent; only its draft is not.
      expect((await op(signIn, name, input)).status).toBe(200);
      expect(JSON.stringify(text.body).includes(id)).toBe(text.status === 200);
      return [text.status, await file(signIn, id)];
    };
    for (const [human, agent] of [
      [owner, bee],
      [person, pip],
    ]) {
      const reads = connected(agent, "zack:read");
      const works = connected(agent, "zack:work");
      const readonly = { ...works, "x-zack-via": "mcp-readonly" };
      for (const signIn of [reads, works, readonly])
        expect(await both(signIn)).toEqual([403, 404]);
      await callOp(as(human), "draft.ask", {
        ...target,
        revision,
        agent: agent.handle,
      });
      expect(await both(reads)).toEqual([403, 404]);
      expect(await both(readonly)).toEqual([403, 404]);
      expect(await both(works)).toEqual([200, 200]);
    }
    // Published, it follows the page or task, whoever asks and however.
    await callOp(as(owner), "draft.publish", { ...target, revision });
    for (const signIn of [
      connected(bee, "zack:read"),
      connected(pip, "zack:read"),
      script(person),
      script(owner),
    ])
      expect(await file(signIn, id)).toBe(200);
  }
});

it("opens the file for a person in the signed-in app, not for their API token", async () => {
  for (const { target, id } of await records("people")) {
    const both = async (signIn: SignIn) => [
      (await op(signIn, "draft.get", target)).status,
      await file(signIn, id),
    ];
    for (const actor of [owner, person]) {
      expect(await both(browser(actor))).toEqual([200, 200]);
      expect(await both(desktop(actor))).toEqual([200, 200]);
      // The owner uploaded it; see the next test.
      if (actor === person)
        expect(await both(script(actor))).toEqual([403, 404]);
    }
  }
});

it("opens the file for whoever uploaded it with any sign-in", async () => {
  const [page] = await records("uploader");
  await callOp(as(owner), "draft.discard", {
    ...page.target,
    revision: page.revision,
  });
  for (const [signIn, others] of [
    [script(person), [script(owner), connected(pip, "zack:work")]],
    [connected(bee, "zack:work"), [script(owner), connected(pip, "zack:work")]],
  ] as const) {
    const id = await send(signIn);
    const revision = await drafted(page.target, "Hello", id);
    expect(await file(signIn, id)).toBe(200);
    expect(await file(browser(owner), id)).toBe(200);
    for (const other of others) expect(await file(other, id)).toBe(404);
    await callOp(as(owner), "draft.discard", { ...page.target, revision });
  }
});

it("opens a file of the rules draft for the owner in the app alone", async () => {
  // Not the owner's own upload, which would open for them anyway.
  const id = await send(connected(pip, "zack:work"));
  const target = { kind: "rules" as const };
  const revision = await drafted(target, "", id);
  for (const [signIn, status] of [
    [browser(owner), 200],
    [desktop(owner), 200],
    [script(owner), 404],
    [browser(person), 404],
    [connected(bee, "zack:work"), 404],
  ] as const)
    expect(await file(signIn, id)).toBe(status);
  await callOp(as(owner), "draft.publish", { ...target, revision });
  for (const signIn of [
    script(owner),
    script(person),
    connected(bee, "zack:read"),
    connected(pip, "zack:read"),
  ])
    expect(await file(signIn, id)).toBe(200);
});
