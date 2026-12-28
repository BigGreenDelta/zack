import { execFile, spawn } from "node:child_process";
import { once } from "node:events";
import { mkdtemp, rm, writeFile } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { promisify } from "node:util";
import { createMcpHandler } from "@modelcontextprotocol/server";
import {
  type AreaState,
  browserOnly,
  callOp,
  EventBus,
  invokeOp,
  invokeOpWithEvents,
  type ManifestEntry,
  manifest,
  type OpContext,
  operations,
  readAreas,
  schema,
} from "@zack/core";
import { zackProvider } from "@zack/core/code/zack";
import { createZackMcp, groupedMcpManifest } from "@zack/core/mcp";
import { createTestDb, enableTestAreas } from "@zack/core/testing";
import { eq } from "drizzle-orm";
import { afterAll, beforeAll, expect, it, vi } from "vitest";
import { commandTree } from "../../../../packages/cli/src/commands.ts";
import { getOpenApi, getOps, getTypes, postOp } from "./http.server";

vi.mock("./code-worker.server", async () => {
  const { executeCode } = await import(
    "../../../../packages/core/src/code/sandbox.ts"
  );
  return { executeInWorker: executeCode };
});

let areaOwner: typeof schema.actor.$inferSelect;
let database: Awaited<ReturnType<typeof createTestDb>>;
beforeAll(async () => {
  database = await createTestDb();
  await enableTestAreas(database.db);
  [areaOwner] = await database.db
    .insert(schema.actor)
    .values({ kind: "human", role: "owner", handle: "owner", name: "Owner" })
    .returning();
}, 30_000);
afterAll(async () => database?.close());
vi.mock("./runtime.server", () => ({ getRuntime: async () => database }));
vi.mock("./auth.server", () => ({
  getAuth: async () => ({}),
  sessionIdentity: async () => ({
    actor: areaOwner,
  }),
}));

it("keeps REST, CLI and Code Mode complete and groups the default MCP actions", async () => {
  const rest = await getOps(new Request("http://localhost:4310/api/v1/ops"));
  expect(rest.status).toBe(200);
  const { data }: { data: ManifestEntry[] } = await rest.json();
  const names = operations.map((op) => op.name).sort();
  expect(new Set(names).size).toBe(names.length);
  expect(data.map((op) => op.name).sort()).toEqual(names);
  const provider = zackProvider(
    "fixture",
    async () => {
      throw new Error("Operation listing does not need an actor.");
    },
    false,
  );
  expect(provider.methods.map(({ name }) => name).sort()).toEqual(names);

  const invoked: string[] = [];
  const rpc = mcpClient(false, invoked);
  const list = await rpc("tools/list");
  const requestTool = list.result.tools.find(
    (tool: Tool) => tool.name === "zack_request",
  );
  // request.answer names the exact keys a reviewer releases (approvedKeys).
  expect(Buffer.byteLength(JSON.stringify(requestTool))).toBeLessThanOrEqual(
    5660, // Includes withdrawal guidance and the human Inbox recipient.
  );
  const order = [
    "zack_prime",
    "zack_search",
    "zack_task",
    "zack_comment",
    "zack_inbox",
    "zack_project",
    "zack_doc",
    "zack_source",
    "zack_people",
    "zack_time",
    "zack_docs",
    "zack_idea",
    "zack_experiment",
    "zack_asset",
    "zack_link",
    "zack_win",
    "zack_request",
    "zack_key",
    "zack_meeting",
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
      if (name === "run.preview")
        Object.assign(args, {
          repo: "/fixture/repository",
          baseCommit: "a".repeat(40),
        });
      const called = await rpc("tools/call", {
        name: tool.name,
        arguments: { action, ...args },
      });
      expect(called.result?.structuredContent, JSON.stringify(called)).toEqual({
        data: name,
      });
    }
  }
  // The approval page's operations never reach agents' tool lists.
  expect(invoked.sort()).toEqual(
    groupedMcpManifest(manifest)
      .map(({ name }) => name)
      .filter((name) => !browserOnly.has(name))
      .sort(),
  );
  expect(
    commandTree(data)
      .filter(
        ({ path, op }) => path.join(".") === op.name.replace(/^key\./, "keys."),
      )
      .map(({ op }) => op.name)
      .sort(),
  ).toEqual(names);
}, 30_000);

type Field = {
  anyOf?: Field[];
  type?: string;
  format?: string;
  pattern?: string;
  const?: unknown;
  enum?: unknown[];
  items?: Field;
  minItems?: number;
  properties?: Record<string, Field>;
  required?: string[];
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
  if (field.format === "date-time") return "2026-04-20T12:00:00Z";
  if (field.format === "date") return "2026-04-20";
  if (field.pattern === "^[a-f0-9]{64}$") return "b".repeat(64);
  if (field.pattern?.startsWith("^secret:"))
    return "secret://730c3964-72e8-47d7-af09-6d506f6e8dde";
  if (field.pattern?.includes("asset|project|idea")) return "project:example";
  if (field.pattern?.includes("[01]")) return "09:30";
  if (field.type === "integer" || field.type === "number") return 1;
  if (field.type === "boolean") return true;
  if (field.type === "object")
    return Object.fromEntries(
      (field.required ?? []).map((key) => [
        key,
        sample(field.properties?.[key] ?? {}),
      ]),
    );
  if (field.type === "array")
    return Array.from({ length: field.minItems ?? 1 }, () =>
      sample(field.items ?? {}),
    );
  return "example";
}

