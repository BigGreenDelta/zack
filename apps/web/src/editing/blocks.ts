import type { Node } from "@tiptap/pm/model";
import type { Transaction } from "@tiptap/pm/state";
import type { Anchor } from "./presence";

export type Saved = { version: string; doc: Node };

// StarterKit adds an empty typing line after a final list, quote or table.
// It has no counterpart in the stored Markdown.
function aligned(doc: Node, saved: Node, index: number) {
  return (
    index < saved.childCount &&
    (doc.childCount === saved.childCount ||
      (doc.childCount === saved.childCount + 1 &&
        saved.lastChild?.type.name !== "paragraph" &&
        doc.lastChild?.type.name === "paragraph" &&
        !doc.lastChild.content.size))
  );
}

// A list, table, quote or callout is one top-level unit. Never guess by
// proximity: repeated text and structural edits can put a different block
// under the same index. No draft text goes over the wire.
function unchanged(doc: Node, saved: Node, index: number) {
  if (!aligned(doc, saved, index)) return false;
  if (doc.eq(saved)) return true;
  const block = saved.child(index);
  if (!block.eq(doc.child(index))) return false;
  for (let i = 0; i < saved.childCount; i++)
    if (i !== index && (block.eq(saved.child(i)) || block.eq(doc.child(i))))
      return false;
  return true;
}

export function atCursor(
  doc: Node,
  saved: Saved,
  index: number,
): Anchor | null {
  if (!unchanged(doc, saved.doc, index)) {
    // The writer's own paragraph differs while typing. Only identify it
    // when the other blocks still delimit exactly that one slot.
    if (!aligned(doc, saved.doc, index)) return null;
    for (let i = 0; i < saved.doc.childCount; i++)
      if (i !== index && !doc.child(i).eq(saved.doc.child(i))) return null;
  }
  return { version: saved.version, index };
}

export function locate(doc: Node, saved: Saved, anchor: Anchor | null) {
  if (
    !anchor ||
    anchor.version !== saved.version ||
    !unchanged(doc, saved.doc, anchor.index)
  )
    return null;
  let pos = 0;
  for (let i = 0; i < anchor.index; i++) pos += doc.child(i).nodeSize;
  return pos;
}

export const remote = (tr: Transaction) =>
  tr.getMeta("remoteText") ||
  (tr.getMeta("preventUpdate") && tr.getMeta("addToHistory") === false);
