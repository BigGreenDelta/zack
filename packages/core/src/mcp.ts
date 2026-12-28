import {
  ProtocolError,
  ProtocolErrorCode,
  Server,
} from "@modelcontextprotocol/server";
import { browserOnly, permits } from "./access.ts";
import { type AreaState, namespaceArea } from "./area-definitions.ts";
import { areaDisabled, visibleManifest } from "./areas.ts";
import type { ManifestEntry } from "./contract.ts";
import { OpError } from "./errors.ts";
import { compactPayload, formatResult, previewAt } from "./output.ts";
import { sessionRule, zackLine } from "./rules.ts";
import { registerSavePrompts } from "./save-prompts.ts";
import {
  errorText,
  groupedAddress,
  groupedTools,
  mcpFieldInstructions,
} from "./tools.ts";
import { zackVersion } from "./version.ts";

/** One line for a write's result (an ID and title, or the summary). */
export { resultText } from "./tools.ts";
export { registerSavePrompts, zackVersion };

/**
 * Admin, review and rare actions stay in Code Mode, the CLI and REST, so the
 * grouped tools a connector loads up front carry only everyday work.
 */
const codeModeNamespaces = new Set(["routine", "worker", "run"]);
const codeModeActions = new Set([
  ...["decline", "release", "answer", "approve", "reject", "extend"].map(
    (action) => `task.${action}`,
  ),
  ...["restore", "link", "unlink", "links", "tags", "delete"].map(
    (action) => `task.${action}`,
  ),
  ...["get", "create", "update", "status", "archive", "restore"].map(
    (action) => `project.${action}`,
  ),
  ...["update", "move", "archive", "history", "restore"].map(
    (action) => `doc.${action}`,
  ),
  ...["decide", "return", "approval", "clarify", "consume"].map(
    (action) => `request.${action}`,
  ),
  "comment.delete",
  "suggestion.apply",
  "suggestion.dismiss",
  "source.list",
  "source.voice",
  "source.retry",
  "history.revert",
  "language.set",
  "agent.action-policy",
  "secret.get",
  "secret.revoke",
]);

/** Standalone commands keep their own tools. Namespaces need two actions. */
export function groupedMcpManifest(manifest: readonly ManifestEntry[]) {
  const candidates = manifest.filter(
    ({ name, mcp }) =>
      mcp !== "code-only" &&
      !codeModeActions.has(name) &&
      !codeModeNamespaces.has(name.split(".")[0]),
  );
  const counts = new Map<string, number>();
  for (const { name } of candidates) {
    const [group] = groupedAddress(name);
    counts.set(group, (counts.get(group) ?? 0) + 1);
  }
  return candidates.filter(({ name }) => {
    const [group] = groupedAddress(name);
    return group === name || (counts.get(group) ?? 0) > 1;
  });
}

export function groupedMcpUnavailable(name: string) {
  return new OpError(
    "not_found",
    `${name} is unavailable in grouped MCP. Use Code Mode (/mcp/code) or the CLI.`,
  );
}

/** Codex supplies its thread per tool call, including on shared MCP transports. */
export function mcpThread(meta?: Record<string, unknown>) {
  const thread = meta?.threadId;
  return typeof thread === "string" &&
    /^[a-zA-Z0-9][a-zA-Z0-9:_-]{0,255}$/.test(thread)
    ? thread
    : undefined;
}

