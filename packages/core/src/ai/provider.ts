import Anthropic from "@anthropic-ai/sdk";
import { OpenAiCompatibleProvider } from "./openai-compatible.ts";

export { OpenAiCompatibleProvider };

export type ModelInfo = Pick<
  Anthropic.ModelInfo,
  "id" | "display_name" | "created_at"
> &
  Partial<
    Pick<
      Anthropic.ModelInfo,
      | "line"
      | "lifecycle"
      | "deprecated_at"
      | "retires_at"
      | "capabilities"
      | "max_input_tokens"
      | "max_tokens"
    >
  >;
export type CreateParams = Anthropic.MessageCreateParamsNonStreaming;

/**
 * How a provider's tiers find their model. `anthropic` (the default) follows
 * the model lines of Anthropic's Models API; the others use configured ids
 * (`ZACK_AI_MODEL_<TIER>`) or the defaults in models.ts.
 */
export type ProviderFamily =
  | "anthropic"
  | "openrouter"
  | "openai"
  | "compatible";

/**
 * The provider behind every model call. Requests and replies use Anthropic's
 * message shape everywhere in Zack; a provider with another wire format
 * translates at its edge. Tests use FakeAiProvider.
 */
export interface AiProvider {
  readonly family?: ProviderFamily;
  listModels(): Promise<ModelInfo[]>;
  /** Throws ProviderError (or, from fakes, a raw Anthropic SDK error). */
  create(
    params: CreateParams,
    signal?: AbortSignal,
  ): Promise<Anthropic.Message>;
}

export type ProviderErrorKind =
  | "auth"
  | "billing"
  | "rate"
  | "overloaded"
  | "invalid"
  | "unknown";

/**
 * A failed call, the same for every provider. Every kind but `unknown` means
 * the provider answered in its own error format that it did not run the
 * request, so nothing was billed. `unknown` may have run: a timeout, a lost
 * connection, a gateway error, a cancellation.
 */
export class ProviderError extends Error {
  readonly kind: ProviderErrorKind;
  readonly status?: number;
  /** Worth one more attempt soon: rate limits and overload. */
  readonly retryable: boolean;
  /** No answer at all, or a 5xx the provider did not explain: an outage. */
  readonly unreachable: boolean;
  constructor({
    kind,
    message,
    status,
    retryable = kind === "rate" || kind === "overloaded",
    unreachable = false,
    cause,
  }: {
    kind: ProviderErrorKind;
    message: string;
    status?: number;
    retryable?: boolean;
    unreachable?: boolean;
    cause?: unknown;
  }) {
    super(message, { cause });
    this.name = "ProviderError";
    this.kind = kind;
    this.status = status;
    this.retryable = retryable;
    this.unreachable = unreachable;
  }
}

/** Anthropic's error types that say the request was not run. */
const anthropicKinds: Record<string, ProviderErrorKind> = {
  authentication_error: "auth",
  permission_error: "auth",
  billing_error: "billing",
  rate_limit_error: "rate",
  overloaded_error: "overloaded",
  invalid_request_error: "invalid",
  not_found_error: "invalid",
  request_too_large: "invalid",
};

/**
 * Any failure as a ProviderError. Anthropic SDK errors are read by the error
 * type in their body: only an answer in Anthropic's own format says the
 * request was not run.
 */
export function toProviderError(error: unknown): ProviderError {
  if (error instanceof ProviderError) return error;
  const message = error instanceof Error ? error.message : String(error);
  if (error instanceof Anthropic.APIError && typeof error.status === "number") {
    const kind = (error.type && anthropicKinds[error.type]) || "unknown";
    return new ProviderError({
      kind,
      message,
      status: error.status,
      unreachable: kind === "unknown" && error.status >= 500,
      cause: error,
    });
  }
  return new ProviderError({
    kind: "unknown",
    message,
    unreachable:
      error instanceof Anthropic.APIConnectionError &&
      !(error instanceof Anthropic.APIUserAbortError),
    cause: error,
  });
}

export class AnthropicProvider implements AiProvider {
  readonly family = "anthropic";
  private client: Anthropic;
  constructor(
    apiKey: string,
    options: { timeout?: number; baseURL?: string } = {},
    fetch?: typeof globalThis.fetch,
  ) {
    this.client = new Anthropic({
      apiKey,
      baseURL: options.baseURL,
      timeout: options.timeout ?? 120_000,
      logLevel: "off",
      fetch,
    });
  }

  /** Free to call, so the SDK may retry it. */
  async listModels() {
    const models: ModelInfo[] = [];
    for await (const model of this.client.models.list({ limit: 100 }))
      models.push(model);
    return models;
  }

  /**
   * Billable: never retried by the SDK, so one reservation covers exactly one
   * request. callModel decides about a second attempt.
   */
  async create(params: CreateParams, signal?: AbortSignal) {
    try {
      return await this.client.messages.create(params, {
        signal,
        maxRetries: 0,
      });
    } catch (error) {
      throw toProviderError(error);
    }
  }
}

