import { getSchema } from "@tiptap/core";
import type { Node } from "@tiptap/pm/model";
import { liftListItem } from "@tiptap/pm/schema-list";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { mergeMarkdown } from "@zack/core/merge-markdown";
import { expect, it } from "vitest";
import {
  documentExtensions,
  parseMarkdown,
  serializeMarkdown,
  writeBack,
} from "./extensions";
import { remoteTransaction } from "./remote";

const schema = getSchema(documentExtensions());
const doc = (t: string) => schema.nodeFromJSON(parseMarkdown(t));
const path = (s: EditorState) => {
  const { $head } = s.selection;
  const r = [];
  for (let d = 1; d <= $head.depth; d++) r.push($head.node(d).type.name);
  return r.join(">");
};
const middles: Record<string, string> = {
  para: "Mid",
  callout: "> [!TIP]\n> Mid",
  quote: "> Mid",
  list: "- a\n- Mid\n- c",
  listend: "- a\n- Mid",
  nested: "- a\n  - Mid\n- c",
  nested3: "- a\n  - b\n    - Mid",
  ordered: "1. a\n2. Mid\n3. c",
  task: "- [ ] a\n- [ ] Mid",
  tasknested: "- [ ] a\n  - [ ] Mid",
  details: "<details>\n<summary>S</summary>\n\nMid\n\n</details>",
  detailslist: "<details>\n<summary>S</summary>\n\n- a\n- Mid\n\n</details>",
  table: "| a | b |\n| --- | --- |\n| Mid | 2 |",
  code: "```js\nMid\n```",
  heading: "## Mid",
  calloutlist: "> [!NOTE]\n> - a\n> - Mid",
};
const remotes: Record<string, (s: string) => string> = {
  top: (s) => s.replace("Top", "Top!"),
  end: (s) => s.replace("End", "End!"),
  both: (s) => s.replace("Top", "Top!").replace("End", "End!"),
  delTop: (s) => s.replace("Top\n\n", ""),
  delEnd: (s) => s.replace(/\n\nEnd$/, ""),
  delWay: (s) => s.replace("Way\n\n", ""),
  insBefore: (s) => s.replace("Way", "Way\n\nNew"),
  insAfter: (s) => s.replace("End", "New\n\nEnd"),
  blankTop: (s) => s.replace("Way", "Way\n\n&nbsp;"),
  blankEnd: (s) => s.replace("End", "End\n\n&nbsp;\n\nmore"),
  blankAfter: (s) => s.replace("End", "&nbsp;\n\nEnd"),
  sameList: (s) => s.replace(/(- a|1\. a|- \[ \] a)/, "$1!"),
  addList: (s) => s.replace(/(- a|1\. a|- \[ \] a)/, "- z\n$1"),
  callTop: (s) => s.replace("Top", "> [!TIP]\n> Top"),
};

function cursor(document: Node) {
  let at = 0;
  document.descendants((node, pos) => {
    if (node.text?.startsWith("Mid")) at = pos + node.nodeSize;
  });
  return EditorState.create({
    doc: document,
    selection: TextSelection.create(document, at),
  });
}

function press(state: EditorState, action: string) {
  const { $head } = state.selection;
  if ($head.parent.type.spec.code)
    return state.apply(state.tr.insertText("\n"));
  if (action === "shift")
    return state.apply(
      state.tr.replaceSelectionWith(schema.nodes.hardBreak.create()),
    );
  const item = $head.depth > 1 && $head.node(-1).type.name.endsWith("Item");
  if (item && !$head.parent.content.size) {
    liftListItem($head.node(-1).type)(state, (tr) => {
      state = state.apply(tr);
    });
    return state;
  }
  return state.apply(state.tr.split($head.pos, item ? 2 : 1));
}

function* edits(reader: EditorState) {
  for (const typed of ["", " x", " "]) {
    const state = typed ? reader.apply(reader.tr.insertText(typed)) : reader;
    const enter = press(state, "enter");
    yield { typed, action: "none", state };
    yield { typed, action: "enter", state: enter };
    yield { typed, action: "twice", state: press(enter, "enter") };
    yield { typed, action: "shift", state: press(state, "shift") };
  }
}

