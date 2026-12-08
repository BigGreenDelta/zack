import Anthropic from "@anthropic-ai/sdk";

export type AgentToolSpec = {
  name: string;
  description: string;
  input_schema: Record<string, unknown>;
};
export type AgentModelRequest = {
  system: string;
  tools: AgentToolSpec[];
  messages: Anthropic.MessageParam[];
  /** "none" forces a final text answer (used when the step cap is reached). */
  toolChoice: "auto" | "none";
  maxTokens: number;
};
export type AgentReplyBlock =
  | Anthropic.TextBlock
  | Anthropic.ToolUseBlock
  | Anthropic.ThinkingBlock
  | Anthropic.RedactedThinkingBlock;
export type AgentModelReply = {
  /** Thinking blocks are kept: they must go back to the model unchanged. */
  content: AgentReplyBlock[];
  stopReason: string | null;
};
const replyTypes = new Set([
  "text",
  "tool_use",
  "thinking",
  "redacted_thinking",
]);
export interface AgentModel {
  respond(
    request: AgentModelRequest,
    signal?: AbortSignal,
  ): Promise<AgentModelReply>;
}

export const defaultAgentModel = "claude-sonnet-5-5";

export class AnthropicAgentModel implements AgentModel {
  private client: Anthropic;
  constructor(
    apiKey: string,
    readonly model = defaultAgentModel,
    fetch?: typeof globalThis.fetch,
  ) {
    // The SDK retries 429/5xx with backoff; the caller's job retry covers the rest.
    this.client = new Anthropic({
      apiKey,
      timeout: 90_000,
      maxRetries: 2,
      logLevel: "off",
      fetch,
    });
  }

  async respond(request: AgentModelRequest, signal?: AbortSignal) {
    const messages = structuredClone(request.messages);
    // Second breakpoint: the growing conversation is reused across loop steps.
    const last = messages.at(-1);
    if (last && Array.isArray(last.content) && last.content.length) {
      const block = last.content.at(-1) as { cache_control?: unknown };
      block.cache_control = { type: "ephemeral" };
    }
    const reply = await this.client.messages.create(
      {
        model: this.model,
        max_tokens: request.maxTokens,
        // The frozen system prompt and the tool list form the cached prefix.
        system: [
          {
            type: "text",
            text: request.system,
            cache_control: { type: "ephemeral" },
          },
        ],
        tools: request.tools as Anthropic.Tool[],
        tool_choice:
          request.toolChoice === "none" ? { type: "none" } : { type: "auto" },
        // Chat answers from tool results need no extended thinking. Sonnet 5.5
        // turns it off with between_tools; other models keep their default.
        ...(this.model.startsWith("claude-sonnet-5-5")
          ? { thinking: { type: "between_tools" as const } }
          : {}),
        output_config: { effort: "low" },
        messages,
      },
      { signal },
    );
    return {
      content: reply.content.filter((block): block is AgentReplyBlock =>
        replyTypes.has(block.type),
      ),
      stopReason: reply.stop_reason,
    };
  }
}

/** Deterministic model for tests: a function from the request to the next reply. */
export class FakeAgentModel implements AgentModel {
  readonly requests: AgentModelRequest[] = [];
  constructor(
    private script: (
      request: AgentModelRequest,
      call: number,
    ) => AgentModelReply | Promise<AgentModelReply>,
  ) {}
  async respond(request: AgentModelRequest, signal?: AbortSignal) {
    if (signal?.aborted) throw signal.reason ?? new Error("aborted");
    this.requests.push(structuredClone(request));
    return this.script(request, this.requests.length - 1);
  }
}

export function createAgentModel(env: NodeJS.ProcessEnv) {
  return env.ANTHROPIC_API_KEY
    ? new AnthropicAgentModel(
        env.ANTHROPIC_API_KEY,
        env.ZACK_AGENT_MODEL || defaultAgentModel,
      )
    : undefined;
}
