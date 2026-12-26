import { getSchema } from "@tiptap/core";
import { liftListItem } from "@tiptap/pm/schema-list";
import { EditorState, TextSelection } from "@tiptap/pm/state";
import { mergeMarkdown } from "@zack/core/merge-markdown";
import { expect, it } from "vitest";
import { documentExtensions } from "../wiki/editor/extensions";
import { descriptionBody } from "./description";
import { storedDocument } from "./document";

const schema = getSchema(documentExtensions());
const read = (text: string) => schema.nodeFromJSON(storedDocument(text));

it.each([
  "**Bold** first\nChange me\nlast",
  "First\nChange me\n\n* [ ] Keep\n* an item\n\nLast",
  "Change me\n\n- [x] old\n- another\n\n  Use __init__.py",
  "A\nB\n\nChange me\n\n* __Keep__  \n* this\n",
  "Title\n---\n\nChange me\n\n   \n\n  Room 2*3*4\nend",
  "  __init__.py\r\n\r\nChange me\r\n\r\n`unmodified`  ",
  "* [ ] One\n* [X] Two\n\nChange me\n\n    at build:1",
  "Next\n# Heading\nChange me\n- one\n- two",
  "Next\n# Heading\nChange me\n- one\n- two\n\n* [ ] test\n* [X] Before\n\n   Room 2*3*4\n__init__.py\n\nLast",
  "Use [this][link]\n\nChange me\n\n[link]: https://example.org",
])("retains the original paragraphs of %j", (source) => {
  expect(descriptionBody(source, read(source))).toBe(source);
  const changed = source.replace("Change me", "New");
  expect(descriptionBody(source, read(changed))).toBe(changed);
});

it("does not write the editor's extra typing line or normalize a tick", () => {
  const source = "* [ ] One\n* [X] Two";
  const before = read(source);
  const withLine = before.copy(
    before.content.addToEnd(schema.nodes.paragraph.create()),
  );
  expect(descriptionBody(source, withLine)).toBe(source);
  expect(descriptionBody(source, read(source.replace("[ ]", "[x]")))).toBe(
    "* [x] One\n* [X] Two",
  );
});

it.each(["- one\n- two", "| A | B |\n| --- | --- |\n| 1 | 2 |", "> quote"])(
  "keeps typed text after %j outside the block",
  (source) => {
    const block = read(source);
    const doc = block.copy(block.content.addToEnd(read("Next").child(0)));
    const written = descriptionBody(source, doc);
    expect(read(written).lastChild?.type.name).toBe("paragraph");
    expect(read(written).lastChild?.textContent).toBe("Next");
  },
);

it.each([
  "- first\n- second",
  "1. first\n2. second",
  "> quote",
  "> [!NOTE]\n> note",
  "| A | B |\n| --- | --- |\n| one | two |",
])(
  "keeps typing in the gap after %j outside the block on two saves",
  (block) => {
    const source = `Steps:\n\n${block}\n\nMore text\nLast`;
    const doc = read(source);
    const at = doc.content.size - doc.child(doc.childCount - 1).nodeSize - 1;
    const next = EditorState.create({ doc }).tr.insertText("note", at).doc;
    const body = descriptionBody(source, next);
    expect(body).toBe(source.replace("More text", "note\nMore text"));
    expect(read(body).child(2).eq(doc.child(2))).toBe(true);
    expect(read(body).lastChild?.textContent).toBe("note\nMore text\nLast");
    expect(descriptionBody(body, next)).toBe(body);
  },
);

it.each([
  "First __init__\nSecond line\nThird",
  "First __init__  \r\nSecond line\r\nThird",
  "Do __init__\n\n- one\n\n\n- [ ] two\n\nLast",
  "Do __init__\n\n- [ ] Two\n  continued\n- bullet\n\nLast",
  "See ![shot](/api/files/example) here\n\nLast",
  "Do __init__\r\n\r\n* one\n* two\n\nLast",
  "3) Same\n4) Same",
])("changes only the last line in %j", (source) => {
  const doc = read(source);
  const edited = EditorState.create({ doc }).tr.insertText(
    "!",
    TextSelection.atEnd(doc).head,
  ).doc;
  const body = descriptionBody(source, edited);
  expect(body).toBe(`${source}!`);
  expect(read(body).eq(edited)).toBe(true);
  expect(descriptionBody(body, edited)).toBe(body);
});

