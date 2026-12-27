import { setTimeout as sleep } from "node:timers/promises";
import { expect, it, vi } from "vitest";
import { fetchApi } from "./client.ts";
import { runChores } from "./line-chores.ts";

vi.mock("./client.ts", () => ({ fetchApi: vi.fn() }));
vi.mock("node:timers/promises", () => ({ setTimeout: vi.fn() }));

it.each([
  ["HTML", "<html>Not found</html>"],
  ["JSON", JSON.stringify({ ok: false, error: { code: "unknown" } })],
])("backs off for an hour on an older server's %s 404", async (_, body) => {
  const controller = new AbortController();
  const poll = vi
    .mocked(fetchApi)
    .mockClear()
    .mockImplementation(async () => new Response(body, { status: 404 }));
  let elapsed = 0;
  vi.mocked(sleep).mockImplementation(async (ms = 0) => {
    elapsed += ms;
    if (elapsed >= 35_000) controller.abort();
  });
  await runChores(
    { name: "claude", run: vi.fn() },
    async () => ({ url: "https://example.test", token: "test" }),
    () => false,
    controller.signal,
  );
  expect(poll).toHaveBeenCalledTimes(1);
  expect(elapsed).toBe(3_600_000);
});

it.each([200, 409])(
  "retries the same answer across a restart until %i",
  async (status) => {
    const controller = new AbortController();
    const run = vi.fn(async () => ({ text: "answer" }));
    const delays: number[] = [];
    vi.mocked(sleep).mockImplementation(async (ms = 0) => {
      delays.push(ms);
      if (ms >= 10000) controller.abort();
    });
    const send = vi
      .mocked(fetchApi)
      .mockReset()
      .mockResolvedValueOnce(Response.json({ id: "job", leaseSeconds: 30 }))
      .mockRejectedValueOnce(new Error("offline"))
      .mockResolvedValueOnce(new Response(null, { status: 503 }))
      .mockRejectedValueOnce(new Error("restarting"))
      .mockRejectedValueOnce(new Error("still restarting"))
      .mockResolvedValueOnce(Response.json({ state: "done" }, { status }))
      .mockImplementation(async () => {
        controller.abort();
        return new Response(null, { status: 204 });
      });
    await runChores(
      { name: "claude", run },
      async () => ({ url: "https://example.test", token: "test" }),
      () => false,
      controller.signal,
    );
    expect(run).toHaveBeenCalledTimes(1);
    expect(delays).toEqual([500, 1500, 2500, 3000]);
    expect(
      send.mock.calls.slice(1, 6).map(([, path, init]) => [path, init?.body]),
    ).toEqual(
      Array(5).fill([
        "/api/v1/chores/job/answer",
        JSON.stringify({ text: "answer" }),
      ]),
    );
    expect(send.mock.calls[6][1]).toMatch(/next$/);
  },
);

it.each([
  [undefined, 1],
  [2, 2],
])(
  "runs chores side by side up to the server's limit of %s",
  async (atOnce, most) => {
    const controller = new AbortController();
    let id = 0;
    let running = 0;
    let peak = 0;
    let ended = 0;
    const until = async (done: () => boolean) => {
      while (!done()) await new Promise((resolve) => setTimeout(resolve, 1));
    };
    vi.mocked(sleep).mockImplementation(async () => undefined);
    vi.mocked(fetchApi)
      .mockReset()
      .mockImplementation(async (_url, path) => {
        if (!path.endsWith("/next")) return Response.json({ state: "done" });
        if (id === 4) {
          await until(() => ended === 4);
          controller.abort();
          return new Response(null, { status: 204 });
        }
        return Response.json({ id: `job-${++id}`, leaseSeconds: 30, atOnce });
      });
    const run = vi.fn(async () => {
      peak = Math.max(peak, ++running);
      await until(() => peak >= most);
      await new Promise((resolve) => setTimeout(resolve, 5));
      running--;
      ended++;
      return { text: "answer" };
    });
    await runChores(
      { name: "claude", run },
      async () => ({ url: "https://example.test", token: "test" }),
      () => false,
      controller.signal,
    );
    expect(run).toHaveBeenCalledTimes(4);
    expect(peak).toBe(most);
    expect(running).toBe(0);
  },
);
