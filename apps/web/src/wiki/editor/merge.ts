import { markdown } from "./extensions";

type Range = { from: number; to: number; start: number; end: number };

/** Match surviving blocks in order. Moves and ambiguous repeated lines do
 * not have a safe interpretation without persistent block identities. */
export function changes(before: string[], after: string[]): Range[] | null {
  const positions = new Map<string, number[]>();
  before.forEach((key, i) => {
    const list = positions.get(key) ?? [];
    list.push(i);
    positions.set(key, list);
  });
  const seen = new Map<string, number>();
  const result: Range[] = [];
  let from = 0;
  let start = 0;
  for (let end = 0; end <= after.length; end++) {
    let to = before.length;
    if (end < after.length) {
      const key = after[end];
      const list = positions.get(key);
      if (!list) continue;
      const index = seen.get(key) ?? 0;
      if (index >= list.length || list[index] < from) return null;
      seen.set(key, index + 1);
      to = list[index];
    }
    if (to !== from || end !== start) result.push({ from, to, start, end });
    from = to + 1;
    start = end + 1;
  }
  for (const [key, count] of seen)
    if (positions.get(key)?.length !== count) return null;
  return result;
}

type Block = { text: string; gap: string; item: boolean };
function blocks(source: string) {
  const tokens = markdown().instance.lexer(source);
  if (tokens.map((token) => token.raw).join("") !== source) return null;
  const result: Block[] = [];
  let gap = "";
  for (const token of tokens) {
    if (token.type === "space") {
      gap += token.raw;
      continue;
    }
    const raw = token.raw.replace(/\n+$/, "");
    // Only split flat, single-line items. Continuations, nested lists and
    // indented code belong to their enclosing list.
    const lines = raw.split("\n");
    const item =
      token.type === "list" &&
      lines.every((line) => /^(?:[-+*]|\d+[.)])\s/.test(line));
    for (const text of item ? lines : [raw]) {
      result.push({ text, gap, item });
      gap = "\n";
    }
    gap = token.raw.slice(raw.length);
  }
  return result;
}

const key = (block: Block) => block.text;
type Edit = { from: number; to: number; add: Block[] };

function edits(base: Block[], next: Block[]) {
  const ranges = changes(base.map(key), next.map(key));
  return ranges?.flatMap(({ from, to, start, end }): Edit[] => {
    const add = next.slice(start, end);
    // A shared change beside a different change should only appear once.
    if (to - from === add.length)
      return add.map((block, i) => ({
        from: from + i,
        to: from + i + 1,
        add: [block],
      }));
    return [{ from, to, add }];
  });
}

/** Three-way merge on the same raw Markdown tokens as writeBack.
 * null leaves both versions with the caller for an explicit choice. */
export function mergeMarkdown(
  base: string,
  mine: string,
  theirs: string,
): string | null {
  if (mine === base || mine === theirs) return theirs;
  if (theirs === base) return mine;
  const original = blocks(base);
  const local = blocks(mine);
  const remote = blocks(theirs);
  if (!original || !local || !remote) return null;
  const left = edits(original, local);
  const right = edits(original, remote);
  if (!left || !right) return null;

  // Stable sort puts both insertions before a replacement at their boundary,
  // with the server's insertion first. Never guess at partial overlaps.
  const sorted = [...right, ...left].sort(
    (a, b) => a.from - b.from || a.to - b.to,
  );
  const output: Block[] = [];
  let at = 0;
  let last: Edit | undefined;
  const added = new Set<string>();
  for (const edit of sorted) {
    const { from, to, add } = edit;
    if (
      last &&
      last.from === from &&
      last.to === to &&
      last.add.length === add.length &&
      last.add.every((b, i) => b.text === add[i].text)
    )
      continue;
    if (from < at || add.some((block) => added.has(block.text))) return null;
    for (const block of add) added.add(block.text);
    output.push(...original.slice(at, from), ...add);
    at = to;
    last = edit;
  }
  output.push(...original.slice(at));
  const text = output
    .map((block, i) => {
      if (!i) return block.text;
      const gap = block.item && output[i - 1].item ? "\n" : "\n\n";
      return (block.gap || gap) + block.text;
    })
    .join("");
  // A new neighbour can, for example, disappear into an unclosed fence.
  const check = blocks(text);
  return check?.length === output.length &&
    check.every(
      (block, i) =>
        block.text === output[i].text && block.item === output[i].item,
    )
    ? text
    : null;
}
