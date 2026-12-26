import type { Node } from "@tiptap/pm/model";
import { markdownBlocks } from "@zack/core/markdown-text";
import { changes, preserveMarkdown } from "@zack/core/merge-markdown";
import { publishChecks } from "../wiki/checks";
import { preserveInline } from "./comment";
import {
  readStored,
  type SourcePiece,
  storedDocument,
  writeBlock,
} from "./document";

// Enter, Shift+Enter and a stored line feed can describe the same visible
// lines. Compare the inline content (including marks) one line at a time.
function lines(node: Node) {
  if (node.type.name !== "paragraph") return [node];
  const result: Node[] = [];
  let start = 0;
  function split(pos: number) {
    result.push(node.cut(start, pos));
    start = pos + 1;
  }
  node.forEach((child, offset) => {
    if (child.type.name === "hardBreak") split(offset);
    else if (child.text)
      for (const match of child.text.matchAll(/\n/g))
        split(offset + match.index);
  });
  result.push(node.cut(start));
  return result;
}

type Piece = { nodes: Node[]; raw: string; eol: string; block?: string };

function originalPieces(pieces: SourcePiece[], before: Node) {
  return pieces.flatMap(({ from, to, raw, eol }): Piece[] => {
    const blocks = before.children.slice(from, to);
    const nodes = blocks.flatMap(lines);
    if (blocks.length === 1 && nodes.length > 1) {
      const parts = raw.split(/(\r\n?|\n)/);
      if (parts.length === nodes.length * 2 - 1)
        return nodes.map((node, i) => ({
          nodes: [node],
          raw: parts[2 * i],
          eol: parts[2 * i + 1] ?? eol,
          // A final line alone cannot tell us whether HTML is still open.
          block:
            i === nodes.length - 1 && /^ {0,3}</.test(raw) ? raw : undefined,
        }));
    }
    return [{ nodes, raw, eol }];
  });
}

const blank = (node?: Node | null) =>
  node?.type.name === "paragraph" && !node.content.size;
const key = (node: Node) => JSON.stringify(node.toJSON());

// A text edit can be inside a list, a table cell, or one of several blocks
// made from a single line with a picture. Locate it within that token only.
// An apparent match may be in markup or a URL. Always verify the result.
function inlineEdit(before: Node, after: Node, pieces: SourcePiece[]) {
  const start = before.content.findDiffStart(after.content);
  const end = before.content.findDiffEnd(after.content);
  if (start === null || !end) return;
  const overlap = Math.max(0, start - Math.min(end.a, end.b));
  const old = before.resolve(start);
  const next = after.resolve(start);
  if (
    !old.parent.inlineContent ||
    !next.parent.inlineContent ||
    end.a + overlap > old.end() ||
    end.b + overlap > next.end()
  )
    return;
  const piece = pieces.find(
    (p) => p.from <= old.index(0) && p.to > old.index(0),
  );
  if (!piece) return;
  const a = end.a + overlap - old.start();
  const b = end.b + overlap - next.start();
  const text = old.parent.textBetween(0, old.parent.content.size, "", "\n");
  const from = old.parentOffset;
  let first = from;
  while (first && !/\s/.test(text[first - 1])) first--;
  const left = text.slice(first, from);
  const right = /^\S*/.exec(text.slice(a))?.[0] ?? "";
  const target = left + text.slice(from, a) + right;
  if (!target) return;
  const insert = next.parent.textBetween(next.parentOffset, b, "", "\n");
  // Browsers can replace every line feed by a hardBreak on the first
  // keystroke. Match those lines separately before serializing anything.
  if (target.includes("\n") || insert.includes("\n")) return;
  const { raw } = piece;
  // Skip previous occurrences in the same token, e.g. repeated list items.
  const prefix = before.textBetween(
    old.posAtIndex(piece.from, 0),
    start - left.length,
    "\n",
    "\n",
  );
  let pos = raw.indexOf(target);
  for (
    let i = prefix.indexOf(target);
    i >= 0 && pos >= 0;
    i = prefix.indexOf(target, i + target.length)
  )
    pos = raw.indexOf(target, pos + target.length);
  if (pos < 0) return;
  const at = pos + left.length;
  function replace(from: number, to: number, replacement: string) {
    const candidate = raw.slice(0, from) + replacement + raw.slice(to);
    const edited = pieces
      .map((p) => (p === piece ? candidate : p.raw) + p.eol)
      .join("");
    if (after.type.schema.nodeFromJSON(storedDocument(edited)).eq(after))
      return edited;
  }
  const plain = replace(at, at + a - from, insert);
  if (plain !== undefined) return plain;
  // A changed link label or mark may require new delimiters. Limit the
  // serializer to the affected word, keeping list markers and cells intact.
  const word = next.parent.content.cut(
    next.parentOffset - left.length,
    b + right.length,
  );
  const formatted = after.type.schema.nodes.paragraph.create(null, word);
  return replace(pos, pos + target.length, encode(formatted));
}

