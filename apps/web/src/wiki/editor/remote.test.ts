import { getSchema } from "@tiptap/core";
import { history, undo } from "@tiptap/pm/history";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import {
  documentExtensions,
  parseMarkdown,
  serializeMarkdown,
} from "./extensions";
import { applyBlocks, keepTypingLine } from "./remote";

const schema = getSchema(documentExtensions());
const doc = (text: string) => schema.nodeFromJSON(parseMarkdown(text));

it.each([
  ["first\n\nmiddle\n\nlast", "first changed\n\nmiddle\n\nnew last"],
  ["- first\n- middle\n- last", "- first changed\n- middle\n- new last"],
])(
  "preserves a selection and local undo between edits in %s",
  (before, after) => {
    let state = EditorState.create({ doc: doc(before), plugins: [history()] });
    let at = 0;
    state.doc.descendants((node, pos) => {
      if (node.text === "middle") at = pos + 3;
    });
    state = state.apply(state.tr.insertText("local", at));
    state = state.apply(
      state.tr.setSelection(TextSelection.create(state.doc, at + 5, at)),
    );
    const tr = state.tr;
    expect(applyBlocks(tr, doc(after.replace("middle", "midlocaldle")))).toBe(
      true,
    );
    state = state.apply(tr.setMeta("addToHistory", false));
    expect(
      state.doc.textBetween(state.selection.from, state.selection.to),
    ).toBe("local");
    expect(state.selection.anchor).toBeGreaterThan(state.selection.head);
    expect(
      undo(state, (change) => {
        state = state.apply(change);
      }),
    ).toBe(true);
    expect(state.doc.eq(doc(after))).toBe(true);
  },
);

it("keeps an empty paragraph open while an earlier paragraph changes", () => {
  const before = doc("first\n\nsecond\n\nlast");
  let state = EditorState.create({ doc: before });
  const end = before.content.size;
  state = state.apply(state.tr.insert(end, schema.nodes.paragraph.create()));
  state = state.apply(
    state.tr.setSelection(TextSelection.create(state.doc, end + 1)),
  );
  const tr = state.tr;
  const next = keepTypingLine(state, doc("changed\n\nsecond\n\nend"));
  expect(next.childCount).toBe(4);
  expect(applyBlocks(tr, next)).toBe(true);
  state = state.apply(tr);
  expect(
    state.tr
      .insertText("continued")
      .doc.eq(doc("changed\n\nsecond\n\nend\n\ncontinued")),
  ).toBe(true);
});

it.each([
  ["callout", "> [!TIP]\n> Mid"],
  ["nested item", "- a\n  - Mid"],
  ["details", "<details>\n<summary>S</summary>\n\nMid\n\n</details>"],
  ["empty heading", "Mid"],
  ["Shift+Enter", "Mid"],
  ["another empty paragraph", "&nbsp;\n\nMid"],
])("continues typing in the same block after Enter: %s", (kind, middle) => {
  const original = `Top\n\n${middle}\n\nEnd`;
  let state = EditorState.create({ doc: doc(original) });
  let end = 0;
  state.doc.descendants((node, pos) => {
    if (node.text === "Mid") end = pos + node.nodeSize;
  });
  const enter = state.tr.setSelection(TextSelection.create(state.doc, end));
  if (kind === "Shift+Enter")
    enter.replaceSelectionWith(schema.nodes.hardBreak.create());
  else {
    enter.split(end, kind === "nested item" ? 2 : 1);
    if (kind === "empty heading")
      enter.setBlockType(
        enter.selection.head,
        enter.selection.head,
        schema.nodes.heading,
        { level: 2 },
      );
  }
  state = state.apply(enter);
  const expected = state.tr
    .insertText("!", state.doc.content.size - 1)
    .insertText("typed")
    .insertText("!", 4).doc;
  const local = serializeMarkdown(state.doc.toJSON());
  const incoming = (
    local === serializeMarkdown(doc(original).toJSON()) ? original : local
  )
    .replace("Top", "Top!")
    .replace("End", "End!");
  const next = keepTypingLine(state, doc(incoming));
  const tr = state.tr;
  expect(applyBlocks(tr, next)).toBe(true);
  expect(state.apply(tr).tr.insertText("typed").doc.eq(expected)).toBe(true);
});