function mcpClient(
  readonly: boolean,
  invoked: string[] = [],
  areaState?: () => Promise<AreaState>,
  invoke?: typeof invokeOp,
  catalog = manifest,
) {
  const handler = createMcpHandler(() =>
    createZackMcp(
      catalog,
      async (name, input) => {
        invoked.push(name);
        return invoke
          ? invoke(
              {
                db: database.db,
                actor: areaOwner,
                now: new Date(),
                via: "mcp",
              },
              name,
              input,
            )
          : name;
      },
      readonly,
      undefined,
      areaState,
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
  await expectError(rpc, { action: "assign", id: 42 }, /^Missing: assignee\./);
  await expectError(rpc, { action: "get", id: "invalid" }, /id/);
  await expectError(
    rpc,
    { action: "get", id: 42, title: "x" },
    /unavailable.*title/,
  );
  await expectError(rpc, { action: "unknown" }, /action: Choose.*claim/);
  const blocked = await rpc("tools/call", {
    name: "zack_task",
    arguments: {
      action: "block",
      id: "Z-42",
      text: `  ${"x".repeat(200)}  `,
    },
  });
  expect(blocked.result.structuredContent).toEqual({ data: "task.block" });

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
    /^action: Choose get, list, next\.$/,
  );
});

it("advertises and accepts both forms of the source text field", async () => {
  const rpc = mcpClient(false);
  const { result } = await rpc("tools/list");
  const source = result.tools.find((tool: Tool) => tool.name === "zack_source");
  expect(source.inputSchema.properties.text.anyOf).toEqual(
    expect.arrayContaining([
      expect.objectContaining({ type: "string" }),
      expect.objectContaining({ type: "boolean" }),
    ]),
  );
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
      "curl -fsS https://zack.example.test/install.sh | sh",
    );
    expect(sh).toContain("curl -fsS 'https://zack.example.test/cli/zack.mjs'");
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
    vi.stubEnv("BETTER_AUTH_URL", "http://zack.example.test");
    expect(() => setup(request("/setup.md"))).toThrow(
      "Invalid BETTER_AUTH_URL",
    );
    expect((await install(request("/install.sh"), "sh")).status).toBe(500);
    expect((await install(request("/install.ps1"), "ps1")).status).toBe(500);
    for (const host of ["localhost", "127.0.0.2", "[::1]"]) {
      vi.stubEnv("BETTER_AUTH_URL", `http://${host}:4310`);
      expect(await setup(request("/setup.md")).text()).toContain(
        `http://${host}:4310/install.sh`,
      );
    }
    vi.stubEnv("BETTER_AUTH_URL", "https://hostile'&.example");
    expect(() => setup(request("/setup.md"))).toThrow(
      "Invalid BETTER_AUTH_URL",
    );
  } finally {
    vi.unstubAllEnvs();
    await rm(dir, { recursive: true, force: true });
  }
});

it("omits administrative fields and actions from grouped schemas", async () => {
  const { result } = await mcpClient(false)("tools/list");
  const time = result.tools.find((tool: Tool) => tool.name === "zack_time");
  expect(time.inputSchema.properties.action.enum).toContain("report");
  expect(time.inputSchema.properties.action.enum).not.toContain("import");
  expect(time.inputSchema.properties.clients.anyOf).toContainEqual({
    type: "array",
    items: { type: "string" },
  });
  expect(time.inputSchema.properties).not.toHaveProperty("entries");
  const names = result.tools.map((tool: Tool) => tool.name);
  for (const group of [
    "zack_routine",
    "zack_worker",
    "zack_run",
    "zack_history",
  ])
    expect(names).not.toContain(group);
  const task = result.tools.find((tool: Tool) => tool.name === "zack_task");
  expect(task.inputSchema.properties.action.enum).toContain("claim");
  expect(task.inputSchema.properties).not.toHaveProperty("expectedBody");
  for (const action of ["delete", "approve", "extend", "links", "tags"])
    expect(task.inputSchema.properties.action.enum).not.toContain(action);
  const doc = result.tools.find((tool: Tool) => tool.name === "zack_doc");
  expect(doc.inputSchema.properties.action.enum).toEqual([
    "create",
    "edit",
    "get",
    "list",
    "remember",
    "report",
  ]);
});

it("redirects hidden actions and removed namespaces without invoking them", async () => {
  const invoked: string[] = [];
  for (const readonly of [false, true]) {
    const call = mcpClient(readonly, invoked);
    for (const [name, action, operation] of [
      ["zack_time", "import", "time.import"],
      ["zack_worker", "queue", "worker.queue"],
      ["zack_run", "heartbeat", "run.heartbeat"],
      ["zack_push", "test", "push.test"],
      ["push.list", undefined, "push.list"],
    ]) {
      const { result } = await call("tools/call", {
        name,
        arguments: { action },
      });
      expect(result.isError).toBe(true);
      expect(result.structuredContent.error.code).toBe("not_found");
      expect(result.content[0].text).toContain(
        `${operation} is unavailable in grouped MCP. Use Code Mode (/mcp/code) or the CLI.`,
      );
    }
  }
  expect(invoked).toEqual([]);
});

it("omits namespaces with a single remaining action while keeping standalone commands", () => {
  expect(
    groupedMcpManifest(
      manifest
        .filter(({ name }) =>
          ["prime", "search", "push.list", "push.test"].includes(name),
        )
        .map((op) =>
          op.name === "push.list" ? { ...op, mcp: "default" } : op,
        ),
    ).map(({ name }) => name),
  ).toEqual(["prime", "search"]);
});

