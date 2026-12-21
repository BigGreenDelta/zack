/**
 * bun --no-env-file packages/core/eval/surface-eval.ts --reps 3 --budget-usd 5
 * Real MCP handlers over in-process HTTP. Code Mode runs the same QuickJS
 * sandbox directly, without the deployment's worker or transport authentication.
 */
import type Anthropic from "@anthropic-ai/sdk";
import { createMcpHandler } from "@modelcontextprotocol/server";
import { eq } from "drizzle-orm";
import {
  createCodeMcp,
  prepareApply,
} from "../../../apps/web/src/server/code.server.ts";
import { browserOnly, permits, scopesFor } from "../src/access.ts";
import { executeCode } from "../src/code/sandbox.ts";
import { zackProvider } from "../src/code/zack.ts";
import {
  callOp,
  invokeOp,
  manifest,
  type OpContext,
  readAreas,
  schema,
} from "../src/index.ts";
import { createZackMcp, zackVersion } from "../src/mcp.ts";
import { measure, type Trial } from "./agent-multistep.ts";

const cases = [
  {
    id: "task.get",
    request: "What order number is in Z-1? Reply with the number.",
    answer: "PO-461",
  },
  {
    id: "search",
    request: "Find the task about the courier and tell me its title.",
    answer: "Book courier for Oslo",
  },
  {
    id: "doc.get",
    request: "Read the shipping page and tell me the dock number.",
    answer: "D-17",
  },
  { id: "task.claim", request: "Claim Z-1 for yourself." },
  { id: "comment.add", request: 'Comment exactly "Label printed" on Z-1.' },
  {
    id: "task.stand",
    request:
      'Save this Stand on Z-1. Goal "Ship order", done "Label printed", next "Call courier", where "Depot", open "Pickup time".',
  },
  {
    id: "task.status",
    request: 'Close Z-1 as done with the proof "Carrier receipt R-82".',
  },
  {
    id: "task.create",
    request: 'Create one draft task for @lea titled "Buy labels".',
  },
] as const;
const paths = ["/mcp", "/mcp/code"] as const;
type Item = (typeof cases)[number] & { group: (typeof paths)[number] };
type Tool = {
  name: string;
  description: string;
  inputSchema: Record<string, unknown>;
};
type Result = { content: { type: "text"; text: string }[]; isError?: boolean };

