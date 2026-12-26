import { Fragment, type Node } from "@tiptap/pm/model";
import type { EditorState, Transaction } from "@tiptap/pm/state";
import { changes } from "@zack/core/merge-markdown";
import { parseMarkdown, serializeMarkdown } from "./extensions";

const blanks = (doc: Node) =>
  doc.children.filter((child) => child.isTextblock && !child.content.size)
    .length;

/** Enter can leave a line or break that Markdown cannot represent. Keep
 * the active block if reading it back explains the entire difference. */
export function keepTypingLine({ doc, selection }: EditorState, next: Node) {
  const { $head } = selection;
  const line = $head.parent;
  if (!line.isTextblock) return next;
  if ($head.depth > 1 || line.content.size) {
    const block = $head.node(1);
    if (next.children.some((child) => child.eq(block))) return next;
    const text = serializeMarkdown({ type: "doc", content: [block.toJSON()] });
    const read = doc.type.schema.nodeFromJSON(parseMarkdown(text));
    if (read.childCount !== 1) return next;
    const matches = next.children.filter((child) => child.eq(read.child(0)));
    if (matches.length !== 1) return next;
    return next.copy(
      next.content.replaceChild(next.children.indexOf(matches[0]), block),
    );
  }
  // A top-level empty line may disappear altogether. Follow its next neighbour.
  if (doc.childCount === 1 || blanks(next) >= blanks(doc)) return next;
  const index = $head.index(0);
  const following = doc.maybeChild(index + 1);
  const anchor = following
    ? next.children.findIndex((child) => child.eq(following))
    : next.childCount;
  const content = [...next.children];
  content.splice(anchor < 0 ? index : anchor, 0, line);
  return next.copy(Fragment.from(content));
}

/** Keep unchanged blocks between edits out of the replacement, so the
 * selection and undo steps there map across the transaction. */
export function applyBlocks(tr: Transaction, next: Node) {
  const keys = (node: Node) =>
    node.children.map((child) => JSON.stringify(child.toJSON()));
  function patch(before: Node, after: Node, offset: number) {
    const ranges = changes(keys(before), keys(after));
    if (!ranges) return false;
    const positions: number[] = [];
    before.forEach((_, pos) => {
      positions.push(offset + pos);
    });
    positions.push(offset + before.content.size);
    // Work backwards so all positions are still in the old document.
    for (const { from, to, start, end } of ranges.reverse()) {
      if (to === from + 1 && end === start + 1) {
        const list = before.child(from);
        const updated = after.child(start);
        if (
          list.type.isInGroup("list") &&
          list.sameMarkup(updated) &&
          patch(list, updated, positions[from] + 1)
        )
          continue;
        // For a single changed paragraph keep the finer inline diff.
        if (!offset && ranges.length === 1) return false;
      }
      tr.replaceWith(
        positions[from],
        positions[to],
        after.children.slice(start, end),
      );
    }
    return true;
  }
  return patch(tr.doc, next, 0);
}