it("keeps the grouped tool list identical when registration order changes", async () => {
  const normal = await mcpClient(false)("tools/list");
  const reversed = await mcpClient(
    false,
    [],
    undefined,
    undefined,
    [...manifest].reverse(),
  )("tools/list");
  expect(JSON.stringify(normal.result)).toBe(JSON.stringify(reversed.result));
});

it("accepts private transfers behind a TLS-terminating proxy using the configured origin", async () => {
  const invoke = (name: string, input: unknown) =>
    postOp(
      new Request(`http://keys.example.test/api/v1/op/${name}`, {
        method: "POST",
        headers: {
          "content-type": "application/json",
          "x-forwarded-proto": "https",
        },
        body: JSON.stringify(input),
      }),
      name,
    );
  try {
    vi.stubEnv("BETTER_AUTH_URL", "https://keys.example.test");
    vi.stubEnv(
      "ZACK_REQUEST_SECRET_KEY",
      Buffer.alloc(32, 7).toString("base64"),
    );
    const name = "PROXY_TEST",
      credential = "fixture-only";
    expect((await invoke("key.set", { name, credential })).status).toBe(200);
    const response = await invoke("key.reveal", { name, intent: "reveal" });
    expect(response.headers.get("cache-control")).toBe("no-store");
    expect((await response.json()).data.value).toBe(credential);
    vi.stubEnv("BETTER_AUTH_URL", "http://localhost:4310");
    for (const op of ["key.set", "key.import", "key.fetch", "key.reveal"]) {
      expect((await invoke(op, {})).status).toBe(403);
    }
  } finally {
    vi.unstubAllEnvs();
  }
});

it("enforces grouped visibility for legacy bridge requests only", async () => {
  const url = "http://localhost:4310/api/v1/op/push.list";
  const request = (via?: string) =>
    new Request(url, {
      method: "POST",
      headers: {
        "content-type": "application/json",
        ...(via && { "x-zack-via": via }),
      },
      body: '{"unexpected":true}',
    });
  const groupedError = await mcpClient(false)("tools/call", {
    name: "zack_push",
    arguments: { action: "list" },
  });
  for (const via of ["mcp", "mcp-readonly"]) {
    const response = await postOp(request(via), "push.list");
    expect(response.status).toBe(404);
    expect((await response.json()).error).toEqual(
      groupedError.result.structuredContent.error,
    );
  }
  for (const via of [undefined, "cli"]) {
    const response = await postOp(request(via), "push.list");
    expect(response.status).toBe(422);
  }
});

it("documents grouped availability from the full operations catalog", async () => {
  for (const [operation, guidance] of [
    ["task.claim", 'Grouped MCP: zack_task with action "claim".'],
    ["task.delete", "Use Code Mode (/mcp/code) or the CLI."],
    ["sweep", "Use Code Mode (/mcp/code) or the CLI."],
  ]) {
    const response = await postOp(
      new Request("http://localhost:4310/api/v1/op/docs.get", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ name: "operations", operation }),
      }),
      "docs.get",
    );
    expect((await response.json()).data.markdown).toContain(guidance);
  }
});

it("publishes registry response schemas in OpenAPI", async () => {
  const { paths } = await (await getOpenApi()).json();
  const data = (name: string) =>
    paths[`/api/v1/op/${name}`].post.responses[200].content["application/json"]
      .schema.properties.data;
  for (const { name } of manifest) expect(data(name), name).not.toEqual({});
  expect(data("task.list")).toMatchObject({
    type: "array",
    items: {
      properties: { num: { type: "number" } },
      required: expect.arrayContaining(["num"]),
    },
  });
  expect(data("doc.get")).toMatchObject({
    type: "object",
    properties: { bodyMd: { type: "string" } },
  });
});

