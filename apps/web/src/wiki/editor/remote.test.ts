import { getSchema } from "@tiptap/core";
import { history, undo } from "@tiptap/pm/history";
import {
  AllSelection,
  EditorState,
  NodeSelection,
  TextSelection,
} from "@tiptap/pm/state";
import { expect, it } from "vitest";
import {
  documentExtensions,
  parseMarkdown,
  serializeMarkdown,
  writeBack,
} from "./extensions";
import { applyBlocks, remoteTransaction } from "./remote";

const schema = getSchema(documentExtensions());
const doc = (text: string) => schema.nodeFromJSON(parseMarkdown(text));

it("applies changes from inside details across a different run of blank lines", () => {
  const original =
    "Top\n\n<details>\n<summary>S</summary>\n\none\n\ntwo\n\n</details>\n\nWay\n\n&nbsp;\n\n&nbsp;\n\nfern\n\nEnd";
  const before = doc(original);
  const next = doc(
    original.replace("two", "two river\n\nriver2").replace("&nbsp;\n\n", ""),
  );
  const state = EditorState.create({
    doc: before,
    selection: TextSelection.create(before, before.content.size - 6),
  });
  for (const focused of [false, true]) {
    const tr = remoteTransaction(state, next, focused, original);
    expect(tr?.doc.eq(next)).toBe(true);
    expect(tr?.selection.$head.parent.textContent).toBe("fern");
  }
});

it.each(["all", "---", "![Map](/map.png)"])(
  "updates readers with %s selected",
  (selected) => {
    const original = `Top\n\n${selected}\n\nEnd`;
    const before = doc(original);
    const next = doc(original.replace("Top", "New top"));
    const selection =
      selected === "all"
        ? new AllSelection(before)
        : NodeSelection.create(before, before.child(0).nodeSize);
    const state = EditorState.create({ doc: before, selection });
    const tr = remoteTransaction(state, next, true, original);
    expect(tr?.doc.eq(next)).toBe(true);
    expect(tr?.selection).toBeInstanceOf(selection.constructor);
    expect(
      tr?.selection
        .content()
        .content.eq(
          selected === "all" ? next.content : selection.content().content,
        ),
    ).toBe(true);
  },
);

it("keeps paragraph edges mapped when a separate blank disappears", () => {
  const original = "Top\n\nMiddle\n\nEnd\n\n&nbsp;";
  const state = EditorState.create({ doc: doc(original) });
  const next = doc("Top\n\nMiddle!\n\nEnd");
  const tr = remoteTransaction(state, next, true, original);
  expect(tr?.mapping.mapResult(5).deleted).toBe(false);
  expect(tr?.mapping.mapResult(13, -1).deleted).toBe(false);
  expect(tr?.doc.eq(next)).toBe(true);
});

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

it("waits when the empty paragraph at the end has lost its neighbour", () => {
  const before = doc("first\n\nsecond\n\nlast");
  let state = EditorState.create({ doc: before });
  const end = before.content.size;
  state = state.apply(state.tr.insert(end, schema.nodes.paragraph.create()));
  state = state.apply(
    state.tr.setSelection(TextSelection.create(state.doc, end + 1)),
  );
  expect(
    remoteTransaction(state, doc("changed\n\nsecond\n\nend"), true),
  ).toBeNull();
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
  const tr = remoteTransaction(state, doc(incoming), true);
  if (tr) state = state.apply(tr);
  state = state.apply(state.tr.insertText("typed"));
  if (!tr) {
    const updated = writeBack(
      original,
      state.doc.toJSON(),
      serializeMarkdown(doc(original).toJSON()),
    )
      .replace("Top", "Top!")
      .replace("End", "End!");
    const retry = remoteTransaction(state, doc(updated), true);
    expect(retry).not.toBeNull();
    if (retry) state = state.apply(retry);
  }
  expect(state.doc.eq(expected)).toBe(true);
});

