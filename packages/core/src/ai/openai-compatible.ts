import type Anthropic from "@anthropic-ai/sdk";
import { compatibleExtras } from "./compatible-extras.ts";
import { registerModelPrice } from "./prices.ts";
import {
  type AiProvider,
  type CreateParams,
  type ModelInfo,
  ProviderError,
  type ProviderErrorKind,
} from "./provider.ts";

/**
 * Any OpenAI-compatible Chat Completions API (OpenRouter, OpenAI, DeepSeek,
 * Gemini's compatibility endpoint, vLLM, Ollama) behind Zack's provider
 * interface. Zack speaks Anthropic's message shape everywhere; this file
 * translates a request to the Chat Completions format and the reply back, and
 * nothing else. Anthropic-only fields (`thinking`, `cache_control`) are
 * dropped: these APIs cache prefixes on their own.
 */

type ChatToolCall = {
  id: string;
  type: "function";
  function: { name: string; arguments: string };
};
type ChatMessage =
  | { role: "system"; content: string }
  | { role: "user"; content: string }
  | { role: "assistant"; content: string | null; tool_calls?: ChatToolCall[] }
  | { role: "tool"; tool_call_id: string; content: string };

export type ChatRequest = {
  model: string;
  messages: ChatMessage[];
  max_tokens?: number;
  max_completion_tokens?: number;
  tools?: {
    type: "function";
    function: { name: string; description?: string; parameters: unknown };
  }[];
  tool_choice?:
    | "auto"
    | "required"
    | "none"
    | { type: "function"; function: { name: string } };
  parallel_tool_calls?: boolean;
  response_format?: {
    type: "json_schema";
    json_schema: { name: string; strict: boolean; schema: unknown };
  };
  reasoning_effort?: string;
  reasoning?: { effort: string };
};

type ChatResponse = {
  id?: string;
  model?: string;
  choices?: {
    finish_reason?: string | null;
    message?: {
      content?: string | null;
      refusal?: string | null;
      tool_calls?: ChatToolCall[] | null;
    };
  }[];
  usage?: {
    prompt_tokens?: number;
    completion_tokens?: number;
    prompt_tokens_details?: { cached_tokens?: number | null } | null;
  };
  error?: { message?: string; code?: unknown };
};

type ListedModel = {
  id: string;
  name?: string;
  created?: number;
  context_length?: number;
  top_provider?: { max_completion_tokens?: number | null } | null;
  pricing?: Record<string, string | number | undefined>;
  supported_parameters?: string[];
};

const text = (content: unknown): string =>
  typeof content === "string"
    ? content
    : Array.isArray(content)
      ? content
          .flatMap((block) =>
            block?.type === "text" && typeof block.text === "string"
              ? [block.text]
              : [],
          )
          .join("\n\n")
      : "";

/**
 * Strict structured output needs every property required and no extra ones,
 * in every object of the schema. Optional fields (Zod's `.optional()`) break
 * that, so such a schema is sent without `strict` and validated afterwards,
 * as every answer is.
 */
export function strictCompatible(schema: unknown): boolean {
  if (Array.isArray(schema)) return schema.every(strictCompatible);
  if (!schema || typeof schema !== "object") return true;
  const node = schema as Record<string, unknown>;
  if (node.type === "object" || node.properties) {
    const properties = Object.keys(
      (node.properties as Record<string, unknown> | undefined) ?? {},
    );
    const required = new Set((node.required as string[] | undefined) ?? []);
    if (node.additionalProperties !== false) return false;
    if (properties.some((key) => !required.has(key))) return false;
  }
  return Object.values(node).every(strictCompatible);
}

