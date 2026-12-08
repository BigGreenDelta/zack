import {
  ProtocolError,
  ProtocolErrorCode,
  Server,
} from "@modelcontextprotocol/server";
import { browserOnly, permits } from "./access.ts";
import type { ManifestEntry } from "./contract.ts";
import { OpError } from "./errors.ts";
import { formatResult } from "./output.ts";
import {
  errorText,
  groupedAddress,
  groupedTools,
  mcpFieldInstructions,
} from "./tools.ts";
import { zackVersion } from "./version.ts";

export { zackVersion };

/** Standalone commands keep their own tools. Namespaces need two actions. */
export function groupedMcpManifest(manifest: readonly ManifestEntry[]) {
  const candidates = manifest.filter((op) => op.mcp !== "code-only");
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

export function createZackMcp(
  manifest: readonly ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
  /** `true` (read-only) or a connection's scopes: advertise only what is allowed. */
  restrict: boolean | readonly string[] = false,
  version = zackVersion,
) {
  const server = new Server(
    { name: "zack", version },
    {
      capabilities: { tools: { listChanged: true } },
      instructions: `Start with zack_prime (action "prime", since "last"). Use zack_docs with action "list" for guides, or "get" and name "skill" for session habits. ${mcpFieldInstructions}`,
    },
  );
  const visible = groupedMcpManifest(manifest);
  const visibleNames = new Set(visible.map(({ name }) => name));
  const scopes =
    restrict === true
      ? ["zack:read"]
      : restrict === false
        ? undefined
        : restrict;
  const tools = groupedTools(
    visible,
    (op) => permits(scopes, op) && !browserOnly.has(op.name),
  );
  const toolsByName = new Map(tools.map((tool) => [tool.name, tool]));
  const omitted = new Map<string, string>();
  for (const op of manifest) {
    if (visibleNames.has(op.name)) continue;
    const [group, action] = groupedAddress(op.name);
    omitted.set(op.name, op.name);
    omitted.set(`zack_${group}:${action}`, op.name);
    omitted.set(`zack_${group}:${op.name}`, op.name);
  }

  server.setRequestHandler("tools/list", () => ({
    tools: tools.map((tool) => ({
      name: tool.name,
      description: tool.description,
      inputSchema: tool.inputSchema,
      annotations: {
        readOnlyHint: tool.readOnly,
        destructiveHint: tool.destructive,
      },
    })),
  }));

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
    const hidden =
      omitted.get(params.name) ??
      (typeof args.action === "string"
        ? omitted.get(`${params.name}:${args.action}`)
        : undefined);
    if (hidden) return failureResult(groupedMcpUnavailable(hidden));
    const tool = toolsByName.get(params.name);
    if (!tool)
      throw new ProtocolError(
        ProtocolErrorCode.InvalidParams,
        `Tool ${params.name} not found`,
      );
    try {
      const { op, input } = await tool.resolve(args);
      const data = await invoke(op.name, input);
      return server.projectCallToolResult(
        {
          structuredContent: JSON.parse(JSON.stringify({ data })),
          content: [
            {
              type: "text",
              text: formatResult(op.name, data, { compact: true }),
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