async function run({ db, owner, model, counts }: Trial, item: Item) {
  const human: OpContext = { actor: owner, via: "api", now: new Date(), db };
  await callOp(human, "agent.create", { handle: "courier" });
  const [actor] = await db
    .select()
    .from(schema.actor)
    .where(eq(schema.actor.handle, "courier"));
  await callOp(human, "task.create", {
    title: "Book courier for Oslo",
    body: "Order PO-461",
    assignee: actor.handle,
  });
  await callOp(human, "doc.create", {
    slug: "shipping",
    title: "Shipping",
    standMd: "Use dock D-17.",
  });
  const scopes = scopesFor("work");
  const ctx = (): OpContext => ({
    db,
    actor,
    via: "mcp",
    scopes,
    now: new Date(),
  });
  const areas = () => readAreas(db);
  const completed: string[] = [];
  const provider = zackProvider(
    actor.id,
    async () => ctx(),
    false,
    manifest,
    true,
  );
  const handler = createMcpHandler(() =>
    item.group === "/mcp"
      ? createZackMcp(
          manifest,
          async (name, input) => {
            const data = await invokeOp(ctx(), name, input);
            completed.push(name);
            return data;
          },
          scopes,
          zackVersion,
          areas,
        )
      : createCodeMcp(
          async ({ code, dryRun = false }) => {
            const result = await executeCode(
              code,
              [
                {
                  ...provider,
                  methods: provider.methods.map((method) => ({
                    ...method,
                    async invoke(input, deadline) {
                      const outcome = await method.invoke(input, deadline);
                      completed.push(method.name);
                      return outcome;
                    },
                  })),
                },
              ],
              dryRun,
            );
            return result;
          },
          zackVersion,
          async () => {},
          areas,
          (op) => permits(scopes, op) && !browserOnly.has(op.name),
          prepareApply(actor.id, async () => ctx()),
        ),
  );
  let id = 0;
  async function rpc<T>(method: string, params: unknown): Promise<T> {
    const response = await handler.fetch(
      new Request(`https://zack.example${item.group}`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          accept: "application/json, text/event-stream",
          "mcp-protocol-version": "2025-11-25",
        },
        body: JSON.stringify({ jsonrpc: "2.0", id: ++id, method, params }),
      }),
    );
    const text = await response.text();
    const payload = JSON.parse(text.match(/^data: (.*)$/m)?.[1] ?? text);
    if (!response.ok || payload.error)
      throw new Error(payload.error?.message ?? "MCP request failed");
    return payload.result;
  }
  const init = await rpc<{ instructions: string }>("initialize", {
    protocolVersion: "2025-11-25",
    capabilities: {},
    clientInfo: { name: "desktop", version: "1" },
  });
  const list = await rpc<{ tools: Tool[] }>("tools/list", {});
  counts.schemaBytes = Buffer.byteLength(JSON.stringify(list.tools));
  const tools = list.tools.map(({ name, description, inputSchema }) => ({
    name,
    description,
    input_schema: inputSchema,
  }));
  const messages: Anthropic.MessageParam[] = [
    { role: "user", content: item.request },
  ];
  let answer = "";
  for (let turn = 0; turn < 8; turn++) {
    const reply = await model.respond({
      system: init.instructions,
      tools,
      messages,
      toolChoice: turn === 7 ? "none" : "auto",
      maxTokens: 4000,
    });
    messages.push({ role: "assistant", content: reply.content });
    const results: Anthropic.ToolResultBlockParam[] = [];
    for (const block of reply.content) {
      if (block.type !== "tool_use") continue;
      const result = await rpc<Result>("tools/call", {
        name: block.name,
        arguments: block.input,
      });
      results.push({
        type: "tool_result",
        tool_use_id: block.id,
        content: result.content.map((c) => c.text).join("\n"),
        is_error: result.isError,
      });
    }
    if (!results.length) {
      if (reply.stopReason !== "end_turn") return false;
      answer = reply.content
        .map((b) => (b.type === "text" ? b.text : ""))
        .join("");
      break;
    }
    messages.push({ role: "user", content: results });
  }
  const events = await db
    .select()
    .from(schema.event)
    .where(eq(schema.event.via, "mcp"));
  if (
    !answer ||
    ("answer" in item && !completed.includes(item.id)) ||
    events.some((e) => e.op !== item.id)
  )
    return false;
  if ("answer" in item)
    return events.length === 0 && answer.includes(item.answer);
  const [task, other, ...rest] = await db
    .select()
    .from(schema.task)
    .orderBy(schema.task.num);
  if (!events.length || rest.length || (other && item.id !== "task.create"))
    return false;
  const comments = await callOp(human, "comment.list", { id: 1 });
  switch (item.id) {
    case "task.claim":
      return task.status === "doing" && task.assigneeId === actor.id;
    case "comment.add":
      return comments.length === 1 && comments[0].body === "Label printed";
    case "task.stand":
      return (
        task.stand?.goal === "Ship order" &&
        task.stand.done === "Label printed" &&
        task.stand.next === "Call courier" &&
        task.stand.where === "Depot" &&
        task.stand.open === "Pickup time"
      );
    case "task.status":
      return (
        task.status === "done" &&
        comments.length === 1 &&
        comments[0].body === "Carrier receipt R-82"
      );
    case "task.create":
      return (
        other?.title === "Buy labels" &&
        other.assigneeId === owner.id &&
        other.status === "draft"
      );
  }
}
await measure(
  cases.flatMap((item) => paths.map((group) => ({ ...item, group }))),
  run,
);
