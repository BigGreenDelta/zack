import { createInterface } from "node:readline";
import { type Credentials, localSessionId } from "./client.ts";
import { sseFrames } from "./relay-command.ts";

/** Code runs on the server; give it as long as the server allows. */
const timeout = 5 * 60_000;

/**
 * `zack mcp --code`: a stdio proxy to the server's Code Mode endpoint
 * (`/mcp/code`, two tools). It forwards each JSON-RPC message with this
 * installation's token, so a harness needs no sign-in of its own, and it
 * keeps no copy of the tools: the server describes them.
 */
export async function serveCodeBridge(current: () => Promise<Credentials>) {
  let protocol: string | undefined;
  const write = (message: unknown) =>
    process.stdout.write(`${JSON.stringify(message)}\n`);
  // A subscription stays open until the client ends it, or its input ends.
  const open = new Map<unknown, AbortController>();
  const forward = async (line: string): Promise<void> => {
    let message: {
      id?: string | number;
      method?: string;
      params?: {
        name?: string;
        requestId?: unknown;
        _meta?: Record<string, unknown>;
      };
    };
    try {
      message = JSON.parse(line);
    } catch {
      return;
    }
    const fail = (text: string) =>
      message.id !== undefined &&
      write({
        jsonrpc: "2.0",
        id: message.id,
        error: { code: -32000, message: text },
      });
    if (message.method === "notifications/cancelled")
      open.get(message.params?.requestId)?.abort();
    const lasting =
      message.method === "subscriptions/listen"
        ? new AbortController()
        : undefined;
    if (lasting) {
      // An id used again takes the place of the older subscription.
      open.get(message.id)?.abort();
      open.set(message.id, lasting);
    }
    try {
      const { url, token } = await current();
      const session = localSessionId();
      // Modern stdio clients declare the revision per call. HTTP mirrors
      // the envelope in headers, including on the opening server/discover.
      const revision =
        message.params?._meta?.["io.modelcontextprotocol/protocolVersion"];
      const version = typeof revision === "string" ? revision : protocol;
      const response = await fetch(`${url}/mcp/code`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${token}`,
          "content-type": "application/json",
          accept: "application/json, text/event-stream",
          "x-zack-via": "mcp",
          ...(session ? { "x-zack-session": session } : {}),
          ...(version ? { "mcp-protocol-version": version } : {}),
          ...(revision && message.method
            ? { "mcp-method": message.method }
            : {}),
          ...(revision &&
          (message.method === "tools/call" ||
            message.method === "prompts/get") &&
          message.params?.name
            ? { "mcp-name": message.params.name }
            : {}),
        },
        body: line,
        redirect: "error",
        signal: lasting?.signal ?? AbortSignal.timeout(timeout),
      });
      if (message.id === undefined) return;
      const stream = (response.headers.get("content-type") ?? "").includes(
        "event-stream",
      );
      if (lasting && stream && response.body) {
        // Pass each message on as it comes: the client waits for the first.
        const feed = sseFrames(({ data }) => write(JSON.parse(data)));
        const reader = response.body
          .pipeThrough(new TextDecoderStream())
          .getReader();
        for (;;) {
          const { done, value } = await reader.read();
          if (done) return;
          feed(value);
        }
      }
      const text = await response.text();
      const payloads = stream
        ? text
            .split("\n")
            .filter((part) => part.startsWith("data: "))
            .map((part) => part.slice(6))
        : [text];
      const answers = payloads.flatMap((payload) => {
        try {
          return [JSON.parse(payload)];
        } catch {
          return [];
        }
      });
      if (!answers.length) {
        const reason =
          /"message":"([^"]+)"/.exec(text)?.[1] ?? `HTTP ${response.status}`;
        fail(`Zack refused the call: ${reason}`);
        return;
      }
      for (const answer of answers) {
        if (message.method === "initialize")
          protocol = answer?.result?.protocolVersion ?? protocol;
        write(answer);
      }
    } catch (error) {
      if (!lasting?.signal.aborted)
        fail(error instanceof Error ? error.message : String(error));
    } finally {
      // Also after a broken frame: a stream left open keeps this process alive.
      lasting?.abort();
      if (open.get(message.id) === lasting) open.delete(message.id);
    }
  };
  const pending = new Set<Promise<void>>();
  for await (const line of createInterface({ input: process.stdin })) {
    if (!line.trim()) continue;
    // The version arrives with initialize; later calls may run in parallel.
    const call = forward(line).finally(() => pending.delete(call));
    pending.add(call);
    if (line.includes('"initialize"')) await call;
  }
  for (const lasting of open.values()) lasting.abort();
  await Promise.all(pending);
}
