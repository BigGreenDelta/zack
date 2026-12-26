import type { Node } from "@tiptap/pm/model";
import type { Transaction } from "@tiptap/pm/state";
import { sameLine } from "../wiki/editor/remote";
import type { Anchor, EditingKind as Kind } from "./presence";

export type Saved = { version: string; doc: Node; kind?: Kind };

type Block = { node: Node; pos: number; editorIndex: number };
const cache = new WeakMap<Node, Block[]>();

// Markdown drops empty top-level paragraphs. Use the array index on the
// wire and retain the editor coordinates for selection and lock placement.
export function blocks(doc: Node, kind?: Kind) {
  // An empty description has one unambiguous target for the first key.
  // Blanks among other blocks still have no stable Markdown position.
  if (kind && kind !== "doc" && doc.childCount === 1)
    return [{ node: doc.child(0), pos: 0, editorIndex: 0 }];
  const cached = cache.get(doc);
  if (cached) return cached;
  const result: Block[] = [];
  doc.forEach((node, pos, editorIndex) => {
    if (node.type.name === "paragraph" && !node.content.size) return;
    result.push({ node, pos, editorIndex });
  });
  cache.set(doc, result);
  return result;
}

// A previous position may now be inside a different block or past the end.
export const blockAt = (doc: Node, pos: number, kind?: Kind) =>
  blocks(doc, kind).find((block) => block.pos === pos)?.node;

// Ignore spaces lost on a Markdown round trip, including inside lists.
function sameBlock(a: Node, b: Node): boolean {
  if (a.eq(b)) return true;
  if (a.isTextblock) return sameLine(a, b);
  return (
    !a.isLeaf &&
    a.sameMarkup(b) &&
    a.childCount === b.childCount &&
    a.children.every((child, i) => sameBlock(child, b.child(i)))
  );
}

// A list, table, quote or callout is one top-level unit. Never guess by
// proximity: repeated text and structural edits can put a different block
// under the same index. No draft text goes over the wire.
function unchanged(live: Block[], saved: Block[], index: number) {
  if (live.length !== saved.length || !saved[index]) return false;
  const block = saved[index].node;
  if (!sameBlock(block, live[index].node)) return false;
  if (live.every(({ node }, i) => sameBlock(node, saved[i].node))) return true;
  return !live.some(
    ({ node }, i) =>
      i !== index &&
      (sameBlock(block, saved[i].node) || sameBlock(block, node)),
  );
}

export function atCursor(
  doc: Node,
  saved: Saved,
  editorIndex: number,
): Anchor | null {
  const live = blocks(doc, saved.kind);
  const base = blocks(saved.doc, saved.kind);
  const index = live.findIndex((block) => block.editorIndex === editorIndex);
  if (index < 0 || live.length !== base.length) return null;
  if (!unchanged(live, base, index)) {
    // The writer's own paragraph differs while typing. Only identify it
    // when the other blocks still delimit exactly that one slot.
    for (let i = 0; i < base.length; i++)
      if (i !== index && !sameBlock(live[i].node, base[i].node)) return null;
  }
  return { version: saved.version, index };
}

export function locate(doc: Node, saved: Saved, anchor: Anchor | null) {
  if (!anchor || anchor.version !== saved.version) return null;
  const live = blocks(doc, saved.kind);
  return unchanged(live, blocks(saved.doc, saved.kind), anchor.index)
    ? live[anchor.index].pos
    : null;
}

export const remote = (tr: Transaction) =>
  tr.getMeta("remoteText") ||
  (tr.getMeta("preventUpdate") && tr.getMeta("addToHistory") === false);

/** Check the transaction itself, including commands, paste and drag/drop.
 * An insertion just outside either edge may shift the block intact. A join,
 * deletion or move takes an edge with it. Mark steps can have empty maps. */
export function preserves(tr: Transaction, pos: number, kind?: Kind) {
  if (!tr.docChanged || remote(tr) || !blockAt(tr.before, pos, kind))
    return true;
  return mapBlock(tr, pos, kind) !== null;
}

// Follow both edges. Remote text may change inside the block, but a
// replacement, split or join no longer identifies the same block.
export function mapBlock(tr: Transaction, pos: number, kind?: Kind) {
  const block = blockAt(tr.before, pos, kind);
  if (!block) return null;
  const start = tr.mapping.mapResult(pos, 1);
  const end = tr.mapping.mapResult(pos + block.nodeSize, -1);
  const next = blockAt(tr.doc, start.pos, kind);
  if (
    start.deleted ||
    end.deleted ||
    !next ||
    start.pos + next.nodeSize !== end.pos ||
    !(remote(tr) ? next.sameMarkup(block) : next.eq(block))
  )
    return null;
  return start.pos;
}
