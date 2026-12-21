import { type Actor, callOp, provisionActor, schema } from "@zack/core";
import { createTestDb } from "@zack/core/testing";
import { afterAll, afterEach, beforeAll, expect, it, vi } from "vitest";
import { sessionIdentity } from "./auth.server";
import { createCrmHandler } from "./crm.server";
import { connectedAgent, oauthActor } from "./oauth.server";

let database: Awaited<ReturnType<typeof createTestDb>>;
let actor: Actor;
let token: string;
const origin = "https://zack.example.test";
const cookie = "better-auth.session_token=test";
const crm = createCrmHandler(async () => database);
vi.mock("./auth.server", () => ({
  sessionIdentity: vi.fn(async () => ({
    actor,
    revalidateCredential: async () => actor,
  })),
}));
vi.mock("./oauth.server", () => ({
  isApiToken: (value: string) => value.startsWith("zk_"),
  oauthActor: vi.fn(async () => null),
  connectedAgent: vi.fn(async () => null),
}));

beforeAll(async () => {
  database = await createTestDb();
  const { db } = database;
  const [user] = await db
    .insert(schema.user)
    .values({ id: "leo", name: "Leo", email: "leo@example.test" })
    .returning();
  actor = await provisionActor(db, user);
  await db
    .insert(schema.project)
    .values({ name: "Sales", slug: "sales", tier: "produkt" });
  const result = await callOp(
    { db, actor, via: "api", now: new Date() },
    "token.create",
    { name: "CRM test", actor: actor.handle },
  );
  token = result.token;
});
afterEach(() => {
  vi.clearAllMocks();
  vi.unstubAllEnvs();
});
afterAll(() => database.close());

function request(
  path: string,
  body?: unknown,
  headers: Record<string, string> = { authorization: `Bearer ${token}` },
) {
  vi.stubEnv("BETTER_AUTH_URL", origin);
  return crm(
    new Request(`${origin}/api/v1/crm/${path}`, {
      method: body === undefined ? "GET" : "POST",
      headers: { "content-type": "application/json", ...headers },
      body: body === undefined ? undefined : JSON.stringify(body),
    }),
    path.split("?")[0],
  );
}

