import { type AnyExtension, InputRule, type JSONContent } from "@tiptap/core";
import CodeBlock from "@tiptap/extension-code-block";
import Image from "@tiptap/extension-image";
import { TaskItem, TaskList } from "@tiptap/extension-list";
import { TableKit } from "@tiptap/extension-table";
import { Markdown, MarkdownManager } from "@tiptap/markdown";
import { Plugin, TextSelection } from "@tiptap/pm/state";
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
  addProseMirrorPlugins() {
    const name = this.name;
    return [
      ...(this.parent?.() ?? []),
      // A closing ``` typed on the last line of a diagram or artifact ends
      // the block, as in Markdown, instead of becoming part of it.
      new Plugin({
        props: {
          handleTextInput(view, from, to, text) {
            const { $from } = view.state.selection;
            const block = $from.parent;
            if (text !== "`" || from !== to || block.type.name !== name)
              return false;
            if (blockKind(block.attrs.language) === "code") return false;
            const code = block.textContent;
            const offset = $from.parentOffset;
            const lineStart = code.lastIndexOf("\n", offset - 1) + 1;
            if (code.slice(lineStart, offset) !== "``") return false;
            if (code.slice(offset).trim()) return false;
            const start = $from.start();
            const tr = view.state.tr.delete(
              start + Math.max(0, lineStart - 1),
              start + code.length,
            );
            const after = tr.mapping.map($from.after());
            tr.insert(after, view.state.schema.nodes.paragraph.create());
            tr.setSelection(TextSelection.create(tr.doc, after + 1));
            view.dispatch(tr.scrollIntoView());
            return true;
          },
        },
      }),
    ];
  },
});

/** Task items with German checkbox labels; `[ ] ` also works in a bullet. */
const WikiTaskItem = TaskItem.extend({
  addInputRules() {
    return [
      // In a bullet item, `- [ ] ` would otherwise stay text: turn the item
      // into a task item instead.
      new InputRule({
        find: /^\s*\[([( |x])?\]\s$/,
        handler: ({ state, range, match, chain }) => {
          const $from = state.doc.resolve(range.from);
          if (
            $from.node(-1)?.type.name !== "listItem" ||
            $from.node(-2)?.type.name !== "bulletList"
          )
            return null;
          chain()
            .deleteRange(range)
            .liftListItem("listItem")
            .toggleTaskList()
            .updateAttributes("taskItem", { checked: match[1] === "x" })
            .run();
        },
      }),
      ...(this.parent?.() ?? []),
    ];
  },
}).configure({
  nested: true,
  a11y: {
    checkboxLabel: (node) => `Erledigt: ${node.textContent || "leerer Punkt"}`,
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
    WikiTaskItem,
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
