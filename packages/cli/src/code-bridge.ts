import { createInterface } from "node:readline";
import { type Credentials, localSessionId } from "./client.ts";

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
  const forward = async (line: string): Promise<void> => {
    let message: { id?: string | number; method?: string };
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
    try {
      const { url, token } = await current();
      const session = localSessionId();
      const response = await fetch(`${url}/mcp/code`, {
        method: "POST",
        headers: {
          authorization: `Bearer ${token}`,
          "content-type": "application/json",
          accept: "application/json, text/event-stream",
          "x-zack-via": "mcp",
          ...(session ? { "x-zack-session": session } : {}),
          ...(protocol ? { "mcp-protocol-version": protocol } : {}),
        },
        body: line,
        redirect: "error",
        signal: AbortSignal.timeout(timeout),
      });
      if (message.id === undefined) return;
      const text = await response.text();
      const payloads = (response.headers.get("content-type") ?? "").includes(
        "event-stream",
      )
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
      fail(error instanceof Error ? error.message : String(error));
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
  await Promise.all(pending);
}