it("returns the same disabled-area error through REST, MCP and the CLI", async () => {
  const ctx = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "api",
  } as const;
  const error = {
    code: "area_disabled",
    message:
      "Zeit ist in diesem Workspace ausgeschaltet. Die Workspace-Leitung kann es unter Einstellungen → Bereiche einschalten.",
  };
  const host = "http://localhost:4310";
  const request = () =>
    new Request(`${host}/api/v1/op/time.status`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: "{}",
    });
  const dir = await mkdtemp(join(tmpdir(), "zack-area-cli-"));
  await callOp(ctx, "area.set", { area: "time", enabled: false });
  // Keep the command parser and transport real. The parity fixture supplies the
  // same authenticated test owner to each REST adapter call.
  const subscribers = new Set<import("node:http").ServerResponse>();
  const bus = new EventBus();
  const unsubscribe = bus.subscribe((event) => {
    for (const subscriber of subscribers)
      subscriber.write(`data: ${JSON.stringify(event)}\n\n`);
  });
  const cliServer = createServer(async (req, res) => {
    if (req.url === "/api/v1/stream") {
      res.writeHead(200, { "content-type": "text/event-stream" });
      res.write(": connected\n\n");
      subscribers.add(res);
      res.on("close", () => subscribers.delete(res));
      return;
    }
    try {
      const url = `${host}${req.url}`;
      const response =
        req.method === "GET"
          ? await getOps(new Request(url))
          : await postOp(request(), req.url?.split("/").at(-1) ?? "");
      res.writeHead(response.status, Object.fromEntries(response.headers));
      res.end(await response.text());
    } catch {
      res.writeHead(500).end();
    }
  });
  try {
    expect(await (await postOp(request(), "time.status")).json()).toEqual({
      ok: false,
      error,
    });
    const catalog = await (
      await getOps(new Request(`${host}/api/v1/ops`))
    ).json();
    expect(
      catalog.data.some((op: ManifestEntry) => op.name.startsWith("time.")),
    ).toBe(false);
    const types = await (await getTypes()).text();
    expect(types).toContain("readonly task:");
    expect(types).not.toContain("readonly time:");
    expect(types).not.toContain("readonly client:");
    const mcp = mcpClient(false, [], () => readAreas(database.db), invokeOp);
    expect(
      (await mcp("tools/list")).result.tools.map((tool: Tool) => tool.name),
    ).not.toContain("zack_time");
    expect(
      (
        await mcp("tools/call", {
          name: "zack_time",
          arguments: { action: "status" },
        })
      ).result,
    ).toMatchObject({ isError: true, structuredContent: { error } });

    cliServer.listen(0, "127.0.0.1");
    await once(cliServer, "listening");
    const address = cliServer.address();
    if (!address || typeof address === "string")
      throw new Error("Missing test HTTP port.");
    const cli = await new Promise<{
      code: number | string | null | undefined;
      stdout: string;
    }>((resolve) => {
      execFile(
        "bun",
        ["run", "zack", "time", "status", "--json"],
        {
          timeout: 15_000,
          env: {
            ...process.env,
            XDG_CONFIG_HOME: dir,
            ZACK_URL: `http://127.0.0.1:${address.port}`,
            ZACK_TOKEN: "test-token",
          },
        },
        (failure, stdout) => resolve({ code: failure?.code, stdout }),
      );
    });
    expect(cli.code).toBe(3);
    expect(JSON.parse(cli.stdout)).toMatchObject({ ok: false, data: error });
    const env = {
      ...process.env,
      XDG_CONFIG_HOME: dir,
      ZACK_URL: `http://127.0.0.1:${address.port}`,
      ZACK_TOKEN: "test-token",
    };
    const cliText = async (args: string[]) =>
      new Promise<string>((resolve, reject) => {
        execFile(
          "bun",
          ["run", "zack", ...args],
          { timeout: 15_000, env },
          (failure, stdout) => (failure ? reject(failure) : resolve(stdout)),
        );
      });
    const [help, commands, completions] = await Promise.all([
      cliText(["--help"]),
      cliText(["commands", "--json"]),
      cliText(["completions", "bash"]),
    ]);
    expect(help).not.toContain("clockify");
    expect(commands).not.toContain("clockify");
    expect(completions).not.toContain("clockify");
    expect(completions).toContain("outline");
    expect(completions).not.toContain("time status");

    const stdio = spawn("bun", ["run", "zack", "mcp"], {
      env,
      stdio: ["pipe", "pipe", "ignore"],
    });
    const messages = createInterface({ input: stdio.stdout })[
      Symbol.asyncIterator
    ]();
    const timeout = setTimeout(() => stdio.kill(), 12_000);
    const send = (method: string, id?: number, params?: object) =>
      stdio.stdin.write(
        `${JSON.stringify({ jsonrpc: "2.0", method, id, params })}\n`,
      );
    const next = async () => {
      const line = await messages.next();
      if (line.done) throw new Error("stdio closed");
      return JSON.parse(line.value);
    };
    try {
      send("initialize", 1, {
        protocolVersion: "2025-11-25",
        capabilities: {},
        clientInfo: { name: "test", version: "1" },
      });
      expect((await next()).result.capabilities.tools.listChanged).toBe(true);
      send("notifications/initialized");
      send("tools/list", 2);
      expect(
        (await next()).result.tools.map((tool: Tool) => tool.name),
      ).not.toContain("zack_time");
      await vi.waitFor(() => expect(subscribers.size).toBe(1));
      const events = await invokeOpWithEvents({ ...ctx, bus }, "area.set", {
        area: "time",
        enabled: true,
      });
      expect(await next()).toMatchObject({
        method: "notifications/tools/list_changed",
      });
      send("tools/list", 3);
      expect(
        (await next()).result.tools.map((tool: Tool) => tool.name),
      ).toContain("zack_time");
      const eventId = events.events?.[0];
      if (!eventId) throw new Error("Missing area event");
      await callOp({ ...ctx, bus }, "history.revert", { id: eventId });
      expect(await next()).toMatchObject({
        method: "notifications/tools/list_changed",
      });
    } finally {
      clearTimeout(timeout);
      stdio.stdin.end();
      stdio.kill();
    }
  } finally {
    unsubscribe();
    for (const subscriber of subscribers) subscriber.end();
    cliServer.close();
    await rm(dir, { recursive: true, force: true });
    await callOp(ctx, "area.set", { area: "time", enabled: true });
  }
}, 30_000);

it("returns the disabled-area error for Code Mode reads and preview writes", async () => {
  const ctx = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "api",
  } as const;
  const { prepareExecution, typesResponse } = await import("./code.server");
  const types = await typesResponse({
    ...(await readAreas(ctx.db)),
    runner: false,
  }).text();
  expect(types).toContain("    answer(input:");
  expect(types).toContain("    handoff(input:");
  expect(types).not.toContain("readonly worker:");
  expect(types).not.toContain("readonly run:");
  const run = prepareExecution(areaOwner.id, async () => ctx);
  await callOp(ctx, "area.set", { area: "time", enabled: false });
  try {
    for (const [action, input] of [
      ["status", "{}"],
      ["start", "{}"],
    ]) {
      const result = await run({
        code: `return await zack.time.${action}(${input});`,
        dryRun: true,
      });
      expect(result.error).toMatchObject({
        code: "area_disabled",
        operation: `zack.time.${action}`,
      });
      expect(result.nextWrite).toBeUndefined();
    }
  } finally {
    await callOp(ctx, "area.set", { area: "time", enabled: true });
  }
});

