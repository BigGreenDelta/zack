import { createMcpHandler } from "@modelcontextprotocol/server";
import {
  authenticateToken,
  type Envelope,
  type ErrorCode,
  getFile,
  invokeOp,
  manifest,
  maxFileSize,
  normalizeOpError,
  type OpContext,
  OpError,
  storeFile,
} from "@zack/core";
import { createZackMcp } from "@zack/core/mcp";
import { getAuth, sessionActor } from "./auth.server";
import { getRuntime } from "./runtime.server";

const status: Record<ErrorCode, number> = {
  unauthorized: 401,
  forbidden: 403,
  not_found: 404,
  conflict: 409,
  validation: 422,
  internal: 500,
};
function json<T>(data: T, code = 200) {
  return Response.json({ ok: true, data } satisfies Envelope<T>, {
    status: code,
    headers: { "cache-control": "no-store" },
  });
}
function failure(error: unknown) {
  const { code, message, hint } = normalizeOpError(error);
  if (code === "internal")
    console.error(
      "Zack request failed.",
      error instanceof Error ? error.name : "",
    );
  return Response.json(
    { ok: false, error: { code, message, hint } } satisfies Envelope<never>,
    {
      status: status[code],
      headers:
        code === "unauthorized"
          ? { "www-authenticate": "Bearer", "cache-control": "no-store" }
          : { "cache-control": "no-store" },
    },
  );
}
async function run(action: () => Promise<Response>) {
  try {
    return await action();
  } catch (error) {
    return failure(error);
  }
}

function publicUrl() {
  const url = URL.parse(process.env.BETTER_AUTH_URL ?? "http://localhost:4310");
  if (!url) throw new OpError("internal", "Invalid BETTER_AUTH_URL.");
  return url;
}
async function context(
  request: Request,
  bearerOnly = false,
): Promise<OpContext> {
  const { db, bus } = await getRuntime();
  const header = request.headers.get("authorization");
  let actor: Awaited<ReturnType<typeof sessionActor>> = null;
  if (header) {
    const token = /^Bearer (\S+)$/i.exec(header)?.[1];
    if (token) actor = await authenticateToken(db, token);
  } else if (!bearerOnly) {
    const origin = request.headers.get("origin");
    if (origin && publicUrl().origin !== origin)
      throw new OpError("forbidden", "Origin is not allowed.");
    actor = await sessionActor(request.headers);
  }
  if (!actor)
    throw new OpError("unauthorized", "Sign in or supply a valid Zack token.");
  if (actor.disabledAt)
    throw new OpError("forbidden", "This actor is disabled.");
  const via = request.headers.get("x-zack-via");
  return {
    db,
    bus,
    actor,
    now: new Date(),
    via: bearerOnly
      ? "mcp"
      : !header
        ? "ui"
        : via === "cli" || via === "mcp"
          ? via
          : "api",
  };
}

async function boundedBody(request: Request, max: number) {
  const reader = request.body?.getReader();
  if (!reader) return Buffer.alloc(0);
  const chunks: Uint8Array[] = [];
  let size = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return Buffer.concat(chunks, size);
      size += value.byteLength;
      if (size > max) {
        void reader.cancel();
        throw new OpError(
          "validation",
          "Request body exceeds the allowed size.",
        );
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
}
export function postOp(request: Request, name: string) {
  return run(async () => {
    const ctx = await context(request);
    if (
      !/^application\/json(?:\s*;|$)/i.test(
        request.headers.get("content-type") ?? "",
      )
    ) {
      throw new OpError("validation", "Send an application/json body.");
    }
    const body = await boundedBody(request, 10 * 1024 * 1024);
    let input: unknown;
    try {
      input = JSON.parse(body.toString("utf8"));
    } catch {
      throw new OpError("validation", "Invalid JSON.");
    }
    return json(await invokeOp(ctx, name, input));
  });
}
export function getOps(request: Request) {
  return run(async () => {
    await context(request);
    return json(manifest);
  });
}
export function authRequest(request: Request) {
  return run(async () => (await getAuth()).handler(request));
}
export function upload(request: Request) {
  return run(async () => {
    const ctx = await context(request);
    const type = request.headers.get("content-type") ?? "";
    if (!/^multipart\/form-data\s*;/i.test(type))
      throw new OpError(
        "validation",
        "Send a multipart file field named file.",
      );
    const body = await boundedBody(request, maxFileSize + 64 * 1024);
    const form = await new Response(new Uint8Array(body), {
      headers: { "content-type": type },
    })
      .formData()
      .catch(() => null);
    const file = form?.get("file");
    if (!(file instanceof File))
      throw new OpError(
        "validation",
        "Send a multipart file field named file.",
      );
    const metadata = await storeFile(ctx, {
      name: file.name,
      mime: file.type || "application/octet-stream",
      data: Buffer.from(await file.arrayBuffer()),
    });
    return json(metadata, 201);
  });
}
export function download(request: Request, id: string) {
  return run(async () => {
    const file = await getFile(await context(request), id);
    return new Response(new Uint8Array(file.data), {
      headers: {
        "content-type": "application/octet-stream",
        "content-disposition": `attachment; filename*=UTF-8''${encodeURIComponent(file.name).replace(/['()*]/g, (c) => `%${c.charCodeAt(0).toString(16)}`)}`,
        "content-length": String(file.size),
        "x-content-type-options": "nosniff",
        "cache-control": "no-store",
      },
    });
  });
}
export function stream(request: Request) {
  return run(async () => {
    const ctx = await context(request);
    let cleanup = () => {};
    const encoder = new TextEncoder();
    const body = new ReadableStream<Uint8Array>({
      start(controller) {
        const send = (text: string) => {
          if (
            controller.desiredSize !== null &&
            controller.desiredSize < -100
          ) {
            cleanup();
            controller.close();
            return;
          }
          controller.enqueue(encoder.encode(text));
        };
        const unsubscribe = ctx.bus?.subscribe((event) =>
          send(`data: ${JSON.stringify(event)}\n\n`),
        );
        const timer = setInterval(() => send(": heartbeat\n\n"), 15_000);
        timer.unref();
        function abort() {
          cleanup();
          controller.close();
        }
        cleanup = () => {
          clearInterval(timer);
          unsubscribe?.();
          request.signal.removeEventListener("abort", abort);
        };
        if (request.signal.aborted) abort();
        else {
          request.signal.addEventListener("abort", abort, { once: true });
          send(": connected\n\n");
        }
      },
      cancel() {
        cleanup();
      },
    });
    return new Response(body, {
      headers: {
        "content-type": "text/event-stream",
        "cache-control": "no-cache, no-transform",
        "x-accel-buffering": "no",
      },
    });
  });
}
export function health() {
  return run(async () => {
    await getRuntime();
    return json({ status: "ok" });
  });
}
export function mcp(request: Request) {
  return run(async () => {
    const base = publicUrl();
    const host = request.headers.get("host") ?? URL.parse(request.url)?.host;
    const origin = request.headers.get("origin");
    if (host !== base.host || (origin && origin !== base.origin)) {
      throw new OpError("forbidden", "MCP host or origin is not allowed.");
    }
    const ctx = await context(request, true);
    const handler = createMcpHandler(() =>
      createZackMcp(manifest, async (name, input) => {
        try {
          return await invokeOp(ctx, name, input);
        } catch (error) {
          throw normalizeOpError(error);
        }
      }),
    );
    return handler.fetch(request);
  });
}
