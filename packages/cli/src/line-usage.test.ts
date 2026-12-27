import { expect, it } from "vitest";
import type { Session } from "./line-state.ts";
import { turnUsage } from "./line-usage.ts";

const zero = {
  input_tokens: 0,
  cache_creation_input_tokens: 0,
  cache_read_input_tokens: 0,
  output_tokens: 0,
};
const row = {
  type: "result",
  duration_ms: 100,
  duration_api_ms: 0,
  usage: zero,
  total_cost_usd: 7,
  modelUsage: { sample: { inputTokens: 10000, costUSD: 7 } },
};

it("reads compaction and local commands separately from the session totals", () => {
  const compact = turnUsage();
  compact.claude(
    {
      ...row,
      model_usage_since_last_result: {
        sample: {
          inputTokens: 6,
          cacheCreationInputTokens: 3,
          cacheReadInputTokens: 100,
          outputTokens: 7,
          costUSD: 0.25,
        },
      },
    },
    false,
  );
  expect(compact.read()).toEqual({
    model: "sample",
    in: 9,
    cached: 100,
    out: 7,
    usd: 0.25,
    ms: 100,
  });
  const local = turnUsage();
  local.claude({ ...row, model_usage_since_last_result: {} }, false);
  expect(local.read()).toEqual({ in: 0, cached: 0, out: 0, usd: 0, ms: 100 });
});

it("never borrows a cumulative cost on resume when only token counts are known", () => {
  const report = {
    ...row,
    usage: {
      ...zero,
      input_tokens: 9,
      cache_creation_input_tokens: 4,
      cache_read_input_tokens: 6,
      output_tokens: 2,
    },
  };
  const fresh = turnUsage();
  fresh.claude(report, true);
  expect(fresh.read()).toEqual({ in: 13, cached: 6, out: 2, usd: 7, ms: 100 });
  const resumed = turnUsage();
  resumed.claude(report, false);
  expect(resumed.read()).toEqual({ in: 13, cached: 6, out: 2, ms: 100 });
  resumed.claude({ type: "result", is_error: true }, false);
  expect(resumed.read()).toEqual({
    in: 13,
    cached: 6,
    out: 2,
    ms: expect.any(Number),
  });
});

it("combines models, omits unfinished output and rejects malformed fields", () => {
  const meter = turnUsage();
  meter.claude(
    {
      ...row,
      model_usage_since_last_result: {
        one: {
          inputTokens: 2,
          cacheReadInputTokens: 3,
          outputTokens: 4,
          costUSD: 0.5,
        },
        two: {
          inputTokens: 1,
          cacheReadInputTokens: 2,
          outputTokens: 3,
          costUSD: 0.125,
        },
      },
    },
    false,
  );
  expect(meter.read()).toEqual({
    in: 3,
    cached: 5,
    out: 7,
    usd: 0.625,
    ms: 100,
  });
  meter.claude(
    {
      type: "assistant",
      message: { id: "a", usage: { ...zero, output_tokens: 6 } },
    },
    false,
  );
  expect(meter.read()).toEqual({ in: 3, cached: 5, ms: expect.any(Number) });
  const failed = turnUsage();
  failed.codex({
    type: "turn.failed",
    model: "private words",
    usage: { input_tokens: -2, cached_input_tokens: 0.3, output_tokens: 8 },
  });
  expect(failed.read()).toEqual({ out: 8, ms: expect.any(Number) });
});

it("takes one Codex turn out of the running total of its conversation", () => {
  const session: Session = { id: "a", started: false };
  const turn = (n: number, extra = 0) => {
    const meter = turnUsage(session);
    session.started = true;
    meter.codex({
      type: "turn.completed",
      usage: {
        input_tokens: 100 * n + extra,
        cached_input_tokens: 40 * n,
        output_tokens: 10 * n,
      },
    });
    return meter.read();
  };
  const one = { in: 60, cached: 40, out: 10, ms: expect.any(Number) };
  expect(turn(1)).toEqual(one);
  expect(turn(2, 7)).toEqual({ ...one, in: 67 });
  // A conversation from before this version has no known start.
  delete session.total;
  expect(turn(3)).toEqual({ ms: expect.any(Number) });
  expect(turn(4)).toEqual(one);
});

it("keeps the numbers of a new Codex conversation after its first turn is stopped", () => {
  const session: Session = { id: "a", started: false };
  turnUsage(session).codex({ type: "thread.started", thread_id: "a" });
  session.started = true;
  const next = turnUsage(session);
  next.codex({
    type: "turn.completed",
    usage: { input_tokens: 100, cached_input_tokens: 40, output_tokens: 10 },
  });
  expect(next.read()).toEqual({
    in: 60,
    cached: 40,
    out: 10,
    ms: expect.any(Number),
  });
});
