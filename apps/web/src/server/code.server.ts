import { performance } from "node:perf_hooks";
import { isDeepStrictEqual } from "node:util";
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
  browserOnly,
  isAreaOn,
  languageOfActor,
  manifest,
  namespaceArea,
  normalizeOpError,
  type OpContext,
  OpError,
  readAreas,
  schema as tables,
  visibleManifest,
  writeTransaction,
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
import { and, eq, sql } from "drizzle-orm";
import { z } from "zod";
import declarations from "../../../../packages/client/src/api.ts?raw";
// Not a public entry point of @zack/core: the same receipts invokeOp keeps.
import {
  fingerprint,
  remember,
  replay,
} from "../../../../packages/core/src/ops/idempotency.ts";
import { currentWriter } from "../../../../packages/core/src/ops/people.ts";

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

/** Writes whose result hands out a credential or a secret value. */
const secretOps = new Set([
  "token.create",
  "secret.get",
  "key.fetch",
  "key.pickup",
  "key.reveal",
  "key.rotate",
  "connection.decide",
  "connection.pair",
]);
/** Field names that carry a secret in any result. */
const revealing = new Set(["token", "secret", "privateKey", "raw"]);
/** What a secret-bearing result loses before it is stored. */
const secretFields = new Set([
  ...revealing,
  "value",
  "values",
  "code",
  "prompt",
]);

const hasField = (value: unknown, names: Set<string>): boolean =>
  Array.isArray(value)
    ? value.some((item) => hasField(item, names))
    : !!value &&
      typeof value === "object" &&
      Object.entries(value).some(
        ([name, item]) => names.has(name) || hasField(item, names),
      );

/**
 * Whether a write's result may carry a secret. Such a result is never kept
 * where others can read it: not in a workspace file (any member can download
 * /api/v1/files/<id>), not in a receipt row.
 */
const carriesSecret = (op: string, data: unknown) =>
  secretOps.has(op) || hasField(data, revealing);

/** The result as a receipt keeps it: secret fields dropped and marked. */
function withoutSecrets(data: unknown) {
  const strip = (value: unknown): unknown =>
    Array.isArray(value)
      ? value.map(strip)
      : value && typeof value === "object"
        ? Object.fromEntries(
            Object.entries(value)
              .filter(([name]) => !secretFields.has(name))
              .map(([name, item]) => [name, strip(item)]),
          )
        : value;
  const kept = strip(data);
  return kept && typeof kept === "object" && !Array.isArray(kept)
    ? { ...kept, secretOmitted: true }
    : { secretOmitted: true };
}