/** An Anthropic request in the Chat Completions format. */
export function toChatRequest(
  params: CreateParams,
  options: {
    reasoning?: "openrouter" | "openai";
    maxTokensField?: string;
  } = {},
): ChatRequest {
  const messages: ChatMessage[] = [];
  const system = text(params.system);
  if (system) messages.push({ role: "system", content: system });
  for (const message of params.messages) {
    const blocks =
      typeof message.content === "string"
        ? [{ type: "text" as const, text: message.content }]
        : message.content;
    if (message.role === "assistant") {
      const calls: ChatToolCall[] = [];
      const parts: string[] = [];
      for (const block of blocks) {
        if (block.type === "text") parts.push(block.text);
        else if (block.type === "tool_use")
          calls.push({
            id: block.id,
            type: "function",
            function: {
              name: block.name,
              arguments:
                typeof block.input === "string"
                  ? block.input
                  : JSON.stringify(block.input ?? {}),
            },
          });
        // Thinking blocks belong to Anthropic's own models: dropped.
      }
      messages.push({
        role: "assistant",
        content: parts.length ? parts.join("\n\n") : null,
        ...(calls.length ? { tool_calls: calls } : {}),
      });
      continue;
    }
    // Tool results answer the assistant's calls and must follow them
    // directly; the user's own text comes after them.
    const parts: string[] = [];
    for (const block of blocks) {
      if (block.type === "tool_result") {
        const content = text(block.content);
        messages.push({
          role: "tool",
          tool_call_id: block.tool_use_id,
          content: block.is_error ? `Error: ${content}` : content,
        });
      } else if (block.type === "text") parts.push(block.text);
    }
    if (parts.length)
      messages.push({ role: "user", content: parts.join("\n\n") });
  }

  const request: ChatRequest = { model: params.model, messages };
  if (options.maxTokensField === "max_completion_tokens")
    request.max_completion_tokens = params.max_tokens;
  else request.max_tokens = params.max_tokens;

  const tools = (params.tools ?? []).flatMap((tool) =>
    "input_schema" in tool
      ? [
          {
            type: "function" as const,
            function: {
              name: tool.name,
              ...(tool.description ? { description: tool.description } : {}),
              parameters: tool.input_schema,
            },
          },
        ]
      : [],
  );
  if (tools.length) request.tools = tools;
  const choice = params.tool_choice;
  if (choice) {
    request.tool_choice =
      choice.type === "any"
        ? "required"
        : choice.type === "tool"
          ? { type: "function", function: { name: choice.name } }
          : choice.type;
    if (
      choice.type !== "none" &&
      choice.disable_parallel_tool_use &&
      tools.length
    )
      request.parallel_tool_calls = false;
  }

  const format = params.output_config?.format;
  if (format?.type === "json_schema")
    request.response_format = {
      type: "json_schema",
      json_schema: {
        name: "output",
        strict: strictCompatible(format.schema),
        schema: format.schema,
      },
    };
  const effort = params.output_config?.effort;
  if (effort && options.reasoning === "openrouter")
    request.reasoning = { effort };
  else if (effort && options.reasoning === "openai")
    request.reasoning_effort = effort;
  return request;
}

const stopReasons: Record<string, Anthropic.StopReason> = {
  stop: "end_turn",
  tool_calls: "tool_use",
  function_call: "tool_use",
  length: "max_tokens",
  content_filter: "refusal",
};

/** A Chat Completions reply as an Anthropic message. */
export function fromChatResponse(
  response: ChatResponse,
  model: string,
): Anthropic.Message {
  const choice = response.choices?.[0];
  if (!choice || choice.finish_reason === "error")
    // An error in a 200 answer: the request may have run.
    throw new ProviderError({
      kind: "unknown",
      message: response.error?.message ?? "The provider returned no answer.",
    });
  const message = choice.message ?? {};
  const content: Anthropic.ContentBlock[] = [];
  const said = message.content ?? message.refusal ?? "";
  if (said) content.push({ type: "text", text: said, citations: null });
  for (const call of message.tool_calls ?? []) {
    let input: unknown;
    try {
      input = JSON.parse(call.function.arguments || "{}");
    } catch {
      // Left as sent: the tool's own validation tells the model.
      input = call.function.arguments;
    }
    content.push({
      type: "tool_use",
      id: call.id,
      name: call.function.name,
      input,
    } as Anthropic.ToolUseBlock);
  }
  const stop: Anthropic.StopReason = message.refusal
    ? "refusal"
    : message.tool_calls?.length
      ? "tool_use"
      : (stopReasons[choice.finish_reason ?? "stop"] ?? "end_turn");
  // prompt_tokens includes the cached part; Anthropic counts it apart. A
  // missing or malformed usage (not a safe non-negative integer, or more
  // cached than prompt tokens) stays unknown (NaN), never clamped or 0: the
  // call was billed, and runModel then keeps the full reservation booked.
  const usage = readUsage(response.usage);
  return {
    id: response.id ?? "msg_openai",
    type: "message",
    role: "assistant",
    model: response.model ?? model,
    content,
    stop_reason: stop,
    stop_sequence: null,
    usage: {
      input_tokens: usage.prompt - usage.cached,
      output_tokens: usage.completion,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: usage.cached,
    },
  } as Anthropic.Message;
}