// The two insertions may share a boundary. Check each word exactly once
// independently of which side got there first.
const words = (s: string) =>
  s
    .match(/Top!?|Way|Mid|End!?|typed|New|more|a!|z| x/g)
    ?.sort()
    .join(" ");

function exercise(kind: string, original: string) {
  const cache = new Map<string, Node>();
  function read(md: string) {
    let node = cache.get(md);
    if (!node) {
      node = doc(md);
      cache.set(md, node);
    }
    return node;
  }
  const reader = cursor(read(original));
  // A cursor on someone else's changing line follows their replacement.
  for (const text of ["Mid grows", "M"]) {
    const next = read(original.replace("Mid", text));
    const tr = remoteTransaction(reader, next, true, original);
    expect(tr?.doc.eq(next)).toBe(true);
    expect(tr?.selection.$head.parent.textContent).toBe(text);
    expect(tr?.selection.$head.parentOffset).toBe(Math.min(3, text.length));
  }
  const normalized = serializeMarkdown(reader.doc.toJSON());
  let count = 0;
  for (const { typed, action, state } of edits(reader)) {
    // Share the immutable keystrokes and conversions across remote edits.
    const continued = state.apply(state.tr.insertText("typed"));
    const raw = serializeMarkdown(state.doc.toJSON());
    const local =
      raw === normalized
        ? original
        : original === normalized
          ? raw
          : writeBack(original, state.doc.toJSON(), normalized);
    const expected = continued.selection.$head;
    const line = path(continued);
    for (const saved of [false, true]) {
      const base = saved ? local : original;
      const prior = saved ? raw : normalized;
      const full =
        prior === base
          ? serializeMarkdown(continued.doc.toJSON())
          : writeBack(base, continued.doc.toJSON(), prior);
      for (const [edit, change] of Object.entries(remotes)) {
        const remote = change(base);
        if (remote === base) continue;
        count++;
        let merged = mergeMarkdown(base, local, remote);
        const active = state.selection.$head.parent;
        const open =
          (action !== "none" && !active.content.size) ||
          active.lastChild?.text?.endsWith(" ");
        let tr =
          merged === null
            ? null
            : remoteTransaction(
                state,
                read(merged),
                true,
                open ? undefined : base,
              );
        let after = tr ? state.apply(tr) : state;
        after = after.apply(after.tr.insertText("typed"));
        if (!tr && merged !== null) {
          merged = mergeMarkdown(base, full, remote);
          tr =
            merged === null
              ? null
              : remoteTransaction(after, read(merged), true, base);
          if (tr) after = after.apply(tr);
        }
        const scene = () =>
          JSON.stringify({
            kind,
            original,
            typed,
            action,
            saved,
            edit,
            remote,
            merged,
            screen: after.doc.toString(),
          });
        const actual = after.selection.$head;
        // A reader follows the text even when a marker changes its container.
        const passive =
          base === local &&
          action === "none" &&
          (path(after) === line || path(cursor(read(remote))) === path(after));
        if (
          (!passive && path(after) !== line) ||
          !actual.parent.eq(expected.parent) ||
          actual.parentOffset !== expected.parentOffset
        )
          throw new Error(`Misplaced typing: ${scene()}`);
        if (merged === null) {
          // Nested text belongs to its top-level item. A callout is atomic.
          const overlap =
            (edit === "sameList" && kind.includes("nested")) ||
            (kind === "calloutlist" &&
              (edit === "sameList" || edit === "addList"));
          if (!overlap) throw new Error(`False conflict: ${scene()}`);
        } else if (
          words(tr ? after.doc.textContent : merged) !== words(change(full))
        ) {
          throw new Error(`Lost or duplicated text: ${scene()}`);
        }
      }
    }
  }
  return count;
}

it("keeps both writers' words in their own blocks before and after autosave", () => {
  let count = 0;
  for (const [kind, middle] of Object.entries(middles)) {
    for (const blank of ["", "&nbsp;\n\n"])
      count += exercise(kind, `Top\n\n${blank}Way\n\n${middle}\n\nEnd`);
  }
  expect(count).toBe(10080);
}, 20000);
