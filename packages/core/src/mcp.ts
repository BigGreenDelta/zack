import { type JsonSchemaType, McpServer } from "@modelcontextprotocol/server";
import type { ManifestEntry } from "./contract.ts";
import { errorText, groupedTools, resultText } from "./tools.ts";

export const zackVersion = "1.0.0";

export function createZackMcp(
  manifest: ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
  readonly = false,
  version = zackVersion,
) {
  const server = new McpServer({ name: "zack", version });
  for (const tool of groupedTools(
    manifest,
    (op) => !readonly || op.kind === "read",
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
          return {
            structuredContent,
            content: [{ type: "text", text: resultText(data, op.summary) }],
          };
        } catch (error) {
          return {
            isError: true,
            content: [{ type: "text", text: errorText(error) }],
          };
        }
      },
    );
  }
  return server;
}
