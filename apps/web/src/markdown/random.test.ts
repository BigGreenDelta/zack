import type { JSONContent } from "@tiptap/core";
import { MarkdownManager } from "@tiptap/markdown";
import { markdownBlocks, markdownText } from "@zack/core/markdown-text";
import { expect, it } from "vitest";
import { textOf } from "../wiki/editor/nodes";
import { commentBody } from "./comment";
import { storedDocument } from "./document";

function comments(seed: number) {
  const pick = <T>(items: T[]) => {
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0;
    return items[Math.floor((seed * items.length) / 2 ** 32)];
  };
  const names = [
    "__init__",
    "__name__",
    "__main__.py",
    "__item_2__",
    "src/__tests__/file.ts",
  ];
  function word() {
    const name = pick(names);
    const url = `https://example.org/${name}`;
    return pick([
      "check",
      "first",
      name,
      name,
      "2*3*4",
      "__two words__",
      "**bold**",
      `*see ${name}*`,
      `**see ${name}**`,
      `~~${name}~~`,
      `\`${name}\``,
      `\`x = ${name} * 2\``,
      `\` ${name} \``,
      "<anna@example.org>",
      url,
      `<${url}>`,
      `[${name}](${url})`,
      `[docs](${url} "${name}")`,
    ]);
  }
  const line = () =>
    Array.from({ length: pick([1, 2, 3, 4, 5]) }, word).join(" ");
  return () => {
    const a = line();
    const b = line();
    const name = pick(names);
    return pick([
      a,
      `${a}\n${b}`,
      `${a}\n\n${b}`,
      `## ${a}\n\n${b}`,
      `> ${a}\n> ${b}`,
      `> 1. ${a}\n> 2. ${b}\nI agree`,
      `> - ${a}\n> - ${b}\n${name}`,
      `- ${a}\n  \n  ${b}\n\n  \`\`\`py\n  print(${name})\n  \`\`\``,
      `1. ${a}\n   \n   ${name}\n\n2. ${b}`,
      `- ${a}\n  - ${b}`,
      `${a}\n--\n${b}`,
      `| ${a} | ${b} |\n|---|---|\n| \`x \\| ${name}\` | ${name} |`,
      `${a}\n\n~~~\n${b}\n~~~`,
      `${a}\n\n![${name}](https://example.org/${name}.png)\n\n${b}`,
      `![${name}](https://example.org/${name}.png) ${b}`,
      `[${name}] ${a}\n\n[${name}]: https://example.org/${name}`,
    ]);
  };
}

const marked = new MarkdownManager().instance;

function protectedText(tokens: ReturnType<typeof markdownBlocks>) {
  const result: string[][] = [];
  marked.walkTokens(tokens, (token) => {
    // Edge-spaced spans and bracketed mail are intentionally plain text.
    if (
      token.type === "code" ||
      (token.type === "codespan" && !/^`+\s|\s`+$/.test(token.raw))
    )
      result.push(["code", token.text]);
    if (token.type === "link" && !/^<[^:<>]+@[^<>]+>$/.test(token.raw))
      result.push(["link", token.href]);
    if (token.type === "image") result.push(["image", token.href, token.text]);
  });
  return result;
}

function documentValues(node: JSONContent): string[][] {
  if (node.type === "image")
    return [["image", node.attrs?.src, node.attrs?.alt]];
  if (
    node.type === "codeBlock" ||
    node.marks?.some((mark) => mark.type === "code")
  )
    return [["code", textOf(node)]];
  const link = node.marks?.find((mark) => mark.type === "link");
  if (link) return [["link", link.attrs?.href]];
  return node.content?.flatMap(documentValues) ?? [];
}

it("preserves code, destinations and image captions in generated comments", () => {
  const generate = comments(5);
  for (let i = 0; i < 350; i++) {
    const source = generate();
    const plain = marked.Lexer.lex(source, { gfm: true });
    const expected = protectedText(plain);
    expect(protectedText(markdownBlocks(source)), source).toEqual(expected);
    const doc = storedDocument(source);
    expect(documentValues(doc), source).toEqual(expected);
    for (const text of [textOf(doc), markdownText(source)]) {
      expect(text, source).not.toContain("\\");
    }
    const saved = commentBody(doc);
    expect(storedDocument(saved), `${source} => ${saved}`).toEqual(doc);
  }
});
