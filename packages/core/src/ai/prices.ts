/**
 * List prices in USD per million tokens. A model without a price is never
 * used: without one the budget cannot bound a call.
 *
 * Where a price comes from, first match wins:
 * 1. `ZACK_AI_PRICE_<MODEL>=input,output[,cacheRead,cacheWrite]` in the
 *    environment (the model id upper-cased, every other character `_`).
 * 2. A price the provider reported itself (OpenRouter's `/models`), set with
 *    `registerModelPrice`.
 * 3. The tables below.
 *
 * Anthropic: https://platform.claude.com/docs/en/about-claude/pricing, read
 * 2026-12-08. Requests may only use the 5-minute cache; the 1-hour cache
 * costs more and is refused before the call.
 */
export type Price = {
  input: number;
  output: number;
  cacheRead: number;
  /** 5-minute cache write. */
  cacheWrite: number;
  /** Prompt length in tokens above which `long` applies (Haiku 5.5). */
  longAbove?: number;
  long?: Omit<Price, "longAbove" | "long">;
};

export const prices: Record<string, Price> = {
  "claude-haiku-5-5": {
    input: 0.1,
    output: 0.5,
    cacheRead: 0.01,
    cacheWrite: 0.125,
    longAbove: 100_000,
    long: { input: 0.5, output: 2.5, cacheRead: 0.05, cacheWrite: 0.625 },
  },
  "claude-sonnet-5-5": {
    input: 2,
    output: 10,
    cacheRead: 0.1,
    cacheWrite: 2.5,
  },
  "claude-sonnet-5": { input: 2, output: 10, cacheRead: 0.2, cacheWrite: 2.5 },
  "claude-opus-5-5": { input: 4, output: 20, cacheRead: 0.2, cacheWrite: 5 },
  "claude-opus-5": { input: 5, output: 25, cacheRead: 0.5, cacheWrite: 6.25 },
  "claude-haiku-4-5": { input: 1, output: 5, cacheRead: 0.1, cacheWrite: 1.25 },
};

/**
 * Fallbacks for popular models behind OpenAI-compatible APIs, so a fresh setup
 * never stops on a missing price. Where a provider changed its price, the
 * higher one is kept: an estimate that is too high only reserves more budget.
 * OpenRouter's live `/models` prices replace these. Each entry is also known
 * by its bare id (`gpt-4.1-mini`), as the vendor's own API names it.
 */
const compatiblePrices: Record<string, Price> = {
  "openai/gpt-5": {
    input: 1.25,
    output: 10,
    cacheRead: 0.125,
    cacheWrite: 1.25,
  },
  "openai/gpt-5-mini": {
    input: 0.25,
    output: 2,
    cacheRead: 0.025,
    cacheWrite: 0.25,
  },
  "openai/gpt-4.1": { input: 2, output: 8, cacheRead: 0.5, cacheWrite: 2 },
  "openai/gpt-4.1-mini": {
    input: 0.4,
    output: 1.6,
    cacheRead: 0.1,
    cacheWrite: 0.4,
  },
  "openai/gpt-4o": { input: 2.5, output: 10, cacheRead: 1.25, cacheWrite: 2.5 },
  "openai/gpt-4o-mini": {
    input: 0.15,
    output: 0.6,
    cacheRead: 0.075,
    cacheWrite: 0.15,
  },
  "deepseek/deepseek-chat": {
    input: 0.56,
    output: 2.19,
    cacheRead: 0.07,
    cacheWrite: 0.56,
  },
  "deepseek/deepseek-reasoner": {
    input: 0.56,
    output: 2.19,
    cacheRead: 0.14,
    cacheWrite: 0.56,
  },
  "google/gemini-2.5-flash": {
    input: 0.3,
    output: 2.5,
    cacheRead: 0.075,
    cacheWrite: 0.3,
  },
  "google/gemini-2.5-flash-lite": {
    input: 0.1,
    output: 0.4,
    cacheRead: 0.025,
    cacheWrite: 0.1,
  },
  "google/gemini-2.5-pro": {
    input: 1.25,
    output: 10,
    cacheRead: 0.31,
    cacheWrite: 1.25,
    longAbove: 200_000,
    long: { input: 2.5, output: 15, cacheRead: 0.625, cacheWrite: 2.5 },
  },
};
for (const [id, price] of Object.entries(compatiblePrices))
  prices[id] = prices[id.slice(id.indexOf("/") + 1)] = price;

