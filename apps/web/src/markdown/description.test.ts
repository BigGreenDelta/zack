import { getSchema } from "@tiptap/core";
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
