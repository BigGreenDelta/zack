import Anthropic from "@anthropic-ai/sdk";
import { z } from "zod";
import { defaultAgentModel } from "./model.ts";

/**
 * What the requester explicitly told Zack to change in this turn. It is read
 * from the requester's own message and nothing else: no thread, no files, no
 * task or wiki text, no tool results. The policy enforces it per write.
 */
export const directOps = [
  "task.create",
  "task.update",
  "task.status",
  "task.assign",
  "task.claim",
  "task.block",
  "task.unblock",
  "task.decline",
  "task.answer",
  "task.extend",
  "task.link",
  "task.approve",
  "comment.add",
] as const;

const text = z.string().nullable();
// Strict: an unknown field makes the whole answer invalid.
const authorizedWrite = z.strictObject({
  op: z.enum(directOps),
  task: z.number().int().positive().nullable(),
  title: text,
  body: text,
  text: text,
  note: text,
  answer: text,
  reason: text,
  assignee: text,
  status: z
    .enum(["backlog", "todo", "doing", "review", "done", "trash"])
    .nullable(),
  priority: z.enum(["low", "mid", "high"]).nullable(),
  weight: z.enum(["big", "hard", "easy"]).nullable(),
  dueOn: z
    .string()
    .regex(/^\d{4}-\d{2}-\d{2}$/)
    .nullable(),
  project: text,
  to: z.number().int().positive().nullable(),
  kind: z.enum(["blocks", "relates"]).nullable(),
});
export type AuthorizedWrite = z.infer<typeof authorizedWrite>;
const authorizationSchema = z.strictObject({
  writes: z.array(authorizedWrite).max(20),
});
export type Authorization = z.infer<typeof authorizationSchema>;
export const nothingAuthorized: Authorization = { writes: [] };

export type AuthorizeInput = {
  /** The requester's own message of this turn, nothing else. */
  request: string;
  requester: { handle: string; name: string };
  today: string;
};
export interface Authorizer {
  authorize(
    input: AuthorizeInput,
    signal?: AbortSignal,
  ): Promise<Authorization>;
}

/**
 * The core boundary for every authoriser (the model call, a test, a caller's
 * own): anything that is not exactly the schema authorises nothing.
 */
export function parseAuthorization(raw: unknown): Authorization {
  const result = authorizationSchema.safeParse(raw);
  return result.success ? result.data : nothingAuthorized;
}

const nullable = (schema: Record<string, unknown>) => ({
  anyOf: [schema, { type: "null" }],
});
const str = nullable({ type: "string" });
const fields: Record<string, unknown> = {
  op: { type: "string", enum: directOps },
  task: nullable({ type: "integer" }),
  title: str,
  body: str,
  text: str,
  note: str,
  answer: str,
  reason: str,
  assignee: str,
  status: nullable({
    type: "string",
    enum: ["backlog", "todo", "doing", "review", "done", "trash"],
  }),
  priority: nullable({ type: "string", enum: ["low", "mid", "high"] }),
  weight: nullable({ type: "string", enum: ["big", "hard", "easy"] }),
  dueOn: nullable({ type: "string", format: "date" }),
  project: str,
  to: nullable({ type: "integer" }),
  kind: nullable({ type: "string", enum: ["blocks", "relates"] }),
};
export const authorizationJsonSchema = {
  type: "object",
  additionalProperties: false,
  required: ["writes"],
  properties: {
    writes: {
      type: "array",
      items: {
        type: "object",
        additionalProperties: false,
        required: Object.keys(fields),
        properties: fields,
      },
    },
  },
};

export const authorizerPrompt = `You read one chat message a person wrote to Zack, the task tool of a small German company. List only the changes this person explicitly instructs Zack to make now. You see nothing but this message.

No entry for: questions ("Was blockiert Z-12?"), wishes or plans ("Z-12 sollte bald fertig sein"), hypotheticals, quoted text, requests to look something up, and anything that refers to content you cannot see ("mach aus dem Thread Aufgaben", "die erste", "die von oben", "wie im Transkript"). When in doubt, leave it out; a missing entry only costs the person one click.

One entry per change, with op:
- task.create: new task. title and body in the person's words; assignee only if the person names who it is for.
- task.update: change title, body, priority, weight, dueOn or project of an existing task.
- task.status: move a task (erledigt/fertig → done, anfangen/in Arbeit → doing, to-do → todo, Backlog → backlog, zur Freigabe → review, Papierkorb/löschen/wegwerfen → trash). note: what was done, only if the person says it.
- task.assign (assignee), task.claim (the person takes it), task.block (text: what blocks), task.unblock, task.decline (hand back; reason), task.answer (answer), task.extend, task.link (to, kind), task.approve, comment.add (text).

task: the number from "Z-12", "#12" or a Zack link "?t=12", else null. assignee: the name or handle as written, "me" when the person means themselves. priority: hoch → high, mittel/normal → mid, niedrig → low. weight: groß → big, schwer → hard, leicht/klein → easy. dueOn: YYYY-MM-DD, resolved against today. Every field the person did not give is null. Copy wording, never invent it.`;

export class AnthropicAuthorizer implements Authorizer {
  private client: Anthropic;
  constructor(
    apiKey: string,
    readonly model = defaultAgentModel,
    fetch?: typeof globalThis.fetch,
  ) {
    this.client = new Anthropic({
      apiKey,
      timeout: 30_000,
      maxRetries: 2,
      logLevel: "off",
      fetch,
    });
  }

  async authorize(input: AuthorizeInput, signal?: AbortSignal) {
    try {
      const reply = await this.client.messages.create(
        {
          model: this.model,
          max_tokens: 2_000,
          system: [
            {
              type: "text",
              text: authorizerPrompt,
              cache_control: { type: "ephemeral" },
            },
          ],
          ...(this.model.startsWith("claude-sonnet-5-5")
            ? { thinking: { type: "between_tools" as const } }
            : {}),
          output_config: {
            effort: "low",
            format: { type: "json_schema", schema: authorizationJsonSchema },
          },
          messages: [
            {
              role: "user",
              content: `Person: ${input.requester.name} (@${input.requester.handle})\nHeute: ${input.today}\n\nNachricht:\n${input.request}`,
            },
          ],
        },
        { signal },
      );
      if (reply.stop_reason !== "end_turn") return nothingAuthorized;
      const json = reply.content
        .flatMap((block) => (block.type === "text" ? [block.text] : []))
        .join("");
      return parseAuthorization(JSON.parse(json));
    } catch {
      // No authorisation without a clean answer: everything takes the click path.
      return nothingAuthorized;
    }
  }
}

export function createAuthorizer(env: NodeJS.ProcessEnv) {
  return env.ANTHROPIC_API_KEY
    ? new AnthropicAuthorizer(
        env.ANTHROPIC_API_KEY,
        env.ZACK_AGENT_MODEL || defaultAgentModel,
      )
    : undefined;
}

/** Builds an authorised write with every unspecified field null (tests, replay). */
export function write(
  op: AuthorizedWrite["op"],
  values: Partial<Omit<AuthorizedWrite, "op">> = {},
): AuthorizedWrite {
  return {
    op,
    task: null,
    title: null,
    body: null,
    text: null,
    note: null,
    answer: null,
    reason: null,
    assignee: null,
    status: null,
    priority: null,
    weight: null,
    dueOn: null,
    project: null,
    to: null,
    kind: null,
    ...values,
  };
}