function codeClient(factory: Parameters<typeof createMcpHandler>[0]) {
  const handler = createMcpHandler(factory);
  return async (method: string, params?: unknown) => {
    const response = await handler.fetch(
      new Request("http://localhost:4310/mcp/code", {
        method: "POST",
        headers: {
          "content-type": "application/json",
          accept: "application/json, text/event-stream",
          "mcp-protocol-version": "2025-11-25",
        },
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
      }),
    );
    const payload = (await response.text())
      .replace(/^event:.*\n/m, "")
      .replace(/^data: /m, "");
    return JSON.parse(payload).result;
  };
}

it("offers both local save prompts without invoking an operation", async () => {
  const invoked: string[] = [];
  const grouped = mcpClient(false, invoked);
  const { createCodeMcp } = await import("./code.server");
  const unexpected = async (): Promise<never> => {
    throw new Error("Getting a prompt should not run anything.");
  };
  const code = codeClient(() =>
    createCodeMcp(unexpected, "test", unexpected, unexpected),
  );
  for (const rpc of [
    code,
    async (method: string, params?: unknown) =>
      (await grouped(method, params)).result,
  ]) {
    expect(
      (await rpc("prompts/list")).prompts.map((p: { name: string }) => p.name),
    ).toEqual(["save", "save-asap"]);
    for (const name of ["save", "save-asap"]) {
      const { messages } = await rpc("prompts/get", {
        name,
        arguments: { note: "keep it" },
      });
      expect(messages[0].content.text).toContain(
        name === "save"
          ? "zack save --from-command"
          : "zack save --urgent --from-command",
      );
      expect(messages[0].content.text).toContain("NOT SAVED");
      expect(messages[0].content.text).toContain(`/${name} keep it`);
    }
  }
  expect(invoked).toEqual([]);
  expect((await grouped("prompts/get", { name: "unknown" })).error.code).toBe(
    -32602,
  );
  expect((await mcpClient(true)("prompts/list")).error).toBeDefined();
});

it("splits Code Mode into read-only execute and typed apply writes", async () => {
  const ctx = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "api",
  } as const;
  const { createCodeMcp, prepareApply, prepareExecution } = await import(
    "./code.server"
  );
  const rpc = codeClient(() =>
    createCodeMcp(
      prepareExecution(areaOwner.id, async () => ctx),
      "test",
      async () => undefined,
      () => readAreas(database.db),
      () => true,
      prepareApply(areaOwner.id, async () => ctx),
    ),
  );
  const list = await rpc("tools/list");
  expect(
    list.tools.map((tool: { name: string; annotations: object }) => [
      tool.name,
      tool.annotations,
    ]),
  ).toEqual([
    ["search", { readOnlyHint: true }],
    ["execute", { readOnlyHint: true }],
    ["apply", { destructiveHint: true }],
  ]);

  const title = "Check the apply split";
  const created = async () =>
    (
      (await callOp(ctx, "task.list", {})) as { id: string; title: string }[]
    ).filter((task) => task.title === title);
  // A write inside execute changes nothing and names the apply call to send.
  const refused = await rpc("tools/call", {
    name: "execute",
    arguments: { code: `return await zack.task.create({ title: "${title}" })` },
  });
  expect(refused.isError).toBe(true);
  const report = JSON.parse(refused.content[0].text);
  expect(report.error).toMatchObject({
    code: "forbidden",
    operation: "zack.task.create",
  });
  expect(report.error.message).toContain(
    `Send it with apply: {"writes":[{"op":"task.create","input":{"title":"${title}"}}]}`,
  );
  expect(await created()).toEqual([]);

  // apply runs it; a retry with the same key replays instead of duplicating.
  const args = {
    writes: [{ op: "task.create", input: { title } }],
    idempotencyKey: "apply-split-check",
  };
  const first = await rpc("tools/call", { name: "apply", arguments: args });
  expect(first.isError).toBeUndefined();
  expect(first.content[0].text).toMatch(/^Done: /);
  const again = await rpc("tools/call", { name: "apply", arguments: args });
  expect(again.structuredContent).toEqual(first.structuredContent);
  expect(await created()).toHaveLength(1);
  // The text is the plain summary; the structured content keeps each write's
  // full result, with the ids a client continues with.
  const [task] = await created();
  expect(first.structuredContent).toEqual({
    results: [
      {
        op: "task.create",
        summary: expect.any(String),
        ok: true,
        data: expect.objectContaining({ id: task.id }),
      },
    ],
  });

  // Every write of a keyed batch replays, also one without its own
  // idempotencyKey field: token.create mints once.
  const tokens = async () =>
    (await callOp(ctx, "token.list", {})) as { name: string }[];
  const before = (await tokens()).length;
  const mint = {
    writes: [{ op: "token.create", input: { name: "apply-replay" } }],
    idempotencyKey: "apply-token-check",
  };
  const minted = await rpc("tools/call", { name: "apply", arguments: mint });
  expect(minted.isError).toBeUndefined();
  const retried = await rpc("tools/call", { name: "apply", arguments: mint });
  expect(retried.isError).toBeUndefined();
  expect(await tokens()).toHaveLength(before + 1);
  // The bearer token is shown once: the receipt keeps only its metadata.
  const token = minted.structuredContent.results[0].data;
  expect(token.token).toMatch(/^zk_/);
  const { token: _secret, ...metadata } = token;
  expect(retried.structuredContent.results[0].data).toEqual({
    ...metadata,
    secretOmitted: true,
  });
  const receipts = await database.db
    .select()
    .from(schema.idempotencyKey)
    .where(eq(schema.idempotencyKey.actorId, areaOwner.id));
  expect(receipts.map(({ key }) => key)).toContain("apply-token-check:1");
  expect(JSON.stringify(receipts)).not.toContain(token.token);
  // The same key with a different write is refused, not run.
  const changed = await rpc("tools/call", {
    name: "apply",
    arguments: {
      ...mint,
      writes: [{ op: "token.create", input: { name: "other" } }],
    },
  });
  expect(changed.isError).toBe(true);
  expect(changed.structuredContent.failed.error.code).toBe("conflict");
  expect(await tokens()).toHaveLength(before + 1);

  // The key binds the whole ordered batch: an appended write is a conflict
  // and runs nothing, not even the new write.
  const appended = await rpc("tools/call", {
    name: "apply",
    arguments: {
      writes: [
        { op: "task.create", input: { title } },
        { op: "task.create", input: { title: "Appended later" } },
      ],
      idempotencyKey: "apply-split-check",
    },
  });
  expect(appended.isError).toBe(true);
  expect(appended.structuredContent.failed.error.code).toBe("conflict");
  expect(appended.structuredContent.results).toEqual([]);
  expect(appended.structuredContent.skipped).toEqual(["task.create"]);
  expect(await created()).toHaveLength(1);
  expect(
    ((await callOp(ctx, "task.list", {})) as { title: string }[]).filter(
      (task) => task.title === "Appended later",
    ),
  ).toEqual([]);

  // The batch stops at the first failure and names what did not run.
  const stopped = await rpc("tools/call", {
    name: "apply",
    arguments: {
      writes: [
        { op: "task.list" },
        { op: "task.create", input: { title: "Never created" } },
      ],
    },
  });
  expect(stopped.isError).toBe(true);
  expect(stopped.structuredContent).toEqual({
    results: [],
    failed: {
      op: "task.list",
      summary: expect.any(String),
      error: {
        code: "validation",
        message: "task.list only reads. Run it with execute.",
      },
    },
    skipped: ["task.create"],
  });
  const tooMany = await rpc("tools/call", {
    name: "apply",
    arguments: {
      writes: Array.from({ length: 21 }, () => ({ op: "task.create" })),
    },
  });
  expect(tooMany.isError).toBe(true);
  expect(tooMany.content[0].text).toMatch(/^writes: Send 1 to 20 entries/);
});

