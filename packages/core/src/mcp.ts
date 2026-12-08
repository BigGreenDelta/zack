import { type JsonSchemaType, McpServer } from "@modelcontextprotocol/server";
import { browserOnly, permits } from "./access.ts";
import type { ManifestEntry } from "./contract.ts";
import { OpError } from "./errors.ts";
import { formatResult } from "./output.ts";
import { agentHabits } from "./rules.ts";
import { errorText, groupedTools, mcpFieldInstructions } from "./tools.ts";
import { zackVersion } from "./version.ts";

export { zackVersion };

export function createZackMcp(
  manifest: ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
  /** `true` (read-only) or a scope list: advertise only the tools allowed. */
  restrict: boolean | readonly string[] = false,
  version = zackVersion,
) {
  const server = new McpServer(
    { name: "zack", version },
    {
      instructions: `${agentHabits[0]} Start with zack_prime (action "prime", since "last"); it returns your standing habits. Use zack_docs with action "list" for guides, or "get" and name "skill" for session habits. ${mcpFieldInstructions}`,
    },
  );
  const scopes =
    restrict === true
      ? ["zack:read"]
      : restrict === false
        ? undefined
        : restrict;
  for (const tool of groupedTools(
    manifest,
    (op) => permits(scopes, op) && !browserOnly.has(op.name),
  )) {
    // Advertise the flat schema; validate against the chosen action after dispatch.
    const wireSchema: JsonSchemaType = tool.inputSchema;
    const inputSchema = {
      "~standard": {
        version: 1 as const,
        vendor: "zack",
        jsonSchema: { input: () => wireSchema, output: () => wireSchema },
        validate(input: unknown) {
          if (!input || typeof input !== "object" || Array.isArray(input))
            return { issues: [{ message: "Pass an object with an action." }] };
          return { value: input as Record<string, unknown> };
        },
      },
    };
    server.registerTool(
      tool.name,
      {
        description: tool.description,
        inputSchema,
        annotations: {
          readOnlyHint: tool.readOnly,
          destructiveHint: tool.destructive,
        },
      },
      async (args) => {
        try {
          const { op, input } = await tool.resolve(
            args as Record<string, unknown>,
          );
          const data = await invoke(op.name, input);
          const structuredContent = JSON.parse(JSON.stringify({ data }));
          const text = formatResult(op.name, data, { compact: true });
          return {
            structuredContent,
            content: [{ type: "text", text }],
          };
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
      },
    );
  }
  return server;
}
