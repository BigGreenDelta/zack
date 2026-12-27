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
  const runs: (typeof run & { taken?: string[] })[] = [];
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
    caps: ["threads"],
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

it("waits for a spare slot to report a finished run's additions", async () => {
  const { events, runs, post } = setup();
  const finished = { ...run, taken: ["more"] };
  runs.push(finished);
  post.mockRejectedValueOnce(new Error());
  events.now();
  await vi.advanceTimersByTimeAsync(0);
  runs.pop();
  for (let i = 0; i < 8; i++) runs.push({ ...run, id: String(i) });
  events.changed();
  await vi.advanceTimersByTimeAsync(1000);
  expect(post).toHaveBeenCalledTimes(2);
  expect(post.mock.calls[1][0]).toMatchObject({ runs });
  runs.pop();
  events.changed();
  await vi.advanceTimersByTimeAsync(250);
  expect(post.mock.calls[2][0]).toMatchObject({ runs: [...runs, finished] });
  expect(post.mock.calls[3][0]).toMatchObject({ runs });
  events.close();
});

it("holds eight recent steps until announced and uses one separate slot", async () => {
  const { events, runs, post } = setup();
  const steps = Array.from({ length: 10 }, (_, i) => ({
    name: "Read",
    text: String(i),
  }));
  const held = Promise.withResolvers<void>();
  runs.push(run);
  events.changed();
  for (const step of steps) events.step(run.id, step);
  await vi.advanceTimersByTimeAsync(249);
  expect(post).not.toHaveBeenCalled();
  post.mockResolvedValueOnce().mockReturnValueOnce(held.promise);
  await vi.advanceTimersByTimeAsync(2);
  expect(post.mock.calls[1][0]).toEqual({
    kind: "steps",
    instance: "here",
    run: run.id,
    steps: steps.slice(-8),
  });
  events.step(run.id, steps[0]);
  events.now();
  await vi.advanceTimersByTimeAsync(2000);
  expect(post.mock.calls[2][0]).toMatchObject({ kind: "state", seq: 2 });
  expect(post).toHaveBeenCalledTimes(3);
  held.reject(new Error());
  await vi.advanceTimersByTimeAsync(1);
  expect(post.mock.calls[3][0]).toMatchObject({ steps: [steps[0]] });
  events.step(run.id, steps[1]);
  await vi.advanceTimersByTimeAsync(998);
  expect(post).toHaveBeenCalledTimes(4);
  await vi.advanceTimersByTimeAsync(2);
  expect(post.mock.calls[4][0]).toMatchObject({ steps: [steps[1]] });
  events.step(run.id, steps[2]);
  runs.pop();
  events.changed();
  await vi.advanceTimersByTimeAsync(2000);
  expect(post).toHaveBeenCalledTimes(6);
  expect(post.mock.calls[5][0]).toMatchObject({ kind: "state", runs: [] });
  events.close();
});

it("keeps a separate batch for every active run and rotates through them", async () => {
  const { events, post, runs } = setup();
  const step = { name: "Read", text: "first" };
  runs.push(run, { ...run, id: "two" });
  events.changed();
  events.step("one", step);
  events.step("two", { name: "Edit", text: "second" });
  await vi.advanceTimersByTimeAsync(251);
  expect(post.mock.calls[0][0]).toMatchObject({ caps: ["threads"], runs });
  expect(post.mock.calls[1][0]).toMatchObject({ run: "one", steps: [step] });
  events.step("one", step);
  runs.push({ ...run, id: "three" });
  events.changed();
  events.step("three", { name: "Read", text: "third" });
  await vi.advanceTimersByTimeAsync(1000);
  expect(post.mock.calls[3][0]).toMatchObject({
    run: "two",
    steps: [{ name: "Edit", text: "second" }],
  });
  runs.shift();
  events.changed();
  await vi.advanceTimersByTimeAsync(2000);
  expect(post.mock.calls[5][0]).toMatchObject({
    run: "three",
    steps: [{ name: "Read", text: "third" }],
  });
  expect(post).toHaveBeenCalledTimes(6);
  events.close();
});

it("renews group runs every 15 seconds without private fields", async () => {
  const post = vi.fn(async (_body: object) => {});
  const events = lineEvents({
    instance: "current",
    program: "group",
    post,
    backoff: () => 1000,
    runs: () => [run],
  });
  events.now();
  await vi.advanceTimersByTimeAsync(30_000);
  expect(post).toHaveBeenCalledTimes(3);
  expect(post.mock.calls[2][0]).toEqual({
    kind: "state",
    instance: "current",
    seq: 3,
    runs: [{ run: run.id, startedAt: run.startedAt }],
  });
  events.close();
});

it("coalesces live text per announced run and forgets it on end", async () => {
  const { events, runs, post } = setup();
  runs.push(run, { ...run, id: "two" });
  events.changed();
  events.live(run.id, "a");
  events.live(run.id, "ab");
  events.live("two", "other");
  await vi.advanceTimersByTimeAsync(252);
  const drafts = () => post.mock.calls.map(([body]) => body).slice(1);
  expect(drafts()).toEqual([
    { kind: "live", instance: "here", run: "one", text: "ab" },
    { kind: "live", instance: "here", run: "two", text: "other" },
  ]);
  events.live(run.id, "abc");
  events.live(run.id, "abcd");
  await vi.advanceTimersByTimeAsync(990);
  expect(drafts()).toHaveLength(2);
  await vi.advanceTimersByTimeAsync(10);
  expect(drafts().at(-1)).toMatchObject({ text: "abcd" });
  events.live(run.id, "gone");
  runs.shift();
  events.changed();
  await vi.advanceTimersByTimeAsync(1200);
  expect(JSON.stringify(drafts())).not.toContain("gone");
  events.close();
});
