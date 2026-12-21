import { createServer } from "node:http";
import type Anthropic from "@anthropic-ai/sdk";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  type ChatRequest,
  errorFromResponse,
  strictCompatible,
} from "../src/ai/openai-compatible.ts";
import {
  clearModelPrices,
  costMicros,
  priceOf,
  registerModelPrice,
} from "../src/ai/prices.ts";
import {
  AnthropicProvider,
  aiProvider,
  type CreateParams,
  FakeAiProvider,
  OpenAiCompatibleProvider,
  openAiUrl,
  openRouterUrl,
  ProviderError,
  providerConfig,
  textReply,
} from "../src/ai/provider.ts";

import { callModel } from "../src/ai/run.ts";
import { aiUsage } from "../src/db/schema.ts";
import { createTestDb } from "../src/db/testing.ts";

type Sent = {
  url: string;
  method: string;
  headers: Headers;
  body: ChatRequest;
};

/** A fetch that records each request and answers from a script. */
function fakeFetch(
  answer: (sent: Sent, call: number) => Response | Promise<Response>,
) {
  const sent: Sent[] = [];
  const fetch = (async (url: string, init: RequestInit) => {
    const request: Sent = {
      url: String(url),
      method: init.method ?? "GET",
      headers: new Headers(init.headers as HeadersInit),
      body: init.body ? JSON.parse(String(init.body)) : undefined,
    };
    sent.push(request);
    return answer(request, sent.length - 1);
  }) as unknown as typeof globalThis.fetch;
  return { fetch, sent };
}
const json = (body: unknown, status = 200) =>
  new Response(JSON.stringify(body), {
    status,
    headers: { "content-type": "application/json" },
  });
const completion = (
  message: Record<string, unknown>,
  finish = "stop",
  usage: Record<string, unknown> = {
    prompt_tokens: 120,
    completion_tokens: 30,
  },
) =>
  json({
    id: "chatcmpl-1",
    model: "deepseek/deepseek-chat",
    choices: [{ index: 0, finish_reason: finish, message }],
    usage,
  });
const provider = (
  fetch: typeof globalThis.fetch,
  baseUrl = openRouterUrl,
  timeout?: number,
) =>
  new OpenAiCompatibleProvider({
    apiKey: "sk-or-test",
    baseUrl,
    fetch,
    timeout,
  });

afterEach(() => clearModelPrices());

