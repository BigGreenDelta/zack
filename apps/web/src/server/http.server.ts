import { createMcpHandler } from "@modelcontextprotocol/server";
import {
  authenticateToken,
  type Envelope,
  type ErrorCode,
  getFile,
  invokeOp,
  invokeOpWithEvents,
  manifest,
  maxFileSize,
  normalizeOpError,
  type OpContext,
  OpError,
  storeFile,
} from "@zack/core";
import { createZackMcp, zackVersion } from "@zack/core/mcp";
import { getAuth, sessionActor } from "./auth.server";
import { distributionVersion } from "./cli.server";
import { getRuntime } from "./runtime.server";

const status: Record<ErrorCode, number> = {
  unauthorized: 401,
  forbidden: 403,
  not_found: 404,
  conflict: 409,
  validation: 422,
  internal: 500,
};
function json<T>(data: T, code = 200, events?: string[]) {
  return Response.json({ ok: true, data, events } satisfies Envelope<T>, {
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

export function publicOrigin(request: Request) {
  if (process.env.BETTER_AUTH_URL) return publicUrl().origin;
  const url = new URL(request.url);
  const proto = request.headers.get("x-forwarded-proto")?.split(",")[0]?.trim();
  const host = request.headers.get("x-forwarded-host")?.split(",")[0]?.trim();
  if (proto && /^(http|https)$/.test(proto)) url.protocol = proto;
  if (host && /^[a-z0-9.:[\]-]+$/i.test(host)) url.host = host;
  return url.origin;
}

function publicUrl() {
  const url = URL.parse(process.env.BETTER_AUTH_URL ?? "http://localhost:4310");
  if (!url) throw new OpError("internal", "Invalid BETTER_AUTH_URL.");
  return url;
}
async function context(
  request: Request,
  { bearerOnly = false, revalidate = false } = {},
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
    actor = await sessionActor(request.headers, revalidate);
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
    clock: () => new Date(),
    readonly: !!header && via === "mcp-readonly",
    via: bearerOnly
      ? "mcp"
      : !header
        ? "ui"
        : via === "mcp-readonly"
          ? "mcp"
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
    const { data, events } = await invokeOpWithEvents(ctx, name, input);
    const response = json(data, 200, events);
    response.headers.set(
      "x-zack-version",
      distributionVersion() ?? zackVersion,
    );
    return response;
  });
}
export function getOps(request: Request) {
  return run(async () => {
    await context(request);
    const response = json(manifest);
    response.headers.set(
      "x-zack-version",
      distributionVersion() ?? zackVersion,
    );
    return response;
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
        let closed = false;
        let checking = false;
        const send = (text: string) => {
          if (closed) return;
          if (
            controller.desiredSize !== null &&
            controller.desiredSize < -100
          ) {
            abort();
            return;
          }
          controller.enqueue(encoder.encode(text));
        };
        const unsubscribe = ctx.bus?.subscribe((event) =>
          send(`data: ${JSON.stringify(event)}\n\n`),
        );
        const timer = setInterval(async () => {
          if (checking) return;
          checking = true;
          try {
            const current = await context(request, { revalidate: true });
            if (current.actor.id !== ctx.actor.id) abort();
            else send(": heartbeat\n\n");
          } catch {
            abort();
          } finally {
            checking = false;
          }
        }, 15_000);
        timer.unref();
        function abort() {
          if (closed) return;
          cleanup();
          controller.close();
        }
        cleanup = () => {
          closed = true;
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
export function mcp(request: Request, readonly = false) {
  return run(async () => {
    const base = publicUrl();
    const host = request.headers.get("host") ?? URL.parse(request.url)?.host;
    const origin = request.headers.get("origin");
    if (host !== base.host || (origin && origin !== base.origin)) {
      throw new OpError("forbidden", "MCP host or origin is not allowed.");
    }
    const ctx = await context(request, { bearerOnly: true });
    const handler = createMcpHandler(() =>
      createZackMcp(
        manifest,
        async (name, input) => {
          try {
            return await invokeOp(
              { ...ctx, readonly: readonly || ctx.readonly },
              name,
              input,
            );
          } catch (error) {
            throw normalizeOpError(error);
          }
        },
        readonly,
        distributionVersion() ?? zackVersion,
      ),
    );
    return handler.fetch(request);
  });
}

export function onboardingPrompt(request: Request) {
  const origin = publicOrigin(request);
  return json({
    prompt: [
      `Set me up with Zack by reading ${origin}/setup.md and following the playbook.`,
      `Check existing setup first. On macOS/Linux install with \`curl -fsSL ${origin}/install.sh | sh\`. Verify my identity and keep tokens out of chat.`,
      "Ask once before adding the standing habits to my global instructions.",
    ].join("\n"),
  });
}

function plain(text: string, type = "text/markdown") {
  return new Response(text, {
    headers: { "content-type": `${type}; charset=utf-8` },
  });
}

export function setup(request: Request) {
  const origin = publicOrigin(request);
  return plain(`# Zack setup · v1

## 1. Read-only preflight

- Run \`command -v zack\` and \`zack --version\` if you have a shell. Check installed MCP servers with your client's list command or settings.
- Inspect only the Zack entry. Keep credentials and unrelated configuration out of output. Reuse an existing entry for this host. If it points somewhere else, ask before replacing it.
- API health is ${origin}/api/health. Fetch it without a token.

## 2. Connect and verify

For shell agents with Node.js 24+, install the CLI from this server:

- macOS/Linux: \`curl -fsSL ${origin}/install.sh | sh\`
- Windows PowerShell: \`irm ${origin}/install.ps1 | iex\`
- npm: read ${origin}/cli/manifest.json, then \`npm install -g\` the URL in its \`tarball\` field (relative to ${origin}).

Have your human create a token in Zack's Agents page and provide it through \`ZACK_TOKEN\` in the local environment, or have them type it into \`zack login --url ${origin}\` in a private terminal. Set \`ZACK_URL=${origin}\` when using the environment. Keep the token out of chat, command arguments, output and shared files.

For remote clients use Streamable HTTP at ${origin}/mcp. Use ${origin}/mcp/readonly for read-only access. Set \`ZACK_TOKEN\` in the client process environment where supported.

**Claude Code** — add this local \`.mcp.json\` entry (Claude expands the literal environment reference):

\`\`\`json
{"mcpServers":{"zack":{"type":"http","url":"${origin}/mcp","headers":{"Authorization":"Bearer \${ZACK_TOKEN}"}}}}
\`\`\`

**Codex** — add to \`~/.codex/config.toml\`:

\`\`\`toml
[mcp_servers.zack]
url = "${origin}/mcp"
bearer_token_env_var = "ZACK_TOKEN"
\`\`\`

**Cursor** — add to \`~/.cursor/mcp.json\`:

\`\`\`json
{"mcpServers":{"zack":{"url":"${origin}/mcp","headers":{"Authorization":"Bearer \${env:ZACK_TOKEN}"}}}}
\`\`\`

**Generic MCP** — select Streamable HTTP and ${origin}/mcp. Set the header \`Authorization: Bearer <ZACK_TOKEN>\` using the client’s private credential field or environment reference. Have your human enter the raw credential in the client's private credential field if it cannot reference \`ZACK_TOKEN\`.

Run \`zack doctor\` then \`zack prime --since last\`. With MCP only, call \`zack_prime\` with \`{"action":"prime","since":"last"}\`. Report the actor, project count and open task count.

Ask once before appending the block below to the client's global AGENTS.md or CLAUDE.md. Preserve existing instructions and append only if the Zack block is absent.

<!-- zack-habits -->
- Start each session with \`zack prime --since last\` or the equivalent MCP call.
- Claim active work with \`zack claim <id>\`. Close with \`zack done <id> --note "<commit, URL or test result>"\`.
- File follow-ups as drafts. Suggest edits to human-written tasks in comments.
- Lead with the action. Keep task bodies within 400 characters and five bullets.
- Cut filler, greetings, closers and title emoji. If blocked, state the cause and next step.
<!-- /zack-habits -->
`);
}

export function llms(request: Request) {
  const origin = publicOrigin(request);
  return plain(
    `# Zack
Team tasks, projects and wiki.

- [Setup and writing rules](${origin}/setup.md)
- [MCP](${origin}/mcp)
- [Read-only MCP](${origin}/mcp/readonly)
- [Authenticated operation catalog](${origin}/api/v1/ops)
- [Onboarding copy prompt](${origin}/api/v1/onboarding.prompt)
- [API health](${origin}/api/health)
`,
    "text/plain",
  );
}
