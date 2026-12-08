import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createMcpHandler } from "@modelcontextprotocol/server";
import { type ManifestEntry, manifest, operations } from "@zack/core";
import { createZackMcp } from "@zack/core/mcp";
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

  const invoked: string[] = [];
  const rpc = mcpClient(false, invoked);
  const list = await rpc("tools/list");
  const order = [
    "zack_prime",
    "zack_search",
    "zack_task",
    "zack_comment",
    "zack_inbox",
    "zack_project",
    "zack_doc",
    "zack_timeline",
    "zack_source",
    "zack_history",
    "zack_people",
    "zack_run",
  ];
  expect(list.result.tools.map((tool: Tool) => tool.name)).toEqual(order);

  for (const tool of list.result.tools as Tool[]) {
    expect(tool).not.toHaveProperty("outputSchema");
    for (const action of tool.inputSchema.properties.action.enum) {
      const group = tool.name.slice(5);
      const name =
        group === action ||
        action.includes(".") ||
        ["me", "sweep"].includes(action)
          ? action
          : `${group}.${action}`;
      const op = data.find((op) => op.name === name);
      expect(op, name).toBeDefined();
      if (!op) continue;
      const args = Object.fromEntries(
        (op.input.required ?? []).map((key) => [
          key,
          sample(op.input.properties?.[key] as Field),
        ]),
      );
      const called = await rpc("tools/call", {
        name: tool.name,
        arguments: { action, ...args },
      });
      expect(called.result?.structuredContent, JSON.stringify(called)).toEqual({
        data: name,
      });
    }
  }
  expect(invoked.sort()).toEqual(names);
  expect(
    commandTree(data)
      .filter(({ path, op }) => path.join(".") === op.name)
      .map(({ op }) => op.name)
      .sort(),
  ).toEqual(names);
});

type Field = {
  anyOf?: Field[];
  type?: string;
  format?: string;
  pattern?: string;
  const?: unknown;
  enum?: unknown[];
  items?: Field;
  minItems?: number;
};

type Tool = {
  name: string;
  inputSchema: { properties: { action: { enum: string[] } } };
};

function sample(field: Field): unknown {
  if (field.anyOf) return sample(field.anyOf[0]);
  if (field.const !== undefined) return field.const;
  if (field.enum) return field.enum[0];
  if (field.format === "uuid") return "730c3964-72e8-47d7-af09-6d506f6e8dde";
  if (field.type === "integer" || field.type === "number") return 1;
  if (field.type === "boolean") return true;
  if (field.type === "array")
    return Array.from({ length: field.minItems ?? 1 }, () =>
      sample(field.items ?? {}),
    );
  return "example";
}

function mcpClient(readonly: boolean, invoked: string[] = []) {
  const handler = createMcpHandler(() =>
    createZackMcp(
      manifest,
      async (name) => {
        invoked.push(name);
        return name;
      },
      readonly,
    ),
  );
  return async (method: string, params?: unknown) => {
    const response = await handler.fetch(
      new Request("http://localhost:4310/mcp", {
        method: "POST",
        headers: {
          "content-type": "application/json",
          accept: "application/json, text/event-stream",
          "mcp-protocol-version": "2025-11-25",
        },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
      }),
    );
    expect(response.status).toBe(200);
    const payload = (await response.text())
      .replace(/^event:.*\n/m, "")
      .replace(/^data: /m, "");
    return JSON.parse(payload);
  };
}

