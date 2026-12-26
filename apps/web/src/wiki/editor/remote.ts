import type { Node, ResolvedPos } from "@tiptap/pm/model";
import {
  type EditorState,
  TextSelection,
  type Transaction,
} from "@tiptap/pm/state";
import { changes } from "@zack/core/merge-markdown";

function lines(doc: Node) {
  const result: { node: Node; pos: number; key: string; empty: boolean }[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock && !node.isLeaf) return true;
    const parent = doc.resolve(pos);
    let kind = node.type.name;
    for (let d = parent.depth; d; d--)
      kind = `${parent.node(d).type.name}/${kind}`;
    const text = node
      .textBetween(0, node.content.size, "", "\n")
      .replace(/ +$/, "");
    result.push({
      node,
      pos,
      key: `${kind}:${text}`,
      empty: node.isTextblock && !text,
    });
    return false;
  });
  return result;
}

/** Match the same occurrence, including its enclosing list/quote/etc.
 * A blank only has an identity within the same run between the same neighbours. */
function follow(state: EditorState, next: Node) {
  const before = lines(state.doc);
  const after = lines(next);
  function occurrence(i: number) {
    if (i < 0) return -1;
    if (i === before.length) return after.length;
    const matches = (line: (typeof before)[number]) =>
      line.key === before[i].key;
    const old = before.filter(matches);
    const found = after.filter(matches);
    return old.length === found.length
      ? after.indexOf(found[old.indexOf(before[i])])
      : null;
  }
  function locate(i: number) {
    if (!before[i].empty) return occurrence(i);
    let left = i - 1;
    let right = i + 1;
    while (before[left]?.empty) left--;
    while (before[right]?.empty) right++;
    const start = occurrence(left);
    const end = occurrence(right);
    if (start === null || end === null || end - start !== right - left)
      return null;
    for (let k = 1; k < right - left; k++)
      if (before[left + k].key !== after[start + k].key) return null;
    return start + i - left;
  }

  let shift = 0;
  let previous = -1;
  function endpoint(pos: ResolvedPos) {
    const i = before.findIndex((line) => line.pos === pos.before());
    const j = locate(i);
    if (j === null || j <= previous) return null;
    previous = j;
    const { node, pos: at } = after[j];
    const start = at + shift;
    // Only restore space lost to Markdown. Never overwrite an incoming
    // formatting change or an inline object that happens to have no text.
    const trim = (line: Node) =>
      line.content.cut(
        0,
        line.content.size -
          (line.lastChild?.text?.match(/ +$/)?.[0].length ?? 0),
      );
    if (!node.eq(pos.parent)) {
      if (!node.sameMarkup(pos.parent) || !trim(node).eq(trim(pos.parent)))
        return null;
      next = next.replace(
        start,
        start + node.nodeSize,
        state.doc.slice(pos.before(), pos.after()),
      );
      shift += pos.parent.nodeSize - node.nodeSize;
    }
    return start + 1 + pos.parentOffset;
  }
  const { $from, $to, anchor, head } = state.selection;
  if (
    !(state.selection instanceof TextSelection) ||
    !$from.parent.isTextblock ||
    !$to.parent.isTextblock
  )
    return null;
  const from = endpoint($from);
  if (from === null) return null;
  const to = $from.sameParent($to) ? from + $to.pos - $from.pos : endpoint($to);
  if (to === null || to < from) return null;
  return {
    next,
    anchor: anchor <= head ? from : to,
    head: anchor <= head ? to : from,
  };
}

/** null means leave the screen alone until the selection can be located. */
export function remoteTransaction(
  state: EditorState,
  parsed: Node,
  focused: boolean,
) {
  const tr = state.tr;
  if (state.doc.eq(parsed)) return tr;
  const selection = focused ? follow(state, parsed) : null;
  if (focused && !selection) return null;
  const next = selection?.next ?? parsed;
  const current = state.doc;
  const start = current.content.findDiffStart(next.content);
  if (start === null) return tr;
  const end = current.content.findDiffEnd(next.content);
  let endA = end?.a ?? current.content.size;
  let endB = end?.b ?? next.content.size;
  const overlap = start - Math.min(endA, endB);
  if (overlap > 0) {
    endA += overlap;
    endB += overlap;
  }
  if (!applyBlocks(tr, next)) tr.replace(start, endA, next.slice(start, endB));
  if (!tr.doc.eq(next)) return null;
  if (selection) {
    tr.setSelection(
      TextSelection.create(tr.doc, selection.anchor, selection.head),
    );
    if (state.storedMarks) tr.setStoredMarks(state.storedMarks);
  }
  return tr
    .setMeta("addToHistory", false)
    .setMeta("preventUpdate", true)
    .setMeta("remoteText", true);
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
