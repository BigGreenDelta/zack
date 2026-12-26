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

type Block = {
  text: string;
  gap: string;
  depth: number;
  first?: string;
  repeated?: boolean;
};
const marker = /^ *(?:[*+-]|\d+[.)])/;

// Use the lexer's item boundaries, including child lists. Continuations
// and fenced code stay attached to their item. Keep the source indentation.
function splitItem(block: Block, part: Tokens.ListItem, result: Block[]) {
  const nested = part.tokens.findLast((token) => token.type !== "space");
  if (nested?.type !== "list") return result.push(block);
  const child = nested as Tokens.List;
  const lines = block.text.split("\n");
  const start = lines.length - child.raw.trimEnd().split("\n").length;
  if (start < 1) return result.push(block);
  const children: Block[] = [];
  let at = start;
  for (const item of child.items) {
    const end = at + item.raw.trimEnd().split("\n").length;
    if (!marker.test(lines[at]) || end > lines.length)
      return result.push(block);
    children.push({
      depth: block.depth + 1,
      first: child.raw.match(marker)?.[0].trim(),
      text: lines.slice(at, end).join("\n"),
      gap: "\n".repeat(1 + (lines[at - 1] === "" ? 1 : 0)),
    });
    at += item.raw.split("\n").length - 1;
  }
  const text = lines.slice(0, start).join("\n").replace(/\n+$/, "");
  if (text + children.map((c) => c.gap + c.text).join("") !== block.text)
    return result.push(block);
  result.push({ ...block, text });
  children.forEach((line, i) => {
    splitItem(line, child.items[i], result);
  });
}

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
    const item = token.type === "list";
    const parts = item ? (token as Tokens.List).items : [token];
    const first = item ? token.raw.match(marker)?.[0].trim() : undefined;
    // Some writers use the same number on every line, e.g. "1. 1. 1.".
    const repeated =
      !!first &&
      /^\d/.test(first) &&
      parts.length > 1 &&
      parts.every((part) => part.raw.match(marker)?.[0].trim() === first);
    let at = 0;
    for (const part of parts) {
      const raw = part === parts.at(-1) ? token.raw.slice(at) : part.raw;
      if (!token.raw.startsWith(raw, at)) return null;
      at += raw.length;
      // The extra newline after a hard break is part of the item.
      const text = raw.replace(
        part !== parts.at(-1) && /\\\n\n$/.test(raw) ? /\n$/ : /\n+$/,
        "",
      );
      if (item)
        splitItem(
          { text, gap, depth: 1, first, repeated },
          part as Tokens.ListItem,
          result,
        );
      else result.push({ text, gap, depth: 0 });
      gap = raw.slice(text.length);
    }
  }
  return { list: result, leading: result[0]?.gap ?? "", trailing: gap };
}

const blank = "&nbsp;";
const placeholder = (block: Block) =>
  block.text === blank ||
  (block.depth > 0 &&
    /^ *(?:[*+-]|\d+[.)])(?: +\[[ xX]\])? *(?:&nbsp;)?$/.test(block.text));
const ordered = (block: Block) => /^\d/.test(block.first ?? "");
// A new item renumbers later siblings. Neither those numbers nor the
// editor's preferred bullet are edits to the siblings.
const identity = (block: Block) =>
  block.depth
    ? JSON.stringify([
        block.depth,
        ordered(block),
        block.text.replace(marker, ""),
      ])
    : JSON.stringify(block.text);
type Edit = { from: number; to: number; add: Block[] };

function edits(base: Block[], next: Block[], normalized = false) {
  // Empty paragraphs and unfinished list items can occur in several
  // places. Match their neighbours before matching the blanks.
  const key = (block: Block) => (placeholder(block) ? blank : identity(block));
  const ranges = changes(base.map(key), next.map(key), blank);
  return ranges?.flatMap(({ from, to, start, end }): Edit[] => {
    while (
      from < to &&
      start < end &&
      placeholder(base[from]) &&
      identity(base[from]) === identity(next[start])
    ) {
      from++;
      start++;
    }
    while (
      from < to &&
      start < end &&
      placeholder(base[to - 1]) &&
      identity(base[to - 1]) === identity(next[end - 1])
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
          !normalized &&
          old.depth &&
          block.depth &&
          (next[start + i + 1]?.depth ?? 0) < block.depth &&
          identity({ ...old, text: old.text.trimEnd() }) === identity(block)
        )
          return [];
        return [{ from: from + i, to: from + i + 1, add: [block] }];
      });
    return [{ from, to, add }];
  });
}

// An inserted or rewritten item inherits the list's original marker.
function inherit(base: Block[], { from, to, add }: Edit) {
  for (const [i, block] of add.entries()) {
    if (!block.depth) continue;
    // The previous sibling may end in a nested list.
    let previous = from - 1;
    while (base[previous]?.depth > block.depth) previous--;
    const source = [
      from + i < to ? base[from + i] : undefined,
      base[from],
      base[previous],
      base[to],
    ].find(
      (old) => old?.depth === block.depth && ordered(old) === ordered(block),
    );
    if (source) {
      block.first = source.first;
      block.repeated = source.repeated;
    }
  }
}

