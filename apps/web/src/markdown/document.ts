import type { JSONContent } from "@tiptap/core";
import { MarkdownManager } from "@tiptap/markdown";
import { markdownBlocks } from "@zack/core/markdown-text";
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

export function writeBlock(block: JSONContent) {
  return serializeMarkdown(
    { type: "doc", content: [block] },
    { writer: reader, read: storedDocument },
  );
}

const paragraph = (text: string): JSONContent => ({
  type: "paragraph",
  content: text ? [{ type: "text", text }] : [],
});

// Images are blocks in the editor schema. Tiptap only unwraps an image
// when it is the sole child of its paragraph. Keep adjacent text as well.
function imageBlocks(node: JSONContent): JSONContent[] {
  if (!node.content) return [node];
  if (node.type !== "paragraph" && node.type !== "heading")
    return [{ ...node, content: node.content.flatMap(imageBlocks) }];
  const blocks: JSONContent[] = [];
  for (const child of node.content) {
    if (child.type === "image") blocks.push(child);
    else {
      if (blocks.at(-1)?.type !== node.type)
        blocks.push({ ...node, content: [] });
      blocks.at(-1)?.content?.push(child);
    }
  }
  return blocks.length ? blocks : [node];
}

function parseComment(source: string) {
  const doc = parseMarkdown(source, reader);
  if (source.includes("![")) doc.content = doc.content?.flatMap(imageBlocks);
  return doc;
}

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
  if (Object.keys(tokens.links).length) return parseComment(source);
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
    const blocks = parseComment(raw).content ?? [];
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
