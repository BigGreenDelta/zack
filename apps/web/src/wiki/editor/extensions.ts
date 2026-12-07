import type { AnyExtension, JSONContent } from "@tiptap/core";
import CodeBlock from "@tiptap/extension-code-block";
import Image from "@tiptap/extension-image";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Markdown, MarkdownManager } from "@tiptap/markdown";
import StarterKit from "@tiptap/starter-kit";
import { tidyMarkdown } from "../model";

/** Info strings of the two fenced blocks that render instead of showing code. */
export const MERMAID = "mermaid";
export const ARTIFACT = "html artifact";

export type BlockKind = "mermaid" | "artifact" | "code";
export function blockKind(language: unknown): BlockKind {
  const info =
    typeof language === "string" ? language.trim().toLowerCase() : "";
  if (info === MERMAID) return "mermaid";
  if (/^html\s+artifact$/.test(info)) return "artifact";
  return "code";
}

/** A fence longer than any backtick run in the code, so code may contain ``` itself. */
export function fenceFor(code: string) {
  const longest = Math.max(
    0,
    ...Array.from(code.matchAll(/`+/g), (match) => match[0].length),
  );
  return "`".repeat(Math.max(3, longest + 1));
}

/** Code blocks; Mermaid and HTML artifacts are code blocks with an info string. */
export const WikiCodeBlock = CodeBlock.extend({
  renderMarkdown(node: JSONContent, h) {
    const code = node.content ? h.renderChildren(node.content) : "";
    const fence = fenceFor(code);
    return `${fence}${node.attrs?.language ?? ""}\n${code}\n${fence}`;
  },
});

/**
 * The schema of a wiki document. Shared by the editor, the static first
 * render and the round-trip tests, so all three read Markdown the same way.
 * The editor passes its own code block (same Markdown, with a node view).
 */
export function documentExtensions(
  codeBlock: AnyExtension = WikiCodeBlock,
): AnyExtension[] {
  return [
    StarterKit.configure({
      codeBlock: false,
      heading: { levels: [1, 2, 3, 4] },
      link: {
        openOnClick: false,
        autolink: true,
        defaultProtocol: "https",
        HTMLAttributes: { rel: "noopener noreferrer nofollow", target: null },
      },
    }),
    codeBlock,
    TaskList,
    TaskItem.configure({ nested: true }),
    TableKit.configure({ table: { resizable: false } }),
    Image,
    Markdown,
  ];
}

let manager: MarkdownManager | undefined;
function markdown() {
  manager ??= new MarkdownManager({ extensions: documentExtensions() });
  return manager;
}

const lineBreak = /<br\s*\/?>/i;

/**
 * Inline `<br>` (line breaks inside table cells) becomes a hard break in the
 * browser but stays literal text where there is no DOM. Split it by hand so
 * the server render and the first client render agree.
 */
function splitLineBreaks(node: JSONContent): JSONContent {
  if (!node.content) return node;
  return {
    ...node,
    content: node.content.flatMap((child): JSONContent[] => {
      if (child.type !== "text" || !child.text || !lineBreak.test(child.text))
        return [splitLineBreaks(child)];
      return child.text
        .split(new RegExp(lineBreak, "gi"))
        .flatMap((text, index) => [
          ...(index ? [{ type: "hardBreak" }] : []),
          ...(text ? [{ ...child, text }] : []),
        ]);
    }),
  };
}

/** Markdown to editor JSON, without an editor (static render, tests). */
export function parseMarkdown(source: string): JSONContent {
  return splitLineBreaks(markdown().parse(source));
}

/** Editor JSON to the Markdown that is stored. */
export function serializeMarkdown(json: JSONContent) {
  return tidyMarkdown(markdown().serialize(json));
}
