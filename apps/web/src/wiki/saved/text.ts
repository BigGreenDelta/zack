/** How a save script heads each turn of a chat. */
const turn = /^(?=## [^\n]{1,40}, \d{4}-\d{2}-\d{2} \d{2}:\d{2}$)/m;
/** Longer parts are cut, so one endless message never blocks the page. */
const longest = 12_000;

const inFence = (text: string) =>
  (text.match(/^ {0,3}(?:```|~~~)/gm)?.length ?? 0) % 2 === 1;

function cut(text: string): string[] {
  const parts: string[] = [];
  let rest = text;
  while (rest.length > longest) {
    const head = rest.slice(0, longest);
    let at = head.length;
    for (const mark of ["\n\n", "\n", " "]) {
      let found = head.lastIndexOf(mark);
      // Not inside a code block, unless the block alone is longer than a part.
      while (mark === "\n\n" && found > 0 && inFence(head.slice(0, found)))
        found = head.lastIndexOf(mark, found - 1);
      if (found > 0) {
        at = found + mark.length;
        break;
      }
    }
    // Never between the two halves of an emoji.
    if (/[\uD800-\uDBFF]/.test(rest[at - 1])) at--;
    parts.push(rest.slice(0, at));
    rest = rest.slice(at);
  }
  return rest ? [...parts, rest] : parts;
}

/** The whole text in readable parts; joined they are the text again. */
export const textParts = (text: string) => text.split(turn).flatMap(cut);
