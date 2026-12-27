import { expect, it } from "vitest";
import {
  agentCandidate,
  agentFormHandle,
  suggestedAgent,
} from "../src/agent-name.ts";
import {
  callOp,
  invokeOpWithEvents,
  provisionActor,
  schema,
} from "../src/index.ts";
import { realRules } from "./any-db.ts";

it("keeps the full ending after normalization, numbering and truncation", () => {
  const person = "a".repeat(70);
  const taken = new Set([`aerger-ca-${person}`]);
  expect(suggestedAgent("Ärger Café", person, taken)).toBe(
    `aerger-2-${person}`,
  );
  expect(agentCandidate("a".repeat(80), "anna", 2)).toBe(
    `${"a".repeat(73)}-2-anna`,
  );
});

it("moves owned handles with the person and reverts the whole change", async () => {
  const test = await realRules();
  try {
    const { db } = test;
    const [user] = await db
      .insert(schema.user)
      .values({ id: "one", name: "Ada", email: "ada@example.test" })
      .returning();
    const actor = await provisionActor(db, user);
    const ctx = { db, actor, via: "api" as const, now: new Date() };
    const api = { ...ctx, externalAgentCreation: true };
    const first = await callOp(api, "agent.create", { handle: "ada-helper" });
    expect(first.handle).toBe("ada-helper-ada");
    const second = await callOp(api, "agent.create", { handle: first.handle });
    expect(second.handle).toBe("ada-helper-2-ada");
    const other = await callOp(ctx, "agent.create", {
      handle: "ada-helper-anna",
    });
    const old = await callOp(ctx, "agent.create", { handle: "legacy" });
    await callOp(ctx, "actor.update", { handle: first.handle, disabled: true });
    const change = await invokeOpWithEvents(ctx, "actor.update", {
      handle: "ada",
      newHandle: "anna",
    });
    const actors = () => callOp(ctx, "actor.list", { disabled: true });
    const list = await actors();
    const handle = (id: string) => list.find((a) => a.id === id)?.handle;
    expect(handle(first.id)).toBe("ada-helper-3-anna");
    expect(handle(second.id)).toBe("ada-helper-2-anna");
    expect(handle(other.id)).toBe(other.handle);
    expect(handle(old.id)).toBe("legacy");
    expect(
      await callOp(ctx, "actor.list", {
        query: "@ada-helper-ada",
        disabled: true,
      }),
    ).toContainEqual(expect.objectContaining({ id: first.id }));
    await callOp(ctx, "history.revert", { id: change.events?.[0] ?? "" });
    const restored = await actors();
    for (const a of [actor, first, second, old, other])
      expect(restored).toContainEqual(
        expect.objectContaining({ id: a.id, handle: a.handle }),
      );
    expect(
      await callOp(ctx, "actor.update", { handle: "legacy", name: "New" }),
    ).toMatchObject({ handle: "legacy-ada" });
    expect(
      await callOp(ctx, "actor.update", {
        handle: "legacy",
        newHandle: "ada-helper",
      }),
    ).toMatchObject({ handle: "ada-helper-3-ada" });
    await expect(
      callOp(ctx, "actor.update", { handle: "ada", newHandle: "x".repeat(79) }),
    ).rejects.toMatchObject({ code: "validation" });
    expect(await actors()).toContainEqual(
      expect.objectContaining({ id: actor.id, handle: "ada" }),
    );
  } finally {
    await test.close();
  }
}, 60000);

it("tracks the name until an edit and resumes after clearing, even for a saved custom handle", () => {
  const taken = new Set(["home-helper-anna"]);
  const edit = (handle: string, typed?: string) =>
    agentFormHandle(
      { name: "Scout", handle },
      "Hôme Helper",
      typed,
      "anna",
      taken,
    );
  expect(edit("scout-anna")).toBe("home-helper-2-anna");
  expect(edit("scout")).toBe("home-helper-2-anna");
  expect(edit("scout-anna", "custom")).toBe("custom-anna");
  expect(edit("custom-anna")).toBe("custom-anna");
  expect(edit("custom-anna", "")).toBe("home-helper-2-anna");
  expect(
    agentFormHandle(undefined, "Hôme Helper", undefined, "anna", taken),
  ).toBe("home-helper-2-anna");
});