export function createZackMcp(
  manifest: readonly ManifestEntry[],
  invoke: (name: string, input: unknown, thread?: string) => Promise<unknown>,
  /** `true` (read-only) or a connection's scopes: advertise only what is allowed. */
  restrict: boolean | readonly string[] = false,
  version = zackVersion,
  areaState?: () => Promise<AreaState>,
  catalog?: () => Promise<ManifestEntry[]>,
  subscribe?: (changed: () => void) => () => void,
) {
  const server = new Server(
    { name: "zack", version },
    {
      capabilities: { tools: subscribe ? { listChanged: true } : {} },
      instructions: `${zackLine} Here: zack_prime with action "prime", since "last". ${sessionRule} ${mcpFieldInstructions}`,
    },
  );
  const scopes =
    restrict === true
      ? ["zack:read"]
      : restrict === false
        ? undefined
        : restrict;
  if (permits(scopes, { kind: "write" })) registerSavePrompts(server);
  async function activeTools() {
    const areas = await areaState?.();
    const entries = (await catalog?.()) ?? manifest;
    const available = areas ? visibleManifest(entries, areas) : entries;
    const visible = groupedMcpManifest(available);
    return {
      areas,
      names: new Set(visible.map(({ name }) => name)),
      tools: groupedTools(
        visible,
        (op) => permits(scopes, op) && !browserOnly.has(op.name),
      ),
    };
  }
  let unsubscribe: (() => void) | undefined;
  server.onclose = () => unsubscribe?.();
  server.setRequestHandler("tools/list", async () => {
    unsubscribe ??= subscribe?.(() => {
      void server.sendToolListChanged().catch(() => undefined);
    });
    const { tools } = await activeTools();
    return {
      tools: tools.map((tool) => ({
        name: tool.name,
        description: tool.description,
        inputSchema: tool.inputSchema,
        annotations: {
          readOnlyHint: tool.readOnly,
          destructiveHint: tool.destructive,
        },
      })),
    };
  });

  function failureResult(failure: OpError) {
    return server.projectCallToolResult(
      {
        isError: true,
        structuredContent: {
          error: {
            code: failure.code,
            message: failure.message,
            hint: failure.hint,
            ...failure.details,
          },
        },
        content: [{ type: "text", text: errorText(failure) }],
      },
      undefined,
    );
  }

  // Check omissions before looking up the tool so stale calls to an entire
  // removed group get the same recovery hint as hidden actions in a live group.
  server.setRequestHandler("tools/call", async ({ params }) => {
    const args = params.arguments ?? {};
    const { areas, names, tools } = await activeTools();
    const requested = manifest.find((op) => {
      const [group, action] = groupedAddress(op.name);
      return (
        params.name === op.name ||
        (params.name === `zack_${group}` &&
          (args.action === action || args.action === op.name))
      );
    });
    if (requested) {
      const area = namespaceArea(requested.name);
      if (areas && area && area !== "core" && !areas[area])
        return failureResult(areaDisabled(area));
      if (!names.has(requested.name))
        return failureResult(groupedMcpUnavailable(requested.name));
    }
    const tool = tools.find(({ name }) => name === params.name);
    if (!tool)
      throw new ProtocolError(
        ProtocolErrorCode.InvalidParams,
        `Tool ${params.name} not found`,
      );
    try {
      const { op, input } = await tool.resolve(args);
      const data = await invoke(op.name, input, mcpThread(params._meta));
      // A list past the context budget comes back as a preview; a single
      // record or page the agent asked to read stays whole.
      const text = formatResult(op.name, data, { compact: true });
      const json = JSON.stringify({ data });
      const large = (value: string) => Buffer.byteLength(value) > previewAt;
      const preview =
        Array.isArray(data) && (large(text) || large(json))
          ? compactPayload(
              data,
              `Preview of ${data.length} rows. Narrow with limit, offset or filters, or filter in Code Mode (/mcp/code).`,
            )
          : undefined;
      return server.projectCallToolResult(
        {
          structuredContent:
            preview && large(json) ? { data: preview } : JSON.parse(json),
          content: [
            {
              type: "text",
              text: preview && large(text) ? JSON.stringify(preview) : text,
            },
          ],
        },
        undefined,
      );
    } catch (error) {
      const failure =
        error instanceof OpError
          ? error
          : new OpError("internal", "An internal error occurred.");
      return failureResult(failure);
    }
  });
  return server;
}