function encode(node: Node, literal = true) {
  if (blank(node)) return "";
  // Under a paragraph, three hyphens are a literal signature line.
  if (node.type.name === "horizontalRule") return "***";
  return writeBlock(preserveInline(node.toJSON())[0], literal);
}

// Replay edits inside nested items with the page writer. Its merge rules
// renumber siblings and reject moves. In a single editor we can also match
// intact items by their content and reuse their exact source in any order.
function writeList(source: string, before: Node, after: Node, fresh: string) {
  const raw = source.replace(/\r\n?/g, "\n");
  const read = (text: string) =>
    after.type.schema.nodeFromJSON(storedDocument(text));
  const target = read(fresh);
  if (target.childCount === 1 && target.child(0).eq(before)) return raw;
  const kept = preserveMarkdown(raw, encode(before), fresh);
  const candidate = kept !== null && read(kept).eq(target) ? kept : fresh;
  if (candidate === kept && after.type.name !== "orderedList") return candidate;
  const [old] = markdownBlocks(raw);
  const [next] = markdownBlocks(candidate);
  if (
    old?.type !== "list" ||
    next?.type !== "list" ||
    old.items.length !== before.childCount ||
    next.items.length !== after.childCount
  )
    return candidate;
  const items = new Map<string, string[]>();
  before.forEach((child, _, i) => {
    const id = key(child);
    const copies = items.get(id) ?? [];
    copies.push(old.items[i].raw.replace(/\n+$/, ""));
    items.set(id, copies);
  });
  const result = after.children
    .map((child, i) => {
      const item = next.items[i].raw;
      let original = items.get(key(child))?.shift();
      if (original === undefined) return item;
      // Only the first number sets the list's start in Markdown.
      if (i === 0 && after.type.name === "orderedList")
        original = original.replace(/^ *\d+/, (n) =>
          Number(n) === after.attrs.start ? n : String(after.attrs.start),
        );
      return original + (/\n+$/.exec(item)?.[0] ?? "");
    })
    .join("");
  return read(result).eq(target) ? result : candidate;
}

// A newly adjacent line can become a list continuation, a table row, a
// setext underline, or part of an HTML block. Ask the actual reader if the
// boundary survives. Two ordinary paragraph lines can share a token.
function needsGap(previous: Piece, current: Piece) {
  const left = previous.nodes.at(-1);
  const right = current.nodes[0];
  if (!left || !right || !previous.raw.trim() || !current.raw.trim())
    return false;
  if (left.type.isInGroup("list") && right.type.isInGroup("list")) return false;
  const before = (previous.block ?? previous.raw).replace(/\r\n?/g, "\n");
  const tokens = markdownBlocks(`${before}\n${current.raw}`);
  if (
    left.type.name === "paragraph" &&
    right.type.name === "paragraph" &&
    tokens[0]?.type !== "html"
  )
    return false;
  return tokens[0]?.raw.length > before.length + 1;
}