it("follows both ends of a backwards selection across a list edit", () => {
  const before = doc("- first\n- middle\n- last");
  let state = EditorState.create({ doc: before });
  const positions: number[] = [];
  before.descendants((node, pos) => {
    if (node.isText) positions.push(pos);
  });
  state = state.apply(
    state.tr
      .insertText(" ", positions[2] + 4)
      .insertText(" ", positions[1] + 6),
  );
  state = state.apply(
    state.tr.setSelection(
      TextSelection.create(state.doc, positions[2] + 6, positions[1] + 7),
    ),
  );
  const tr = remoteTransaction(
    state,
    doc("- first edited\n- middle\n- last"),
    true,
  );
  expect(tr?.selection.anchor).toBeGreaterThan(tr?.selection.head ?? 0);
  expect(tr?.selection.$anchor.parent.textContent).toBe("last ");
  expect(tr?.selection.$anchor.parentOffset).toBe(5);
  expect(tr?.selection.$head.parent.textContent).toBe("middle ");
  expect(tr?.selection.$head.parentOffset).toBe(7);
  expect(
    remoteTransaction(state, doc("- first\n- middle\n- changed"), true),
  ).toBeNull();
});

it("requires the same occurrence and kind of line", () => {
  const before = doc("same\n\nother\n\nsame");
  const state = EditorState.create({
    doc: before,
    selection: TextSelection.create(before, before.content.size - 1),
  });
  const tr = remoteTransaction(
    state,
    doc("same\n\nnew\n\nother\n\nsame"),
    true,
  );
  expect(tr?.selection.$head.index(0)).toBe(3);
  for (const next of [
    "same\n\nother",
    "same\n\nother\n\n- same",
    "same\n\nother\n\nsame\n\nsame",
    "same\n\nother\n\n**same**",
  ])
    expect(remoteTransaction(state, doc(next), true)).toBeNull();
});

it.each([
  ["One\n\nLonger text\n\nThree", "Longer text", 3],
  ["One\n\nX\n\nThree", "X", 1],
  ["One\n\nThree", "Three", 0],
  ["One", "One", 3],
  ["One\n\n**Two**\n\nThree", "Two", 3],
] as const)(
  "lets a reader follow a replacement or deletion in %s",
  (incoming, text, offset) => {
    const original = "One\n\nTwo\n\nThree";
    const before = doc(original);
    const state = EditorState.create({
      doc: before,
      selection: TextSelection.create(before, 9),
    });
    const tr = remoteTransaction(state, doc(incoming), true, original);
    expect(tr?.doc.eq(doc(incoming))).toBe(true);
    expect(tr?.selection.$head.parent.textContent).toBe(text);
    expect(tr?.selection.$head.parentOffset).toBe(offset);
  },
);

it("follows a reader's line with a local edit elsewhere, but protects a newly opened line", () => {
  const original = "One\n\nTwo\n\nThree";
  const before = doc(original);
  let state = EditorState.create({
    doc: before,
    selection: TextSelection.create(before, 9),
  });
  state = state.apply(state.tr.insertText("!", 2));
  const incoming = doc("O!ne\n\nTwo changed\n\nThree");
  expect(
    remoteTransaction(state, incoming, true, original)?.selection.$head.parent
      .textContent,
  ).toBe("Two changed");
  state = state.apply(state.tr.split(state.selection.head));
  expect(remoteTransaction(state, incoming, true, original)).toBeNull();
});

it("follows a reader's paragraph when unrelated empty lines collapse", () => {
  const original = "First\n\n&nbsp;\n\nSecond\n\nThird\n\n&nbsp;";
  const before = doc(original);
  const state = EditorState.create({
    doc: before,
    selection: TextSelection.create(before, 16),
  });
  expect(state.selection.$head.parent.textContent).toBe("Second");
  const next = doc("First\n\nSecond edited\n\nThird\n\n&nbsp;");
  const tr = remoteTransaction(state, next, true, original);
  expect(tr?.selection.$head.parent.textContent).toBe("Second edited");
  expect(tr?.selection.$head.parentOffset).toBe(
    state.selection.$head.parentOffset,
  );
});

it("lets a reader follow a space and the next word", () => {
  const before = doc("Mid");
  const reader = EditorState.create({
    doc: before,
    selection: TextSelection.atEnd(before),
  });
  const space = remoteTransaction(reader, doc("Mid "), true, "Mid");
  expect(space?.doc.eq(doc("Mid "))).toBe(true);
  if (!space) return;
  const word = remoteTransaction(
    reader.apply(space),
    doc("Mid word"),
    true,
    "Mid ",
  );
  expect(word?.doc.eq(doc("Mid word"))).toBe(true);
  expect(word?.selection.$head.parentOffset).toBe(3);
});
