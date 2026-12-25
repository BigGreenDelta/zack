import type { ChatRequest } from "./openai-compatible.ts";

/**
 * What a self-hosted OpenAI-compatible server (llama.cpp, vLLM, Ollama) needs
 * on top of the plain request.
 *
 * - Such a server turns the answer's JSON schema into a grammar and does not
 *   show it to the model. The length limits stand only in the schema's
 *   descriptions, so without this the model breaks them unknowingly and the
 *   job fails validation.
 * - `ZACK_AI_REASONING_EFFORT` (for example `none` or `low`) is passed on as
 *   it is: the listing of such a server does not say whether a model thinks,
 *   and without a value it may think at length before every answer.
 */
export function compatibleExtras(
  request: ChatRequest,
  env: NodeJS.ProcessEnv = process.env,
) {
  const schema = request.response_format?.json_schema.schema;
  if (schema) {
    const note = `Answer with one JSON object that follows this JSON schema, including the limits in its descriptions:\n${JSON.stringify(schema)}`;
    const [first] = request.messages;
    if (first?.role === "system") first.content += `\n\n${note}`;
    else request.messages.unshift({ role: "system", content: note });
  }
  const effort = env.ZACK_AI_REASONING_EFFORT?.trim();
  if (effort) request.reasoning_effort = effort;
}
