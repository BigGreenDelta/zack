import type { JSONContent } from "@tiptap/core";
import { MarkdownManager } from "@tiptap/markdown";
import { markdownBlocks } from "@zack/core/markdown-text";
import {
  documentExtensions,
  parseMarkdown,
  serializeMarkdown,
  withEscaping,
} from "../wiki/editor/extensions";

import { commentInput, commentParser } from "./input";

const reader = withEscaping(
  new MarkdownManager({
    extensions: documentExtensions().map(commentInput),
    marked: commentParser(),
  }),
);

export function writeBlock(block: JSONContent) {
  return serializeMarkdown(
    { type: "doc", content: [block] },
    reader,
    storedDocument,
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

/**
 * Page Markdown uses paragraph spacing. Old comments use the actual number
 * of line feeds, including between a paragraph and a list. A block boundary
 * already consumes one. Marked can attach the rest to either neighbour.
 */
export function storedDocument(source: string): JSONContent {
  const tokens = markdownBlocks(source);
  if (Object.keys(tokens.links).length) return parseMarkdown(source, reader);
  const content: JSONContent[] = [];
  let gap = "\n";
  for (const token of tokens) {
    if (token.type === "space") {
      gap += token.raw;
      continue;
    }
    content.push(...blanks(gap));
    gap = /\n+$/.exec(token.raw)?.[0] ?? "";
    const raw = token.raw.slice(0, token.raw.length - gap.length);
    if (
      token.type === "html" ||
      (token.type === "heading" && !token.text) ||
      (token.type === "code" && token.codeBlockStyle === "indented")
    ) {
      content.push(paragraph(raw));
      continue;
    }
    const blocks = parseMarkdown(raw, reader).content ?? [];
    if (token.type === "list") {
      const items = blocks.flatMap((block) => block.content ?? []);
      if (items.length === token.items.length) {
        token.items.forEach((item: { raw: string }, index: number) => {
          if (index < items.length - 1)
            items[index].content?.push(...blanks(item.raw));
        });
      }
    }
    if (token.type === "paragraph" && blocks.length > 1)
      blocks.forEach((block, i) => {
        if (i) content.push(paragraph(""));
        content.push(block);
      });
    else content.push(...blocks);
  }
  content.push(...blanks(gap));
  return { type: "doc", content: content.length ? content : [paragraph("")] };
}
