import { getSchema } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions, parseMarkdown } from "../wiki/editor/extensions";
import { atCursor, locate, preserves } from "./blocks";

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

it("rejects edits, paste, formatting, either join, drag and delete across the block", () => {
  const state = EditorState.create({ doc: saved.doc });
  const from = saved.doc.child(0).nodeSize;
  const to = from + saved.doc.child(1).nodeSize;
  const pasted = page("Pasted").slice(0);
  const attempts = [
    state.tr.insertText("x", from + 1),
    state.tr.replace(from + 1, from + 3, pasted),
    state.tr.addMark(from + 1, from + 2, schema.marks.bold.create()),
    state.tr.delete(from + 1, from + 3),
    state.tr.delete(1, saved.doc.content.size - 1),
    state.tr.join(from),
    state.tr.join(to),
    state.tr.delete(from, to).insert(0, saved.doc.child(1)),
  ];
  for (const tr of attempts) {
    expect(preserves(tr, from)).toBe(false);
    expect(preserves(tr.setMeta("remoteText", true), from)).toBe(true);
  }
  expect(preserves(state.tr.insertText("x", 2), from)).toBe(true);
  expect(preserves(state.tr.insertText("x", to + 1), from)).toBe(true);
  expect(
    preserves(state.tr.insert(from, schema.nodes.paragraph.create()), from),
  ).toBe(true);
  expect(
    preserves(state.tr.insert(to, schema.nodes.paragraph.create()), from),
  ).toBe(true);
});

it.each([
  "## Heading",
  "> Quote",
  "- Item\n- Next",
  "```\nCode\n```",
  "| Header |\n| --- |\n| Body |",
])("treats the whole block as one unit: %s", (md) => {
  const doc = page(md);
  let last = 0;
  doc.descendants((node, pos) => {
    if (node.isText) last = pos;
  });
  const state = EditorState.create({ doc });
  expect(preserves(state.tr.insertText("x", last), 0)).toBe(false);
});