it.each([
  "",
  "Basic invalid",
  "Bearer",
  "Bearer  invalid",
  "Bearer invalid",
  "DPoP zk_invalid",
])(
  "never falls back to cookies with authorization %j",
  async (authorization) => {
    const response = await request("contacts", undefined, {
      cookie,
      authorization,
    });
    expect(response.status).toBe(401);
    expect(sessionIdentity).not.toHaveBeenCalled();
  },
);
it("checks cookie origin before lookup and reads sessions without refreshing on GET", async () => {
  for (const data of [undefined, {}]) {
    expect(
      (
        await request("contacts", data, {
          cookie,
          origin: "https://other.example.test",
        })
      ).status,
    ).toBe(403);
  }
  expect(sessionIdentity).not.toHaveBeenCalled();
  const response = await request("contacts", undefined, { cookie, origin });
  expect(response.status).toBe(200);
  expect(sessionIdentity).toHaveBeenCalledWith(expect.any(Headers), true, true);
  expect(response.headers.get("cache-control")).toBe("no-store");
});
it("enforces OAuth scopes and readonly MCP even before parsing writes", async () => {
  const auth = { authorization: "DPoP connected" };
  const connected = {
    actor,
    scopes: ["zack:read"],
    connectionId: crypto.randomUUID(),
  };
  vi.mocked(oauthActor)
    .mockResolvedValueOnce(connected)
    .mockResolvedValueOnce(connected);
  expect((await request("contacts", undefined, auth)).status).toBe(200);
  expect(oauthActor).toHaveBeenCalledWith(
    expect.any(Request),
    expect.any(Date),
    false,
  );
  expect((await request("contacts", {}, auth)).status).toBe(403);
  expect(
    (
      await request(
        "interaction",
        {},
        { authorization: `Bearer ${token}`, "x-zack-via": "mcp-readonly" },
      )
    ).status,
  ).toBe(403);
});
it("authenticates tokens without touching them on GET and validates JSON, IDs, filters and patch fields", async () => {
  const lastUsed = async () =>
    (await database.db.select().from(schema.apiToken))[0].lastUsedAt;
  const before = await lastUsed();
  expect((await request("contacts")).status).toBe(200);
  expect(await lastUsed()).toBe(before);
  for (const path of [
    "contacts?stage=wrong",
    "contacts?includeArchived=1",
    "contact?id=abc",
  ]) {
    expect((await request(path)).status).toBe(422);
  }
  for (const body of [
    [],
    null,
    { name: "Missing project" },
    { project: "sales", name: "Bad", ownerId: actor.id },
  ]) {
    expect((await request("contacts", body)).status).toBe(422);
  }
  expect(
    (await request("contact-archive", { id: actor.id, archived: "false" }))
      .status,
  ).toBe(422);
  expect(
    (await request("contact-update", { id: actor.id, projectId: actor.id }))
      .status,
  ).toBe(422);
  expect((await request(`contact?id=${actor.id}`)).status).toBe(404);
});
it("runs the contact lifecycle and follow-up through literal endpoints", async () => {
  const created = await request("contacts", {
    name: "Mae",
    project: "sales",
    valueCents: 1234,
  });
  expect(created.status).toBe(201);
  const {
    data: { id },
  } = await created.json();
  expect(
    await (await request("contact-update", { id, stage: "contacted" })).json(),
  ).toMatchObject({ ok: true, data: { stage: "contacted" } });
  const logged = await request("interaction", {
    contactId: id,
    title: "Talking to Mae",
    createFollowUpTask: { title: "Send mail" },
  });
  expect(logged.status).toBe(201);
  const {
    data: { task },
  } = await logged.json();
  const detail = await (await request(`contact?id=${id}`)).json();
  expect(detail.data).toMatchObject({
    contact: { id, stage: "meeting" },
    interactions: [{ title: "Talking to Mae", taskNum: task.num }],
    meetings: [],
  });
  expect(
    await (await request("contacts?project=sales&q=mae&stage=meeting")).json(),
  ).toMatchObject({
    data: {
      contacts: [{ id }],
      pipeline: { meetingCount: 1, totalValueCents: 1234 },
    },
  });
  expect(
    (await request("contact-archive", { id, archived: true })).status,
  ).toBe(200);
  expect((await (await request("contacts")).json()).data.contacts).toHaveLength(
    0,
  );
  expect(
    (await (await request("contacts?includeArchived=true")).json()).data
      .contacts,
  ).toHaveLength(1);
});

it("requires admin to archive a contact but allows work to restore it", async () => {
  const {
    data: { id },
  } = await (
    await request("contacts", { project: "sales", name: "Scopes" })
  ).json();
  const auth = { authorization: "DPoP connected" };
  const connectionId = crypto.randomUUID();
  const change = async (scope: string, archived: boolean) => {
    const scopes = [scope];
    const connection = { actor, connectionId, scopes };
    vi.mocked(oauthActor).mockResolvedValueOnce(connection);
    if (!archived || scope === "zack:admin") {
      vi.mocked(oauthActor).mockResolvedValueOnce(connection);
      vi.mocked(connectedAgent).mockResolvedValueOnce({ agent: actor, scopes });
    }
    return request("contact-archive", { id, archived }, auth);
  };
  expect((await change("zack:work", true)).status).toBe(403);
  expect(connectedAgent).not.toHaveBeenCalled();
  expect(
    (await (await change("zack:admin", true)).json()).data.archivedAt,
  ).toBeTruthy();
  expect(
    (await (await change("zack:work", false)).json()).data.archivedAt,
  ).toBeNull();
});

it("returns 422 for interaction timestamps outside the supported UTC range", async () => {
  expect(
    (
      await request("interaction", {
        contactId: actor.id,
        title: "Range",
        occurredAt: "9999-12-31T23:59:59-01:00",
      })
    ).status,
  ).toBe(422);
});
