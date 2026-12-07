import { eq } from "drizzle-orm";
import { expect, it, vi } from "vitest";
import { stream } from "../../../apps/web/src/server/http.server";
import { createTestDb } from "../src/db/testing.ts";
import { type Actor, callOp, EventBus, schema } from "../src/index.ts";

const runtime = vi.hoisted(() => ({ get: vi.fn(), session: vi.fn() }));
vi.mock("../../../apps/web/src/server/runtime.server", () => ({
  getRuntime: runtime.get,
}));
vi.mock("../../../apps/web/src/server/auth.server", () => ({
  sessionActor: runtime.session,
  getAuth: vi.fn(),
}));

it("closes streams at revalidation after token revocation, disablement, or session end", async () => {
  const { db, close } = await createTestDb();
  const bus = new EventBus();
  runtime.get.mockResolvedValue({ db, bus });
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });

  async function check(
    headers: HeadersInit,
    invalidate: () => Promise<unknown>,
  ) {
    const abort = new AbortController();
    const response = await stream(
      new Request("http://localhost:4310/api/v1/stream", {
        headers,
        signal: abort.signal,
      }),
    );
    expect(response.status).toBe(200);
    const reader = response.body?.getReader();
    if (!reader) throw new Error("Missing stream body");
    try {
      expect(new TextDecoder().decode((await reader.read()).value)).toBe(
        ": connected\n\n",
      );
      await vi.advanceTimersByTimeAsync(15_000);
      expect(new TextDecoder().decode((await reader.read()).value)).toBe(
        ": heartbeat\n\n",
      );
      await invalidate();
      await vi.advanceTimersByTimeAsync(15_000);
      expect(await reader.read()).toMatchObject({ done: true });
    } finally {
      abort.abort();
    }
  }

  try {
    const [actor] = await db
      .insert(schema.actor)
      .values({
        handle: "stream-owner",
        name: "Owner",
        kind: "human",
        role: "owner",
      })
      .returning();
    const issueToken = (name: string) =>
      callOp({ db, actor, via: "api", now: new Date() }, "token.create", {
        name,
      });
    const first = await issueToken("First stream");
    await check({ authorization: `Bearer ${first.token}` }, async () => {
      await db
        .update(schema.apiToken)
        .set({ revokedAt: new Date().toISOString() })
        .where(eq(schema.apiToken.id, first.id));
    });
    const second = await issueToken("Second stream");
    await check({ authorization: `Bearer ${second.token}` }, async () => {
      await db
        .update(schema.actor)
        .set({ disabledAt: new Date().toISOString() })
        .where(eq(schema.actor.id, actor.id));
    });

    let session: Actor | null = actor;
    runtime.session.mockImplementation(async () => session);
    await check({}, async () => {
      session = null;
    });
  } finally {
    vi.useRealTimers();
    await close();
  }
}, 30_000);