it("replays a receipt only while the caller may still run the write", async () => {
  let ctx: OpContext = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "mcp",
    scopes: ["zack:work"],
  };
  const { prepareApply } = await import("./code.server");
  const apply = prepareApply(areaOwner.id, async () => ctx);
  const ideas = async () =>
    (
      (await callOp(
        { ...ctx, scopes: undefined, via: "api" },
        "idea.list",
        {},
      )) as { title: string }[]
    ).filter((idea) => idea.title === "Replay guard");
  const batch = {
    writes: [{ op: "idea.create", input: { title: "Replay guard" } }],
    idempotencyKey: "apply-revalidate-check",
  };
  const first = await apply(batch);
  expect(first.failed).toBeUndefined();
  expect(await ideas()).toHaveLength(1);
  // A connection downgraded to read since the first call gets no replay.
  ctx = { ...ctx, scopes: ["zack:read"] };
  expect((await apply(batch)).failed?.error.code).toBe("forbidden");
  // Nor once the area is switched off.
  ctx = { ...ctx, scopes: ["zack:work"] };
  const owner = { ...ctx, scopes: undefined, via: "api" } as const;
  await callOp(owner, "area.set", { area: "ideas", enabled: false });
  try {
    expect((await apply(batch)).failed?.error.code).toBe("area_disabled");
  } finally {
    await callOp(owner, "area.set", { area: "ideas", enabled: true });
  }
  // Restored access replays the first result; nothing ran twice.
  expect((await apply(batch)).results).toEqual(first.results);
  expect(await ideas()).toHaveLength(1);
});

it("keeps oversized apply results inline even for mixed private batches", async () => {
  const ctx = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "api",
  } as const;
  const { prepareApply } = await import("./code.server");
  const apply = prepareApply(areaOwner.id, async () => ctx);
  const files = async () =>
    (await database.db.select().from(schema.file)).filter(
      ({ name }) => name === "apply-result.json",
    ).length;
  const bulky = Array.from({ length: 12 }, (_, n) => ({
    op: "task.create",
    input: { title: `Bulky ${n}`, body: "y".repeat(1500) },
  }));
  // No result belongs in a workspace-public file.
  const before = await files();
  const plain = await apply({ writes: bulky });
  expect(plain.failed).toBeUndefined();
  expect(await files()).toBe(before);
  // With token.create in the batch: a bounded inline preview, no file.
  const secret = await apply({
    writes: [
      { op: "token.create", input: { name: "apply-no-file" } },
      ...bulky,
    ],
  });
  expect(secret.failed).toBeUndefined();
  expect(await files()).toBe(before);
  const json = JSON.stringify(secret.results);
  expect(json).not.toContain("/api/v1/files/");
  expect(Buffer.byteLength(json)).toBeLessThan(16 * 1024);
});

