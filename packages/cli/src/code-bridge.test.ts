import { type ChildProcess, spawn } from "node:child_process";
import { once } from "node:events";
import { createServer, type Server, type ServerResponse } from "node:http";
import type { AddressInfo } from "node:net";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const source = fileURLToPath(new URL("./code-bridge.ts", import.meta.url));
let server: Server;
let child: ChildProcess;
let listening: ServerResponse | undefined;
let closed = false;
let answers: Record<string, unknown>[];
const send = (message: object) =>
  child.stdin?.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
// A busy machine needs seconds to start the child.
const patient = { timeout: 15_000 };
const listen = async () => {
  send({ id: "listen:0", method: "subscriptions/listen", params: {} });
  await vi.waitFor(
    () => expect(answers).toEqual([{ method: "acknowledged" }]),
    patient,
  );
};
const ends = async () => {
  child.stdin?.end();
  const [code] = await once(child, "exit");
  expect(code).toBe(0);
};

beforeEach(async () => {
  answers = [];
  closed = false;
  // A server that keeps the stream of a subscription open, as Zack does.
  server = createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => {
      body += chunk;
    });
    request.on("end", () => {
      const { id, method } = JSON.parse(body);
      response.writeHead(200, { "content-type": "text/event-stream" });
      if (method !== "subscriptions/listen")
        return response.end(`data: ${JSON.stringify({ id, result: {} })}\n\n`);
      listening = response;
      response.on("close", () => {
        closed = true;
      });
      response.write(': keepalive\n\ndata: {"method":"acknowledged"}\n\n');
    });
  });
  await once(server.listen(0, "127.0.0.1"), "listening");
  const url = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const script = `import { serveCodeBridge } from ${JSON.stringify(source)};
    await serveCodeBridge(async () => ({ url: ${JSON.stringify(url)}, token: "invented" }));`;
  child = spawn("bun", ["-e", script], { stdio: ["pipe", "pipe", "inherit"] });
  if (child.stdout)
    createInterface({ input: child.stdout }).on("line", (line) =>
      answers.push(JSON.parse(line)),
    );
});
afterEach(() => {
  child.kill("SIGKILL");
  server.closeAllConnections();
  server.close();
});

it("hands on what a subscription says at once, and other calls beside it", async () => {
  await listen();
  listening?.write('data: {"method":"changed"}\n\n');
  await vi.waitFor(() => expect(answers).toHaveLength(2), patient);
  send({ id: 1, method: "tools/list" });
  await vi.waitFor(() => expect(answers).toHaveLength(3), patient);
  expect(answers.slice(1)).toEqual([
    { method: "changed" },
    { id: 1, result: {} },
  ]);
  expect(closed).toBe(false);
});

it("ends a subscription when the client cancels it", async () => {
  await listen();
  send({
    method: "notifications/cancelled",
    params: { requestId: "listen:0" },
  });
  await vi.waitFor(() => expect(closed).toBe(true), patient);
  expect(answers).toHaveLength(1);
});

it("ends with its input, also while a subscription is open", async () => {
  await listen();
  await ends();
  expect(answers).toHaveLength(1);
});

it("ends with its input after an id was used twice", async () => {
  await listen();
  send({ id: "listen:0", method: "subscriptions/listen", params: {} });
  await vi.waitFor(() => expect(answers).toHaveLength(2), patient);
  await ends();
});

it("ends with its input after an id was used again behind its cancel", async () => {
  await listen();
  send({
    method: "notifications/cancelled",
    params: { requestId: "listen:0" },
  });
  send({ id: "listen:0", method: "subscriptions/listen", params: {} });
  await vi.waitFor(() => expect(answers).toHaveLength(2), patient);
  await ends();
});

it("reports a broken frame, closes that subscription and ends", async () => {
  await listen();
  listening?.write("data: {broken\n\n");
  await vi.waitFor(() => expect(closed).toBe(true), patient);
  await vi.waitFor(() => expect(answers).toHaveLength(2), patient);
  expect(answers[1]).toMatchObject({ id: "listen:0", error: { code: -32000 } });
  await ends();
});

it("ends with its input after a subscription without an id", async () => {
  send({ method: "subscriptions/listen", params: {} });
  await vi.waitFor(() => expect(closed).toBe(true), patient);
  await ends();
});
