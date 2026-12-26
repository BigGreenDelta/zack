import {
  type AnyExtension,
  getSchema,
  InputRule,
  type JSONContent,
} from "@tiptap/core";
import CodeBlock from "@tiptap/extension-code-block";
import HardBreak from "@tiptap/extension-hard-break";
import Highlight from "@tiptap/extension-highlight";
import Link from "@tiptap/extension-link";
import { ListItem, TaskItem, TaskList } from "@tiptap/extension-list";
import { Table, TableKit } from "@tiptap/extension-table";
import { Markdown, MarkdownManager } from "@tiptap/markdown";
import type { Schema } from "@tiptap/pm/model";
import { Plugin, TextSelection } from "@tiptap/pm/state";
import StarterKit from "@tiptap/starter-kit";
import { preserveMarkdown, restoreListSpace } from "@zack/core/merge-markdown";
import { type Language, translator } from "@zack/i18n";
import { tidyMarkdown } from "../model";
import { escapeText } from "./escape";
import {
  allowedHref,
  Callout,
  RawBlock,
  RawInline,
  RawMarkdown,
  WikiDetails,
  WikiDetailsContent,
  WikiDetailsSummary,
  WikiImage,
} from "./nodes";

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
  addAttributes() {
    return {
      language: {
        default: null,
        parseHTML: (element) =>
          element.getAttribute("data-language") ||
          element.firstElementChild?.className.match(/language-(\S+)/)?.[1] ||
          null,
        renderHTML: (attributes) =>
          attributes.language
            ? {
                "data-language": attributes.language,
                class: `language-${attributes.language}`,
              }
            : {},
      },
    };
  },
  parseMarkdown: (token, helpers) =>
    helpers.createNode(
      "codeBlock",
      { language: token.lang ? String(token.lang).trim() || null : null },
      token.text ? [helpers.createTextNode(String(token.text))] : [],
    ),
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