/** A provider for tests: a model list and a scripted reply per call. */
export class FakeAiProvider implements AiProvider {
  readonly calls: CreateParams[] = [];
  constructor(
    public models: ModelInfo[] | (() => Promise<ModelInfo[]>),
    private reply: (
      params: CreateParams,
      call: number,
    ) => Anthropic.Message | Promise<Anthropic.Message>,
  ) {}
  async listModels() {
    return typeof this.models === "function"
      ? this.models()
      : structuredClone(this.models);
  }
  async create(params: CreateParams) {
    this.calls.push(JSON.parse(JSON.stringify(params)));
    return this.reply(params, this.calls.length - 1);
  }
}

/** A finished reply with one text block, for fakes and replays. */
export function textReply(
  text: string,
  model: string,
  usage: Partial<Anthropic.Usage> = {},
  stop: Anthropic.StopReason = "end_turn",
): Anthropic.Message {
  return {
    id: "msg_fake",
    type: "message",
    role: "assistant",
    model,
    content: [{ type: "text", text, citations: null }],
    stop_reason: stop,
    stop_sequence: null,
    usage: {
      input_tokens: 100,
      output_tokens: 50,
      cache_creation_input_tokens: 0,
      cache_read_input_tokens: 0,
      ...usage,
    },
  } as Anthropic.Message;
}

let registered:
  | ((env: NodeJS.ProcessEnv) => AiProvider | undefined)
  | undefined;
/** Replaces the provider for this process (tests, replays). */
export function registerAiProvider(factory: typeof registered) {
  registered = factory;
}

export const openRouterUrl = "https://openrouter.ai/api/v1";
export const openAiUrl = "https://api.openai.com/v1";

export type ProviderConfig =
  | { family: "anthropic"; apiKey: string; baseUrl?: string }
  | {
      family: "openrouter" | "openai" | "compatible";
      apiKey: string;
      baseUrl: string;
    };

/**
 * Which provider the environment configures.
 *
 * `ZACK_AI_PROVIDER` (`anthropic` or `openai`) decides when set; otherwise the
 * key's prefix does (`sk-ant-` Anthropic, `sk-or-` OpenRouter), then
 * `ZACK_AI_BASE_URL` (an OpenAI-compatible API), then the variable the key
 * came from. The key is `ZACK_AI_API_KEY`, else `ANTHROPIC_API_KEY`, else
 * `OPENROUTER_API_KEY`. `OPENAI_API_KEY` counts only when OpenAI-compatible
 * mode is asked for (`ZACK_AI_PROVIDER=openai` or `ZACK_AI_BASE_URL`): other
 * tools on the same machine set it too.
 */
export function providerConfig(
  env: NodeJS.ProcessEnv = process.env,
): ProviderConfig | undefined {
  const value = (name: string) => env[name]?.trim() || undefined;
  const asked = value("ZACK_AI_PROVIDER")?.toLowerCase();
  if (asked && !["anthropic", "openai", "openrouter"].includes(asked))
    return undefined;
  const baseUrl = value("ZACK_AI_BASE_URL")?.replace(/\/+$/u, "");
  const compatibleAsked = asked === "openai" || asked === "openrouter";
  const sources =
    asked === "anthropic"
      ? ["ZACK_AI_API_KEY", "ANTHROPIC_API_KEY"]
      : compatibleAsked
        ? ["ZACK_AI_API_KEY", "OPENROUTER_API_KEY", "OPENAI_API_KEY"]
        : [
            "ZACK_AI_API_KEY",
            "ANTHROPIC_API_KEY",
            "OPENROUTER_API_KEY",
            ...(baseUrl ? ["OPENAI_API_KEY"] : []),
          ];
  const source = sources.find((name) => value(name));
  if (!source) return undefined;
  const apiKey = value(source) as string;
  const anthropic =
    asked === "anthropic" ||
    (!compatibleAsked &&
      (apiKey.startsWith("sk-ant-") ||
        (!apiKey.startsWith("sk-or-") &&
          !baseUrl &&
          source !== "OPENROUTER_API_KEY")));
  if (anthropic) return { family: "anthropic", apiKey, baseUrl };
  const url =
    baseUrl ??
    (apiKey.startsWith("sk-or-") ||
    source === "OPENROUTER_API_KEY" ||
    asked === "openrouter"
      ? openRouterUrl
      : openAiUrl);
  const host = new URL(url).hostname;
  return {
    family:
      host === "openrouter.ai"
        ? "openrouter"
        : host === "api.openai.com"
          ? "openai"
          : "compatible",
    apiKey,
    baseUrl: url,
  };
}

const cache = new Map<string, AiProvider>();
/** The process's provider, from the environment (see providerConfig). */
export function aiProvider(env: NodeJS.ProcessEnv = process.env) {
  if (registered) return registered(env);
  let config: ProviderConfig | undefined;
  try {
    config = providerConfig(env);
  } catch {
    // An unparsable ZACK_AI_BASE_URL: no provider rather than a wrong one.
    return undefined;
  }
  if (!config) return undefined;
  const id = JSON.stringify(config);
  let provider = cache.get(id);
  if (!provider) {
    cache.clear();
    provider =
      config.family === "anthropic"
        ? new AnthropicProvider(config.apiKey, { baseURL: config.baseUrl })
        : new OpenAiCompatibleProvider({
            apiKey: config.apiKey,
            baseUrl: config.baseUrl,
            family: config.family,
          });
    cache.set(id, provider);
  }
  return provider;
}
