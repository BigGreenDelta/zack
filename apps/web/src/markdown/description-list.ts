import type { Node } from "@tiptap/pm/model";
import { markdownBlocks } from "@zack/core/markdown-text";
import { preserveMarkdown } from "@zack/core/merge-markdown";
import { storedDocument } from "./document";

type Source = { nodes: Node[]; raw: string };
type Item = {
  list: Node;
  node: Node;
  index: number;
  depth: number;
  indent: string;
  sign: string;
  tick: string;
  text: string;
  tail: string;
  gap: string;
};

// Use the lexer's item boundaries, not apparent markers in code examples.
// Nested token text has lost the parent's indentation, so count lines.
function itemLines(source: string) {
  const starts: number[] = [];
  const breaks = (text: string) => text.split("\n").length - 1;
  function visit(tokens: ReturnType<typeof markdownBlocks>, at: number) {
    for (const token of tokens) {
      if (token.type === "list") {
        let line = at;
        for (const item of token.items) {
          starts.push(line);
          visit(item.tokens, line);
          line += breaks(item.raw);
        }
      }
      at += breaks(token.raw);
    }
  }
  visit(markdownBlocks(source), 0);
  const lines = source.split(/(?<=\n)|(?<=\r)(?!\n)/);
  return starts.map((start, i) => lines.slice(start, starts[i + 1]).join(""));
}

function items(root: Node, source: string) {
  const parts = itemLines(source);
  const entries: Item[] = [];
  let count = 0;
  function visit(list: Node, depth: number) {
    list.forEach((node, _, index) => {
      const part = parts[count++];
      const match = part && /^( *)([*+-]|\d+[.)])([^\r\n]*)/.exec(part);
      if (!match) return;
      const [, indent, sign, first] = match;
      const tick =
        node.type.name === "taskItem"
          ? (/^[ \t]+\[[ xX]\]/.exec(first)?.[0] ?? "")
          : "";
      const gap = /[\r\n]+$/.exec(part)?.[0] ?? "";
      entries.push({
        list,
        node,
        index,
        depth,
        indent,
        sign,
        tick,
        text: first.slice(tick.length),
        tail: part.slice(match[0].length, part.length - gap.length),
        gap,
      });
      for (const nested of node.children)
        if (nested.type.isInGroup("list")) visit(nested, depth + 1);
    });
  }
  visit(root, 0);
  return count === parts.length && entries.length === count ? entries : [];
}

function column(indent: string, sign: string, content: string) {
  return indent.length + sign.length + (/^ +/.exec(content)?.[0].length ?? 1);
}

function render(
  row: Item,
  old: Item | undefined,
  style: Item,
  minimum: number[],
) {
  const { list, index, depth } = row;
  const indent = (old?.depth === depth ? old.indent : style.indent).padEnd(
    minimum[depth],
  );
  let sign = style.sign;
  if (list.type.name === "orderedList") {
    // Only the first number sets the start. The delimiter must agree
    // across all siblings, including when two lists become one.
    const number = old?.list.type === list.type ? old.sign : row.sign;
    const start = !index && Number.parseInt(number, 10) !== list.attrs.start;
    sign =
      (start ? String(list.attrs.start) : number.slice(0, -1)) +
      style.sign.at(-1);
  }
  const tick =
    old?.tick && row.tick.toLowerCase() === old.tick.toLowerCase()
      ? old.tick
      : row.tick;
  const content = tick + (old?.text ?? row.text);
  // A wider marker or extra space moves continuations and child lists.
  minimum[depth + 1] = column(indent, sign, content);
  const rest = old?.node.eq(row.node) && !!old.tail === !!row.tail ? old : row;
  const delta =
    minimum[depth + 1] - column(rest.indent, rest.sign, rest.tick + rest.text);
  const tail = delta
    ? rest.tail.replace(
        /\n( +)/g,
        (_, spaces: string) =>
          "\n" +
          (spaces.length > rest.indent.length
            ? " ".repeat(Math.max(0, spaces.length + delta))
            : spaces),
      )
    : rest.tail;
  const gap =
    old?.gap &&
    old.gap.replace(/\r\n?/g, "\n") === row.gap.replace(/\r\n?/g, "\n")
      ? old.gap
      : row.gap;
  return indent + sign + content + tail + gap;
}

// Match the paragraph independently of its children. Indenting a sibling
// changes the parent's subtree but leaves its own text intact.
const key = (item: Item) => JSON.stringify(item.node.firstChild);

export function listWriter(
  sources: Source[],
  encode: (node: Node) => string,
  eol: string,
) {
  const copies = new Map<string, Item[]>();
  for (const source of sources) {
    for (const item of items(source.nodes[0], source.raw)) {
      const id = key(item);
      const matches = copies.get(id) ?? [];
      matches.push(item);
      copies.set(id, matches);
    }
  }
  return (after: Node, fresh: string) => {
    const read = (text: string) =>
      after.type.schema.nodeFromJSON(storedDocument(text));
    const target = read(fresh);
    let candidate = fresh;
    if (sources.length === 1 && sources[0].nodes[0].type === after.type) {
      const {
        raw,
        nodes: [before],
      } = sources[0];
      if (target.childCount === 1 && target.child(0).eq(before)) return raw;
      const kept = preserveMarkdown(
        raw.replace(/\r\n?/g, "\n"),
        encode(before),
        fresh,
      );
      if (kept !== null && read(kept).eq(target)) candidate = kept;
    }
    candidate = candidate.replace(/\n/g, eol);
    const styles = new Map<Node, Item>();
    const rows = items(after, candidate).map((row) => {
      // A repeated label can belong to distinct tasks or nesting levels.
      const matches = copies.get(key(row)) ?? [];
      const exact = matches.findIndex(
        (item) => item.depth === row.depth && item.node.eq(row.node),
      );
      const [old] = matches.splice(Math.max(0, exact), 1);
      if (
        old?.list.type === row.list.type &&
        old.depth === row.depth &&
        !styles.has(row.list)
      )
        styles.set(row.list, old);
      return { row, old };
    });
    if (!rows.length) return candidate;
    const minimum = [0];
    const result = rows
      .map(({ row, old }) =>
        render(row, old, styles.get(row.list) ?? row, minimum),
      )
      .join("");
    return result === candidate || read(result).eq(target) ? result : candidate;
  };
}
