import Anthropic from "@anthropic-ai/sdk";
import {
  OpenAiCompatibleProvider as ChatAdapter,
  type OpenAiCompatibleOptions,
} from "./openai-compatible.ts";

// Even a same-origin redirect can lead to another redirect. Never let the
// transport replay a credential-bearing request at a different destination.
function noRedirects(send = globalThis.fetch): typeof globalThis.fetch {
  return ((input, init) =>
    send(input, { ...init, redirect: "error" })) as typeof globalThis.fetch;
}

/** Keep the wire adapter behind the same transport policy as the SDK. */
export class OpenAiCompatibleProvider implements AiProvider {
  readonly family;
  readonly listModels;
  readonly create;
  constructor(options: OpenAiCompatibleOptions) {
    const client = new ChatAdapter({
      ...options,
      fetch: noRedirects(options.fetch),
    });
    this.family = client.family;
    this.listModels = client.listModels.bind(client);
    this.create = client.create.bind(client);
  }
}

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

function anthropicBaseURL(value: string) {
  const url = new URL(value);
  if (
    !["http:", "https:"].includes(url.protocol) ||
    url.username ||
    url.password
  )
    throw new TypeError("Invalid Anthropic API URL");
  return url.href.replace(/\/+$/u, "");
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
      baseURL: anthropicBaseURL(options.baseURL ?? anthropicUrl),
      timeout: options.timeout ?? 120_000,
      logLevel: "off",
      fetch: noRedirects(fetch),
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

export const anthropicUrl = "https://api.anthropic.com";
export const openRouterUrl = "https://openrouter.ai/api/v1";
export const openAiUrl = "https://api.openai.com/v1";

/** Whether `url` is the official HTTPS origin, port and scheme included. */
const at = (url: string, origin: string) => new URL(url).origin === origin;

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
 * The destination is decided first, then only its own credential is read, so
 * a key never travels to a host it was not issued for. `ZACK_AI_PROVIDER`
 * (`anthropic`, `openai` or `openrouter`) decides when set; otherwise the
 * prefix of `ZACK_AI_API_KEY` does (`sk-ant-` Anthropic, `sk-or-`
 * OpenRouter), then `ZACK_AI_BASE_URL` (an OpenAI-compatible API), then
 * whichever of `ANTHROPIC_API_KEY` / `OPENROUTER_API_KEY` is set.
 *
 * `ZACK_AI_API_KEY` is the explicit key and goes wherever Zack is pointed.
 * Otherwise https://api.anthropic.com takes `ANTHROPIC_API_KEY`,
 * https://openrouter.ai takes `OPENROUTER_API_KEY`, https://api.openai.com
 * takes `OPENAI_API_KEY` (only when asked for: other tools on the same
 * machine set it too), and any other URL (another host, plain http, another
 * port, Anthropic's `ANTHROPIC_BASE_URL` pointed elsewhere) takes nothing but
 * `ZACK_AI_API_KEY`.
 */
export function providerConfig(
  env: NodeJS.ProcessEnv = process.env,
): ProviderConfig | undefined {
  const value = (name: string) => env[name]?.trim() || undefined;
  const trim = (url: string | undefined) => url?.replace(/\/+$/u, "");
  const asked = value("ZACK_AI_PROVIDER")?.toLowerCase();
  if (asked && !["anthropic", "openai", "openrouter"].includes(asked))
    return undefined;
  const baseUrl = trim(value("ZACK_AI_BASE_URL"));
  const explicit = value("ZACK_AI_API_KEY");
  const anthropic = asked
    ? asked === "anthropic"
    : explicit
      ? explicit.startsWith("sk-ant-") ||
        (!explicit.startsWith("sk-or-") && !baseUrl)
      : !baseUrl && Boolean(value("ANTHROPIC_API_KEY"));
  if (anthropic) {
    // The SDK would read ANTHROPIC_BASE_URL itself: resolved here instead,
    // so the key is chosen for the URL the request really goes to.
    const configured = baseUrl ?? trim(value("ANTHROPIC_BASE_URL"));
    const url = configured && anthropicBaseURL(configured);
    const apiKey =
      explicit ??
      (!url || at(url, anthropicUrl) ? value("ANTHROPIC_API_KEY") : undefined);
    return apiKey
      ? { family: "anthropic", apiKey, ...(url && { baseUrl: url }) }
      : undefined;
  }
  const openRouter =
    asked === "openrouter" ||
    (explicit
      ? explicit.startsWith("sk-or-")
      : asked !== "openai" || Boolean(value("OPENROUTER_API_KEY")));
  const url = baseUrl ?? (openRouter ? openRouterUrl : openAiUrl);
  const family = at(url, "https://openrouter.ai")
    ? "openrouter"
    : at(url, "https://api.openai.com")
      ? "openai"
      : "compatible";
  const apiKey =
    explicit ??
    (family === "openrouter"
      ? value("OPENROUTER_API_KEY")
      : family === "openai"
        ? value("OPENAI_API_KEY")
        : undefined);
  return apiKey ? { family, apiKey, baseUrl: url } : undefined;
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
        ? // Always an explicit URL: the SDK never falls back to
          // process.env.ANTHROPIC_BASE_URL behind providerConfig's back.
          new AnthropicProvider(config.apiKey, {
            baseURL: config.baseUrl ?? anthropicUrl,
          })
        : new OpenAiCompatibleProvider({
            apiKey: config.apiKey,
            baseUrl: config.baseUrl,
            family: config.family,
          });
    cache.set(id, provider);
  }
  return provider;
}
