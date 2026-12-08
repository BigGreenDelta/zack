import Anthropic from "@anthropic-ai/sdk";

export type ModelInfo = Pick<
  Anthropic.ModelInfo,
  "id" | "display_name" | "created_at"
> &
  Partial<
    Pick<
      Anthropic.ModelInfo,
      "line" | "lifecycle" | "deprecated_at" | "retires_at" | "capabilities"
    >
  >;
export type CreateParams = Anthropic.MessageCreateParamsNonStreaming;
export type BatchRequest = { custom_id: string; params: CreateParams };
export type BatchResult =
  | { custom_id: string; type: "succeeded"; message: Anthropic.Message }
  | { custom_id: string; type: "errored" | "canceled" | "expired" };

/**
 * The provider behind every model call. Tests use FakeAiProvider; nothing in
 * Zack talks to the Anthropic SDK except AnthropicProvider.
 */
export interface AiProvider {
  listModels(): Promise<ModelInfo[]>;
  create(
    params: CreateParams,
    signal?: AbortSignal,
  ): Promise<Anthropic.Message>;
  /** Submits a batch and resolves when it has ended (Batch API, half price). */
  batch?(
    requests: BatchRequest[],
    signal?: AbortSignal,
  ): Promise<BatchResult[]>;
}

export class AnthropicProvider implements AiProvider {
  private client: Anthropic;
  constructor(
    apiKey: string,
    options: { timeout?: number; maxRetries?: number } = {},
    fetch?: typeof globalThis.fetch,
  ) {
    this.client = new Anthropic({
      apiKey,
      timeout: options.timeout ?? 120_000,
      maxRetries: options.maxRetries ?? 2,
      logLevel: "off",
      fetch,
    });
  }

  async listModels() {
    const models: ModelInfo[] = [];
    for await (const model of this.client.models.list({ limit: 100 }))
      models.push(model);
    return models;
  }

  create(params: CreateParams, signal?: AbortSignal) {
    return this.client.messages.create(params, { signal });
  }

  async batch(requests: BatchRequest[], signal?: AbortSignal) {
    let batch = await this.client.messages.batches.create(
      { requests },
      { signal },
    );
    for (let wait = 5_000; batch.processing_status !== "ended"; ) {
      await new Promise((resolve) => setTimeout(resolve, wait));
      signal?.throwIfAborted();
      wait = Math.min(wait * 2, 60_000);
      batch = await this.client.messages.batches.retrieve(batch.id);
    }
    const results: BatchResult[] = [];
    for await (const entry of await this.client.messages.batches.results(
      batch.id,
    ))
      results.push(
        entry.result.type === "succeeded"
          ? {
              custom_id: entry.custom_id,
              type: "succeeded",
              message: entry.result.message,
            }
          : { custom_id: entry.custom_id, type: entry.result.type },
      );
    return results;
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
const cache = new Map<string, AnthropicProvider>();
export function aiProvider(env: NodeJS.ProcessEnv = process.env) {
  if (registered) return registered(env);
  const key = env.ANTHROPIC_API_KEY;
  if (!key) return undefined;
  let provider = cache.get(key);
  if (!provider) {
    cache.clear();
    provider = new AnthropicProvider(key);
    cache.set(key, provider);
  }
  return provider;
}
