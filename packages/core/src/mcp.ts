import {
  fromJsonSchema,
  type JsonSchemaType,
  McpServer,
} from "@modelcontextprotocol/server";
import type { ManifestEntry } from "./contract.ts";

export function toolName(name: string) {
  return name.replaceAll(".", "_");
}

export function createZackMcp(
  manifest: ManifestEntry[],
  invoke: (name: string, input: unknown) => Promise<unknown>,
) {
  const server = new McpServer({ name: "zack", version: "1.0.0" });
  for (const op of manifest) {
    server.registerTool(
      toolName(op.name),
      {
        description: op.summary,
        inputSchema: fromJsonSchema(op.input as JsonSchemaType),
        annotations: {
          readOnlyHint: op.kind === "read",
          destructiveHint: op.kind === "destructive",
          openWorldHint: false,
        },
      },
      async (input) => {
        try {
          const data = await invoke(op.name, input);
          const structuredContent = JSON.parse(JSON.stringify({ data }));
          const text = JSON.stringify(data);
          return {
            structuredContent,
            content: [
              {
                type: "text",
                text:
                  text.length > 200
                    ? `${op.summary} See structured result.`
                    : text,
              },
            ],
          };
        } catch (error) {
          const message =
            error instanceof Error ? error.message : "Operation failed.";
          const hint =
            error && typeof error === "object" && "hint" in error
              ? error.hint
              : undefined;
          return {
            isError: true,
            content: [
              {
                type: "text",
                text:
                  hint && !message.includes(String(hint))
                    ? `${message} ${hint}`
                    : message,
              },
            ],
          };
        }
      },
    );
  }
  return server;
}
