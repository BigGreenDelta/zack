import { Marked, type Tokens } from "marked";

// The same GFM lexer used by wikiLinks and the editor, without a DOM.
const reader = new Marked({ gfm: true });

type Range = { from: number; to: number; start: number; end: number };

/** Match surviving blocks in order. Moves and ambiguous repeated lines do
 * not have a safe interpretation without persistent block identities. */
export function changes(
  before: string[],
  after: string[],
  separator?: string,
): Range[] | null {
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
      if (key === separator) continue;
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

/** Marked turns a single space at the end of a list into a newline,
 * including the space after a newly typed bullet. Restore the source. */
export function restoreListSpace(
  tokens: { type: string; raw: string }[],
  source: string,
) {
  // Inside a page the lexer puts the last item's spaces in the gap
  // before the next block. A task marker needs that space to stay a task.
  for (let i = 1; i < tokens.length; i++) {
    if (tokens[i - 1].type !== "list" || tokens[i].type !== "space") continue;
    const spaces = tokens[i].raw.match(/^ +/)?.[0];
    if (spaces) {
      tokens[i - 1].raw += spaces;
      tokens[i].raw = tokens[i].raw.slice(spaces.length);
    }
  }
  const last = tokens.at(-1);
  if (
    last?.type === "list" &&
    source.endsWith(" ") &&
    last.raw.endsWith("\n")
  ) {
    last.raw = `${last.raw.slice(0, -1)} `;
  }
}

type Block = { text: string; gap: string; item: boolean };
function blocks(source: string) {
  const tokens = reader.lexer(source);
  restoreListSpace(tokens, source);
  if (tokens.map((token) => token.raw).join("") !== source) return null;
  const result: Block[] = [];
  let gap = "";
  for (const token of tokens) {
    if (token.type === "space") {
      gap += token.raw;
      continue;
    }
    // Use the lexer's top-level item boundaries. A hard break, continuation
    // or nested list belongs to its item, not to the other items in the list.
    const item = token.type === "list";
    const parts = item ? (token as Tokens.List).items : [token];
    let at = 0;
    for (const part of parts) {
      const raw = part === parts.at(-1) ? token.raw.slice(at) : part.raw;
      if (!token.raw.startsWith(raw, at)) return null;
      at += raw.length;
      const text = raw.replace(part === parts.at(-1) ? /\n+$/ : /\n$/, "");
      result.push({ text, gap, item });
      gap = raw.slice(text.length);
    }
  }
  return { list: result, leading: result[0]?.gap ?? "", trailing: gap };
}

const blank = "&nbsp;";
const placeholder = (block: Block) =>
  block.text === blank ||
  (block.item && /^(?:[*+-]|\d+[.)])(?: +\[[ xX]\])? *$/.test(block.text));
type Edit = { from: number; to: number; add: Block[] };

function edits(base: Block[], next: Block[]) {
  // Empty paragraphs and unfinished list items can occur in several
  // places. Match their neighbours before matching the blanks.
  const key = (block: Block) => (placeholder(block) ? blank : block.text);
  const ranges = changes(base.map(key), next.map(key), blank);
  return ranges?.flatMap(({ from, to, start, end }): Edit[] => {
    while (
      from < to &&
      start < end &&
      placeholder(base[from]) &&
      base[from].text === next[start].text
    ) {
      from++;
      start++;
    }
    while (
      from < to &&
      start < end &&
      placeholder(base[to - 1]) &&
      base[to - 1].text === next[end - 1].text
    ) {
      to--;
      end--;
    }
    const add = next.slice(start, end);
    // A shared change beside a different change should only appear once.
    if (!add.length)
      return base.slice(from, to).map((_, i) => ({
        from: from + i,
        to: from + i + 1,
        add: [],
      }));
    if (to - from === add.length)
      return add.flatMap((block, i) => {
        const old = base[from + i];
        // A round trip can trim the last item while editing another one.
        if (
          old.item &&
          block.item &&
          old.text.replace(/ +$/, "") === block.text
        )
          return [];
        return [{ from: from + i, to: from + i + 1, add: [block] }];
      });
    return [{ from, to, add }];
  });
}

/** Three-way merge on raw Markdown blocks, as in writeBack.
 * null leaves both versions with the caller for an explicit choice. */
export function mergeMarkdown(
  base: string,
  mine: string,
  theirs: string,
  preferMine = false,
): string | null {
  if (mine === base || mine === theirs) return theirs;
  if (theirs === base) return mine;
  const original = blocks(base);
  const local = blocks(mine);
  const remote = blocks(theirs);
  if (!original || !local || !remote) return null;
  const left = edits(original.list, local.list);
  const right = edits(original.list, remote.list);
  if (!left || !right) return null;

  // After "Keep mine", skip only server edits that overlap a local edit.
  // Both sides are in source order. Insertions on a boundary still fit.
  let i = 0;
  const incoming = preferMine
    ? right.filter(({ from, to }) => {
        while (i < left.length && left[i].to <= from) i++;
        return i === left.length || left[i].from >= to;
      })
    : right;

  // Keep a continuation (e.g. the next list item) against its preceding
  // block. Otherwise use server-first order for simultaneous insertions.
  const sorted = [...incoming, ...left].sort(
    (a, b) =>
      a.from - b.from ||
      a.to - b.to ||
      Number(b.add[0]?.gap === "\n") - Number(a.add[0]?.gap === "\n"),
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
    for (const block of add) if (!placeholder(block)) added.add(block.text);
    output.push(...original.list.slice(at, from), ...add);
    at = to;
    last = edit;
  }
  output.push(...original.list.slice(at));
  if (!output.length) return "";
  // Preserve raw margins, including a final newline from an imported file.
  const margin = (key: "leading" | "trailing") =>
    local[key] === remote[key] || remote[key] === original[key]
      ? local[key]
      : local[key] === original[key]
        ? remote[key]
        : preferMine
          ? local[key]
          : null;
  const leading = margin("leading");
  const trailing = margin("trailing");
  if (leading === null || trailing === null) return null;
  const text =
    leading +
    output
      .map((block, i) => {
        if (!i) return block.text;
        if (block.item && output[i - 1].item) return `\n${block.text}`;
        return (block.gap || "\n\n") + block.text;
      })
      .join("") +
    trailing;
  // A new neighbour can, for example, disappear into an unclosed fence.
  const check = blocks(text);
  return check?.list.length === output.length &&
    check.list.every(
      (block, i) =>
        block.text === output[i].text && block.item === output[i].item,
    )
    ? text
    : null;
}