const isCount = (value: unknown): value is number =>
  Number.isSafeInteger(value) && (value as number) >= 0;

/** The reported counts, all NaN unless every one of them is consistent. */
function readUsage(usage: ChatResponse["usage"]) {
  const prompt = usage?.prompt_tokens;
  const completion = usage?.completion_tokens;
  const cached = usage?.prompt_tokens_details?.cached_tokens ?? 0;
  return isCount(prompt) &&
    isCount(completion) &&
    isCount(cached) &&
    cached <= prompt
    ? { prompt, completion, cached }
    : { prompt: Number.NaN, completion: Number.NaN, cached: Number.NaN };
}

/**
 * What a failed HTTP answer means. Only an answer with the API's own JSON
 * error body says the request was not run; a 5xx (except an explained 503)
 * or a body that is not the API's own (a proxy's HTML page) may have run.
 */
export function errorFromResponse(
  status: number,
  body: unknown,
  raw: string,
): ProviderError {
  const error =
    body && typeof body === "object" && "error" in body
      ? (body as { error: unknown }).error
      : undefined;
  const own = !!error && typeof error === "object";
  const message =
    (own && typeof (error as { message?: unknown }).message === "string"
      ? (error as { message: string }).message
      : raw.slice(0, 200)) || `HTTP ${status}`;
  const kind: ProviderErrorKind = !own
    ? "unknown"
    : status === 401 || status === 403
      ? "auth"
      : status === 402
        ? "billing"
        : status === 429
          ? "rate"
          : status === 503 || status === 529
            ? "overloaded"
            : status >= 400 && status < 500
              ? "invalid"
              : "unknown";
  return new ProviderError({
    kind,
    status,
    message,
    unreachable: kind === "unknown" && status >= 500,
  });
}

export type OpenAiCompatibleOptions = {
  apiKey: string;
  baseUrl: string;
  family?: "openrouter" | "openai" | "compatible";
  timeout?: number;
  headers?: Record<string, string>;
  fetch?: typeof globalThis.fetch;
};

/** The name OpenRouter shows for requests from Zack; no address goes along. */
export const openRouterHeaders = {
  "X-Title": "Zack",
};

const perMillion = (value: string | number | undefined) => {
  if (value === undefined || value === "") return undefined;
  const number = Number(value);
  return Number.isFinite(number) && number >= 0
    ? Math.round(number * 1e6 * 1e6) / 1e6
    : Number.NaN;
};

export class OpenAiCompatibleProvider implements AiProvider {
  readonly family: "openrouter" | "openai" | "compatible";
  private readonly baseUrl: string;
  private readonly timeout: number;
  private readonly headers: Record<string, string>;
  private readonly fetch: typeof globalThis.fetch;
  /** Models whose listing says they take a reasoning effort. */
  private readonly reasons = new Set<string>();

  constructor(options: OpenAiCompatibleOptions) {
    this.baseUrl = options.baseUrl.replace(/\/+$/u, "");
    const origin = new URL(this.baseUrl).origin;
    this.family =
      options.family ??
      (origin === "https://openrouter.ai"
        ? "openrouter"
        : origin === "https://api.openai.com"
          ? "openai"
          : "compatible");
    this.timeout = options.timeout ?? 120_000;
    this.headers = {
      authorization: `Bearer ${options.apiKey}`,
      ...(this.family === "openrouter" ? openRouterHeaders : {}),
      ...options.headers,
    };
    this.fetch = options.fetch ?? globalThis.fetch.bind(globalThis);
  }

