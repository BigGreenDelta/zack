import { Editor } from "@tiptap/core";
import { joinBackward } from "@tiptap/pm/commands";
import { NodeSelection } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { blockTypes } from "../wiki/editor/blocks";
import { commentExtensions } from "./comment";
import { descriptionBody } from "./description";
import { storedDocument } from "./document";

function edit(source: string, change: (editor: Editor, at: number) => void) {
  const editor = new Editor({
    element: null,
    extensions: commentExtensions(),
    content: storedDocument(source),
  });
  try {
    const { doc } = editor.state;
    let at = 0;
    doc.descendants((node, pos) => {
      if (node.text === "Target") at = pos;
    });
    expect(at).toBeGreaterThan(0);
    editor.commands.setTextSelection(at);
    change(editor, at);
    const next = editor.state.doc;
    next.check();
    expect(next.eq(doc)).toBe(false);
    const saved = descriptionBody(source, next);
    expect(
      editor.schema.nodeFromJSON(storedDocument(saved)).eq(next),
      saved,
    ).toBe(true);
    expect(descriptionBody(saved, next)).toBe(saved);
    return saved;
  } finally {
    editor.destroy();
  }
}

for (const sign of ["*", "+", "-", "1.", "3)", "* [ ]", "- [ ]"]) {
  const list = [
    "* _Parent_",
    "    * A &amp; B",
    "    * Before",
    "    * Target",
    "    * _After_",
    "* Last &amp; more",
  ].map((line) => line.replace("*", sign));
  it.each(["Enter", "Backspace", "Tab", "Shift+Tab", "selection", "kind"])(
    `keeps untouched lines after %s in a nested ${sign} list`,
    (action) => {
      const saved = edit(list.join("\r\n"), (editor, at) => {
        const type = editor.state.selection.$from.node(-1).type.name;
        switch (action) {
          case "Enter":
            editor.commands.setTextSelection(at + 3);
            editor.commands.splitListItem(type);
            break;
          case "Backspace":
            joinBackward(editor.state, (tr) => editor.view.dispatch(tr));
            break;
          case "Tab":
            editor.commands.sinkListItem(type);
            break;
          case "Shift+Tab":
            editor.commands.liftListItem(type);
            break;
          case "selection":
            editor.commands.deleteRange({ from: at - 7, to: at + 3 });
            break;
          case "kind":
            if (sign.includes("[")) editor.commands.toggleOrderedList();
            else editor.commands.toggleTaskList();
            break;
        }
      });
      const lines = saved.split("\r\n");
      expect(lines[0]).toBe(list[0]);
      expect(lines.at(-1)).toBe(list.at(-1));
      if (action === "kind") {
        expect(lines[1]).toContain("A &amp; B");
        expect(lines.at(-2)).toContain("_After_");
      } else {
        expect(lines[1]).toBe(list[1]);
        expect(lines.at(-2)).toBe(list[4]);
      }
    },
  );
}

it.each([
  [
    "* _Left_\n* Target\n+ Right\n+  A &amp; B",
    "* _Left_\n* Tarht\n*  A &amp; B",
  ],
  [
    "1) _Left_\n2) Target\n1. Right\n2.  A &amp; B",
    "1) _Left_\n2) Tarht\n2)  A &amp; B",
  ],
  [
    "* [X] _Left_\n* [ ] Target\n- [ ] Right\n- [X] A &amp; B",
    "* [X] _Left_\n* [ ] Tarht\n* [X] A &amp; B",
  ],
])(
  "takes items from both lists on a selection across %j",
  (source, expected) => {
    const saved = edit(source, (editor, at) => {
      let end = 0;
      editor.state.doc.descendants((node, pos) => {
        if (node.text === "Right") end = pos;
      });
      editor.commands.deleteRange({ from: at + 3, to: end + 3 });
    });
    expect(saved).toBe(expected);
  },
);

it("changes a paragraph to a heading and back between lists", () => {
  const source = "* A &amp; B\n\nTarget\n\n+ [X] _Keep_";
  const change = (id: string) => (editor: Editor) =>
    blockTypes
      .find((type) => type.id === id)
      ?.apply(editor.chain())
      .run();
  const heading = edit(source, change("h2"));
  expect(heading).toBe(source.replace("Target", "## Target"));
  expect(edit(heading, change("paragraph"))).toBe(source);
});

it("keeps source with blocks moved using the handle's node selection", () => {
  const list = "* Target\n* A &amp; B";
  const heading = "##  _Heading_";
  const paragraph = "_Paragraph_ &amp; more";
  const saved = edit([list, heading, paragraph].join("\n"), (editor) => {
    const { doc, tr } = editor.state;
    const selection = NodeSelection.create(doc, 0);
    tr.setSelection(selection).deleteSelection();
    tr.replace(tr.doc.content.size, tr.doc.content.size, selection.content());
    editor.view.dispatch(tr);
  });
  expect(saved).toBe([heading, paragraph, list].join("\n"));
});

it.each([
  "* _Parent_\n    + Nested &amp; more\n        * [ ] Target\n        * [X] _Keep_\n    + _Last_\n* End",
  "* Target\n* Example\n  ```\n  - a marker inside code\n  ```\n* _Last_",
  "* _Root_\r\n* Target\r\n* _Keep_\n* End &amp; more",
  "* _Same_\n* Target\n* *Same*",
])("splits an item without changing the surrounding source in %j", (source) => {
  const saved = edit(source, (editor, at) => {
    editor.commands.setTextSelection(at + 3);
    editor.commands.splitListItem(editor.state.selection.$from.node(-1).type);
  });
  const marker = source
    .split(/\r?\n/)
    .find((line) => line.endsWith("Target"))
    ?.slice(0, -6);
  const eol = source.includes("\r\n") ? "\r\n" : "\n";
  expect(saved).toBe(source.replace("Target", `Tar${eol}${marker}get`));
});

it("keeps the checked copy when an unchecked item has the same label", () => {
  const source = "* [ ] _Same_\n* [ ] Target\n* [X] *Same*";
  const saved = edit(source, (editor) => {
    editor.commands.deleteRange({
      from: 1,
      to: 1 + editor.state.doc.child(0).child(0).nodeSize,
    });
  });
  expect(saved).toBe("* [ ] Target\n* [X] *Same*");
});
