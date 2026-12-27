import { type LineQuestion, questionText } from "@zack/core/line-question";
import type { TurnFiles } from "./line-files.ts";
import type {
  LineData,
  LineMessage,
  OpenQuestions,
  Part,
  Queued,
} from "./line-state.ts";
import { plainPrompt } from "./line-text.ts";
import { hasFiles } from "./line-transfer.ts";

export function openQuestion(data: LineData, thread?: string) {
  return data.scope?.questions?.[thread ?? ""];
}

export function repliesTo(head: LineMessage, open: OpenQuestions) {
  if (head.from !== "telegram" || open.before.includes(head.id)) return false;
  if (head.pick || head.replyTo)
    return !!open.sent && head.replyTo?.id === open.sent.id;
  // Use the server clock, including microseconds, even after a lost receipt.
  return !open.sent?.at || head.at > open.sent.at;
}

// Save the next question in the same write as the message that prompted it.
export function enqueueQuestion(
  state: LineData,
  parent: Queued,
  list: LineQuestion[],
  number: number,
  scoped: boolean,
  personal: boolean,
  replies: LineMessage[][] = [],
) {
  if (!state.scope || !parent.linkId || state.scope.linkId !== parent.linkId)
    return;
  const { id, thread, linkId } = parent;
  const question = list[replies.length];
  const ref = `${id}.${number}`;
  const part: Part = {
    ref,
    thread,
    replyTo: id,
    linkId,
    question,
    text: questionText(question),
  };
  if (scoped || hasFiles(parent)) {
    if (personal) part.private = true;
    part.scopedText = part.text;
    part.text = "?";
  }
  state.outbox.push(part);
  state.scope.questions ??= {};
  state.scope.questions[thread ?? ""] = {
    list,
    ...(part.private && { private: true }),
    replies,
    ref,
    before: state.queue.filter((m) => m.thread === thread).map((m) => m.id),
  };
}

export async function questionPrompts(
  open: OpenQuestions,
  files: TurnFiles | undefined,
  fetch: (message: LineMessage) => Promise<string | undefined>,
) {
  const prompts: string[] = [];
  for (const [i, question] of open.list.entries()) {
    prompts.push(`> ${questionText(question).replaceAll("\n", "\n> ")}`);
    const pieces = open.replies[i];
    if (!pieces) break; // The last answer starts the turn itself.
    const [prior] = pieces;
    const start = files?.inputs.length ?? 0;
    const error = hasFiles(prior) && (await fetch(prior));
    prompts.push(
      error
        ? `[Note from zack line: ${error}]`
        : plainPrompt(
            {
              ...prior,
              replyTo: null,
              text: pieces.map((p) => p.text).join("\n"),
            },
            files && { ...files, inputs: files.inputs.slice(start) },
            false,
          ),
    );
  }
  return prompts;
}

export function askInstruction(path: string) {
  return [
    `Only if a choice blocks the work, write 1 to 4 questions as JSON to ${path} (4096 bytes total), then finish. Do not repeat them in the answer. Never ask for secrets, tool permissions or choices you can safely make.`,
    '[{"prompt":"Which day?","options":[{"label":"Today"},{"label":"Tomorrow"}]}]',
    "Use 2 to 8 distinct labels (60 characters each). Prompt up to 800. Optional header up to 64, description per option up to 100, multiple: true for several choices.",
  ].join("\n");
}