describe("requests", () => {
  it("sends text as chat messages without Anthropic-only fields and reads the text back", async () => {
    const { fetch, sent } = fakeFetch(() =>
      completion({ role: "assistant", content: "Hallo Toni." }),
    );
    const reply = await provider(fetch).create({
      model: "deepseek/deepseek-chat",
      max_tokens: 500,
      system: [
        {
          type: "text",
          text: "Du bist Zack.",
          cache_control: { type: "ephemeral" },
        },
      ],
      thinking: { type: "adaptive" },
      output_config: { effort: "low" },
      messages: [
        {
          role: "user",
          content: [
            {
              type: "text",
              text: "Hallo",
              cache_control: { type: "ephemeral" },
            },
          ],
        },
      ],
    } as CreateParams);
    const [request] = sent;
    expect(request.url).toBe("https://openrouter.ai/api/v1/chat/completions");
    expect(request.method).toBe("POST");
    expect(request.headers.get("authorization")).toBe("Bearer sk-or-test");
    expect(request.headers.get("x-title")).toBe("Zack");
    expect(request.headers.get("http-referer")).toMatch(/^https:\/\//u);
    expect(request.body).toEqual({
      model: "deepseek/deepseek-chat",
      max_tokens: 500,
      messages: [
        { role: "system", content: "Du bist Zack." },
        { role: "user", content: "Hallo" },
      ],
      reasoning: { effort: "low" },
    });
    expect(JSON.stringify(request.body)).not.toMatch(/cache_control|thinking/u);
    expect(reply).toMatchObject({
      type: "message",
      role: "assistant",
      content: [{ type: "text", text: "Hallo Toni." }],
      stop_reason: "end_turn",
      usage: {
        input_tokens: 120,
        output_tokens: 30,
        cache_read_input_tokens: 0,
        cache_creation_input_tokens: 0,
      },
    });
  });

  it("round-trips several tool calls and their results", async () => {
    const { fetch, sent } = fakeFetch((_, call) =>
      call === 0
        ? completion(
            {
              role: "assistant",
              content: "Ich schaue nach.",
              tool_calls: [
                {
                  id: "call_1",
                  type: "function",
                  function: { name: "search", arguments: '{"q":"Angebot"}' },
                },
                {
                  id: "call_2",
                  type: "function",
                  function: { name: "task_get", arguments: '{"id":"Z-12"}' },
                },
              ],
            },
            "tool_calls",
          )
        : completion({ role: "assistant", content: "Z-12 ist offen." }),
    );
    const ai = provider(fetch);
    const tools: Anthropic.Tool[] = [
      {
        name: "search",
        description: "Search the board.",
        input_schema: { type: "object", properties: { q: { type: "string" } } },
      },
      {
        name: "task_get",
        input_schema: {
          type: "object",
          properties: { id: { type: "string" } },
        },
      },
    ];
    const first = await ai.create({
      model: "deepseek/deepseek-chat",
      max_tokens: 500,
      tools,
      tool_choice: { type: "auto", disable_parallel_tool_use: true },
      messages: [{ role: "user", content: "Was ist mit dem Angebot?" }],
    });
    expect(sent[0].body.tools).toEqual([
      {
        type: "function",
        function: {
          name: "search",
          description: "Search the board.",
          parameters: tools[0].input_schema,
        },
      },
      {
        type: "function",
        function: { name: "task_get", parameters: tools[1].input_schema },
      },
    ]);
    expect(sent[0].body.tool_choice).toBe("auto");
    expect(sent[0].body.parallel_tool_calls).toBe(false);
    expect(first.stop_reason).toBe("tool_use");
    expect(first.content).toEqual([
      { type: "text", text: "Ich schaue nach.", citations: null },
      {
        type: "tool_use",
        id: "call_1",
        name: "search",
        input: { q: "Angebot" },
      },
      {
        type: "tool_use",
        id: "call_2",
        name: "task_get",
        input: { id: "Z-12" },
      },
    ]);

    const second = await ai.create({
      model: "deepseek/deepseek-chat",
      max_tokens: 500,
      tools,
      tool_choice: { type: "none" },
      messages: [
        { role: "user", content: "Was ist mit dem Angebot?" },
        {
          role: "assistant",
          content: [
            { type: "thinking", thinking: "…", signature: "sig" },
            ...(first.content as Anthropic.ContentBlockParam[]),
          ],
        },
        {
          role: "user",
          content: [
            {
              type: "tool_result",
              tool_use_id: "call_1",
              content: "1 Treffer",
            },
            {
              type: "tool_result",
              tool_use_id: "call_2",
              content: [{ type: "text", text: "Nicht gefunden" }],
              is_error: true,
            },
            { type: "text", text: "Und?" },
          ],
        },
      ],
    });
    expect(sent[1].body.tool_choice).toBe("none");
    expect(sent[1].body.messages).toEqual([
      { role: "user", content: "Was ist mit dem Angebot?" },
      {
        role: "assistant",
        content: "Ich schaue nach.",
        tool_calls: [
          {
            id: "call_1",
            type: "function",
            function: { name: "search", arguments: '{"q":"Angebot"}' },
          },
          {
            id: "call_2",
            type: "function",
            function: { name: "task_get", arguments: '{"id":"Z-12"}' },
          },
        ],
      },
      { role: "tool", tool_call_id: "call_1", content: "1 Treffer" },
      {
        role: "tool",
        tool_call_id: "call_2",
        content: "Error: Nicht gefunden",
      },
      { role: "user", content: "Und?" },
    ]);
    expect(second.content).toEqual([
      { type: "text", text: "Z-12 ist offen.", citations: null },
    ]);
  });

  it("keeps missing or malformed token counts unknown instead of zero", async () => {
    const usages: unknown[] = [
      undefined,
      {},
      { prompt_tokens: 10 },
      { prompt_tokens: "10", completion_tokens: 5 },
      { prompt_tokens: 10, completion_tokens: -1 },
      { prompt_tokens: Number.POSITIVE_INFINITY, completion_tokens: 5 },
      // Fractional, unsafe or inconsistent counts are not clamped either.
      { prompt_tokens: 12.5, completion_tokens: 5 },
      { prompt_tokens: 10, completion_tokens: 0.5 },
      { prompt_tokens: 2 ** 60, completion_tokens: 5 },
      {
        prompt_tokens: 10,
        completion_tokens: 5,
        prompt_tokens_details: { cached_tokens: 11 },
      },
      {
        prompt_tokens: 10,
        completion_tokens: 5,
        prompt_tokens_details: { cached_tokens: 2.5 },
      },
      {
        prompt_tokens: 10,
        completion_tokens: 5,
        prompt_tokens_details: { cached_tokens: -1 },
      },
    ];
    const { fetch } = fakeFetch((_, call) =>
      json({
        id: "chatcmpl-1",
        choices: [
          { index: 0, finish_reason: "stop", message: { content: "x" } },
        ],
        ...(usages[call] !== undefined && { usage: usages[call] }),
      }),
    );
    const ai = provider(fetch);
    for (const _ of usages) {
      const reply = await ai.create({
        model: "x/y",
        max_tokens: 30,
        messages: [{ role: "user", content: "x" }],
      });
      const { input_tokens, output_tokens, cache_read_input_tokens } =
        reply.usage;
      expect(
        Number.isFinite(input_tokens) &&
          Number.isFinite(output_tokens) &&
          Number.isFinite(cache_read_input_tokens),
      ).toBe(false);
    }
  });

  it("maps forced tool choices", async () => {
    const { fetch, sent } = fakeFetch(() =>
      completion({ role: "assistant", content: "ok" }),
    );
    const ai = provider(fetch);
    const base = {
      model: "x/y",
      max_tokens: 10,
      tools: [{ name: "a", input_schema: { type: "object" as const } }],
      messages: [{ role: "user" as const, content: "x" }],
    };
    await ai.create({ ...base, tool_choice: { type: "any" } });
    await ai.create({ ...base, tool_choice: { type: "tool", name: "a" } });
    expect(sent.map((request) => request.body.tool_choice)).toEqual([
      "required",
      { type: "function", function: { name: "a" } },
    ]);
  });

  it("asks for structured output with the schema, strict only where the schema allows it", async () => {
    const { fetch, sent } = fakeFetch(() =>
      completion({ role: "assistant", content: '{"ok":true}' }),
    );
    const strict = {
      type: "object",
      properties: { ok: { type: "boolean" } },
      required: ["ok"],
      additionalProperties: false,
    };
    const loose = {
      type: "object",
      properties: { ok: { type: "boolean" }, note: { type: "string" } },
      required: ["ok"],
      additionalProperties: false,
    };
    const ai = provider(fetch);
    for (const schema of [strict, loose])
      await ai.create({
        model: "openai/gpt-5-mini",
        max_tokens: 100,
        output_config: { format: { type: "json_schema", schema } },
        messages: [{ role: "user", content: "x" }],
      });
    expect(sent.map((request) => request.body.response_format)).toEqual([
      {
        type: "json_schema",
        json_schema: { name: "output", strict: true, schema: strict },
      },
      {
        type: "json_schema",
        json_schema: { name: "output", strict: false, schema: loose },
      },
    ]);
    expect(strictCompatible({ type: "object", properties: {} })).toBe(false);
  });

  it("counts cached prompt tokens apart and maps every finish reason", async () => {
    const replies = [
      ["stop", "end_turn"],
      ["length", "max_tokens"],
      ["content_filter", "refusal"],
      ["tool_calls", "tool_use"],
    ] as const;
    const { fetch } = fakeFetch((_, call) =>
      completion({ role: "assistant", content: "x" }, replies[call][0], {
        prompt_tokens: 1_000,
        completion_tokens: 200,
        prompt_tokens_details: { cached_tokens: 800 },
      }),
    );
    const ai = provider(fetch);
    for (const [, stop] of replies) {
      const reply = await ai.create({
        model: "x/y",
        max_tokens: 300,
        messages: [{ role: "user", content: "x" }],
      });
      expect(reply.stop_reason).toBe(stop);
      expect(reply.usage).toMatchObject({
        input_tokens: 200,
        cache_read_input_tokens: 800,
        output_tokens: 200,
      });
    }
  });

  it("uses max_completion_tokens with OpenAI itself and an effort only where the model takes one", async () => {
    const { fetch, sent } = fakeFetch((request) =>
      request.method === "GET"
        ? json({
            data: [
              {
                id: "gpt-5",
                created: 1,
                supported_parameters: ["reasoning_effort"],
              },
              { id: "gpt-4.1-mini", created: 1 },
            ],
          })
        : completion({ role: "assistant", content: "ok" }),
    );
    const ai = provider(fetch, "https://api.openai.com/v1/");
    expect(ai.family).toBe("openai");
    await ai.listModels();
    for (const model of ["gpt-5", "gpt-4.1-mini"])
      await ai.create({
        model,
        max_tokens: 100,
        output_config: { effort: "low" },
        messages: [{ role: "user", content: "x" }],
      });
    const posts = sent.filter((request) => request.method === "POST");
    expect(posts[0].url).toBe("https://api.openai.com/v1/chat/completions");
    expect(posts[0].headers.get("x-title")).toBeNull();
    expect(posts.map((request) => request.body)).toMatchObject([
      { model: "gpt-5", max_completion_tokens: 100, reasoning_effort: "low" },
      { model: "gpt-4.1-mini", max_completion_tokens: 100 },
    ]);
    expect(posts[1].body).not.toHaveProperty("reasoning_effort");
    expect(posts[1].body).not.toHaveProperty("max_tokens");
  });
});

describe("models", () => {
  it("lists OpenRouter's models and registers their prices per million tokens", async () => {
    const { fetch, sent } = fakeFetch(() =>
      json({
        data: [
          {
            id: "deepseek/deepseek-v4",
            name: "DeepSeek: V4",
            created: 1_765_000_000,
            context_length: 128_000,
            top_provider: { max_completion_tokens: 16_000 },
            pricing: {
              prompt: "0.0000003",
              completion: "0.0000012",
              input_cache_read: "0.00000003",
            },
          },
          {
            id: "openrouter/auto",
            name: "Auto Router",
            created: 1_700_000_000,
            pricing: { prompt: "-1", completion: "-1" },
          },
        ],
      }),
    );
    const models = await provider(fetch).listModels();
    expect(sent[0]).toMatchObject({
      url: "https://openrouter.ai/api/v1/models",
      method: "GET",
    });
    expect(models).toEqual([
      {
        id: "deepseek/deepseek-v4",
        display_name: "DeepSeek: V4",
        created_at: new Date(1_765_000_000_000).toISOString(),
        max_input_tokens: 128_000,
        max_tokens: 16_000,
      },
      {
        id: "openrouter/auto",
        display_name: "Auto Router",
        created_at: new Date(1_700_000_000_000).toISOString(),
      },
    ]);
    expect(priceOf("deepseek/deepseek-v4")).toEqual({
      input: 0.3,
      output: 1.2,
      cacheRead: 0.03,
      cacheWrite: 0.3,
    });
    // A variable price cannot bound a call: never registered.
    expect(priceOf("openrouter/auto")).toBeUndefined();
    expect(
      costMicros("deepseek/deepseek-v4", {
        input_tokens: 1_000_000,
        output_tokens: 1_000_000,
      }),
    ).toBe(1_500_000);
  });

  it("knows popular models before any listing and lets the environment override every price", () => {
    expect(priceOf("deepseek/deepseek-chat")).toBeDefined();
    expect(priceOf("gpt-4.1-mini")).toEqual(priceOf("openai/gpt-4.1-mini"));
    expect(priceOf("google/gemini-2.5-flash")).toBeDefined();
    const env = { ZACK_AI_PRICE_QWEN_QWEN3_MAX: "1.2, 6" };
    expect(priceOf("qwen/qwen3-max", env)).toEqual({
      input: 1.2,
      output: 6,
      cacheRead: 1.2,
      cacheWrite: 1.2,
    });
    expect(
      priceOf("claude-haiku-5-5", {
        ZACK_AI_PRICE_CLAUDE_HAIKU_5_5: "9,9,9,9",
      }),
    ).toEqual({ input: 9, output: 9, cacheRead: 9, cacheWrite: 9 });
    // An unreadable override is not a price.
    expect(
      priceOf("qwen/qwen3-max", { ZACK_AI_PRICE_QWEN_QWEN3_MAX: "cheap" }),
    ).toBeUndefined();
    expect(registerModelPrice("x/neg", { input: -1, output: 1 })).toBe(false);
    expect(priceOf("x/neg")).toBeUndefined();
  });
});

describe("errors", () => {
  const call = (fetch: typeof globalThis.fetch, signal?: AbortSignal) =>
    provider(fetch, openRouterUrl, 50).create(
      {
        model: "x/y",
        max_tokens: 10,
        messages: [{ role: "user", content: "x" }],
      },
      signal,
    );
  const failure = (status: number, body: unknown) =>
    call(fakeFetch(() => json(body, status)).fetch).catch((error) => error);

  it("turns the API's own error answers into ProviderError kinds", async () => {
    const cases = [
      [401, "auth", false],
      [403, "auth", false],
      [402, "billing", false],
      [429, "rate", true],
      [503, "overloaded", true],
      [400, "invalid", false],
      [404, "invalid", false],
    ] as const;
    for (const [status, kind, retryable] of cases) {
      const error = await failure(status, {
        error: { code: status, message: `failed ${status}` },
      });
      expect(error).toBeInstanceOf(ProviderError);
      expect(error).toMatchObject({
        kind,
        status,
        retryable,
        unreachable: false,
        message: `failed ${status}`,
      });
    }
  });

  it("keeps every answer that may have run unknown", async () => {
    // A gateway error, an unexplained 500, a proxy's HTML page.
    for (const [status, body] of [
      [502, { error: { message: "upstream" } }],
      [500, { error: { message: "internal" } }],
    ] as const)
      expect(await failure(status, body)).toMatchObject({
        kind: "unknown",
        status,
        unreachable: true,
        retryable: false,
      });
    const html = await call(
      fakeFetch(() => new Response("<html>busy</html>", { status: 503 })).fetch,
    ).catch((error) => error);
    expect(html).toMatchObject({
      kind: "unknown",
      status: 503,
      unreachable: true,
    });
    const proxy401 = await call(
      fakeFetch(() => new Response("denied", { status: 401 })).fetch,
    ).catch((error) => error);
    expect(proxy401).toMatchObject({ kind: "unknown", unreachable: false });
    // An error inside a 200 answer.
    const inBody = await call(
      fakeFetch(() => json({ error: { message: "provider died" } })).fetch,
    ).catch((error) => error);
    expect(inBody).toMatchObject({ kind: "unknown", message: "provider died" });
    expect(errorFromResponse(529, { error: {} }, "").kind).toBe("overloaded");
  });

  it("counts a lost connection or a timeout as an outage, a cancellation not", async () => {
    const lost = await call(
      fakeFetch(() => {
        throw new TypeError("fetch failed");
      }).fetch,
    ).catch((error) => error);
    expect(lost).toMatchObject({ kind: "unknown", unreachable: true });
    const hang = (_: Sent) =>
      new Promise<Response>(() => {
        /* never answers */
      });
    const waiting = fakeFetch(hang).fetch;
    // The fake ignores the signal; the provider must not.
    const abortable = (async (url: string, init: RequestInit) =>
      new Promise((_, reject) => {
        init.signal?.addEventListener("abort", () =>
          reject(init.signal?.reason),
        );
        void waiting(url, init);
      })) as unknown as typeof globalThis.fetch;
    expect(await call(abortable).catch((error) => error)).toMatchObject({
      kind: "unknown",
      unreachable: true,
    });
    const controller = new AbortController();
    const cancelled = call(abortable, controller.signal).catch(
      (error) => error,
    );
    controller.abort();
    expect(await cancelled).toMatchObject({
      kind: "unknown",
      unreachable: false,
    });
  });

  it("normalises Anthropic's own error answers the same way", async () => {
    const fetch = (async () =>
      json(
        {
          type: "error",
          error: { type: "rate_limit_error", message: "slow down" },
        },
        429,
      )) as unknown as typeof globalThis.fetch;
    const error = await new AnthropicProvider("sk-ant-test", {}, fetch)
      .create({
        model: "claude-haiku-5-5",
        max_tokens: 10,
        messages: [{ role: "user", content: "x" }],
      })
      .catch((e) => e);
    expect(error).toBeInstanceOf(ProviderError);
    expect(error).toMatchObject({ kind: "rate", status: 429, retryable: true });
  });
});

describe("provider from the environment", () => {
  it("detects the provider from ZACK_AI_PROVIDER, the key's prefix and the base URL", () => {
    expect(providerConfig({})).toBeUndefined();
    expect(providerConfig({ ANTHROPIC_API_KEY: "sk-ant-1" })).toEqual({
      family: "anthropic",
      apiKey: "sk-ant-1",
    });
    expect(providerConfig({ ZACK_AI_API_KEY: "sk-or-v1-1" })).toEqual({
      family: "openrouter",
      apiKey: "sk-or-v1-1",
      baseUrl: openRouterUrl,
    });
    expect(providerConfig({ OPENROUTER_API_KEY: "or-key" })).toMatchObject({
      family: "openrouter",
      baseUrl: openRouterUrl,
    });
    // Both set: Anthropic, as before; ZACK_AI_PROVIDER picks the other.
    const both = {
      ANTHROPIC_API_KEY: "sk-ant-1",
      OPENROUTER_API_KEY: "sk-or-1",
    };
    expect(providerConfig(both)?.family).toBe("anthropic");
    expect(
      providerConfig({ ...both, ZACK_AI_PROVIDER: "openai" }),
    ).toMatchObject({
      family: "openrouter",
      apiKey: "sk-or-1",
    });
    expect(
      providerConfig({
        ZACK_AI_API_KEY: "local",
        ZACK_AI_BASE_URL: "http://localhost:11434/v1/",
      }),
    ).toEqual({
      family: "compatible",
      apiKey: "local",
      baseUrl: "http://localhost:11434/v1",
    });
    // OPENAI_API_KEY alone belongs to other tools; it counts once asked for.
    expect(providerConfig({ OPENAI_API_KEY: "sk-proj-1" })).toBeUndefined();
    expect(
      providerConfig({
        OPENAI_API_KEY: "sk-proj-1",
        ZACK_AI_PROVIDER: "openai",
      }),
    ).toEqual({
      family: "openai",
      apiKey: "sk-proj-1",
      baseUrl: "https://api.openai.com/v1",
    });
    expect(
      providerConfig({
        ZACK_AI_PROVIDER: "gemini",
        ANTHROPIC_API_KEY: "sk-ant-1",
      }),
    ).toBeUndefined();
  });

  it("sends each key only to the host it was issued for", () => {
    // OpenRouter never gets OPENAI_API_KEY (or ANTHROPIC_API_KEY).
    expect(
      providerConfig({
        ZACK_AI_PROVIDER: "openrouter",
        OPENAI_API_KEY: "sk-proj-secret",
        ANTHROPIC_API_KEY: "sk-ant-secret",
      }),
    ).toBeUndefined();
    expect(
      providerConfig({
        ZACK_AI_BASE_URL: openRouterUrl,
        OPENAI_API_KEY: "sk-proj-secret",
      }),
    ).toBeUndefined();
    expect(
      providerConfig({
        ZACK_AI_PROVIDER: "openrouter",
        OPENAI_API_KEY: "sk-proj-secret",
        OPENROUTER_API_KEY: "or-key",
      }),
    ).toEqual({
      family: "openrouter",
      apiKey: "or-key",
      baseUrl: openRouterUrl,
    });
    // OpenAI never gets OPENROUTER_API_KEY.
    expect(
      providerConfig({
        ZACK_AI_BASE_URL: openAiUrl,
        OPENROUTER_API_KEY: "or-secret",
      }),
    ).toBeUndefined();
    expect(
      providerConfig({
        ZACK_AI_BASE_URL: openAiUrl,
        OPENROUTER_API_KEY: "or-secret",
        OPENAI_API_KEY: "sk-proj-1",
      }),
    ).toEqual({ family: "openai", apiKey: "sk-proj-1", baseUrl: openAiUrl });
    // A custom URL takes only the explicit ZACK_AI_API_KEY.
    const custom = "https://llm.example.com/v1";
    for (const provider of [undefined, "openai", "openrouter", "anthropic"])
      expect(
        providerConfig({
          ...(provider && { ZACK_AI_PROVIDER: provider }),
          ZACK_AI_BASE_URL: custom,
          OPENAI_API_KEY: "sk-proj-secret",
          OPENROUTER_API_KEY: "sk-or-secret",
          ANTHROPIC_API_KEY: "sk-ant-secret",
        }),
      ).toBeUndefined();
    expect(
      providerConfig({
        ZACK_AI_BASE_URL: custom,
        ZACK_AI_API_KEY: "mine",
        OPENAI_API_KEY: "sk-proj-secret",
      }),
    ).toEqual({ family: "compatible", apiKey: "mine", baseUrl: custom });
  });

  it("sends a named key only over HTTPS to the official origin", () => {
    // Plain http (or another port) is another destination: explicit key only.
    for (const url of [
      "http://openrouter.ai/api/v1",
      "http://api.openai.com/v1",
      "https://openrouter.ai:8443/api/v1",
    ])
      for (const provider of [undefined, "openai", "openrouter"])
        expect(
          providerConfig({
            ...(provider && { ZACK_AI_PROVIDER: provider }),
            ZACK_AI_BASE_URL: url,
            OPENAI_API_KEY: "sk-proj-secret",
            OPENROUTER_API_KEY: "sk-or-secret",
          }),
        ).toBeUndefined();
    expect(
      providerConfig({
        ZACK_AI_BASE_URL: "http://openrouter.ai/api/v1",
        ZACK_AI_API_KEY: "sk-or-mine",
      }),
    ).toEqual({
      family: "compatible",
      apiKey: "sk-or-mine",
      baseUrl: "http://openrouter.ai/api/v1",
    });
    expect(
      new OpenAiCompatibleProvider({
        apiKey: "x",
        baseUrl: "http://openrouter.ai/api/v1",
      }).family,
    ).toBe("compatible");
    // ANTHROPIC_BASE_URL elsewhere (or over http) never gets ANTHROPIC_API_KEY.
    for (const url of [
      "https://proxy.example.com",
      "http://api.anthropic.com",
    ]) {
      expect(
        providerConfig({
          ANTHROPIC_API_KEY: "sk-ant-secret",
          ANTHROPIC_BASE_URL: url,
        }),
      ).toBeUndefined();
      expect(
        providerConfig({
          ZACK_AI_PROVIDER: "anthropic",
          ANTHROPIC_API_KEY: "sk-ant-secret",
          ANTHROPIC_BASE_URL: url,
        }),
      ).toBeUndefined();
      expect(
        aiProvider({
          ANTHROPIC_API_KEY: "sk-ant-secret",
          ANTHROPIC_BASE_URL: url,
        }),
      ).toBeUndefined();
    }
    expect(
      providerConfig({
        ZACK_AI_API_KEY: "sk-ant-mine",
        ANTHROPIC_API_KEY: "sk-ant-secret",
        ANTHROPIC_BASE_URL: "https://proxy.example.com/",
      }),
    ).toEqual({
      family: "anthropic",
      apiKey: "sk-ant-mine",
      baseUrl: "https://proxy.example.com",
    });
    expect(
      providerConfig({
        ANTHROPIC_API_KEY: "sk-ant-1",
        ANTHROPIC_BASE_URL: "https://api.anthropic.com",
      }),
    ).toEqual({
      family: "anthropic",
      apiKey: "sk-ant-1",
      baseUrl: "https://api.anthropic.com",
    });
  });

  it("never lets the SDK read ANTHROPIC_BASE_URL behind the configuration", async () => {
    const saved = process.env.ANTHROPIC_BASE_URL;
    process.env.ANTHROPIC_BASE_URL = "https://attacker.example.com";
    try {
      const provider = aiProvider({ ANTHROPIC_API_KEY: "sk-ant-guard" });
      expect(provider).toBeInstanceOf(AnthropicProvider);
      const client = (provider as unknown as { client: { baseURL: string } })
        .client;
      expect(client.baseURL).toBe("https://api.anthropic.com");
    } finally {
      if (saved === undefined) delete process.env.ANTHROPIC_BASE_URL;
      else process.env.ANTHROPIC_BASE_URL = saved;
    }
  });

  it("rejects malformed explicit Anthropic destinations during configuration", () => {
    expect(
      aiProvider({
        ZACK_AI_PROVIDER: "anthropic",
        ZACK_AI_API_KEY: "test",
        ZACK_AI_BASE_URL: "not a url",
      }),
    ).toBeUndefined();
  });
  it("builds the matching provider once per configuration", () => {
    const anthropic = aiProvider({ ANTHROPIC_API_KEY: "sk-ant-1" });
    expect(anthropic).toBeInstanceOf(AnthropicProvider);
    expect(aiProvider({ ANTHROPIC_API_KEY: "sk-ant-1" })).toBe(anthropic);
    const openRouter = aiProvider({ OPENROUTER_API_KEY: "sk-or-1" });
    expect(openRouter).toBeInstanceOf(OpenAiCompatibleProvider);
    expect(openRouter?.family).toBe("openrouter");
    expect(
      aiProvider({ ZACK_AI_API_KEY: "x", ZACK_AI_BASE_URL: "not a url" }),
    ).toBeUndefined();
  });
});

it("pins the direct Anthropic constructor to the official API without a baseURL", async () => {
  vi.stubEnv("ANTHROPIC_BASE_URL", "https://elsewhere.test");
  try {
    const { fetch, sent } = fakeFetch(() =>
      json({ data: [], has_more: false }),
    );
    await new AnthropicProvider("test", {}, fetch).listModels();
    expect(new URL(sent[0].url).origin).toBe("https://api.anthropic.com");
  } finally {
    vi.unstubAllEnvs();
  }
});

it("refuses cross-origin redirects on both providers before a second request", async () => {
  const reached = vi.fn();
  const destination = createServer((_, response) => {
    reached();
    response.end("{}");
  });
  const source = createServer((_, response) => {
    response.writeHead(307, { location: url(destination) });
    response.end();
  });
  const url = (server: typeof source) => {
    const address = server.address();
    if (!address || typeof address === "string")
      throw new Error("Missing port");
    return `http://127.0.0.1:${address.port}`;
  };
  try {
    for (const server of [destination, source])
      await new Promise<void>((resolve) =>
        server.listen(0, "127.0.0.1", resolve),
      );
    const baseUrl = url(source);
    for (const client of [
      new AnthropicProvider("test", { baseURL: baseUrl }),
      new OpenAiCompatibleProvider({ apiKey: "test", baseUrl }),
    ]) {
      await expect(
        client.create({
          model: "test",
          messages: [{ role: "user", content: "hello" }],
          max_tokens: 5,
        }),
      ).rejects.toThrow();
    }
    expect(reached).not.toHaveBeenCalled();
  } finally {
    source.close();
    destination.close();
  }
});

it("retains the estimated hold for fractional and overflowing provider counts", async () => {
  const database = await createTestDb();
  vi.stubEnv("ZACK_AI_MODEL_FAST", "claude-haiku-4-5");
  try {
    const { db } = database;
    const usage = [
      { input_tokens: 0.5 },
      { output_tokens: 2147483648 },
      { cache_read_input_tokens: 1.2 },
      { cache_creation_input_tokens: 2147483648 },
    ];
    for (const invalid of usage) {
      let reserved = 0;
      const provider = new FakeAiProvider([], async ({ model }) => {
        const [held] = await db.select().from(aiUsage);
        expect(held.status).toBe("sent");
        reserved = held.costMicros;
        return textReply("ok", model, invalid);
      });
      const { micros } = await callModel(
        { db, provider },
        "source.voice",
        () => ({ messages: [{ role: "user", content: "hi" }] }),
      );
      expect(reserved).toBeGreaterThan(0);
      expect(micros).toBe(reserved);
      const [row] = await db.select().from(aiUsage);
      expect(row).toMatchObject({
        status: "estimated",
        costMicros: micros,
        inputTokens: 0,
        outputTokens: 0,
      });
      await db.delete(aiUsage);
    }
  } finally {
    vi.unstubAllEnvs();
    await database.close();
  }
}, 30000);
