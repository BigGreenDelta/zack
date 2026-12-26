import { Editor, getSchema } from "@tiptap/core";
import { markdownBlocks, markdownText } from "@zack/core/markdown-text";
import { expect, it } from "vitest";
import { parseMarkdown } from "../wiki/editor/extensions";
import { textOf } from "../wiki/editor/nodes";
import { commentBody, commentExtensions, pastedComment } from "./comment";
import { storedDocument } from "./document";

const url = "https://example.org/__init__.py";
const picture = "![__init__](https://example.org/__init__.png)";
const schema = getSchema(commentExtensions());

function pasted(source: string) {
  const doc = storedDocument(source);
  expect(pastedComment(source, "")).toEqual(doc.content);
  schema.nodeFromJSON(doc).check();
  const body = commentBody(doc);
  expect(storedDocument(body)).toEqual(doc);
  return body;
}

it.each([url, "`__init__.py`"])(
  "keeps the list after a space-only line intact with %s",
  (target) => {
    const source = `1. Open the file\n   \n   __init__.py is empty\n\n2. See ${target}`;
    const body = pasted(source);
    expect(body).toContain("__init__.py is empty");
    expect(body).toContain(target);
    expect(body).not.toContain("\\");
    expect(markdownText(source)).toContain("__init__.py is empty");
  },
);

it("keeps list names out of the following code fence", () => {
  const source =
    "- Set __name__ first\n  \n  then __name__ again\n\n  ```py\n  print(__name__)\n  ```";
  expect(pasted(source)).toContain("  print(__name__)");
  expect(markdownText(source)).toContain("then __name__ again");
});

it("retains escaped table pipes in storage and literal pipes in code", () => {
  const source =
    "| a | b |\n|---|---|\n| `x \\| __init__` | __init__ |\n| __init__ | `__init__` |";
  expect(pasted(source)).toContain("`x \\| __init__`");
  expect(markdownText(source)).toBe(
    "a · b\nx | __init__ · __init__\n__init__ · __init__",
  );
});

it.each([picture, `${picture} __init__`])(
  "keeps the original image caption in %s",
  (source) => {
    expect(pasted(source)).toContain(picture);
    expect(storedDocument(source).content?.[0].attrs?.alt).toBe("__init__");
  },
);

it.each([
  ["> 1. first point\n> 2. second point\nI agree", "orderedList"],
  [
    "> - first point\n> - second point\nI agree, __init__ is wrong",
    "bulletList",
  ],
  [
    "> 1. first point\r\n> 2. second point\r\nI agree, see <anna@example.org>",
    "orderedList",
  ],
])("takes a continued quoted list from the source in %j", (source, type) => {
  const normalized = source.replaceAll("\r\n", "\n");
  expect(
    markdownBlocks(source)
      .map((t) => t.raw)
      .join(""),
  ).toBe(normalized);
  const list = storedDocument(source).content?.[0].content?.[0];
  expect(list?.type).toBe(type);
  expect(list?.content?.map(textOf)).toEqual([
    "first point",
    `second point\n${normalized.split("\n")[2]}`,
  ]);
  expect(pasted(source)).toBe(normalized.replace("\nI agree", "\n> I agree"));
  expect(markdownText(source)).not.toContain("1.1.");
});

it("preserves both ends of a reference link whose label is an identifier", () => {
  const source = `[__init__]\n\n[__init__]: ${url}`;
  expect(pasted(source)).toBe(`[__init__](${url})`);
});

it.each(["` space`", "`space `", "`\nline`", "`line\n`", "`` a ` b ``"])(
  "keeps %j as typed",
  (source) => {
    expect(markdownText(source)).toBe(source);
    expect(pasted(source)).toBe(source);
  },
);

it("isolates the comment editor from the shared wiki lexer", () => {
  const source = "__name__ <anna@example.org> ` x ` 2*3*4\n===";
  const page = parseMarkdown(source);
  expect(page.content?.[0].type).toBe("heading");
  expect(page.content?.[0].content?.[0].marks?.[0].type).toBe("bold");
  const editor = new Editor({
    element: null,
    extensions: commentExtensions(),
    content: source,
    contentType: "markdown",
  });
  try {
    expect(editor.markdown?.parse(source)).toEqual(storedDocument(source));
    expect(textOf(editor.getJSON())).toBe(source);
    expect(markdownText(source)).toBe(source);
    expect(parseMarkdown(source)).toEqual(page);
  } finally {
    editor.destroy();
  }
});

it("does not escape a typed URL after a hard break in an ordered list", () => {
  const doc = storedDocument("1. Open the file");
  doc.content?.[0].content?.[0].content?.[0].content?.push(
    { type: "hardBreak" },
    { type: "text", text: `2. See ${url}` },
  );
  const body = commentBody(doc);
  expect(body).toContain(url);
  expect(textOf(storedDocument(body))).toContain(url);
});

