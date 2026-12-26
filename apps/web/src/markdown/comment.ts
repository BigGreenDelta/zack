import {
  type Editor,
  Extension,
  InputRule,
  type JSONContent,
} from "@tiptap/core";
import { serializeMarkdown } from "../wiki/editor/extensions";
import { storedDocument } from "./document";

/** Plain text from the clipboard can be Markdown. Let the page schema
 * handle formatted HTML, bare URLs over a selection, and files itself. */
export function pastedComment(text: string, html: string) {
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
    return storedDocument(text).content;
  } catch {
    return;
  }
}

export function commentBody(doc: JSONContent) {
  // Shift+Enter starts a paragraph for typing rules, but consecutive lines
  // in a comment are one Markdown paragraph with explicit line breaks.
  const content: JSONContent[] = [];
  let breaks = 1;
  for (const node of doc.content ?? []) {
    if (node.type === "paragraph" && !node.content?.length) {
      breaks++;
      continue;
    }
    const last = content.at(-1);
    if (
      node.type === "paragraph" &&
      last?.type === "paragraph" &&
      last.content
    ) {
      for (let i = 0; i < breaks; i++) last.content.push({ type: "hardBreak" });
      last.content.push(...(node.content ?? []));
    } else if (node.type === "paragraph") {
      content.push({ ...node, content: [...(node.content ?? [])] });
    } else content.push(node);
    breaks = 1;
  }
  return serializeMarkdown({ ...doc, content }).trim();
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
