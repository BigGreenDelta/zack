import { getSchema } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions, parseMarkdown } from "../wiki/editor/extensions";
import { atCursor, locate } from "./blocks";

const schema = getSchema(documentExtensions());
const page = (md: string) => schema.nodeFromJSON(parseMarkdown(md));
const saved = { version: "1", doc: page("Before\n\nMiddle\n\nAfter") };
const anchor = { version: "1", index: 1 };

it("places a writer in a changed paragraph while the reader edits elsewhere", () => {
  const mine = page("My own change\n\nMiddle\n\nAfter");
  const other = page("Before\n\nNew text\n\nAfter");
  expect(atCursor(other, saved, 1)).toEqual(anchor);
  expect(locate(mine, saved, anchor)).toBe(mine.child(0).nodeSize);
  expect(locate(other, saved, anchor)).toBeNull();
});

it("falls back for a different version, an inserted, reordered or ambiguous block", () => {
  expect(locate(saved.doc, saved, { ...anchor, version: "2" })).toBeNull();
  const inserted = page("New\n\nBefore\n\nMiddle\n\nAfter");
  expect(atCursor(inserted, saved, 1)).toBeNull();
  expect(locate(inserted, saved, anchor)).toBeNull();
  expect(atCursor(page("Middle\n\nBefore\n\nAfter"), saved, 1)).toBeNull();
  expect(locate(page("Middle\n\nMiddle\n\nAfter"), saved, anchor)).toBeNull();
});

it("ignores the empty typing line the editor adds after a list", () => {
  const list = { version: "1", doc: page("Before\n\n- one\n- two") };
  const live = EditorState.create({ doc: list.doc }).tr.insert(
    list.doc.content.size,
    schema.nodes.paragraph.create(),
  ).doc;
  expect(atCursor(live, list, 1)).toEqual(anchor);
  expect(locate(live, list, anchor)).toBe(live.child(0).nodeSize);
  expect(atCursor(live, list, 2)).toBeNull();
});