it("previews oversized Code Mode results and grouped lists as valid JSON", async () => {
  const ctx = {
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    via: "api",
  } as const;
  const { prepareExecution } = await import("./code.server");
  const run = prepareExecution(areaOwner.id, async () => ctx);
  const code =
    'return Array.from({ length: 400 }, (_, n) => ({ n, text: "x".repeat(40) }))';
  const readOnly = await run({ code, readOnly: true });
  expect(readOnly.error).toBeUndefined();
  expect(readOnly.result).toMatchObject({
    truncated: true,
    count: 400,
    fields: ["n", "text"],
  });
  expect(readOnly.result).not.toHaveProperty("file");
  expect(Buffer.byteLength(JSON.stringify(readOnly))).toBeLessThan(8192);
  expect((await run({ code })).result).toEqual(readOnly.result);
  expect(
    (await database.db.select().from(schema.file)).filter(
      (row) => row.name === "code-result.json",
    ),
  ).toHaveLength(0);

  const rows = Array.from({ length: 300 }, (_, num) => ({
    num,
    status: "todo",
    title: "x".repeat(60),
  }));
  const rpc = mcpClient(
    false,
    [],
    undefined,
    (async () => rows) as unknown as typeof invokeOp,
  );
  const { result } = await rpc("tools/call", {
    name: "zack_task",
    arguments: { action: "list" },
  });
  expect(result.structuredContent.data).toMatchObject({
    truncated: true,
    count: 300,
    fields: ["num", "status", "title"],
  });
  expect(JSON.parse(result.content[0].text)).toMatchObject({ count: 300 });
  expect(Buffer.byteLength(result.content[0].text)).toBeLessThan(8192);
});

const receiptTable = schema.idempotencyKey;
const receipt = async (key: string) =>
  (
    await database.db
      .select()
      .from(receiptTable)
      .where(eq(receiptTable.key, key))
  )[0];
const applyAsOwner = async (clock?: () => Date) => {
  const { prepareApply } = await import("./code.server");
  return prepareApply(areaOwner.id, async () => ({
    db: database.db,
    actor: areaOwner,
    now: new Date(),
    clock,
    via: "ui",
    origin: "https://zack.example.test",
  }));
};

it("refuses legacy step-only retries before running or binding a different batch", async () => {
  const apply = await applyAsOwner();
  const key = "legacy:_%";
  const step = { op: "task.create", input: { title: "Legacy" } };
  const batch = { idempotencyKey: key, writes: [step] };
  expect((await apply(batch)).failed).toBeUndefined();
  await database.db.delete(receiptTable).where(eq(receiptTable.key, key));
  const retry = await apply({
    ...batch,
    writes: [step, { op: "task.create", input: { title: "Extra" } }],
  });
  expect(retry.failed?.error.code).toBe("conflict");
  expect(retry.results).toEqual([]);
  expect(await receipt(key)).toBeUndefined();
  expect(await receipt(`${key}:2`)).toBeUndefined();
  // Even a later surviving step outside the new write list must block it.
  await database.db
    .update(receiptTable)
    .set({ key: `${key}:7` })
    .where(eq(receiptTable.key, `${key}:1`));
  expect((await apply(batch)).failed?.error.code).toBe("conflict");
  expect(await receipt(`${key}:1`)).toBeUndefined();
});

it("shares the original batch expiry across writes completed on a later retry", async () => {
  let time = Date.now();
  const apply = await applyAsOwner(() => {
    time += 1000;
    return new Date(time);
  });
  const key = "same-window";
  const batch = {
    idempotencyKey: key,
    writes: [
      { op: "task.create", input: { title: "One" } },
      { op: "task.create", input: { title: "Two" } },
    ],
  };
  expect((await apply(batch)).failed).toBeUndefined();
  await database.db
    .delete(receiptTable)
    .where(eq(receiptTable.key, `${key}:2`));
  time += 3600000;
  expect((await apply(batch)).failed).toBeUndefined();
  const rows = await Promise.all([key, `${key}:1`, `${key}:2`].map(receipt));
  expect(new Set(rows.map((r) => r.createdAt)).size).toBe(1);
});

it.each(["early", "direct", "ordinary write"])(
  "expires late pre-upgrade steps with their batch (%s)",
  async (path) => {
    let time = Date.now();
    const apply = await applyAsOwner(() => new Date(time));
    const key = `late:_%:${path}`;
    const batch = {
      idempotencyKey: key,
      writes: [{ op: "task.create", input: { title: "Original" } }],
    };
    expect((await apply(batch)).failed).toBeUndefined();
    time += 3600000;
    await database.db
      .update(receiptTable)
      .set({ createdAt: new Date(time).toISOString() })
      .where(eq(receiptTable.key, `${key}:1`));
    if (path === "early") {
      expect((await apply(batch)).failed).toBeUndefined();
      expect((await receipt(`${key}:1`)).createdAt).toBe(
        (await receipt(key)).createdAt,
      );
    }
    time += 23 * 3600000 + 1;
    if (path === "ordinary write") {
      await callOp(
        { db: database.db, actor: areaOwner, now: new Date(time), via: "api" },
        "task.create",
        { title: "Unrelated", idempotencyKey: "ordinary-prune" },
      );
      expect(await receipt(key)).toBeUndefined();
      expect(await receipt(`${key}:1`)).toBeUndefined();
    }
    const fresh = await apply({
      idempotencyKey: key,
      writes: [{ op: "task.create", input: { title: "Fresh" } }],
    });
    expect(fresh.failed).toBeUndefined();
    expect(fresh.results[0].data).toMatchObject({ title: "Fresh" });
  },
);