// A bare first marker after a paragraph can turn the list into prose.
// Use Tiptap's nested-item placeholder here too, and read it as a blank
// paragraph even in tight lists where the lexer emits inline text.
const WikiListItem = ListItem.extend({
  renderMarkdown(node, helpers, context) {
    const text = this.parent?.(node, helpers, context) ?? "";
    return context?.index === 0 && !node.content?.[0]?.content?.length
      ? text.replace(/^(-|\d+\.) (?=\n|$)/, "$1 &nbsp;")
      : text;
  },
  parseMarkdown(token, helpers) {
    const [first, ...tail] = token.tokens ?? [];
    if (first?.type === "text" && first.raw?.trim() === "&nbsp;")
      token = { ...token, tokens: [{ ...first, type: "paragraph" }, ...tail] };
    return this.parent?.(token, helpers) ?? [];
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
});

/** A line break is a visible `\` at the end of the line (`<br>` in a table cell). */
const WikiHardBreak = HardBreak.extend({
  renderMarkdown: () => "\\\n",
});
const WikiTable = Table.extend({
  renderMarkdown(node, helpers, context) {
    const parent = this.parent as
      | ((...args: [JSONContent, typeof helpers, typeof context]) => string)
      | undefined;
    return (parent?.(node, helpers, context) ?? "").replace(/\\<br>/g, "<br>");
  },
}).configure({ resizable: false });

/** `==markiert==`; the text may contain single or escaped `=`. */
const WikiHighlight = Highlight.extend({
  markdownTokenizer: {
    name: "highlight",
    level: "inline",
    start: (src: string) => src.indexOf("=="),
    tokenize(src, _tokens, lexer) {
      const match =
        /^==(?![\s=])((?:\\[\s\S]|[^\\=]|=(?!=))*?(?:\\[\s\S]|[^\\=\s]))==(?!=)/.exec(
          src,
        );
      if (!match) return undefined;
      return {
        type: "highlight",
        raw: match[0],
        text: match[1],
        tokens: lexer.inlineTokens(match[1]),
      };
    },
  },
});

/** Plain web links whose text is the address are written as the bare address. */
const bareUrl = /^https?:\/\/[^\s<>()[\]`]*[^\s<>()[\]`.,;:!?'"*_~]$/;
const WikiLink = Link.extend({
  renderMarkdown: (node, helpers, context) => {
    const href = String(node.attrs?.href ?? "");
    const title = node.attrs?.title ?? "";
    if (
      !title &&
      context?.meta?.markText === href &&
      bareUrl.test(href) &&
      escapeText(href, false) === href
    )
      return helpers.renderChildren(node);
    const target = /[\s()<>]/.test(href) ? `<${href}>` : href;
    const text = helpers.renderChildren(node);
    return title
      ? `[${text}](${target} "${String(title).replace(/"/g, '\\"')}")`
      : `[${text}](${target})`;
  },
}).configure({
  // One rule for what a link may open, here and in the link bar.
  isAllowedUri: (url) => allowedHref(url),
  openOnClick: false,
  autolink: true,
  linkOnPaste: true,
  defaultProtocol: "https",
  HTMLAttributes: { rel: "noopener noreferrer nofollow", target: null },
});

/**
 * The schema of a wiki document. Shared by the editor, the static first
 * render and the round-trip tests, so all three read Markdown the same way.
 * The editor passes its own versions of blocks that need a node view.
 */
export function documentExtensions(
  views: Partial<
    Record<"codeBlock" | "image" | "callout" | "details", AnyExtension>
  > = {},
  language: Language = "en",
): AnyExtension[] {
  const t = translator(language);
  return [
    StarterKit.configure({
      codeBlock: false,
      hardBreak: false,
      link: false,
      listItem: false,
      underline: false,
      heading: { levels: [1, 2, 3, 4, 5, 6] },
    }),
    WikiHardBreak,
    WikiLink,
    WikiHighlight,
    views.codeBlock ?? WikiCodeBlock,
    WikiListItem,
    TaskList,
    WikiTaskItem.configure({
      nested: true,
      a11y: {
        checkboxLabel: (node) =>
          t("webWiki.taskItemCheckbox", {
            label: node.textContent || t("webWiki.emptyTaskItem"),
          }),
      },
    }),
    TableKit.configure({ table: false }),
    WikiTable,
    views.image ?? WikiImage.configure({ language }),
    views.callout ?? Callout,
    views.details ??
      WikiDetails.configure({
        HTMLAttributes: { class: "wiki-details" },
        renderToggleButton: ({ element, isOpen }) => {
          element.setAttribute(
            "aria-label",
            isOpen ? t("webWiki.zuklappen") : t("webWiki.aufklappen"),
          );
          element.setAttribute("aria-expanded", String(isOpen));
          element.className = "wiki-details-toggle";
        },
      }),
    WikiDetailsSummary,
    WikiDetailsContent,
    RawBlock,
    RawInline,
    RawMarkdown,
    Markdown,
  ];
}

type Escaping = "literal" | "minimal" | "strict";
type Encoder = (
  text: string,
  node: JSONContent,
  parent?: JSONContent,
) => string;

let escaping: Escaping = "minimal";
let manager: MarkdownManager | undefined;
let schema: Schema | undefined;
function markdown() {
  manager ??= withEscaping(
    new MarkdownManager({ extensions: documentExtensions() }),
  );
  return manager;
}

export function withEscaping(
  created: MarkdownManager,
  verbatim?: (node: JSONContent) => boolean,
) {
  // The manager escapes every special character; agents read what people
  // write, so escape only where meaning would change (see escape.ts).
  const internals = created as unknown as { encodeTextForMarkdown: Encoder };
  const strict = internals.encodeTextForMarkdown.bind(created);
  internals.encodeTextForMarkdown = (text, node, parent) => {
    if (escaping === "literal" || verbatim?.(node)) return text;
    if (escaping === "strict") return strict(text, node, parent);
    const code = (node.marks ?? []).some(
      (mark) => mark.type === "code" || mark.type === "rawInline",
    );
    if (code || parent?.type === "codeBlock" || parent?.type === "rawBlock")
      return text;
    const siblings = parent?.content ?? [];
    let index = siblings.indexOf(node);
    if (index < 0)
      index = siblings.findIndex((child) => child.text === node.text);
    const lineStart = index <= 0 || siblings[index - 1]?.type === "hardBreak";
    return escapeText(text, lineStart);
  };
  return created;
}
function documentSchema() {
  schema ??= getSchema(documentExtensions());
  return schema;
}

const lineBreak = /<br\s*\/?>/i;

/**
 * Inline `<br>` (line breaks inside table cells) becomes a hard break in the
 * browser but stays literal text where there is no DOM. Split it by hand so
 * the server render and the first client render agree.
 */
function splitLineBreaks(node: JSONContent): JSONContent {
  if (!node.content) return node;
  if (node.type === "codeBlock" || node.type === "rawBlock") return node;
  return {
    ...node,
    content: node.content.flatMap((child): JSONContent[] => {
      if (child.type !== "text" || !child.text || !lineBreak.test(child.text))
        return [splitLineBreaks(child)];
      if (child.marks?.some((mark) => mark.type === "code")) return [child];
      return child.text
        .split(new RegExp(lineBreak, "gi"))
        .flatMap((text, index) => [
          ...(index ? [{ type: "hardBreak" }] : []),
          ...(text ? [{ ...child, text }] : []),
        ]);
    }),
  };
}

const lists = new Set(["bulletList", "orderedList", "taskList"]);
/**
 * Two lists of the same kind next to each other are one list once written
 * as Markdown; merge them right away so reading is stable.
 */
function mergeLists(node: JSONContent): JSONContent {
  // An empty numbered item can parse without its required paragraph.
  // It must remain a valid typing target and serialize during a live merge.
  if (node.type === "listItem" && !node.content?.length)
    return { ...node, content: [{ type: "paragraph" }] };
  if (!node.content) return node;
  const content: JSONContent[] = [];
  for (const child of node.content.map(mergeLists)) {
    const previous = content.at(-1);
    if (
      previous &&
      child.type &&
      lists.has(child.type) &&
      previous.type === child.type &&
      child.type !== "orderedList"
    )
      content[content.length - 1] = {
        ...previous,
        content: [...(previous.content ?? []), ...(child.content ?? [])],
      };
    else content.push(child);
  }
  return { ...node, content };
}

/** The editor recognizes extra block boundaries, including after checklists. */
export function editorBlocks(source: string) {
  return markdown().instance.lexer(source);
}

// Images are blocks in the editor schema. Tiptap only unwraps an image
// when it is the sole child of its paragraph. Keep adjacent text as well.
function imageBlocks(node: JSONContent): JSONContent[] {
  if (!node.content) return [node];
  if (node.type !== "paragraph" && node.type !== "heading") {
    const content = node.content.flatMap(imageBlocks);
    // A list item must begin with a paragraph, even for a lone image.
    if (
      (node.type === "listItem" || node.type === "taskItem") &&
      content[0]?.type === "image"
    )
      content.unshift({ type: "paragraph" });
    return [{ ...node, content }];
  }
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

/** Markdown to editor JSON, without an editor (static render, tests). */
export function parseMarkdown(
  source: string,
  reader = markdown(),
): JSONContent {
  const doc = mergeLists(splitLineBreaks(reader.parse(source)));
  if (source.includes("![")) doc.content = doc.content?.flatMap(imageBlocks);
  if (!doc.content?.length) doc.content = [{ type: "paragraph" }];
  return doc;
}

// Shift+Enter has no Markdown representation until something follows it.
// A terminal backslash would reopen as literal text.
function trimBreaks(node: JSONContent): JSONContent {
  if (!node.content) return node;
  const content = node.content.map(trimBreaks);
  if (node.type === "paragraph")
    while (content.at(-1)?.type === "hardBreak") content.pop();
  return { ...node, content };
}

function render(json: JSONContent, mode: Escaping, writer: MarkdownManager) {
  escaping = mode;
  try {
    return tidyMarkdown(writer.serialize(json));
  } finally {
    escaping = "minimal";
  }
}

function sameDocument(a: JSONContent, b: JSONContent) {
  try {
    const schema = documentSchema();
    return schema.nodeFromJSON(a).eq(schema.nodeFromJSON(b));
  } catch {
    return false;
  }
}

function withStoredBlanks(
  json: JSONContent,
  stored = (i: number) => json.content?.[i].content !== undefined,
) {
  // Tiptap skips the first empty paragraph of every run. A run read
  // from Markdown has no spare typing line, so supply one to the writer.
  // The parser supplies [] for a stored blank. Live editors track the
  // original nodes instead, as ProseMirror omits empty content in JSON.
  const blank = (node?: JSONContent) =>
    node?.type === "paragraph" && !node.content?.length;
  const content = json.content?.flatMap((node, i, siblings) => {
    if (!blank(node) || blank(siblings[i - 1])) return [node];
    for (let j = i; blank(siblings[j]); j++) if (!stored(j)) return [node];
    return [node, node];
  });
  return { ...json, content };
}

/**
 * Editor JSON to the Markdown that is stored. Text is escaped only where
 * needed; if reading the result back would differ from the document while
 * escaping everything would not, the fully escaped form is stored instead.
 */
export function serializeMarkdown(
  json: JSONContent,
  options: {
    writer?: MarkdownManager;
    read?: (source: string) => JSONContent;
    stored?: (i: number) => boolean;
  } = {},
) {
  const { writer = markdown(), read = parseMarkdown, stored } = options;
  // Comments write one block at a time and join their own lines.
  const input = trimBreaks(
    options.writer ? json : withStoredBlanks(json, stored),
  );
  const target = options.writer ? input : json;
  if (options.read) {
    const literal = render(input, "literal", writer);
    if (sameDocument(read(literal), target)) return literal;
  }
  const minimal = render(input, "minimal", writer);
  if (sameDocument(read(minimal), target)) return minimal;
  const strict = render(input, "strict", writer);
  return sameDocument(read(strict), target) ? strict : minimal;
}

/**
 * The Markdown to store after an edit of a page whose stored text is
 * `original`: top-level blocks the edit left alone keep their text as
 * written (reference definitions, `*` bullets, setext headings …), only the
 * changed run of blocks is written fresh. When the stored text does not
 * line up block by block, the whole document is written fresh.
 */
export function writeBack(
  original: string,
  json: JSONContent,
  normalized?: string | null,
  fresh = serializeMarkdown(json),
): string {
  const target = parseMarkdown(fresh);
  // Reuse unchanged raw list items and explicit blank lines even inside
  // an edited block. Compare with the stored form, without typing aids.
  if (normalized != null && normalized !== original) {
    const preserved = preserveMarkdown(original, normalized, fresh);
    if (preserved !== null) {
      const parsed = parseMarkdown(preserved);
      if (sameDocument(parsed, target) || sameDocument(parsed, json))
        return preserved;
    }
  }
  // What the fresh text reads as (no trailing empty line, …): the result
  // has to read the same.
  const schema = documentSchema();
  const tokens = editorBlocks(original);
  restoreListSpace(tokens, original);
  if (tokens.map((token) => token.raw).join("") !== original) return fresh;
  const pieces: {
    start: number;
    end: number;
    blocks: number;
    list: boolean;
  }[] = [];
  let at = 0;
  for (const token of tokens) {
    const start = at;
    at += token.raw.length;
    // Definitions show nothing; every other block is one node.
    if (token.type !== "space")
      pieces.push({
        start,
        end: at,
        blocks: token.type === "def" ? 0 : 1,
        list: token.type === "list",
      });
  }
  /** The stored text of pieces `from` to `to`, with its own spacing. */
  const written = (from: number, to: number) =>
    from < to
      ? original
          .slice(pieces[from].start, pieces[to - 1].end)
          .replace(/^\n+/, "")
          .replace(pieces[to - 1].list ? /\n+$/ : /\s+$/, "")
      : "";
  const before = schema.nodeFromJSON(parseMarkdown(original));
  const after = schema.nodeFromJSON(target);
  if (
    pieces.reduce((sum, piece) => sum + piece.blocks, 0) !== before.childCount
  )
    return fresh;
  const same = (from: number, to: number) =>
    to < after.childCount && before.child(from).eq(after.child(to));

  let head = 0;
  let old = 0;
  while (head < pieces.length && (!pieces[head].blocks || same(old, old))) {
    old += pieces[head].blocks;
    head++;
  }
  let tail = pieces.length;
  let oldEnd = before.childCount;
  let newEnd = after.childCount;
  while (tail > head) {
    const { blocks } = pieces[tail - 1];
    if (blocks && (newEnd <= old || !same(oldEnd - 1, newEnd - 1))) break;
    oldEnd -= blocks;
    newEnd -= blocks;
    tail--;
  }
  const changed: JSONContent[] = [];
  for (let i = old; i < newEnd; i++) changed.push(after.child(i).toJSON());
  const text = [
    written(0, head),
    changed.length ? serializeMarkdown({ type: "doc", content: changed }) : "",
    // Definitions between changed blocks stay; links may still use them.
    ...pieces
      .map((piece, index) => (piece.blocks ? "" : written(index, index + 1)))
      .slice(head, tail),
    written(tail, pieces.length),
  ]
    .filter(Boolean)
    .join("\n\n");
  return sameDocument(parseMarkdown(text), target) ? text : fresh;
}
