import { afterEach, describe, expect, it, vi } from "vitest";
import type { ChatRequest } from "../src/ai/openai-compatible.ts";
import {
  type CreateParams,
  OpenAiCompatibleProvider,
} from "../src/ai/provider.ts";

const schema = {
  type: "object",
  properties: { reason: { type: "string", description: "{maxLength: 300}" } },
  required: ["reason"],
  additionalProperties: false,
};

async function send(baseUrl: string, params: Partial<CreateParams> = {}) {
  let body: ChatRequest | undefined;
  await new OpenAiCompatibleProvider({
    apiKey: "local",
    baseUrl,
    fetch: (async (_url: unknown, init: RequestInit) => {
      body = JSON.parse(String(init.body));
      return Response.json({
        choices: [{ finish_reason: "stop", message: { content: "{}" } }],
        usage: { prompt_tokens: 1, completion_tokens: 1 },
      });
    }) as typeof globalThis.fetch,
  }).create({
    model: "local-model",
    max_tokens: 100,
    system: "Check the page.",
    messages: [{ role: "user", content: "x" }],
    output_config: { effort: "low", format: { type: "json_schema", schema } },
    ...params,
  } as CreateParams);
  if (!body) throw new Error("Nothing was sent.");
  return body;
}

const local = "http://127.0.0.1:8080/v1";
afterEach(() => vi.unstubAllEnvs());

describe("a self-hosted OpenAI-compatible server", () => {
  it("shows the model the answer's schema with its limits", async () => {
    const body = await send(local);
    expect(body.messages).toHaveLength(2);
    expect(body.messages[0].content).toMatch(/^Check the page\./u);
    expect(body.messages[0].content).toContain(JSON.stringify(schema));
    expect(body.response_format?.json_schema.schema).toEqual(schema);
    expect(
      (await send(local, { system: undefined })).messages.map((m) => m.role),
    ).toEqual(["system", "user"]);
  });

  it("adds nothing to a request without a schema", async () => {
    const body = await send(local, { output_config: { effort: "low" } });
    expect(body.messages[0].content).toBe("Check the page.");
    expect(body).not.toHaveProperty("reasoning_effort");
  });

  it("passes on the configured reasoning effort", async () => {
    vi.stubEnv("ZACK_AI_REASONING_EFFORT", "none");
    expect((await send(local)).reasoning_effort).toBe("none");
  });

  it("leaves OpenRouter and OpenAI requests as they were", async () => {
    vi.stubEnv("ZACK_AI_REASONING_EFFORT", "none");
    for (const url of [
      "https://openrouter.ai/api/v1",
      "https://api.openai.com/v1",
    ]) {
      const body = await send(url);
      expect(body.messages[0].content).toBe("Check the page.");
      expect(body).not.toHaveProperty("reasoning_effort");
    }
  });
});