it("keeps the pairing code and prompt out of receipts and oversized results out of files", async () => {
  const apply = await applyAsOwner();
  const key = "pair-check";
  const batch = {
    idempotencyKey: key,
    writes: [
      { op: "connection.pair" },
      { op: "task.create", input: { title: "Large", body: "x".repeat(9000) } },
    ],
  };
  const first = await apply(batch);
  expect(first.failed).toBeUndefined();
  expect(first.results[0].data).toMatchObject({
    code: expect.stringMatching(/^zp_/),
    prompt: expect.stringContaining("zp_"),
  });
  const kept = await receipt(`${key}:1`);
  expect(kept.result).toMatchObject({ data: { secretOmitted: true } });
  expect(JSON.stringify(kept.result)).not.toContain("zp_");
  expect(JSON.stringify((await apply(batch)).results)).not.toContain("zp_");
  expect(
    await database.db
      .select()
      .from(schema.file)
      .where(eq(schema.file.name, "apply-result.json")),
  ).toHaveLength(0);
});

it("sanitizes and repairs pre-upgrade plaintext receipts on replay", async () => {
  const apply = await applyAsOwner();
  const key = "old-secret";
  const batch = {
    idempotencyKey: key,
    writes: [{ op: "token.create", input: { name: "legacy receipt" } }],
  };
  expect((await apply(batch)).failed).toBeUndefined();
  await database.db
    .update(receiptTable)
    .set({
      result: {
        data: {
          id: "old",
          token: "plaintext",
          nested: { secret: "plaintext" },
        },
      },
    })
    .where(eq(receiptTable.key, `${key}:1`));
  const retry = await apply(batch);
  expect(retry.results[0].data).toEqual({
    id: "old",
    nested: {},
    secretOmitted: true,
  });
  expect((await receipt(`${key}:1`)).result).toEqual({
    data: retry.results[0].data,
  });
});

it("never publishes private request and handoff results as a file", async () => {
  const { prepareApply } = await import("./code.server");
  const { db } = database;
  const [actor] = await db
    .insert(schema.actor)
    .values({
      kind: "agent",
      handle: "private-helper",
      ownerId: areaOwner.id,
      name: "Helper",
    })
    .returning();
  const now = new Date();
  const apply = prepareApply(actor.id, async () => ({
    db,
    actor,
    now,
    via: "api",
  }));
  const deadline = new Date(now.getTime() + 3600000).toISOString();
  const result = await apply({
    writes: [
      {
        op: "request.ask",
        input: {
          activity: "Review",
          blocker: "Choose a date",
          question: "When?",
          options: ["Today", "Tomorrow"],
          recommended: "Today",
          reason: "Ready",
          fallback: "Wait",
          deadline,
        },
      },
      {
        op: "request.handoff",
        input: {
          need: "Review a private draft",
          why: "Check clarity",
          done: "Review posted",
          form: "text",
          capability: "review",
          deadline,
        },
      },
      ...Array.from({ length: 18 }, (_, i) => ({
        op: "task.create",
        input: { title: `Private ${i}`, body: "x".repeat(780) },
      })),
    ],
  });
  expect(result.failed).toBeUndefined();
  expect(Buffer.byteLength(JSON.stringify(result.results))).toBeLessThan(
    16 * 1024,
  );
  expect(JSON.stringify(result.results)).not.toContain("/api/v1/files/");
  expect(
    await db
      .select()
      .from(schema.file)
      .where(eq(schema.file.name, "apply-result.json")),
  ).toHaveLength(0);
});

it("strips terminal controls from CRM text and preserves raw JSON", async () => {
  const data = {
    contact: {
      id: "c1",
      name: "\x1b[31mMae\x1b[0m",
      company: "Labs\r\x07",
      stage: "lead",
      project: { slug: "sales" },
      valueCents: null,
      owner: { handle: "a\x7fb" },
      notes: "Line\n\tNext\x1b]0;title\x07",
    },
    interactions: [
      {
        occurredAt: "2026-12-21",
        kind: "call",
        title:
          "\x9b2JHello\x1b]8;;https://example.test\x1b\\link\x1b]8;;\x1b\\",
        summary: "ok\x9d0;secret\x9c\x85",
      },
    ],
  };
  const server = createServer((_, res) => {
    res.writeHead(200, { "content-type": "application/json" });
    res.end(JSON.stringify({ ok: true, data }));
  });
  server.listen(0, "127.0.0.1");
  try {
    await once(server, "listening");
    const address = server.address();
    if (!address || typeof address === "string")
      throw new Error("Missing test HTTP port.");
    const run = async (...flags: string[]) =>
      (
        await promisify(execFile)(
          "bun",
          ["run", "zack", "crm", "show", "c1", ...flags],
          {
            env: {
              ...process.env,
              ZACK_URL: `http://127.0.0.1:${address.port}`,
              ZACK_TOKEN: "test-token",
            },
          },
        )
      ).stdout;
    expect(await run()).toBe(
      "c1 · Mae · Labs · sales · lead\n@ab\nLine\n\tNext\n2026-12-21 · call · Hellolink · ok\n",
    );
    expect(JSON.parse(await run("--json")).data).toEqual(data);
    expect(await run("--select", "contact.name")).toBe("Mae\n");
    expect(
      JSON.parse(await run("--select", "contact.name", "--json")).data,
    ).toBe(data.contact.name);
  } finally {
    server.close();
  }
});
