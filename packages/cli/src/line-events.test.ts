import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { lineEvents } from "./line-events.ts";

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

const run = { id: "one", startedAt: "2026-01-01T00:00:00.000Z" };
const setup = () => {
  const post = vi.fn(async (_body: object, _signal: AbortSignal) => {});
  const runs: (typeof run)[] = [];
  const events = lineEvents({
    instance: "here",
    program: "codex",
    post,
    backoff: (n) => 1000 * n,
    runs: () => [...runs],
  });
  return { events, post, runs };
};

it("sends one snapshot per change and renews only a running state", async () => {
  const { events, runs, post } = setup();
  events.now();
  expect(post.mock.calls[0][0]).toEqual({
    kind: "state",
    instance: "here",
    program: "codex",
    seq: 1,
    caps: [],
    runs: [],
  });
  runs.push(run);
  events.changed();
  await vi.advanceTimersByTimeAsync(250);
  expect(post.mock.calls[1][0]).toMatchObject({ seq: 2, runs: [run] });
  await vi.advanceTimersByTimeAsync(15_000);
  expect(post.mock.calls[2][0]).toMatchObject({ seq: 3, runs: [run] });
  runs.pop();
  events.changed();
  await vi.advanceTimersByTimeAsync(30_000);
  expect(post).toHaveBeenCalledTimes(4);
  expect(post.mock.calls[3][0]).toMatchObject({ seq: 4, runs: [] });
  events.close();
});

it("keeps only the latest state behind a request or a retry", async () => {
  const { events, runs, post } = setup();
  const held = Promise.withResolvers<void>();
  post.mockReturnValueOnce(held.promise).mockRejectedValueOnce(new Error());
  events.now();
  runs.push(run);
  events.changed();
  await vi.advanceTimersByTimeAsync(300);
  runs[0] = { ...run, id: "two" };
  events.changed();
  await vi.advanceTimersByTimeAsync(300);
  expect(post).toHaveBeenCalledTimes(1);
  held.resolve();
  await vi.advanceTimersByTimeAsync(0);
  expect(post.mock.calls[1][0]).toMatchObject({ seq: 2, runs });
  runs.pop();
  events.changed();
  events.now();
  await vi.advanceTimersByTimeAsync(999);
  expect(post).toHaveBeenCalledTimes(2);
  await vi.advanceTimersByTimeAsync(1);
  expect(post.mock.calls[2][0]).toMatchObject({ seq: 3, runs: [] });
  events.close();
  expect(post.mock.calls[0][1].aborted).toBe(true);
});
