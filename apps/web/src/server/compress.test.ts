import { brotliDecompressSync, gunzipSync } from "node:zlib";
import { describe, expect, it } from "vitest";
import { acceptedEncoding, compressed } from "./compress.server";

const page = "<p>Aufgabe</p>".repeat(500);
const ask = (
  path: string,
  accept = "gzip, deflate, br",
  init: ResponseInit = {},
  body: BodyInit | null = page,
) =>
  compressed(
    new Request(`https://zack.example.test${path}`, {
      headers: { "accept-encoding": accept },
    }),
    new Response(body, {
      ...init,
      headers: { "content-type": "text/html; charset=utf-8", ...init.headers },
    }),
  );
const bytes = async (response: Response) =>
  Buffer.from(await response.arrayBuffer());

describe("compressed", () => {
  it("shrinks pages and operations to what the client accepts", async () => {
    const br = await ask("/alle", undefined, {
      status: 404,
      headers: { vary: "Cookie", "content-length": String(page.length) },
    });
    expect(br.status).toBe(404);
    expect(br.headers.get("content-encoding")).toBe("br");
    expect(br.headers.get("content-length")).toBeNull();
    expect(br.headers.get("vary")).toBe("Cookie, Accept-Encoding");
    const packed = await bytes(br);
    expect(packed.length).toBeLessThan(page.length / 10);
    expect(brotliDecompressSync(packed).toString()).toBe(page);

    const gzip = await ask("/api/v1/op/task.list", "gzip", {
      headers: { "content-type": "application/json" },
    });
    expect(gunzipSync(await bytes(gzip)).toString()).toBe(page);
  });

  it.each([
    ["sign-in", "/api/auth/get-session", {}],
    ["MCP", "/mcp/code", {}],
    ["a sign-in link", "/login/link?token=x", {}],
    ["an invitation", "/willkommen", {}],
    ["a revealed key", "/api/v1/op/key.reveal", {}],
    ["the same, spelled otherwise", "/api/v1/op/key%2Ereveal", {}],
    [
      "an event stream",
      "/api/v1/op/x",
      { "content-type": "text/event-stream" },
    ],
    ["what is compressed already", "/", { "content-encoding": "gzip" }],
    ["a short answer", "/", { "content-length": "12" }],
  ])("leaves %s alone", async (_what, path, headers) => {
    const response = await ask(path, undefined, { headers });
    expect(response.headers.get("content-encoding")).not.toBe("br");
    expect((await bytes(response)).toString()).toBe(page);
  });

  it("sends each part of a streaming page at once", async () => {
    let finish = () => {};
    const response = await ask(
      "/",
      "br",
      {},
      new ReadableStream({
        start(controller) {
          controller.enqueue(new TextEncoder().encode("<h1>Heute</h1>"));
          finish = () => controller.close();
        },
      }),
    );
    const reader = (response.body as ReadableStream<Uint8Array>).getReader();
    const first = await reader.read();
    expect(first.value?.length).toBeGreaterThan(0);
    finish();
    while (!(await reader.read()).done);
  });

  it("respects a refused encoding", () => {
    expect(acceptedEncoding("br;q=0, gzip")).toBe("gzip");
    expect(acceptedEncoding("identity")).toBeNull();
    expect(acceptedEncoding(null)).toBeNull();
  });
});