function renumber(output: Block[]) {
  const lists: { first: string; number: number; indent: number }[] = [];
  for (const block of output) {
    const { depth, first } = block;
    lists.length = Math.min(lists.length, depth);
    if (!first) continue;
    const prior = lists[depth - 1];
    const number =
      prior && !block.repeated && /^\d/.test(prior.first) && ordered(block)
        ? prior.number + 1
        : Number.parseInt(first, 10);
    const sign = ordered(block) ? String(number) + first.at(-1) : first;
    // Growing from 9 to 10 also moves the required indentation of
    // the child list by a column.
    const indent = Math.max(
      lists[depth - 2]?.indent ?? 0,
      block.text.search(/\S/),
    );
    lists[depth - 1] = { first, number, indent: indent + sign.length + 1 };
    block.text = block.text.replace(marker, " ".repeat(indent) + sign);
    if (depth === 1 && block.gap === "\n" && ordered(block) && !prior)
      block.gap = "\n\n";
  }
}

/** Replay just this editor's changes onto the source it was given. Formatting
 * differences between that source and its first render are not edits. */
export function preserveMarkdown(
  source: string,
  normalized: string,
  fresh: string,
) {
  const raw = blocks(source);
  const before = blocks(normalized);
  const after = blocks(fresh);
  if (!raw || !before || !after) return null;
  const original: Block[] = [];
  for (const block of raw.list) {
    // The editor also reads four newlines as a visible blank paragraph.
    while (
      block.gap.startsWith("\n\n\n\n") &&
      before.list[original.length]?.text === blank
    ) {
      original.push({ text: "", gap: "\n\n", depth: 0 });
      block.gap = block.gap.slice(2);
    }
    original.push(block);
  }
  if (original.length !== before.list.length)
    return mergeMarkdown(normalized, fresh, source);
  const local = edits(before.list, after.list, true);
  if (!local) return null;
  const output = original.slice();
  for (const edit of local.reverse()) {
    inherit(original, edit);
    const { from, to, add } = edit;
    if (
      to === from + 1 &&
      add.length === 1 &&
      original[from].depth === add[0].depth
    )
      add[0].gap = original[from].gap;
    output.splice(from, to - from, ...add);
  }
  if (!output.length) return "";
  renumber(output);
  return (
    raw.leading +
    output
      .map((block, i) => {
        const prior = output[i - 1];
        if (!prior) return block.text;
        if (prior.depth && block.depth) return (block.gap || "\n") + block.text;
        return (block.gap.length >= 2 ? block.gap : "\n\n") + block.text;
      })
      .join("") +
    raw.trailing
  );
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
  // Marked normalizes CRLF before reporting block boundaries.
  if (
    base.includes("\r\n") &&
    !/\r(?!\n)|(?<!\r)\n/.test(base + mine + theirs)
  ) {
    const lf = (text: string) => text.replaceAll("\r\n", "\n");
    const merged = mergeMarkdown(lf(base), lf(mine), lf(theirs), preferMine);
    return merged?.replaceAll("\n", "\r\n") ?? null;
  }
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
      (b.add[0]?.depth ?? 0) - (a.add[0]?.depth ?? 0) ||
      Number(b.add[0]?.gap === "\n") - Number(a.add[0]?.gap === "\n"),
  );
  const output: Block[] = [];
  let at = 0;
  let last: Edit | undefined;
  const added = new Set<string>();
  const removed = new Set<number>();
  for (const edit of sorted) {
    const { from, to, add } = edit;
    if (
      last &&
      last.from === from &&
      last.to === to &&
      last.add.length === add.length &&
      last.add.every((b, i) => identity(b) === identity(add[i]))
    )
      continue;
    if (from < at || add.some((block) => added.has(identity(block))))
      return null;
    // Do not attach a newly inserted child to the previous family when
    // the other writer removed its parent and all its siblings.
    if (!add.length) removed.add(from);
    if (from === to && add[0]?.depth > 1) {
      let parent = from - 1;
      while (parent >= 0 && original.list[parent].depth >= add[0].depth)
        parent--;
      if (removed.has(parent)) return null;
    }
    for (const block of add)
      if (!placeholder(block)) added.add(identity(block));
    inherit(original.list, edit);
    output.push(...original.list.slice(at, from), ...add);
    at = to;
    last = edit;
  }
  output.push(...original.list.slice(at));
  if (!output.length) return "";
  renumber(output);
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
        if (block.depth && output[i - 1].depth)
          return (block.gap || "\n") + block.text;
        return (block.gap || "\n\n") + block.text;
      })
      .join("") +
    trailing;
  // A new neighbour can, for example, disappear into an unclosed fence.
  const check = blocks(text);
  return check?.list.length === output.length &&
    check.list.every(
      (block, i) =>
        block.text === output[i].text && block.depth === output[i].depth,
    )
    ? text
    : null;
}
