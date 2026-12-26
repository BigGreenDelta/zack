import type { Node, ResolvedPos } from "@tiptap/pm/model";
import {
  type EditorState,
  TextSelection,
  type Transaction,
} from "@tiptap/pm/state";
import { changes } from "@zack/core/merge-markdown";
import { parseMarkdown } from "./extensions";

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
function locate(before: Lines, after: Lines, i: number) {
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

type Lines = ReturnType<typeof lines>;

// Readers follow a replacement at their old offset. A deletion puts the
// cursor at the start of the next line, or at the end of the document.
function replacement(before: Lines, after: Lines, i: number, offset: number) {
  // A reader can also follow a paragraph that changed its enclosing kind.
  const keys = (list: Lines) =>
    list.map((line) => line.node.textContent || line.key);
  let ranges = changes(keys(before), keys(after));
  if (!ranges && !before[i].empty && after.some((line) => !line.empty)) {
    // Placeholder counts can differ between the screen and Markdown.
    const current = before[i];
    before = before.filter((line) => !line.empty);
    after = after.filter((line) => !line.empty);
    i = before.indexOf(current);
    ranges = changes(keys(before), keys(after));
  }
  let index = i;
  for (const { from, to, start, end } of ranges ?? []) {
    if (i < from) break;
    if (i < to) {
      if (start === end) {
        index = start;
        offset = start < after.length ? 0 : Infinity;
      } else index = Math.min(start + i - from, end - 1);
      break;
    }
    index = end + i - to;
  }
  const line = after[Math.min(index, after.length - 1)];
  if (!line?.node.isTextblock) return line?.pos ?? 0;
  return line.pos + 1 + Math.min(offset, line.node.content.size);
}

const trim = (line: Node) =>
  line.content.cut(
    0,
    line.content.size - (line.lastChild?.text?.match(/ +$/)?.[0].length ?? 0),
  );

// A saved list item can read back without its trailing space.
export const sameLine = (a: Node, b: Node) =>
  a.sameMarkup(b) && trim(a).eq(trim(b));

function follow(
  state: EditorState,
  next: Node,
  original?: string,
  parse = parseMarkdown,
) {
  const before = lines(state.doc);
  const after = lines(next);
  let agreed: Lines | undefined;
  let shift = 0;
  let previous = -1;
  function endpoint(pos: ResolvedPos) {
    const i = before.findIndex((line) => line.pos === pos.before());
    const j = locate(before, after, i);
    const target = j === null ? null : after[j];
    // A reader follows even a whitespace-only edit. Only restore the
    // screen's whitespace if this writer changed the line.
    if (original !== undefined && !target?.node.eq(pos.parent)) {
      agreed ??= lines(state.schema.nodeFromJSON(parse(original)));
      const old = locate(before, agreed, i);
      if (old !== null && sameLine(agreed[old].node, pos.parent))
        return replacement(before, after, i, pos.parentOffset) + shift;
    }
    if (target && target.pos > previous && sameLine(target.node, pos.parent)) {
      const start = target.pos + shift;
      previous = target.pos;
      if (!target.node.eq(pos.parent)) {
        next = next.replace(
          start,
          start + target.node.nodeSize,
          state.doc.slice(pos.before(), pos.after()),
        );
        shift += pos.parent.nodeSize - target.node.nodeSize;
      }
      return start + 1 + pos.parentOffset;
    }

    return null;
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
  const to = $from.sameParent($to)
    ? Math.min(from + $to.pos - $from.pos, next.resolve(from).end())
    : endpoint($to);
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
  original?: string,
  parse = parseMarkdown,
) {
  let tr = state.tr;
  if (state.doc.eq(parsed)) return tr;
  const selection = focused ? follow(state, parsed, original, parse) : null;
  // Let ProseMirror map a reader's node or whole-document selection.
  if (
    focused &&
    !selection &&
    (state.selection instanceof TextSelection || original === undefined)
  )
    return null;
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
  if (!tr.doc.eq(next)) {
    // An open slice crossing a details boundary may not fit. Replace
    // complete top-level blocks, leaving the matching edges mapped.
    tr = state.tr;
    let from = 0;
    let to = current.content.size;
    let first = 0;
    let a = current.childCount;
    let b = next.childCount;
    while (first < a && first < b && current.child(first).eq(next.child(first)))
      from += current.child(first++).nodeSize;
    while (
      a > first &&
      b > first &&
      current.child(a - 1).eq(next.child(b - 1))
    ) {
      to -= current.child(--a).nodeSize;
      b--;
    }
    tr.replaceWith(from, to, next.children.slice(first, b));
    if (!tr.doc.eq(next)) return null;
  }
  if (selection) {
    tr.setSelection(
      TextSelection.between(
        tr.doc.resolve(selection.anchor),
        tr.doc.resolve(selection.head),
      ),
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
    // A discard can trim adjacent paragraphs. A save can trim a list's
    // last space while extending the next paragraph. Keep each block's
    // edges mapped if only the endings changed in the same slots.
    const edits = ranges.flatMap((range) => {
      const { from, to, start, end } = range;
      if (offset || to - from < 2 || to - from !== end - start) return [range];
      const blocks = after.children.slice(start, end);
      const aligned = blocks.every((node, i) => {
        const old = before.child(from + i);
        const a = old.textContent;
        const b = node.textContent;
        return (
          old.sameMarkup(node) && a && b && (a.startsWith(b) || b.startsWith(a))
        );
      });
      return aligned
        ? blocks.map((_, i) => ({
            from: from + i,
            to: from + i + 1,
            start: start + i,
            end: start + i + 1,
          }))
        : [range];
    });
    // Work backwards so all positions are still in the old document.
    for (const { from, to, start, end } of edits.reverse()) {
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
        if (!offset && edits.length === 1) return false;
        // Another edit (even just a disappearing blank line) must not
        // replace the block edges used to map a reader's lock, including
        // when the block is a table and the writer is inside a cell.
        if (!list.isLeaf && list.sameMarkup(updated)) {
          tr.replaceWith(
            positions[from] + 1,
            positions[to] - 1,
            updated.content,
          );
          continue;
        }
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