/** Programs can combine private data in arbitrary ways. Keep previews inline. */
function fitResult(result: CodeResult): CodeResult {
  if (bytes({ output: result.output, result: result.result }) <= previewAt)
    return result;
  // i18n-ignore: stable agent or HTTP protocol text
  const hint =
    "Preview only. Return only the rows and fields you need, or count in code.";
  const large = (value: unknown) => bytes(value) > previewAt / 2;
  return {
    ...result,
    output: large(result.output)
      ? [compactPayload(result.output, hint)]
      : result.output,
    ...("result" in result &&
      large(result.result) && {
        result: compactPayload(result.result, hint),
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
    const provider = zackProvider(actorId, context, dryRun, manifest, readOnly);
    let result = await executeInWorker(code, [provider], dryRun);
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
    return fitResult(result);
  };
}

type Applied = { op: string; summary: string; ok: true; data: unknown };
type Failed = {
  op: string;
  summary: string;
  error: { code: string; message: string };
};
export type ApplyResult = {
  results: Applied[];
  failed?: Failed;
  skipped?: string[];
  /** One plain line per write, for the person reading along. */
  text: string;
};

type DispatchDeadline = NonNullable<OpContext["deadline"]>;
const applyStep = z.object({ op: z.string(), input: z.unknown() });

/**
 * A stored result goes back only to a caller who could run the writes now:
 * the same live credential and access level, the browser-only rule and the
 * area, all read under the write lock. A revoked scope or a switched-off
 * area since the first call refuses the replay.
 */
async function stillAllowed(
  base: OpContext,
  tx: OpContext["db"],
  ops: string[],
) {
  for (const op of new Set(ops)) {
    const entry = manifest.find(({ name }) => name === op);
    if (!entry) continue;
    await currentWriter(base, tx, op, entry.kind);
    if (browserOnly.has(op) && base.via !== "ui" && !base.app)
      throw new OpError(
        "forbidden",
        // i18n-ignore: stable agent or HTTP protocol text
        `${op} is only available to a signed-in person in the Zack app.`,
      );
    const area = namespaceArea(op);
    if (area && area !== "core" && !(await isAreaOn(tx, area)))
      throw areaDisabled(area);
  }
}

const receipts = tables.idempotencyKey;
const receiptFor = (actorId: string, key: string) =>
  and(eq(receipts.actorId, actorId), eq(receipts.key, key));
const receiptData = (op: string, data: unknown) =>
  carriesSecret(op, data) ? withoutSecrets(data) : data;

/**
 * Binds a keyed batch to its whole ordered list of writes before any of them
 * runs: the receipt `(actor, "code.apply.batch", key)` holds a hash of every
 * write. A retry with an added, reordered or changed write is a conflict and
 * runs nothing.
 */
async function bindBatch(
  base: OpContext,
  actorId: string,
  key: string,
  writes: z.infer<typeof applyStep>[],
  deadline: DispatchDeadline,
) {
  const print = fingerprint(z.array(applyStep), writes) ?? "";
  return writeTransaction(
    base.db,
    async (tx) => {
      const now = base.clock?.() ?? base.now;
      // Older versions stamped each step at completion. Repair all bound
      // steps before replay prunes this actor's expired batches, even when
      // the first retry arrives after expiry. Unbound legacy steps stay put.
      await tx.execute(sql`
        update ${receipts} step set created_at = batch.created_at
        from ${receipts} batch
        where batch.actor_id = ${actorId} and batch.op = 'code.apply.batch'
          and step.actor_id = batch.actor_id and step.op = 'code.apply'
          and step.created_at <> batch.created_at
          and regexp_replace(step.key, ':[1-9][0-9]*$', '') = batch.key
      `);
      const first = await replay(
        tx,
        actorId,
        "code.apply.batch",
        key,
        print,
        now,
      );
      if (first) {
        await stillAllowed(
          base,
          tx,
          writes.map(({ op }) => op),
        );
        const [batch] = await tx
          .select({ createdAt: receipts.createdAt })
          .from(receipts)
          .where(receiptFor(actorId, key));
        return { key, createdAt: new Date(batch.createdAt) };
      }
      // replay has already pruned expired rows. Match literal keys (including
      // any colons or SQL wildcards) and all positive step numbers.
      const [legacy] = await tx
        .select({ key: receipts.key })
        .from(receipts)
        .where(
          and(
            eq(receipts.actorId, actorId),
            eq(receipts.op, "code.apply"),
            sql`regexp_replace(${receipts.key}, ':[1-9][0-9]*$', '') = ${key} and ${receipts.key} <> ${key}`,
          ),
        )
        .limit(1);
      if (legacy)
        // i18n-ignore: stable agent or HTTP protocol text
        throw new OpError(
          "conflict",
          "This key has step receipts without a matching batch.",
        );
      await remember(tx, actorId, "code.apply.batch", key, print, null, now);
      return { key, createdAt: now };
    },
    deadline,
  );
}

/**
 * Runs one write of a keyed batch exactly once: its receipt, scoped by
 * `(actor, "code.apply", "<key>:<n>")`, commits in the same transaction as
 * the write, so a retry after a lost answer replays the first result instead
 * of running the write again. This covers every operation, also those
 * without an `idempotencyKey` input (token.create, task.status). A secret in
 * the result is not kept: the replay says `secretOmitted` and never mints a
 * second token.
 */
async function once(
  base: OpContext,
  actorId: string,
  batch: Awaited<ReturnType<typeof bindBatch>>,
  key: string,
  step: z.infer<typeof applyStep>,
  deadline: DispatchDeadline,
  run: (scope: Partial<OpContext>) => Promise<unknown>,
) {
  const print = fingerprint(applyStep, step) ?? "";
  const deferred: NonNullable<OpContext["deferred"]> = [];
  const outcome = await writeTransaction(
    base.db,
    async (tx): Promise<{ data: unknown } | { error: unknown }> => {
      const now = base.clock?.() ?? base.now;
      const first = await replay(tx, actorId, "code.apply", key, print, now);
      // Each step holds its own transaction. Do not execute if the batch
      // expired or was replaced between admission and this step.
      const [bound] = await tx
        .select({ key: receipts.key })
        .from(receipts)
        .where(
          and(
            receiptFor(actorId, batch.key),
            eq(receipts.op, "code.apply.batch"),
            eq(receipts.createdAt, batch.createdAt.toISOString()),
          ),
        );
      if (!bound)
        // i18n-ignore: stable agent or HTTP protocol text
        throw new OpError("conflict", "The batch expired before this write.");
      if (first) {
        await stillAllowed(base, tx, [step.op]);
        const data = receiptData(step.op, first.data);
        if (!isDeepStrictEqual(data, first.data))
          await tx
            .update(receipts)
            .set({ result: { data } })
            .where(receiptFor(actorId, key));
        return { data };
      }
      let data: unknown;
      try {
        // The operation's own key is not used: this receipt replaces it.
        data = await run({ db: tx, deferred, idempotencyKey: undefined });
      } catch (error) {
        // A refused write leaves no receipt (a retry runs it again) but keeps
        // what its operation committed on refusal.
        return { error };
      }
      // replay expires receipts by createdAt. Even steps first completed on
      // a retry must expire at the same instant as the batch.
      await remember(
        tx,
        actorId,
        "code.apply",
        key,
        print,
        receiptData(step.op, data),
        batch.createdAt,
      );
      return { data };
    },
    deadline,
  );
  for (const settle of deferred) settle(base.db);
  if ("error" in outcome) throw outcome.error;
  return outcome.data;
}

/**
 * Typed writes in order. The batch stops at the first failure. Each write's
 * result comes back inline, with previews for large results.
 */
export function prepareApply(
  actorId: string,
  currentContext: () => Promise<OpContext>,
) {
  return async (
    { writes, idempotencyKey }: z.infer<typeof applyInput>,
    thread?: string,
  ): Promise<ApplyResult> => {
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
    const lines: string[] = [];
    let failed: Failed | undefined;
    const steps = writes.map(({ op, input = {} }) => ({ op, input }));
    let batch: Awaited<ReturnType<typeof bindBatch>> | undefined;
    if (idempotencyKey)
      try {
        batch = await bindBatch(
          first,
          actorId,
          idempotencyKey,
          steps,
          deadline,
        );
      } catch (error) {
        const [{ op, input }] = steps;
        const { code, message } = normalizeOpError(error, op);
        failed = {
          op,
          summary: describeOp(op, input, language),
          error: { code, message },
        };
      }
    for (const [index, { op, input }] of failed ? [] : steps.entries()) {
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
      const run = async (scope: Partial<OpContext>) => {
        const context = async () => ({
          ...(await currentContext()),
          ...(thread && { harnessSession: thread }),
          ...scope,
        });
        const [method] = zackProvider(actorId, context, false, [entry]).methods;
        return (await method.invoke(input, deadline)).data;
      };
      try {
        const data = batch
          ? await once(
              await currentContext(),
              actorId,
              batch,
              `${batch.key}:${index + 1}`,
              { op, input },
              deadline,
              run,
            )
          : await run({});
        applied.push({ op, summary, ok: true, data });
        const result = resultText(data, summary, op);
        // i18n-ignore: stable agent or HTTP protocol text
        lines.push(
          result === summary
            ? `Done: ${summary}.`
            : `Done: ${summary}. ${result}`,
        );
      } catch (error) {
        const { code, message } = normalizeOpError(error, op);
        failed = { op, summary, error: { code, message } };
        break;
      }
    }
    const skipped = writes
      .slice(applied.length + (failed ? 1 : 0))
      .map(({ op }) => op);
    // i18n-ignore: stable agent or HTTP protocol text
    if (failed)
      lines.push(`Failed: ${failed.summary}. ${failed.error.message}`);
    // i18n-ignore: stable agent or HTTP protocol text
    if (skipped.length) lines.push(`Not run: ${skipped.join(", ")}.`);
    return {
      results: fitApplied(applied),
      ...(failed && { failed }),
      ...(skipped.length && { skipped }),
      text: lines.join("\n"),
    };
  };
}

/** Writes may return participant-only data. Never publish their JSON. */
function fitApplied(applied: Applied[]): Applied[] {
  if (bytes(applied) <= previewAt) return applied;
  // i18n-ignore: stable agent or HTTP protocol text
  const hint = "Preview only. Read the full record with execute.";
  const share = previewAt / 2 / applied.length;
  return applied.map((item) =>
    bytes(item.data) > share
      ? { ...item, data: compactPayload(item.data, hint, undefined, share) }
      : item,
  );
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
      const { text, ...data } = await apply(
        parsed.data,
        mcpThread(mcpReq._meta),
      );
      return {
        isError: data.failed ? true : undefined,
        // The full per-write results: ids and links a client continues with.
        structuredContent: data,
        content: [{ type: "text", text }],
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
