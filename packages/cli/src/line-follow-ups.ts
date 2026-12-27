import type { TurnFiles } from "./line-files.ts";
import type { Queued } from "./line-state.ts";
import { lineCommandIn, plainPrompt, sameConversation } from "./line-text.ts";
import { hasFiles } from "./line-transfer.ts";

export const maxTaken = 32;

// Commands stay in order, even ones only a newer listener knows.
export const command = (message: Queued) =>
  !message.pick &&
  !hasFiles(message) &&
  (!!message.ownCommand ||
    /^\/\w+(?:@\w+)?(?:\s|$)/.test(message.text.trimStart()));

export function promptFor(pieces: Queued[], files?: TurnFiles, start = 0) {
  const text = pieces.map((piece) => piece.text).join("\n");
  return plainPrompt(
    { ...pieces[0], text },
    files && { ...files, inputs: files.inputs.slice(start) },
  );
}

// The original pieces and each addition stay in the ordinary queue. Only
// retry a group if it is still intact (an older listener may have run it).
export function interruptedGroups(queue: Queued[]) {
  const [head] = queue;
  if (!head?.offered) return;
  const groups: Queued[][] = [];
  let at = 0;
  for (const ids of head.offered) {
    const group = queue.slice(at, at + ids.length);
    if (!ids.length || ids.some((id, i) => group[i]?.id !== id)) return;
    // A missing file may end its own turn, never another question.
    if (groups.length && (hasFiles(head) || group.some(hasFiles))) break;
    if (
      group.some(
        (m, i) =>
          !m.confirmed ||
          !sameConversation(head, m) ||
          (groups.length || i === 0 ? command(m) : lineCommandIn(m.text)),
      )
    )
      return;
    groups.push(group);
    at += ids.length;
  }
  return groups;
}