  /**
   * One HTTP request with a timeout. A failure without an answer is
   * `unknown`: a timeout or lost connection counts as an outage, the
   * caller's own cancellation does not.
   */
  private async request(path: string, init: RequestInit, signal?: AbortSignal) {
    const timeout = AbortSignal.timeout(this.timeout);
    let response: Response;
    try {
      response = await this.fetch(`${this.baseUrl}${path}`, {
        ...init,
        headers: { ...this.headers, ...(init.headers as object) },
        signal: signal ? AbortSignal.any([signal, timeout]) : timeout,
      });
    } catch (error) {
      throw new ProviderError({
        kind: "unknown",
        message: error instanceof Error ? error.message : String(error),
        unreachable: !signal?.aborted,
        cause: error,
      });
    }
    let raw = "";
    try {
      raw = await response.text();
    } catch (error) {
      throw new ProviderError({
        kind: "unknown",
        status: response.status,
        message: error instanceof Error ? error.message : String(error),
        unreachable: !signal?.aborted,
        cause: error,
      });
    }
    let body: unknown;
    try {
      body = raw ? JSON.parse(raw) : undefined;
    } catch {
      body = undefined;
    }
    if (!response.ok) throw errorFromResponse(response.status, body, raw);
    if (body === undefined)
      throw new ProviderError({
        kind: "unknown",
        status: response.status,
        message: "The provider's answer was not JSON.",
      });
    return body;
  }

  /**
   * The catalogue. OpenRouter also reports prices (USD per token), which go
   * to the price table so the budget can bound its models.
   */
  async listModels(): Promise<ModelInfo[]> {
    const body = (await this.request("/models", { method: "GET" })) as {
      data?: ListedModel[];
    };
    const models: ModelInfo[] = [];
    for (const model of body.data ?? []) {
      if (!model || typeof model.id !== "string") continue;
      const pricing = model.pricing;
      if (pricing) {
        const input = perMillion(pricing.prompt);
        const output = perMillion(pricing.completion);
        if (input !== undefined && output !== undefined) {
          const cacheRead = perMillion(pricing.input_cache_read);
          const cacheWrite = perMillion(pricing.input_cache_write);
          registerModelPrice(model.id, {
            input,
            output,
            // A cache price below the input price only counts when reported.
            ...(cacheRead !== undefined && { cacheRead }),
            ...(cacheWrite !== undefined && {
              cacheWrite: Math.max(cacheWrite, input),
            }),
          });
        }
      }
      if (
        model.supported_parameters?.some(
          (name) => name === "reasoning" || name === "reasoning_effort",
        )
      )
        this.reasons.add(model.id);
      models.push({
        id: model.id,
        display_name: model.name ?? model.id,
        created_at: new Date((model.created ?? 0) * 1000).toISOString(),
        ...(model.context_length && { max_input_tokens: model.context_length }),
        ...(model.top_provider?.max_completion_tokens && {
          max_tokens: model.top_provider.max_completion_tokens,
        }),
      });
    }
    return models;
  }

  /** Billable: sent once, never retried here. callModel decides. */
  async create(
    params: CreateParams,
    signal?: AbortSignal,
  ): Promise<Anthropic.Message> {
    const request = toChatRequest(params, {
      // OpenRouter normalises `reasoning` and ignores it where unsupported;
      // other APIs reject `reasoning_effort` on models without it.
      reasoning:
        this.family === "openrouter"
          ? "openrouter"
          : this.reasons.has(params.model)
            ? "openai"
            : undefined,
      maxTokensField:
        this.family === "openai" ? "max_completion_tokens" : "max_tokens",
    });
    if (this.family === "compatible") compatibleExtras(request);
    const body = await this.request(
      "/chat/completions",
      {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify(request),
      },
      signal,
    );
    return fromChatResponse(body as ChatResponse, params.model);
  }
}
