import { getSchema } from "@tiptap/core";
import { history, undo } from "@tiptap/pm/history";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions, parseMarkdown } from "./extensions";
import { applyBlocks } from "./remote";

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