it("keeps the first line after Enter and a second save", () => {
  const source = "Mail carol@example.test and set __name__ in Room 2*3*4";
  const doc = read(source);
  const end = doc.content.size - 1;
  const tr = EditorState.create({ doc })
    .tr.split(end)
    .insertText("more", end + 2);
  const first = descriptionBody(source, tr.doc);
  expect(first).toBe(`${source}\nmore`);
  const next = tr.insertText(" words", end + 6).doc;
  expect(descriptionBody(first, next)).toBe(`${first} words`);
  expect(descriptionBody(source, next)).toBe(`${first} words`);
});

it("inserts text beside an inline picture without moving it", () => {
  const source = "See ![shot](/api/files/example) here";
  const doc = read(source);
  const next = EditorState.create({ doc }).tr.insertText("Now ", 1).doc;
  const saved = descriptionBody(source, next);
  expect(saved).toBe(`Now ${source}`);
  expect(read(saved).eq(next)).toBe(true);
});

it("writes a divider below a paragraph as a divider", () => {
  const source = "Some text";
  const doc = read(source);
  const next = doc.copy(doc.content.append(read("***\nafter").content));
  const saved = descriptionBody(source, next);
  expect(saved).toBe("Some text\n***\nafter");
  expect(read(saved).eq(next)).toBe(true);
  expect(descriptionBody(saved, next)).toBe(saved);
});

it("keeps a toggle and its body editable after reopening", () => {
  const source =
    "First\n\n<details>\n<summary>Open</summary>\n\nInside\n\n</details>\n\nLast";
  const doc = read(source);
  doc.check();
  expect(doc.child(2).type.name).toBe("details");
  const next = read(source.replace("Inside", "Changed"));
  expect(descriptionBody(source, next)).toBe(
    source.replace("Inside", "Changed"),
  );
});

it("preserves other items when editing the displayed text of a bare link", () => {
  const source = "3) See https://example.org/file\n4) A &amp; B";
  const doc = read(source);
  let end = 0;
  doc.descendants((n, pos) => {
    if (n.text === "https://example.org/file") end = pos + n.nodeSize;
  });
  const next = EditorState.create({ doc }).tr.insertText("more", end).doc;
  const saved = descriptionBody(source, next);
  expect(saved.split("\n")[1]).toBe("4) A &amp; B");
  expect(read(saved).eq(next)).toBe(true);
});

it("keeps both source spellings when inserting a paragraph between mixed lists", () => {
  const source = "- A &amp; B\n\n- [ ] Also &amp; later";
  const doc = read(source);
  const next = EditorState.create({ doc }).tr.insert(
    doc.child(0).nodeSize + doc.child(1).nodeSize,
    read("note").child(0),
  ).doc;
  const saved = descriptionBody(source, next);
  expect(read(saved).eq(next)).toBe(true);
  expect(descriptionBody(saved, next)).toBe(saved);
  expect(saved).toBe("- A &amp; B\n\nnote\n- [ ] Also &amp; later");
});

it("matches browser hard breaks to source line feeds before patching text", () => {
  const source = "First __init__\nSecond line\nThird";
  const expected = `${source} edited`;
  const edited = read(expected.replaceAll("\n", "\\\n"));
  expect(descriptionBody(source, edited)).toBe(expected);
  expect(descriptionBody(expected, edited)).toBe(expected);
});

it.each([
  ["- first\n\n- [ ] A &amp; B\n  continued", 2],
  ["- [ ] A &amp; B\n  continued\nLast &amp; here", 1],
] as const)(
  "keeps the lines beside a continued checkbox in %j",
  (source, index) => {
    const doc = read(source);
    const at = doc.resolve(0).posAtIndex(index);
    const next = EditorState.create({ doc }).tr.insert(
      at,
      read("note").child(0),
    ).doc;
    const saved = descriptionBody(source, next);
    expect(saved).toBe(
      index === 2
        ? source.replace("- [ ]", "note\n- [ ]")
        : source.replace("Last", "\nnote\nLast"),
    );
    expect(descriptionBody(saved, next)).toBe(saved);
  },
);

it.each(["```", "~~~~ts\nlet n = 1"])(
  "ends an open fence before a new paragraph after %j",
  (code) => {
    const source = `${code}\n\n`;
    const doc = read(source);
    const next = EditorState.create({ doc }).tr.insertText(
      "note",
      doc.content.size - 1,
    ).doc;
    const saved = descriptionBody(source, next);
    expect(read(saved).eq(next)).toBe(true);
    expect(descriptionBody(saved, next)).toBe(saved);
  },
);