it.each([
  "See ![shot](/shot.png) here",
  "# See ![shot](/shot.png) here",
  "- See ![shot](/shot.png) here",
  "- ![shot](/shot.png) here",
  "1. ![shot](/shot.png)",
  "- [ ] ![shot](/shot.png)",
  "> See ![shot](/shot.png) here",
  "| See ![shot](/shot.png) here |\n| --- |\n| ok |",
])(
  "keeps pictures in valid comment, task and wiki documents for %j",
  (source) => {
    for (const parse of [storedDocument, parseMarkdown]) {
      const doc = schema.nodeFromJSON(parse(source));
      doc.check();
      const images: string[] = [];
      doc.descendants((node) => {
        if (node.type.name === "image") images.push(node.attrs.src);
      });
      expect(images).toEqual(["/shot.png"]);
      if (source.includes("here")) expect(doc.textContent).toContain("here");
    }
  },
);

it("keeps a bare link before a pasted picture", () => {
  const address = "https://example.org/~anna/x";
  const source = `See ${address}\n![shot](https://example.org/s.png)`;
  const content = pastedComment(source, "");
  expect(content?.at(-1)?.type).toBe("image");
  expect(commentBody({ type: "doc", content })).toContain(address);
});

it.each([
  "1. Run this:\n   ```\n   ls\n   ```\n   ",
  "- Run this:\n  ```\n  ls\n  ```\n  ",
  "1. ### Step\n   ",
])("keeps inline marks in tight list text after %j", (prefix) => {
  const next = prefix.startsWith("-") ? "- Done" : "2. Done";
  const source = `${prefix}then see [the docs](https://example.org/a) and \`x\`\n${next}`;
  const doc = storedDocument(source);
  expect(pastedComment(source, "")).toEqual(doc.content);
  schema.nodeFromJSON(doc).check();
  for (const read of [doc, storedDocument(commentBody(doc))]) {
    const step = read.content?.[0].content?.[0];
    expect(step?.content?.at(-1)).toMatchObject({
      type: "paragraph",
      content: [
        { text: "then see " },
        {
          text: "the docs",
          marks: [{ type: "link", attrs: { href: "https://example.org/a" } }],
        },
        { text: " and " },
        { text: "x", marks: [{ type: "code" }] },
      ],
    });
    if (prefix.includes("ls")) expect(step && textOf(step)).toContain("ls");
  }
});

it("pastes a valid list starting with a block image", () => {
  const source = `- ${picture}\n- next`;
  schema.nodeFromJSON(storedDocument(source)).check();
  expect(pastedComment(source, "", schema)).toEqual(
    storedDocument(source).content,
  );
});

it("keeps a picture inside a toggle summary as editable source", () => {
  const source =
    "<details>\n<summary>See ![shot](/x) here</summary>\n\nBody\n\n</details>";
  for (const parse of [storedDocument, parseMarkdown]) {
    const doc = schema.nodeFromJSON(parse(source));
    doc.check();
    expect(doc.textContent).toBe(source);
  }
});

it.each([
  ["**`npm test`** is slow", "`npm test` is slow"],
  [
    "See [`input.ts`](https://example.org/input.ts) please",
    "See [input.ts](https://example.org/input.ts) please",
  ],
  [
    "- **`x`**: does this\n- **`y`**: does that\n\n```\nls\n```",
    "- `x`: does this\n- `y`: does that\n\n```\nls\n```",
  ],
  ["## _`title`_", "## `title`"],
  ["> ~~`old`~~", "> `old`"],
  [
    "| **a** | b |\n|---|---|\n| ==`x`== | y |",
    "| **a** | b |\n|---|---|\n| `x` | y |",
  ],
  [
    "1. [**`go`**](https://example.org/a)",
    "1. [**go**](https://example.org/a)",
  ],
  ["****bold****", "**bold**"],
  ["[[docs](/docs)](/docs)", "[docs](/docs)"],
  ["**<kbd>X</kbd>**", "**&lt;kbd>X&lt;/kbd>**"],
  ["![**`alt`**](/image.png)", "![**`alt`**](/image.png)"],
])("keeps compatible formatting when pasting %j", (source, expected) => {
  const content = pastedComment(source, "", schema);
  expect(content).toBeDefined();
  const body = commentBody({ type: "doc", content });
  expect(storedDocument(body)).toEqual(storedDocument(expected));
});

it("leaves conflicting link destinations to plain paste", () => {
  expect(pastedComment("[[docs](/one)](/two)", "", schema)).toBeUndefined();
});

it("keeps links after a fence in a nested task item", () => {
  const source =
    "- outer\n  - [ ] Run\n    ```\n    ls\n    ```\n    then see [docs](https://example.org/a)";
  expect(pasted(source)).toContain("[docs](https://example.org/a)");
});
