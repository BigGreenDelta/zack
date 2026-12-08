import { expect, it } from "vitest";
import { runT3Turn } from "./t3-runner.ts";

it.each(["interrupted", "running"])(
  "persists the thread before sending and uses the terminal T3 receipt (%s)",
  async (status) => {
    const calls: string[] = [];
    const abort = new AbortController();
    const reply = await runT3Turn(
      async (name, args) => {
        calls.push(name);
        if (name === "t3_thread_launch") {
          expect(args).not.toHaveProperty("message");
          return { threadId: "thread-1" };
        }
        if (name === "t3_thread_send") {
          expect(calls.at(-2)).toBe("persist:thread-1");
          abort.abort();
          return { runId: "turn-1" };
        }
        expect(args).toMatchObject({ threadId: "thread-1", runId: "turn-1" });
        return {
          runId: "turn-1",
          status:
            name === "t3_thread_interrupt" ? "interrupt_requested" : status,
        };
      },
      { projectId: "project", task: 1, prompt: "Fixture", lease: "lease-1" },
      async (thread) => {
        calls.push(`persist:${thread}`);
      },
      abort.signal,
    );
    expect(calls).toContain("t3_thread_interrupt");
    expect(reply).toMatchObject(
      status === "interrupted" ? { stopConfirmed: true } : { unknown: true },
    );
  },
);

it("returns the exact provider turn ID when T3 suspends", async () => {
  const reply = await runT3Turn(
    async (name, args) => {
      if (name === "t3_thread_launch") return { threadId: "thread-1" };
      if (name === "t3_thread_send") return { runId: "provider-turn-1" };
      expect(args).toMatchObject({
        threadId: "thread-1",
        runId: "provider-turn-1",
      });
      return { status: "waiting", runId: "provider-turn-1" };
    },
    { projectId: "project", task: 1, prompt: "Fixture", lease: "lease-1" },
    async () => {},
    AbortSignal.timeout(1000),
  );
  expect(reply).toMatchObject({
    externalRef: "thread-1",
    providerRunId: "provider-turn-1",
    result: { outcome: "needs_input" },
  });
});
