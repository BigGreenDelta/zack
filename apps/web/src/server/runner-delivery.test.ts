import { createHmac } from "node:crypto";
import { expect, it, vi } from "vitest";
import { workNotifier } from "./runner-delivery.server";

it("signs a notification containing a link and a stable delivery ID", async () => {
  const request = vi.fn(
    async (_url: URL, _init: RequestInit) =>
      new Response(null, { status: 204 }),
  );
  const secret = "local-webhook-signature-fixture-only";
  const send = workNotifier(
    {
      BETTER_AUTH_URL: "https://zack.example.test",
      ZACK_RUNNER_WEBHOOKS: JSON.stringify({
        fixture: { url: "https://bot.example.test/assigned", secret },
      }),
    },
    request,
  );
  const notice = {
    id: "fixture-notice",
    task: 54,
    delivery: { mode: "webhook", destination: "fixture" },
  } as const;
  await send(notice);
  const [url, init] = request.mock.calls[0];
  const headers = new Headers(init.headers);
  expect(url.href).toBe("https://bot.example.test/assigned");
  expect(JSON.parse(String(init.body))).toEqual({
    event: "task.assigned",
    task: "https://zack.example.test/?t=54",
    id: notice.id,
  });
  const expected = createHmac("sha256", secret)
    .update(`${headers.get("X-Zack-Timestamp")}.${init.body}`)
    .digest("hex");
  expect(headers.get("X-Zack-Signature")).toBe(`sha256=${expected}`);
  expect(headers.get("Idempotency-Key")).toBe(notice.id);
  expect(init.redirect).toBe("error");
});

it("refuses a destination outside the workspace allowlist", async () => {
  const request = vi.fn();
  const send = workNotifier(
    { BETTER_AUTH_URL: "https://zack.example.test" },
    request,
  );
  await expect(
    send({
      id: "fixture",
      task: 1,
      delivery: { mode: "webhook", destination: "unregistered" },
    }),
  ).rejects.toThrow("not configured");
  expect(request).not.toHaveBeenCalled();
});
