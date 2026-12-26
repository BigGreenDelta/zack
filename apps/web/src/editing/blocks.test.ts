import { getSchema } from "@tiptap/core";
import { EditorState } from "@tiptap/pm/state";
import { expect, it } from "vitest";
import { documentExtensions, parseMarkdown } from "../wiki/editor/extensions";
import { atCursor, blockAt, locate, mapBlock, preserves } from "./blocks";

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

it.each(["- First\n- Last", "> Last", "Last", "- First\n  - Last"])(
  "finds the writer after a trailing space in %s",
  (before) => {
    const doc = page(`${before}\n\nNext`);
    const base = { version: "1", doc };
    let end = 0;
    doc.descendants((node, pos) => {
      if (node.text === "Last") end = pos + node.nodeSize;
    });
    const tr = EditorState.create({ doc }).tr.insertText(" ", end);
    const first = { ...anchor, index: 0 };
    expect(locate(tr.doc, base, first)).toBe(0);
    tr.insertText("!", tr.doc.content.size - 1);
    expect(atCursor(tr.doc, base, 1)).toEqual(anchor);
    expect(locate(tr.doc, base, first)).toBe(0);
    tr.insertText("word", end + 1);
    expect(atCursor(tr.doc, base, 1)).toBeNull();
    expect(locate(tr.doc, base, first)).toBeNull();
  },
);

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

it("anchors the first character only on a task's single empty line", () => {
  const empty = page("");
  const typed = EditorState.create({ doc: empty }).tr.insertText("W", 1).doc;
  const wiki = { version: "1", doc: empty };
  const task = { ...wiki, kind: "task" as const };
  expect(atCursor(typed, wiki, 0)).toBeNull();
  const first = atCursor(typed, task, 0);
  expect(first).toEqual({ index: 0, version: "1" });
  expect(locate(empty, task, first)).toBe(0);
  expect(locate(typed, task, first)).toBeNull();
});

function withBlanks(counts: number[]) {
  const children = counts.flatMap((count, i) => {
    const lines = Array.from({ length: count }, () =>
      schema.nodes.paragraph.create(),
    );
    const block = saved.doc.maybeChild(i);
    return block ? [...lines, block] : lines;
  });
  return schema.node("doc", null, children);
}

function checkPair(writer: typeof saved.doc, reader: typeof saved.doc) {
  writer.forEach((node, pos, index) => {
    if (!node.content.size) {
      expect(atCursor(writer, saved, index)).toBeNull();
      return;
    }
    const draft = EditorState.create({ doc: writer }).tr.insertText(
      "x",
      pos + 1,
    ).doc;
    const sent = atCursor(draft, saved, index);
    expect(sent?.index).toBe(saved.doc.children.indexOf(node));
    const found = locate(reader, saved, sent);
    expect(found === null ? null : reader.nodeAt(found)).toBe(node);
  });
}

it.each([
  [0, 0, 0, 1],
  [0, 1, 0, 0],
  [2, 3, 1, 2],
])("ignores %i/%i/%i/%i blank lines on either side", (...counts) => {
  const live = withBlanks(counts);
  checkPair(live, saved.doc);
  checkPair(saved.doc, live);
  checkPair(live, live);
});

it("maps random blank lines on both sides and drops locks on whole-document replacements", () => {
  let seed = 42;
  function random() {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return seed >>> 30;
  }
  function randomPage() {
    return withBlanks(Array.from({ length: 4 }, random));
  }
  for (let i = 0; i < 100; i++) {
    const reader = randomPage();
    checkPair(randomPage(), reader);
    const replacement = page(
      Array.from({ length: random() }, () => "x".repeat(random() + 1)).join(
        "\n\n",
      ),
    );
    const tr = EditorState.create({ doc: reader })
      .tr.replaceWith(0, reader.content.size, replacement.content)
      .setMeta("remoteText", true);
    const edit = EditorState.create({ doc: tr.doc }).tr.insertText("y", 1);
    reader.forEach((node, pos) => {
      if (!node.content.size) return;
      expect(mapBlock(tr, pos)).toBeNull();
      if (!blockAt(tr.doc, pos)) {
        expect(mapBlock(edit, pos)).toBeNull();
        expect(preserves(edit, pos)).toBe(true);
      }
    });
    expect(locate(tr.doc, saved, anchor)).toBeNull();
  }
});

it("does not guess through a real insertion or a duplicate beside a blank", () => {
  const live = withBlanks([0, 1, 0, 0]);
  const inserted = EditorState.create({ doc: live }).tr.insertText(
    "new",
    9,
  ).doc;
  expect(atCursor(inserted, saved, 2)).toBeNull();
  expect(locate(inserted, saved, anchor)).toBeNull();
  const duplicate = EditorState.create({ doc: live }).tr.insertText(
    "Middle",
    1,
    7,
  ).doc;
  expect(locate(duplicate, saved, anchor)).toBeNull();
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