/** Prices providers reported at runtime (OpenRouter's `/models`). */
const reported = new Map<string, Price>();

/**
 * Records a provider's own price for a model, in USD per million tokens.
 * Cache reads and writes default to the input price: never cheaper than the
 * provider might bill.
 */
export function registerModelPrice(
  model: string,
  price: Pick<Price, "input" | "output"> & Partial<Price>,
) {
  const valid = (value: number | undefined) =>
    value === undefined || (Number.isFinite(value) && value >= 0);
  if (
    !Number.isFinite(price.input) ||
    !Number.isFinite(price.output) ||
    price.input < 0 ||
    price.output < 0 ||
    !valid(price.cacheRead) ||
    !valid(price.cacheWrite)
  )
    return false;
  reported.set(model, {
    input: price.input,
    output: price.output,
    cacheRead: price.cacheRead ?? price.input,
    cacheWrite: price.cacheWrite ?? price.input,
  });
  return true;
}

/** Forgets every reported price (tests). */
export function clearModelPrices() {
  reported.clear();
}

/** `ZACK_AI_PRICE_<MODEL>=input,output[,cacheRead,cacheWrite]`. */
function configuredPrice(
  model: string,
  env: NodeJS.ProcessEnv,
): Price | undefined {
  const name = `ZACK_AI_PRICE_${model.toUpperCase().replace(/[^A-Z0-9]/gu, "_")}`;
  const raw = env[name]?.trim();
  if (!raw) return undefined;
  const parts = raw.split(",").map((part) => Number(part.trim()));
  if (
    parts.length < 2 ||
    parts.length > 4 ||
    parts.some((part) => !Number.isFinite(part) || part < 0)
  )
    return undefined;
  const [input, output, cacheRead = input, cacheWrite = input] = parts;
  return { input, output, cacheRead, cacheWrite };
}

export function priceOf(
  model: string,
  env: NodeJS.ProcessEnv = process.env,
): Price | undefined {
  return (
    configuredPrice(model, env) ??
    reported.get(model) ??
    prices[model] ??
    prices[model.replace(/-\d{8}$/u, "")]
  );
}

export type TokenUsage = {
  input_tokens: number;
  output_tokens: number;
  cache_read_input_tokens?: number | null;
  cache_creation_input_tokens?: number | null;
};

function known(model: string) {
  const price = priceOf(model);
  if (!price) throw new Error(`No price for ${model}.`);
  return price;
}

/** Cost of one call in millionths of a dollar, rounded up. */
export function costMicros(model: string, usage: TokenUsage) {
  const price = known(model);
  const read = usage.cache_read_input_tokens ?? 0;
  const write = usage.cache_creation_input_tokens ?? 0;
  const prompt = usage.input_tokens + read + write;
  const rate =
    price.long && price.longAbove && prompt > price.longAbove
      ? price.long
      : price;
  const micros =
    usage.input_tokens * rate.input +
    usage.output_tokens * rate.output +
    read * rate.cacheRead +
    write * rate.cacheWrite;
  return Math.ceil(micros);
}

/**
 * Tokens the API adds to a request on its own: the tool-use system prompt and
 * the structured-output grammar. Generous on purpose.
 */
export const requestOverheadTokens = 4_000;

/**
 * Upper bound for a call before it runs: every byte of the serialised request
 * (system, messages, tools, output schema) counted as one token written to
 * the cache, plus the overhead, and the whole output cap used. A token is
 * never shorter than one byte, so this never undercounts.
 */
export function maxCostMicros(
  model: string,
  requestBytes: number,
  maxTokens: number,
) {
  const price = known(model);
  const input = requestBytes + requestOverheadTokens;
  const rate =
    price.long && price.longAbove && input > price.longAbove
      ? price.long
      : price;
  return Math.ceil(
    input * Math.max(rate.input, rate.cacheWrite) + maxTokens * rate.output,
  );
}
