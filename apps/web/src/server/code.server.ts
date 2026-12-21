import { performance } from "node:perf_hooks";
import {
  fromJsonSchema,
  type JsonSchemaType,
  McpServer,
} from "@modelcontextprotocol/server";
import { responseSchemas } from "@zack/client/responses";
import { signatures } from "@zack/client/signatures";
import { codePath, operationPath, typesPath } from "@zack/client/source";
import {
  type AreaState,
  areaDisabled,
  languageOfActor,
  manifest,
  namespaceArea,
  normalizeOpError,
  type OpContext,
  readAreas,
  storeFile,
  visibleManifest,
} from "@zack/core";
import {
  applyInput,
  type CodeResult,
  codeInput,
  codeLimits,
} from "@zack/core/code";
import { zackProvider } from "@zack/core/code/zack";
import { mcpThread, resultText } from "@zack/core/mcp";
import { compactPayload, previewAt } from "@zack/core/output";
import { zackLine } from "@zack/core/rules";
import { z } from "zod";
import declarations from "../../../../packages/client/src/api.ts?raw";

export function typesResponse(areas: AreaState) {
  // The generator emits one top-level block per namespace and one method per line.
  let namespace: string | undefined;
  const filtered = declarations
    .split("\n")
    .filter((line) => {
      const match = /^ {2}readonly (\w+): \{/.exec(line);
      if (match) namespace = match[1];
      if (!namespace) return true;
      const method = /^ {4}(\w+)\(/.exec(line)?.[1];
      const area = namespaceArea(method ? `${namespace}.${method}` : namespace);
      if (line === "  };") namespace = undefined;
      return area === "core" || (area !== undefined && areas[area]);
    })
    .join("\n");
  return new Response(`${filtered}\ndeclare global { const zack: Zack; }\n`, {
    headers: {
      "content-type": "text/plain; charset=utf-8",
      "x-content-type-options": "nosniff",
      "cache-control": "no-store",
    },
  });
}

const searchInput = z.object({
  query: z
    .string()
    .trim()
    .min(1)
    .max(160)
    // i18n-ignore: stable agent or HTTP protocol text
    .describe("Names or intent, e.g. task.move or weekly time report."),
});

function searchOperations(
  query: string,
  areas: AreaState,
  allowed: (op: (typeof manifest)[number]) => boolean,
) {
  const lower = query.toLowerCase();
  const tokens = lower.match(/[\p{L}\p{N}]+/gu) ?? [];
  const matches = visibleManifest(manifest, areas)
    .filter(allowed)
    .map(({ name, summary }) => {
      const words = new Set(summary.toLowerCase().match(/[\p{L}\p{N}]+/gu));
      const segments = name.toLowerCase().split(".");
      return {
        name,
        summary,
        score:
          name === lower
            ? 1000
            : name.startsWith(lower)
              ? 100
              : tokens.reduce(
                  (score, token) =>
                    score +
                    (segments.includes(token) ? 5 : words.has(token) ? 1 : 0),
                  0,
                ),
      };
    })
    .filter(({ score }) => score > 0)
    .sort((a, b) => b.score - a.score);
  const hits = [];
  let size = 0;
  const count = matches[0]?.name === lower ? 1 : 5;
  for (const { name, summary } of matches.slice(0, count)) {
    const signature = signatures[name];
    size += Buffer.byteLength(signature) + Buffer.byteLength(summary);
    // The cap limits further hits; the best match always comes back, even
    // when its signature alone is larger (prime's is).
    if (hits.length && size > 10 * 1024) break;
    hits.push(`/** ${summary} */\n${signature}`);
  }
  return (
    hits.join("\n\n") ||
    // i18n-ignore: stable agent or HTTP protocol text
    `No matching operations. Try a namespace or read ${typesPath}.`
  );
}

const bytes = (value: unknown) =>
  Buffer.byteLength(JSON.stringify(value ?? null));

/**
 * Logs and result past 8 KiB come back as a preview. A run that may write
 * also keeps the full JSON as a file; a read-only run changes nothing.
 */
async function fitResult(
  result: CodeResult,
  store?: (json: string) => Promise<string>,
): Promise<CodeResult> {
  const json = JSON.stringify({ output: result.output, result: result.result });
  if (Buffer.byteLength(json) <= previewAt) return result;
  const file = await store?.(json).catch(() => undefined);
  const hint = file
    ? // i18n-ignore: stable agent or HTTP protocol text
      `Preview only. The full JSON is at ${file}. Return only the rows and fields you need.`
    : // i18n-ignore: stable agent or HTTP protocol text
      "Preview only. Return only the rows and fields you need, or count in code.";
  const large = (value: unknown) => bytes(value) > previewAt / 2;
  return {
    ...result,
    output: large(result.output)
      ? [compactPayload(result.output, hint, file)]
      : result.output,
    ...("result" in result &&
      large(result.result) && {
        result: compactPayload(result.result, hint, file),
      }),
  };
}

export function prepareExecution(
  actorId: string,
  currentContext: (dryRun: boolean) => Promise<OpContext>,
) {
  return async (
    {
      code,
      dryRun = false,
      readOnly = false,
    }: z.infer<typeof codeInput> & { readOnly?: boolean },
    thread?: string,
  ) => {
    const { executeInWorker } = await import("./code-worker.server");
    const context = async () => {
      const ctx = await currentContext(dryRun);
      return thread ? { ...ctx, harnessSession: thread } : ctx;
    };
    let result = await executeInWorker(
      code,
      [zackProvider(actorId, context, dryRun, manifest, readOnly)],
      dryRun,
    );
    if (result.nextWrite) {
      const area = namespaceArea(
        result.nextWrite.operation.replace(/^zack\./, ""),
      );
      if (
        area &&
        area !== "core" &&
        !(await readAreas((await currentContext(true)).db))[area]
      ) {
        const { nextWrite, ...rest } = result;
        result = {
          ...rest,
          error: {
            code: "area_disabled" as const,
            message: areaDisabled(area).message,
            operation: nextWrite.operation,
          },
        };
      }
    }
    return fitResult(
      result,
      dryRun || readOnly
        ? undefined
        : async (json) => {
            const file = await storeFile(await currentContext(false), {
              name: "code-result.json",
              mime: "application/json",
              data: Buffer.from(json),
            });
            return `/api/v1/files/${file.id}`;
          },
    );
  };
}

type Applied = { op: string; summary: string; result: string };
type Failed = {
  op: string;
  summary: string;
  error: { code: string; message: string };
};

/** Typed writes in order. The batch stops at the first failure. */
export function prepareApply(
  actorId: string,
  currentContext: () => Promise<OpContext>,
) {
  return async (
    { writes, idempotencyKey }: z.infer<typeof applyInput>,
    thread?: string,
  ) => {
    const [{ describeOp }, first] = await Promise.all([
      import("@zack/core/agent"),
      currentContext(),
    ]);
    const language = await languageOfActor(first.db, first.actor);
    const deadline = {
      signal: AbortSignal.timeout(codeLimits.wall),
      expiresAt: performance.now() + codeLimits.wall,
    };
    const applied: Applied[] = [];
    let failed: Failed | undefined;
    for (const [index, { op, input = {} }] of writes.entries()) {
      const summary = describeOp(op, input, language);
      const entry = manifest.find(({ name }) => name === op);
      if (!entry || entry.kind === "read") {
        failed = {
          op,
          summary,
          error: entry
            ? // i18n-ignore: stable agent or HTTP protocol text
              {
                code: "validation",
                message: `${op} only reads. Run it with execute.`,
              }
            : {
                code: "not_found",
                // i18n-ignore: stable agent or HTTP protocol text
                message: `${op} is not an operation. Call search with "${op}" for the exact name.`,
              },
        };
        break;
      }
      const context = async () => ({
        ...(await currentContext()),
        ...(thread && { harnessSession: thread }),
        // Each write gets its own replay key, so a retried batch repeats none.
        ...(idempotencyKey && {
          idempotencyKey: `${idempotencyKey}:${index + 1}`,
        }),
      });
      const [method] = zackProvider(actorId, context, false, [entry]).methods;
      try {
        const { data } = await method.invoke(input, deadline);
        applied.push({ op, summary, result: resultText(data, summary, op) });
      } catch (error) {
        const { code, message } = normalizeOpError(error, op);
        failed = { op, summary, error: { code, message } };
        break;
      }
    }
    const skipped = writes
      .slice(applied.length + (failed ? 1 : 0))
      .map(({ op }) => op);
    return {
      applied,
      ...(failed && { failed }),
      ...(skipped.length && { skipped }),
    };
  };
}

/** One plain line per write, for the person reading along. */
function applyText({
  applied,
  failed,
  skipped,
}: Awaited<ReturnType<ReturnType<typeof prepareApply>>>) {
  return [
    // i18n-ignore: stable agent or HTTP protocol text
    ...applied.map(({ summary, result }) =>
      result === summary ? `Done: ${summary}.` : `Done: ${summary}. ${result}`,
    ),
    ...(failed
      ? // i18n-ignore: stable agent or HTTP protocol text
        [`Failed: ${failed.summary}. ${failed.error.message}`]
      : []),
    // i18n-ignore: stable agent or HTTP protocol text
    ...(skipped?.length ? [`Not run: ${skipped.join(", ")}.`] : []),
  ].join("\n");
}

// Plain JSON Schema keeps the up-front tool list small; zod validates after.
const schema = (properties: Record<string, unknown>, required: string[]) =>
  fromJsonSchema({
    type: "object",
    properties,
    required,
  } as JsonSchemaType);

export function createCodeMcp(
  execute: ReturnType<typeof prepareExecution>,
  version: string,
  recordUse: () => Promise<unknown>,
  areas: () => Promise<AreaState>,
  /** What this connection may call; search shows nothing else. */
  allowed: (op: (typeof manifest)[number]) => boolean = () => true,
  apply?: ReturnType<typeof prepareApply>,
) {
  const server = new McpServer(
    { name: "zack-code", version },
    {
      // i18n-ignore: stable agent or HTTP protocol text
      instructions: `${zackLine} Here: execute \`return await zack.prime({ since: "last" })\`. execute reads and computes (batch reads with Promise.allSettled) and changes nothing. apply sends writes: {"writes":[{"op":"task.claim","input":{"id":"Z-12"}}],"idempotencyKey":"<random>"}; a retry with the same key repeats none.`,
    },
  );
  const invalid = (message: string) => ({
    isError: true,
    content: [{ type: "text" as const, text: message }],
  });
  server.registerTool(
    "search",
    {
      description:
        // i18n-ignore: stable agent or HTTP protocol text
        "Find operations and TypeScript signatures by name or intent.",
      inputSchema: schema({ query: { type: "string", maxLength: 160 } }, [
        "query",
      ]),
      annotations: { readOnlyHint: true },
    },
    async (args) => {
      const parsed = searchInput.safeParse(args);
      if (!parsed.success)
        // i18n-ignore: stable agent or HTTP protocol text
        return invalid("query: Send a name or intent, e.g. task.claim.");
      await recordUse();
      return {
        content: [
          {
            type: "text",
            text: searchOperations(parsed.data.query, await areas(), allowed),
          },
        ],
      };
    },
  );
  server.registerTool(
    "execute",
    {
      description:
        // i18n-ignore: stable agent or HTTP protocol text
        "Run an async JS/TS function body: await zack.* reads, compute, return. Writes go to apply.",
      inputSchema: schema(
        { code: { type: "string", maxLength: codeLimits.source } },
        ["code"],
      ),
      annotations: { readOnlyHint: true },
    },
    async (args, { mcpReq }) => {
      const parsed = codeInput.pick({ code: true }).safeParse(args);
      if (!parsed.success)
        // i18n-ignore: stable agent or HTTP protocol text
        return invalid("code: Send an async function body up to 16 KiB.");
      await recordUse();
      const data = await execute(
        { code: parsed.data.code, readOnly: true },
        mcpThread(mcpReq._meta),
      );
      return {
        isError: data.error ? true : undefined,
        content: [{ type: "text", text: JSON.stringify(data) }],
      };
    },
  );
  server.registerTool(
    "apply",
    {
      description:
        // i18n-ignore: stable agent or HTTP protocol text
        "Run up to 20 writes in order, e.g. {op:'task.claim',input:{id:'Z-12'}}.",
      inputSchema: schema(
        {
          writes: {
            type: "array",
            items: {
              type: "object",
              properties: { op: { type: "string" }, input: { type: "object" } },
              required: ["op"],
            },
          },
          idempotencyKey: { type: "string" },
        },
        ["writes"],
      ),
      annotations: { destructiveHint: true },
    },
    async (args, { mcpReq }) => {
      const parsed = applyInput.safeParse(args);
      if (!parsed.success)
        return invalid(
          // i18n-ignore: stable agent or HTTP protocol text
          `writes: Send 1 to ${codeLimits.writes} entries of {"op":"task.claim","input":{"id":"Z-12"}}; idempotencyKey: up to 160 characters.`,
        );
      if (!apply)
        // i18n-ignore: stable agent or HTTP protocol text
        return invalid("apply is unavailable on this connection.");
      await recordUse();
      const data = await apply(parsed.data, mcpThread(mcpReq._meta));
      return {
        isError: data.failed ? true : undefined,
        structuredContent: data,
        content: [{ type: "text", text: applyText(data) }],
      };
    },
  );
  return server;
}

const bearer = [{ bearer: [] }];
const errors = Object.fromEntries(
  [401, 403, 404, 409, 422, 500].map((status) => [
    status,
    {
      // i18n-ignore: stable agent or HTTP protocol text
      description: "Zack error",
      content: {
        "application/json": {
          schema: { $ref: "#/components/schemas/Error" },
        },
      },
    },
  ]),
);
const jsonResponse = (description: string, schema: object, status = 200) => ({
  [status]: { description, content: { "application/json": { schema } } },
});
const textResponse = (media: string) => ({
  200: {
    // i18n-ignore: stable agent or HTTP protocol text
    description: "Text response",
    content: { [media]: { schema: { type: "string" } } },
  },
});
const success = (data: object | boolean = {}) => ({
  type: "object",
  required: ["ok", "data"],
  properties: {
    ok: { const: true },
    data,
    events: { type: "array", items: { type: "string" } },
  },
});
const id = {
  in: "path",
  name: "id",
  required: true,
  schema: { type: "string" },
};
const query = (name: string) => ({
  in: "query",
  name,
  schema: { type: "string" },
});
function post(summary: string, schema: object, data?: object | boolean) {
  return {
    summary,
    security: bearer,
    requestBody: {
      required: true,
      content: { "application/json": { schema } },
    },
    // i18n-ignore: stable agent or HTTP protocol text
    responses: { ...jsonResponse("Zack result", success(data)), ...errors },
  };
}

function openApiInput(input: (typeof manifest)[number]["input"], path: string) {
  const pointer = path.replaceAll("~", "~0").replaceAll("/", "~1");
  const prefix = `#/paths/${pointer}/post/requestBody/content/application~1json/schema`;
  return JSON.parse(
    JSON.stringify(input, (key, value) =>
      key === "$ref" &&
      typeof value === "string" &&
      value.startsWith("#/$defs/")
        ? prefix + value.slice(1)
        : value,
    ),
  );
}

export function openApi(version: string, entries: typeof manifest) {
  return Response.json({
    openapi: "3.1.0",
    // i18n-ignore: stable agent or HTTP protocol text
    info: { title: "Zack HTTP API", version },
    paths: {
      ...Object.fromEntries(
        entries.map(({ name, summary, input }) => [
          operationPath(name),
          {
            post: {
              ...post(
                summary,
                openApiInput(input, operationPath(name)),
                responseSchemas[name],
              ),
              operationId: name,
              "x-zack-typescript": signatures[name],
            },
          },
        ]),
      ),
      [codePath]: {
        post: post(
          // i18n-ignore: stable agent or HTTP protocol text
          "Execute an authenticated, bounded Zack program",
          z.toJSONSchema(codeInput, { io: "input" }),
          {
            type: "object",
            required: ["output"],
            properties: {
              output: { type: "array", items: {} },
              result: {},
              error: { type: "object" },
              completed: { type: "array", items: { type: "object" } },
              nextWrite: { type: "object" },
            },
          },
        ),
      },
      [typesPath]: { get: { responses: textResponse("text/plain") } },
      "/api/health": { get: { responses: jsonResponse("Ready", success()) } },
      "/api/v1/openapi.json": {
        get: {
          // i18n-ignore: stable agent or HTTP protocol text
          responses: jsonResponse("OpenAPI document", { type: "object" }),
        },
      },
      "/api/v1/onboarding.prompt": {
        // i18n-ignore: stable agent or HTTP protocol text
        get: { responses: jsonResponse("Setup prompt", success()) },
      },
      "/api/v1/ops": {
        get: {
          parameters: [query("name"), query("prefix")],
          security: bearer,
          responses: {
            ...jsonResponse(
              // i18n-ignore: stable agent or HTTP protocol text
              "Operation catalog",
              success({ type: "array", items: { type: "object" } }),
            ),
            ...errors,
          },
        },
      },
      "/api/v1/stream": {
        get: {
          security: bearer,
          responses: { ...textResponse("text/event-stream"), ...errors },
        },
      },
      "/api/v1/files": {
        post: {
          security: bearer,
          requestBody: {
            required: true,
            content: {
              "multipart/form-data": {
                schema: {
                  type: "object",
                  required: ["file"],
                  properties: { file: { type: "string", format: "binary" } },
                },
              },
            },
          },
          responses: {
            // i18n-ignore: stable agent or HTTP protocol text
            ...jsonResponse("Uploaded file metadata", success(), 201),
            ...errors,
          },
        },
      },
      "/api/v1/files/{id}": {
        get: {
          security: bearer,
          parameters: [id, query("play")],
          responses: {
            200: {
              // i18n-ignore: stable agent or HTTP protocol text
              description: "File bytes",
              content: {
                "application/octet-stream": {
                  schema: { type: "string", format: "binary" },
                },
              },
            },
            // i18n-ignore: stable agent or HTTP protocol text
            206: { description: "Audio byte range" },
            // i18n-ignore: stable agent or HTTP protocol text
            416: { description: "Invalid byte range" },
            ...errors,
          },
        },
      },
    },
    components: {
      securitySchemes: { bearer: { type: "http", scheme: "bearer" } },
      schemas: {
        Error: {
          type: "object",
          required: ["ok", "error"],
          properties: {
            ok: { const: false },
            error: {
              type: "object",
              required: ["code", "message"],
              properties: {
                code: { type: "string" },
                message: { type: "string" },
                hint: { type: "string" },
              },
            },
          },
        },
      },
    },
  });
}