it("keeps an inserted divider outside a multiline HTML block", () => {
  const html = "<div>\nfirst\n</div>\n* text";
  const source = `${html}\n\nLast`;
  const doc = read(source);
  const next = EditorState.create({ doc }).tr.insert(
    doc.child(0).nodeSize,
    schema.nodes.horizontalRule.create(),
  ).doc;
  const saved = descriptionBody(source, next);
  expect(saved).toBe(`${html}\n\n***\n\nLast`);
  expect(read(saved).child(2).type.name).toBe("horizontalRule");
  expect(descriptionBody(saved, next)).toBe(saved);
});

it.each(["\n", "\n\nMore"])(
  "retains the last empty checkbox before %j",
  (suffix) => {
    const source = "- [ ] one\n- [ ] two";
    const next = read(`${source}\n- [ ] ${suffix}`);
    expect(next.firstChild?.type.name).toBe("taskList");
    expect(next.firstChild?.childCount).toBe(3);
    expect(next.firstChild?.lastChild?.textContent).toBe("");
    expect(descriptionBody(source + suffix, next)).toBe(
      `${source}\n- [ ] ${suffix}`,
    );
  },
);

it.each(["- Last\n- two", "1. Last\n2. two"])(
  "keeps an unfinished first item in %j",
  (source) => {
    const doc = read(source);
    const next = EditorState.create({ doc }).tr.split(3, 2).doc;
    const saved = descriptionBody(source, next);
    expect(read(saved).eq(next), saved).toBe(true);
  },
);

it.each([
  ["* Set _limits_\n* Mail Carol\n* Final", "* added"],
  ["+ Set _limits_\n+ Mail Carol\n+ Final", "+ added"],
  ["1. Set _limits_\n1. Mail Carol\n1. Final", "1. added"],
  ["3) Set _limits_\n4) Mail Carol\n5) Final", "6) added"],
  ["* [X] Set _limits_\n* [ ] Mail Carol\n* [ ] Final", "* [ ] added"],
  ["* Set _limits_\n    * A &amp; B\n* Mail Carol\n* Final", "* added"],
])("merges a new item in %j with a published edit", (list, added) => {
  const source = `Checks:\n\n${list}\n\nEnd`;
  const expected = source.replace("Final", `Final\n${added}`);
  const next = read(expected);
  const saved = descriptionBody(source, next);
  expect(saved).toBe(expected);
  const peer = (text: string) =>
    text.replace("Mail Carol", "Mail Carol and Dave");
  expect(mergeMarkdown(source, saved, peer(source))).toBe(peer(expected));
});

it.each([
  ["* One _a_", "*  Two &amp; three", "* Last"],
  ["1. One _a_", "4.  Two &amp; three", "7. Last"],
  ["+ [ ] One _a_", "+ [X] Two &amp; three", "+ [ ] Last"],
])("moves the last item after %s and removes the middle one", (a, b, c) => {
  const source = [a, b, c].join("\r\n");
  for (const items of [
    [a, c, b],
    [a, c],
  ]) {
    const expected = items.join("\r\n");
    expect(descriptionBody(source, read(expected))).toBe(expected);
  }
});

it("keeps the list start when moving a numbered item to the front", () => {
  const source = "3) _One_\n4)  A &amp; B\n5) Last";
  const expected = "3)  A &amp; B\n3) _One_\n5) Last";
  expect(descriptionBody(source, read(expected))).toBe(expected);
});

it("keeps the numbers of identical URLs while one link is still being typed", () => {
  const url = "https://example.org/path";
  const source = `1. First\n2. ${url}\n3. ${url}`;
  const doc = read(source);
  const edited = EditorState.create({ doc }).tr.removeMark(
    0,
    doc.child(0).child(0).nodeSize + doc.child(0).child(1).nodeSize + 1,
    schema.marks.link,
  ).doc;
  expect(edited.eq(doc)).toBe(false);
  expect(descriptionBody(source, edited)).toBe(source);
});

it("merges a peer edit after Backspace splits a list around an empty item", () => {
  const source = "* First\n* Remove me\n* Set _limits_ here\n* Last";
  const doc = read(source);
  const from = doc.resolve(1).posAtIndex(1) + 2;
  const state = EditorState.create({
    doc,
    selection: TextSelection.create(doc, from, from + "Remove me".length),
  });
  const empty = state.apply(state.tr.deleteSelection());
  let next = empty.doc;
  liftListItem(schema.nodes.listItem)(empty, (tr) => {
    next = tr.doc;
  });
  const saved = descriptionBody(source, next);
  expect(saved).toBe(source.replace("* Remove me", ""));
  expect(descriptionBody(saved, next)).toBe(saved);
  expect(mergeMarkdown(source, saved, source.replace("here", "there"))).toBe(
    "* First\n* Set _limits_ there\n* Last",
  );
});