it("validates the selected action and rejects readonly writes", async () => {
  const rpc = mcpClient(false);
  const expectError = async (
    call: ReturnType<typeof mcpClient>,
    args: object,
    message: string | RegExp,
  ) => {
    const { result } = await call("tools/call", {
      name: "zack_task",
      arguments: args,
    });
    expect(result.isError).toBe(true);
    expect(result.content[0].text).toMatch(message);
  };
  await expectError(rpc, { action: "link", id: 42 }, /^Missing: to\./);
  await expectError(rpc, { action: "get", id: "invalid" }, /id/);
  await expectError(
    rpc,
    { action: "get", id: 42, title: "x" },
    /unavailable.*title/,
  );
  await expectError(rpc, { action: "unknown" }, /action: Choose.*claim/);
  const declined = await rpc("tools/call", {
    name: "zack_task",
    arguments: {
      action: "decline",
      id: "Z-42",
      reason: `  ${"x".repeat(200)}  `,
    },
  });
  expect(declined.result.structuredContent).toEqual({ data: "task.decline" });

  const readonly = mcpClient(true);
  const { result } = await readonly("tools/list");
  expect(
    result.tools.every(
      (tool: { annotations: { readOnlyHint: boolean } }) =>
        tool.annotations.readOnlyHint,
    ),
  ).toBe(true);
  await expectError(
    readonly,
    { action: "create", title: "Write" },
    /^action: Choose get, list, links, tags, next\.$/,
  );
});

it("advertises and accepts both forms of the source text field", async () => {
  const rpc = mcpClient(false);
  const { result } = await rpc("tools/list");
  const source = result.tools.find((tool: Tool) => tool.name === "zack_source");
  expect(source.inputSchema.properties.text.anyOf).toEqual([
    expect.objectContaining({ type: "string" }),
    expect.objectContaining({ type: "boolean" }),
  ]);
  const { result: called } = await rpc("tools/call", {
    name: "zack_source",
    arguments: {
      action: "get",
      id: "730c3964-72e8-47d7-af09-6d506f6e8dde",
      text: true,
    },
  });
  expect(called.structuredContent).toEqual({ data: "source.get" });
});

it("uses only the configured origin for onboarding and both installers", async () => {
  const dir = await mkdtemp(join(tmpdir(), "zack-origin-"));
  vi.stubEnv("ZACK_CLI_DIST", dir);
  vi.stubEnv("BETTER_AUTH_URL", "https://zack.example.test");
  try {
    await writeFile(
      join(dir, "manifest.json"),
      JSON.stringify({
        bundle: "/cli/zack.mjs",
        sha256: "a".repeat(64),
      }),
    );
    const request = (path: string) =>
      new Request(`http://hostile'&.example${path}`, {
        headers: {
          host: "hostile'&.example",
          "x-forwarded-host": "hostile.example",
          "x-forwarded-proto": "https",
        },
      });
    const { install, setup, onboardingPrompt, llms } = await import(
      "./http.server"
    );
    const playbook = await setup(request("/setup.md")).text();
    const sh = await (await install(request("/install.sh"), "sh")).text();
    const ps1 = await (await install(request("/install.ps1"), "ps1")).text();
    expect(playbook).toContain(
      "curl -fsSL https://zack.example.test/install.sh | sh",
    );
    expect(sh).toContain("curl -fsSL 'https://zack.example.test/cli/zack.mjs'");
    expect(ps1).toContain("-Uri 'https://zack.example.test/cli/zack.mjs'");
    for (const body of [playbook, sh, ps1])
      expect(body).not.toContain("hostile");
    expect(
      (await onboardingPrompt(request("/api/v1/onboarding.prompt")).json()).data
        .prompt,
    ).toContain("https://zack.example.test/setup.md");
    expect(await llms(request("/llms.txt")).text()).not.toContain("hostile");
    vi.stubEnv("NODE_ENV", "development");
    vi.stubEnv("BETTER_AUTH_URL", undefined);
    expect(await setup(request("/setup.md")).text()).toContain(
      "http://localhost:4310/install.sh",
    );
    expect(
      await (await install(request("/install.sh"), "sh")).text(),
    ).toContain("http://localhost:4310/cli/zack.mjs");
    expect(
      await (await install(request("/install.ps1"), "ps1")).text(),
    ).toContain("http://localhost:4310/cli/zack.mjs");
    vi.stubEnv("NODE_ENV", "production");
    expect(() => setup(request("/setup.md"))).toThrow(
      "Invalid BETTER_AUTH_URL",
    );
    vi.stubEnv("BETTER_AUTH_URL", "https://hostile'&.example");
    expect(() => setup(request("/setup.md"))).toThrow(
      "Invalid BETTER_AUTH_URL",
    );
  } finally {
    vi.unstubAllEnvs();
    await rm(dir, { recursive: true, force: true });
  }
});
