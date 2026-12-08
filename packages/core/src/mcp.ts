import { McpServer, type Tool } from "@modelcontextprotocol/server";
import { type AreaState, namespaceArea } from "./area-definitions.ts";
import { requireEnabled, visibleManifest } from "./areas.ts";
import type { ManifestEntry } from "./contract.ts";
import { OpError } from "./errors.ts";
import { formatResult } from "./output.ts";
import {
  errorText,
  groupedTools,
  mcpFieldInstructions,
  toolAddress,
} from "./tools.ts";
import { zackVersion } from "./version.ts";

export { zackVersion };

export function createZackMcp(
  manifest: ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
  readonly = false,
  version = zackVersion,
  areaState?: () => Promise<AreaState>,
  catalog?: () => Promise<ManifestEntry[]>,
  subscribe?: (changed: () => void) => () => void,
) {
  const server = new McpServer(
    { name: "zack", version },
    {
      instructions: `Start with zack_prime (action "prime", since "last"). Use zack_docs with action "list" for guides, or "get" and name "skill" for session habits. ${mcpFieldInstructions}`,
    },
  );

  const include = (op: ManifestEntry) =>
    !op.name.startsWith("area.") && (!readonly || op.kind === "read");
  const activeTools = (areas?: AreaState, entries = manifest) =>
    groupedTools(areas ? visibleManifest(entries, areas) : entries, include);
  server.server.registerCapabilities({
    tools: subscribe ? { listChanged: true } : {},
  });
  let unsubscribe: (() => void) | undefined;
  server.server.onclose = () => unsubscribe?.();
  server.server.setRequestHandler("tools/list", async () => {
    unsubscribe ??= subscribe?.(() => {
      void server.server.sendToolListChanged().catch(() => undefined);
    });
    const tools = activeTools(await areaState?.(), await catalog?.());
    return {
      tools: tools.map(
        ({ name, description, inputSchema, readOnly, destructive }) => ({
          name,
          description,
          inputSchema: inputSchema as Tool["inputSchema"],
          annotations: { readOnlyHint: readOnly, destructiveHint: destructive },
        }),
      ),
    };
  });
  server.server.setRequestHandler("tools/call", async (request) => {
    try {
      const { name, arguments: args = {} } = request.params;
      const areas = await areaState?.();
      const tool = activeTools(areas, await catalog?.()).find(
        (item) => item.name === name,
      );
      if (areas) {
        const requested = manifest.find((op) => {
          const [group, action] = toolAddress(op.name);
          return name === `zack_${group}` && args.action === action;
        });
        const area = requested ? namespaceArea(requested.name) : undefined;
        if (area && area !== "core") requireEnabled(areas, area);
      }
      if (!tool) throw new OpError("not_found", "Tool not found.");
      const { op, input } = await tool.resolve(args);
      const data = await invoke(op.name, input);
      return server.server.projectCallToolResult(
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
      return {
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
      };
    }
  });
  return server;
}
