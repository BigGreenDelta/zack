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
