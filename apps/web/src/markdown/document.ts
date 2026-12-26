import type { JSONContent } from "@tiptap/core";
import { MarkdownManager } from "@tiptap/markdown";
import { markdownBlocks } from "@zack/core/markdown-text";
import { restoreListSpace } from "@zack/core/merge-markdown";
import {
  documentExtensions,
  parseMarkdown,
  serializeMarkdown,
  withEscaping,
} from "../wiki/editor/extensions";

import { bareLink, commentInput, commentParser } from "./input";

const reader = withEscaping(
  new MarkdownManager({
    extensions: documentExtensions().map(commentInput),
    marked: commentParser(),
  }),
  (node) => !!node.marks?.some((mark) => bareLink(mark, node.text)),
);

export function writeBlock(block: JSONContent, literal = true) {
  return serializeMarkdown(
    { type: "doc", content: [block] },
    { writer: reader, read: literal ? storedDocument : undefined },
  );
}

const paragraph = (text: string): JSONContent => ({
  type: "paragraph",
  content: text ? [{ type: "text", text }] : [],
});

function blanks(raw: string) {
  const space = raw.slice(raw.trimEnd().length);
  return Array.from({ length: Math.max(0, space.split("\n").length - 2) }, () =>
    paragraph(""),
  );
}

/** A token may produce several top-level blocks, for instance a list that
 * switches between bullets and checkboxes. Keep its source range together. */
export type SourcePiece = {
  from: number;
  to: number;
  raw: string;
  eol: string;
};

export function readStored(source: string) {
  // The editor's details tokenizer owns its whole body, including blank
  // lines that would end an ordinary HTML block.
  const tokens = /^ {0,3}<details[\s>]/im.test(source)
    ? reader.instance.lexer(source.replace(/\r\n?/g, "\n"))
    : markdownBlocks(source);
  restoreListSpace(tokens, source.replace(/\r\n?/g, "\n"));
  const definitions = tokens
    .filter((t) => t.type === "def")
    .map((t) => t.raw.trimEnd())
    .join("\n");
  const content: JSONContent[] = [];
  const pieces: SourcePiece[] = [];
  // Marked normalizes line endings. Slice the original lines, including
  // their individual terminators, so a local edit also preserves mixed EOLs.
  const lines = source.split(/(?<=\n)|(?<=\r)(?!\n)/);
  let line = 0;
  function add(blocks: JSONContent[], count: number) {
    const text = lines.slice(line, line + count).join("");
    line += count;
    const eol = /(?:\r\n?|\n)$/.exec(text)?.[0] ?? "";
    const from = content.length;
    content.push(...blocks);
    pieces.push({
      from,
      to: content.length,
      raw: text.slice(0, text.length - eol.length),
      eol,
    });
  }
  let at = 0;
  function gap(end: number) {
    while (line < end) add(definitions ? [] : [paragraph("")], 1);
  }
  for (const token of tokens) {
    const start = at;
    at += token.raw.split("\n").length - 1;
    if (token.type === "space") continue;
    gap(start);
    const raw = token.raw.replace(/\n+$/, "");
    const count = raw.split("\n").length;
    if (token.type === "def") {
      add([], count);
      continue;
    }
    if (
      token.type === "html" ||
      (token.type === "heading" && !token.text) ||
      (token.type === "code" && token.codeBlockStyle === "indented")
    ) {
      add([paragraph(raw)], count);
      continue;
    }
    const context =
      definitions && raw.includes("[") ? `${raw}\n\n${definitions}` : raw;
    const blocks = parseMarkdown(context, reader).content ?? [];
    if (token.type === "list") {
      // The editor ends a checklist before an unindented paragraph.
      // Marked can include that paragraph in its last list item.
      if (blocks[0]?.type === "taskList" && blocks[1]?.type === "paragraph") {
        const first = reader.instance.lexer(raw)[0]?.raw;
        if (first?.endsWith("\n") && raw.startsWith(first)) {
          const size = first.split("\n").length - 1;
          add([blocks[0]], size);
          add(blocks.slice(1), count - size);
          continue;
        }
      }
      // Retain loose item spacing inside a list. At a switch between
      // bullets and checkboxes the gap belongs between the editor blocks.
      const items = token.items.map((item: { raw: string }) => item.raw);
      if (
        blocks.every((b) => b.type?.endsWith("List")) &&
        blocks.reduce((n, b) => n + (b.content?.length ?? 0), 0) ===
          items.length &&
        items.join("") === raw
      ) {
        let i = 0;
        for (const block of blocks) {
          const first = i;
          for (const child of block.content ?? []) {
            if (child !== block.content?.at(-1))
              child.content?.push(...blanks(items[i]));
            i++;
          }
          const text = items.slice(first, i).join("");
          // Loose lists can split a continued checkbox into two paragraphs.
          // Read the same lines the same way even after a neighbouring edit.
          const group = text.trimEnd();
          if (!definitions && blocks.length > 1 && group.length < raw.length) {
            const part = readStored(group);
            for (const p of part.pieces)
              add(
                part.doc.content.slice(p.from, p.to),
                p.raw.split("\n").length,
              );
          } else add([block], group.split("\n").length);
          for (const empty of blanks(text)) add([empty], 1);
        }
        continue;
      }
    }
    add(
      token.type === "paragraph" && blocks.length > 1
        ? blocks.flatMap((block, i) => (i ? [paragraph(""), block] : [block]))
        : blocks,
      count,
    );
  }
  gap(lines.length);
  if (!content.length) add([paragraph("")], 0);
  return { doc: { type: "doc", content }, pieces };
}

export function storedDocument(source: string): JSONContent {
  return readStored(source).doc;
}