export function descriptionBody(source: string, doc: Node) {
  const { doc: parsed, pieces: ranges } = readStored(source);
  const before = doc.type.schema.nodeFromJSON(parsed);
  if (before.eq(doc)) return source;
  if (
    doc.lastChild &&
    blank(doc.lastChild) &&
    doc.childCount > 1 &&
    doc.child(doc.childCount - 2).type.name !== "paragraph" &&
    before.lastChild?.type.name !== "paragraph"
  )
    doc = doc.cut(0, doc.content.size - doc.lastChild.nodeSize);
  const edit = inlineEdit(before, doc, ranges);
  if (edit !== undefined) return edit;
  const pieces = originalPieces(ranges, before);
  const slots = pieces.flatMap((piece) =>
    piece.nodes.map((node) => ({
      node,
      piece: piece as Piece | undefined,
      split: undefined as Piece | undefined,
    })),
  );
  const next = doc.children.flatMap(lines);
  const old = slots.map(({ node }) => key(node));
  const keys = next.map(key);
  let head = 0;
  let to = slots.length;
  let end = next.length;
  while (head < to && old[head] === keys[head]) head++;
  if (head === to && head === end) return source;
  while (to > head && end > head && old[to - 1] === keys[end - 1]) {
    to--;
    end--;
  }
  // Repeated blank lines may be ambiguous. Even then the common prefix
  // and suffix are certain.
  const edits = changes(old, keys) ?? [{ from: head, to, start: head, end }];
  for (const edit of edits.reverse()) {
    // Backspace on an item, or Enter twice, splits its list in two.
    const lists = slots
      .slice(edit.from, edit.to)
      .flatMap(({ piece: p }) =>
        p?.nodes.length === 1 && p.nodes[0].type.isInGroup("list") ? [p] : [],
      );
    const added = next.slice(edit.start, edit.end).map((node, i) => ({
      node,
      piece: edit.from + i < edit.to ? slots[edit.from + i].piece : undefined,
      split: lists.find((p) => p.nodes[0].type === node.type),
    }));
    slots.splice(edit.from, edit.to - edit.from, ...added);
  }

  const eol = /\r\n?|\n/.exec(source)?.[0] ?? "\n";
  const result: Piece[] = [];
  const original = new Map(pieces.map((piece, i) => [piece, i]));
  let cursor = 0;
  for (let i = 0; i < slots.length; ) {
    const { piece, split } = slots[i];
    const nodes = [slots[i++].node];
    if (piece) {
      // Invisible definitions and their original spacing stay in place.
      const index = original.get(piece) ?? cursor;
      while (cursor < index) {
        if (!pieces[cursor].nodes.length) result.push(pieces[cursor]);
        cursor++;
      }
      cursor = index + 1;
      while (slots[i]?.piece === piece) nodes.push(slots[i++].node);
      if (
        piece.nodes.length === nodes.length &&
        nodes.every((n, j) => n.eq(piece.nodes[j]))
      ) {
        result.push(piece);
        continue;
      }
    }
    let encoded = nodes.map((node) => encode(node)).join("\n");
    const list =
      piece?.nodes.length === 1 && nodes[0].type === piece.nodes[0].type
        ? piece
        : split;
    if (list && nodes.length === 1 && nodes[0].type.isInGroup("list"))
      encoded = writeList(list.raw, list.nodes[0], nodes[0], encoded);
    encoded = encoded.replace(/\n/g, eol);
    const raw =
      piece && nodes.length === 1 && nodes[0].type.name === "taskList"
        ? publishChecks(piece.raw, piece.raw, encoded)
        : undefined;
    result.push({
      nodes,
      raw:
        raw &&
        doc.type.schema
          .nodeFromJSON(storedDocument(raw))
          .firstChild?.eq(nodes[0])
          ? raw
          : encoded,
      eol: piece?.eol ?? eol,
    });
  }
  result.push(...pieces.slice(cursor).filter((p) => !p.nodes.length));

  // A literal delimiter on one line can pair with another line when the
  // two become a paragraph. Escape only the newly written lines in that run.
  const paragraph = (p?: Piece) =>
    p?.nodes.length === 1 &&
    p.nodes[0].type.name === "paragraph" &&
    p.raw.trim();
  for (let i = 0; i < result.length; i++) {
    if (!paragraph(result[i])) continue;
    const start = i;
    while (paragraph(result[i + 1])) i++;
    if (i === start) continue;
    const run = result.slice(start, i + 1);
    if (run.every((p) => original.has(p))) continue;
    const raw = run.map((p) => p.raw).join("\n");
    const parsed = doc.type.schema.nodeFromJSON(storedDocument(raw));
    if (
      parsed.textBetween(0, parsed.content.size, "\n", "\n") ===
      run.map((p) => p.nodes[0].textContent).join("\n")
    )
      continue;
    for (const p of run)
      if (!original.has(p)) p.raw = encode(p.nodes[0], false);
  }

  const lastText = result.findLastIndex((p) => p.raw.trim());
  return result
    .map((piece, i) => {
      const { raw, eol: ending } = piece;
      const previous = result[i - 1];
      const index = original.get(piece);
      const adjacent = index !== undefined && pieces[index - 1] === previous;
      // A blank line cannot end an unfinished fence. Close it only if
      // another nonempty block follows, even across a run of empty lines.
      let separator = "";
      if (previous?.nodes.at(-1)?.type.name === "codeBlock") {
        if (i <= lastText && needsGap(previous, result[lastText]))
          separator =
            (/^ {0,3}(`{3,}|~{3,})/.exec(previous.raw)?.[1] ?? "") + eol;
      } else if (previous && !adjacent && needsGap(previous, piece))
        separator = eol;
      const suffix =
        i < result.length - 1
          ? ending || eol
          : (/(?:\r\n?|\n)$/.exec(source)?.[0] ?? "");
      return separator + raw + suffix;
    })
    .join("");
}

export const descriptionFormat = {
  parse: storedDocument,
  write: descriptionBody,
};
