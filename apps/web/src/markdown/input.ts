import {
  type AnyExtension,
  InputRule,
  type JSONContent,
  type MarkdownParseHelpers,
  type MarkdownToken,
} from "@tiptap/core";
import type { MarkdownManager } from "@tiptap/markdown";
import { commentMarked, markdownBlocks } from "@zack/core/markdown-text";

// Tiptap types the injectable Marked instance as the callable singleton.
export const commentParser = () =>
  commentMarked() as unknown as MarkdownManager["instance"];

// A URL ending in "__" loses the suffix when written without its brackets.
export function bareLink(mark: JSONContent, text = "") {
  if (mark.type !== "link" || mark.attrs?.title || !text) return false;
  const [block] = markdownBlocks(text);
  const link = block?.type === "paragraph" && block.tokens?.[0];
  return (
    link &&
    link.type === "link" &&
    link.raw === text &&
    link.text === text &&
    (link.href === mark.attrs?.href ||
      (text.startsWith("www.") && mark.attrs?.href === `https://${text}`))
  );
}

// Wait for a space after __two words__ so identifiers stay literal.
function guard(rule: InputRule) {
  const delayed = rule.find instanceof RegExp && rule.find.test("__word__");
  return new InputRule({
    ...rule,
    find: delayed ? /(?:^|\s)__([^_]+)__[ \t]$/ : rule.find,
    handler(props) {
      const inner = props.match.at(-1);
      if (!inner || inner.trim() !== inner) return null;
      if (delayed && /^[\p{L}\p{N}_]+$/u.test(inner)) return null;
      // Keep the space outside the range removed by the mark rule.
      if (delayed) props.range.to--;
      return rule.handler(props);
    },
  });
}

export function commentInput(extension: AnyExtension): AnyExtension {
  if (extension.name === "markdown")
    return extension.configure({ marked: commentParser() });
  if (extension.name === "link")
    return extension.extend({
      renderMarkdown(node, helpers, context) {
        if (bareLink(node, context.meta?.markText))
          return helpers.renderChildren(node);
        return this.parent?.(node, helpers, context) ?? "";
      },
    });
  // Keep marked's own table and list tokens. Tiptap otherwise rewrites
  // pipes in code and can lose inline marks in continued quoted lists.
  if (extension.name === "table")
    return extension.extend({ markdownTokenizer: null as never });
  if (extension.name === "orderedList")
    return extension.extend({
      markdownTokenizer: null as never,
      parseMarkdown(token: MarkdownToken, helpers: MarkdownParseHelpers) {
        if (!token.ordered) return [];
        return helpers.createNode(
          "orderedList",
          token.start === 1 ? undefined : { start: token.start },
          helpers.parseChildren(token.items ?? []),
        );
      },
    });
  // Tiptap reads a tight item's text after another block as raw text.
  if (extension.name === "listItem" || extension.name === "taskItem")
    return extension.extend({
      parseMarkdown(token: MarkdownToken, helpers: MarkdownParseHelpers) {
        const key = extension.name === "taskItem" ? "nestedTokens" : "tokens";
        const children = token[key] as MarkdownToken[] | undefined;
        const split = children?.some((t, i) => i && t.type === "text");
        const tokens = children?.map((child) =>
          split && child.type === "text"
            ? { ...child, type: "paragraph" }
            : child,
        );
        return this.parent?.({ ...token, [key]: tokens }, helpers) ?? [];
      },
    });
  if (extension.name === "starterKit")
    return extension.extend({
      addExtensions() {
        return (this.parent?.() ?? []).map(commentInput);
      },
    });
  // The page rule selects the new image, so the next key would delete it.
  if (extension.name === "image")
    return extension.extend({ addInputRules: () => [] });
  if (
    !["bold", "italic", "code", "strike", "highlight"].includes(extension.name)
  )
    return extension;
  return extension.extend({
    addInputRules() {
      return (this.parent?.() ?? []).map(guard);
    },
  });
}
