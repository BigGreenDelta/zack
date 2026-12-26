import {
  type Editor,
  Extension,
  getSchema,
  InputRule,
  type JSONContent,
} from "@tiptap/core";
import { documentExtensions } from "../wiki/editor/extensions";
import { storedDocument, writeBlock } from "./document";
import { bareLink, commentInput } from "./input";

// The editor allows no other mark on code. Keep the link, else the code.
function singleCode(node: JSONContent): JSONContent {
  if (node.content) return { ...node, content: node.content.map(singleCode) };
  const types = node.marks?.map((mark) => mark.type) ?? [];
  if (types.length < 2 || !types.includes("code")) return node;
  const code = !types.includes("link");
  return {
    ...node,
    marks: node.marks?.filter((mark) => (mark.type === "code") === code),
  };
}

/** Plain text from the clipboard can be Markdown. Let the page schema
 * handle formatted HTML, bare URLs over a selection, and files itself. */
export function pastedComment(
  text: string,
  html: string,
  schema = getSchema(commentExtensions()),
) {
  if (
    !text ||
    /<(h[1-6]|ul|ol|li|table|blockquote|pre|p|strong|em|b|i|a)[\s>]/i.test(html)
  )
    return;
  if (
    !/(^|\n) {0,3}(?:#{1,6}\s|[-*+>]\s|\d+[.)]\s|```|~~~|\|.*\|)|\n|\*[^*\n]+\*|`[^`]+`|~~.+~~|_[^_]+_|\[[^\]\n]*\]\([^)\n]+\)/.test(
      text,
    )
  )
    return;
  try {
    const doc = singleCode(storedDocument(text));
    schema.nodeFromJSON(doc).check();
    return doc.content;
  } catch {
    return;
  }
}

export const commentAutoLink = (url: string) =>
  /^(https?:\/\/|www\.)/i.test(url);

export function commentExtensions(
  ...args: Parameters<typeof documentExtensions>
) {
  return documentExtensions(...args).map((extension) =>
    extension.name === "link"
      ? commentInput(extension).configure({ shouldAutoLink: commentAutoLink })
      : commentInput(extension),
  );
}

function plainText(blocks: JSONContent[]) {
  const lines: string[] = [];
  for (const block of blocks) {
    if (block.type !== "paragraph") return;
    let line = "";
    for (const child of block.content ?? []) {
      if (child.type === "hardBreak") line += "\n";
      else if (
        child.type === "text" &&
        !child.marks?.some(
          (mark) => mark.type !== "rawInline" && !bareLink(mark, child.text),
        )
      )
        line += child.text;
      else return;
    }
    lines.push(line);
  }
  return lines.join("\n");
}

// Mixed formatting still needs the page serializer. Keep URLs and pending
// __two words__ (sent before typing a space) out of its punctuation escaper.
function preserveInline(node: JSONContent): JSONContent[] {
  if (node.content && node.type !== "codeBlock" && node.type !== "rawBlock")
    return [{ ...node, content: node.content.flatMap(preserveInline) }];
  if (!node.text || node.marks?.length) return [node];
  const parts = node.text.split(
    /(\b(?:www\.|https?:\/\/)[^\s<>`]+|(?<!\S)__(?!\s)[^_\n]+[ \t][^_\n]+(?<!\s)__)/i,
  );
  if (parts.length === 1) return [node];
  return parts.flatMap((text, i) =>
    text
      ? [{ type: "text", text, marks: i % 2 ? [{ type: "rawInline" }] : [] }]
      : [],
  );
}

function paragraphBody(blocks: JSONContent[]) {
  // Keep the original spelling whenever it reads back without formatting.
  const text = plainText(blocks);
  if (
    text !== undefined &&
    plainText(storedDocument(text).content ?? []) === text
  )
    return text;
  return blocks
    .map((block) => writeBlock(block).replace(/\\\n/g, "\n"))
    .join("\n");
}

export function commentBody(doc: JSONContent) {
  // Shift+Enter starts a paragraph for typing rules. Only transitions to
  // other block types need Markdown's blank line separator.
  const parts: string[] = [];
  let paragraphs: JSONContent[] = [];
  const flush = () => {
    if (paragraphs.length)
      parts.push(paragraphBody(paragraphs).replace(/^\n+|\n+$/g, ""));
    paragraphs = [];
  };
  for (const block of doc.content?.flatMap(preserveInline) ?? []) {
    if (block.type === "paragraph") paragraphs.push(block);
    else {
      flush();
      parts.push(writeBlock(block));
    }
  }
  flush();
  return parts.filter(Boolean).join("\n\n").trim();
}

export function shouldSend(event: KeyboardEvent, editor: Editor) {
  if (event.key !== "Enter" || event.isComposing || event.keyCode === 229)
    return false;
  if (event.ctrlKey || event.metaKey) return true;
  return (
    !event.shiftKey &&
    !["listItem", "taskItem", "table", "codeBlock", "rawBlock"].some((type) =>
      editor.isActive(type),
    )
  );
}

/** A table can also be started without reaching for the insert menu. */
export const CommentTable = Extension.create({
  name: "commentTable",
  addInputRules() {
    return [
      new InputRule({
        find: /^\/table\s$/,
        handler: ({ chain, range }) => {
          chain()
            .deleteRange(range)
            .insertTable({ rows: 2, cols: 2, withHeaderRow: true })
            .run();
        },
      }),
    ];
  },
});
