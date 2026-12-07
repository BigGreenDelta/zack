import { createMcpHandler } from "@modelcontextprotocol/server";
import { type ManifestEntry, manifest, operations } from "@zack/core";
import { createZackMcp, toolName } from "@zack/core/mcp";
import { expect, it, vi } from "vitest";
import { commandTree } from "../../../../packages/cli/src/commands.ts";
import { getOps } from "./http.server";

vi.mock("./runtime.server", () => ({ getRuntime: async () => ({}) }));
vi.mock("./auth.server", () => ({
  getAuth: async () => ({}),
  sessionActor: async () => ({
    kind: "human",
    role: "owner",
    disabledAt: null,
  }),
}));

it("exposes the complete operation registry through REST, HTTP MCP and the CLI", async () => {
  const rest = await getOps(new Request("http://localhost:4310/api/v1/ops"));
  expect(rest.status).toBe(200);
  const { data }: { data: ManifestEntry[] } = await rest.json();
  const names = operations.map((op) => op.name).sort();
  expect(new Set(names).size).toBe(names.length);
  expect(data.map((op) => op.name).sort()).toEqual(names);

  const handler = createMcpHandler(() =>
    createZackMcp(manifest, async () => ({})),
  );
  const response = await handler.fetch(
    new Request("http://localhost:4310/mcp", {
      method: "POST",
      headers: {
        "content-type": "application/json",
        accept: "application/json, text/event-stream",
        "mcp-protocol-version": "2025-11-25",
      },
      body: JSON.stringify({ jsonrpc: "2.0", id: 1, method: "tools/list" }),
    }),
  );
  expect(response.status).toBe(200);
  const payload = (await response.text())
    .replace(/^event:.*\n/m, "")
    .replace(/^data: /m, "");
  const rpc = JSON.parse(payload);
  expect(
    rpc.result.tools.map((tool: { name: string }) => tool.name).sort(),
  ).toEqual(names.map(toolName).sort());
  expect(
    commandTree(data)
      .filter(({ path, op }) => path.join(".") === op.name)
      .map(({ op }) => op.name)
      .sort(),
  ).toEqual(names);
});
