import type { Editor, JSONContent } from "@tiptap/core";
import { expect, it } from "vitest";
import {
  commentAutoLink,
  commentBody,
  commentEditDocument,
  pastedComment,
  shouldSend,
} from "./comment";
import { storedDocument } from "./document";

const roundTrip = (text: string) =>
  commentBody({ type: "doc", content: pastedComment(text, "") });

it.each([
  "See README.md\n\nUse Array<string>, a==b",
  "Room size 2*3*4\n--\nTeam",
  "Write to anna@example.org\n~5 min or ~10 min",
])("opens plain comments without changing their spelling: %j", (text) => {
  const doc = commentEditDocument(text);
  expect(doc).toEqual(storedDocument(text));
  expect(commentBody(doc)).toBe(text);
});

it.each(["First\n- one\n- two", "| A | B |\n|---|---|\n| 1 | 2 |", "> Quote"])(
  "includes the editor's trailing paragraph in the unchanged baseline: %j",
  (text) => {
    expect(commentEditDocument(text).content).toEqual([
      ...(storedDocument(text).content ?? []),
      { type: "paragraph" },
    ]);
  },
);

it("writes page Markdown in the existing comment field", () => {
  const doc: JSONContent = {
    type: "doc",
    content: [
      {
        type: "paragraph",
        content: [
          { type: "text", text: "Ready", marks: [{ type: "bold" }] },
          { type: "hardBreak" },
          {
            type: "text",
            text: "See docs",
            marks: [{ type: "link", attrs: { href: "https://example.org" } }],
          },
        ],
      },
      {
        type: "codeBlock",
        attrs: { language: "ts" },
        content: [{ type: "text", text: "a*b < c" }],
      },
    ],
  };
  expect(commentBody(doc)).toBe(
    "**Ready**\n[See docs](https://example.org)\n\n```ts\na*b < c\n```",
  );
});
it("keeps pasted lists, tables, links and code as Markdown", () => {
  const text = roundTrip(
    "- one\n- two\n\n| Item | Status |\n| --- | --- |\n| A | **ok** |\n\n[Plan](/wiki/plan)\n\n```\nconst x = 2\n```",
  );
  expect(text).toContain("- one\n- two");
  expect(text).toContain("**ok**");
  expect(text).toContain("[Plan](/wiki/plan)");
  expect(
    storedDocument(text)
      .content?.map((b) => b.type)
      .filter((type) => type !== "paragraph"),
  ).toEqual(["bulletList", "table", "codeBlock"]);
});
it("leaves HTML paste to the editor and ignores a blank draft", () => {
  expect(pastedComment("**Hello**", "<strong>Hello</strong>")).toBeUndefined();
  expect(commentBody({ type: "doc", content: [{ type: "paragraph" }] })).toBe(
    "",
  );
});
it.each([
  "listItem",
  "taskItem",
  "codeBlock",
  "table",
  "rawBlock",
  "paragraph",
])("Enter in %s", (block) => {
  const editor = { isActive: (type: string) => type === block } as Editor;
  const send = (flags: Partial<KeyboardEvent>) =>
    shouldSend({ key: "Enter", ...flags } as KeyboardEvent, editor);
  expect(send({})).toBe(block === "paragraph");
  expect(send({ shiftKey: true })).toBe(false);
  expect(send({ ctrlKey: true })).toBe(true);
  expect(send({ metaKey: true })).toBe(true);
  expect(send({ isComposing: true })).toBe(false);
});

it("saves consecutive lines with a single break and ignores a trailing empty block", () => {
  const para = (text: string) => ({
    type: "paragraph",
    content: [{ type: "text", text }],
  });
  expect(
    commentBody({
      type: "doc",
      content: [para("One"), para("Two"), { type: "paragraph" }],
    }),
  ).toBe("One\nTwo");
  expect(roundTrip("First\n\n- item")).toBe("First\n\n- item");
  expect(roundTrip("First\n\nSecond")).toBe("First\n\nSecond");
});

it.each([
  "First line\nsecond line",
  "Hallo,\n\nGruesse",
  "Use Array<string> here, a==b",
  "See README.md",
  "run install.sh then app.py",
  "write to anna@example.org",
  "~5 min or ~10 min",
])("stores typed text byte for byte: %j", (text) => {
  const content = text.split("\n").map((line) => ({
    type: "paragraph",
    content: line ? [{ type: "text", text: line }] : [],
  }));
  expect(commentBody({ type: "doc", content })).toBe(text);
});

it("only links explicit web addresses while typing", () => {
  for (const text of ["README.md", "install.sh", "app.py", "anna@example.org"])
    expect(commentAutoLink(text)).toBe(false);
  for (const text of [
    "http://example.org",
    "https://example.org",
    "www.example.org",
  ])
    expect(commentAutoLink(text)).toBe(true);
});

it.each([
  "Viele Gruesse\nAnna\n--\nAnna Muster",
  "Notizen\n=====",
  "Teil eins\n---",
])("pastes and sends %j as plain lines", (text) => {
  expect(pastedComment(text, "")?.map((node) => node.type)).toEqual([
    "paragraph",
  ]);
  expect(roundTrip(text)).toBe(text);
});
