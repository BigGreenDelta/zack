import { eq } from "drizzle-orm";
import { expect, it } from "vitest";
import {
  agentTools,
  FakeAgentModel,
  openSession,
  runAgentTurn,
  startTurn,
} from "../src/agent/index.ts";
import { defaultAreas, initializeAreas } from "../src/areas.ts";
import { createTestDb } from "../src/db/testing.ts";
import { provisionActor, schema } from "../src/index.ts";

it("keeps the Slack prefix stable across steps, area changes and block windows", async () => {
  const database = await createTestDb();
  const { db } = database;
  try {
    const [user] = await db
      .insert(schema.user)
      .values({
        id: "lea",
        name: "Lea Sommer",
        email: "lea@example.test",
      })
      .returning();
    const requester = await provisionActor(db, user);
    await initializeAreas(db, [...defaultAreas(undefined), "slack"].join(","));
    const [task] = await db
      .insert(schema.task)
      .values(
        Array.from({ length: 20 }, (_, i) => ({
          title: `Reise ${i}`,
          creatorId: requester.id,
          assigneeId: requester.id,
          status: "todo" as const,
          body: "Grüße aus Köln. ".repeat(i === 0 ? 500 : 10),
        })),
      )
      .returning();
    const session = await openSession(db, "slack:prefix");
    const wikiCalls = [
      { action: "list" },
      { action: "create", title: "Reise", slug: "reise" },
    ];
    const model = new FakeAgentModel(async (_, step) => {
      if (step === 0)
        await db
          .update(schema.workspaceArea)
          .set({ enabled: false })
          .where(eq(schema.workspaceArea.area, "wiki"));
      if (step % 3 !== 2)
        return {
          content: [
            {
              type: "tool_use",
              id: `call-${step}`,
              caller: { type: "direct" },
              name: wikiCalls[step] ? "zack_doc" : "zack_task",
              input:
                wikiCalls[step] ??
                (step % 3 === 1
                  ? { action: "get", id: task.num }
                  : { action: "list", mine: true }),
            },
          ],
          stopReason: "tool_use",
        };
      return {
        content: [{ type: "text", text: "Fertig.", citations: null }],
        stopReason: "end_turn",
      };
    });
    for (let turn = 1; turn <= 13; turn++) {
      const request = `Turn ${turn}`;
      await startTurn(db, session.id, request, requester.id, request);
      const result = await runAgentTurn({
        runtime: { db },
        model,
        sessionId: session.id,
        turnId: request,
        requester,
        via: "slack",
        request,
      });
      expect(result.cards).toEqual([]);
    }
    const { requests } = model;
    expect(requests).toHaveLength(13 * 3);
    const [first] = requests;
    const bytes = Buffer.byteLength(JSON.stringify(first.tools));
    console.log("Slack tool catalog", bytes, "bytes");
    expect(first.tools).toEqual(agentTools);
    expect(bytes).toBeLessThanOrEqual(16_000);
    for (const step of [0, 1])
      expect(requests[step + 1].messages.at(-1)?.content).toMatchObject([
        {
          type: "tool_result",
          tool_use_id: `call-${step}`,
          is_error: true,
          content: expect.stringContaining("Wiki"),
        },
      ]);
    const resultAt = (index: number) => {
      const blocks = requests[index].messages.at(-1)?.content;
      const result = Array.isArray(blocks) ? blocks[0] : undefined;
      if (result?.type !== "tool_result" || typeof result.content !== "string")
        throw new Error("Missing tool result");
      expect(result.content.length).toBeLessThanOrEqual(6_000);
      return JSON.parse(result.content);
    };
    const detail = resultAt(5);
    expect(detail).toMatchObject({
      truncated: true,
      keys: expect.arrayContaining(["body"]),
      preview: { num: task.num, body: expect.stringContaining("Grüße") },
      hint: "Filter more narrowly or open one item by id/slug.",
    });
    expect(detail.totalBytes).toBeGreaterThan(
      Buffer.byteLength(task.body ?? ""),
    );
    const list = resultAt(4);
    expect(list).toMatchObject({ truncated: true, count: 20 });
    expect(list.preview[0].num).toBe(task.num);
    expect(list.preview.length).toBeLessThan(list.count);

    const prefixes = requests.map(({ system, tools }) =>
      JSON.stringify({ system, tools }),
    );
    expect(new Set(prefixes).size).toBe(1);
    for (const [index, { messages }] of requests.entries()) {
      if (index === 0) continue;
      if (index === 9 * 3) {
        // Turn 10 drops turns 1–4, then the window grows again.
        expect(messages[0]).toEqual({
          role: "user",
          content: [{ type: "text", text: "Turn 5" }],
        });
        expect(messages).toHaveLength(5 * 6 + 1);
        expect(messages[2].content).toMatchObject([
          {
            type: "tool_result",
            tool_use_id: "call-12",
            content: expect.stringContaining("omitted"),
          },
        ]);
        expect(messages.at(-2)?.role).toBe("assistant");
        continue;
      }
      const previous = requests[index - 1].messages;
      expect(messages.length).toBeGreaterThan(previous.length);
      expect(JSON.stringify(messages.slice(0, previous.length))).toBe(
        JSON.stringify(previous),
      );
    }
  } finally {
    await database.close();
  }
}, 30_000);
