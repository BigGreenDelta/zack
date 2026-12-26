import { Editor } from "@tiptap/core";
import { markdownText } from "@zack/core/markdown-text";
import { expect, it } from "vitest";
import { textOf } from "../wiki/editor/nodes";
import { commentBody, commentExtensions } from "./comment";
import { storedDocument } from "./document";

// A headless editor has no DOM to install its plugins or dispatch input.
function type(text: string) {
  const editor = new Editor({
    element: null,
    content: { type: "doc", content: [{ type: "paragraph" }] },
    extensions: commentExtensions(),
  });
  const { view } = editor;
  const plugins = editor.extensionManager.plugins;
  view.updateState(editor.state.reconfigure({ plugins }));
  for (const key of text) {
    if (key === "\n") {
      editor.commands.splitBlock();
      continue;
    }
    const { from, to } = editor.state.selection;
    const insert = () => editor.state.tr.insertText(key, from, to);
    if (
      !plugins.some((plugin) =>
        plugin.props.handleTextInput?.call(plugin, view, from, to, key, insert),
      )
    )
      view.dispatch(insert());
  }
  const doc = editor.getJSON();
  editor.destroy();
  return doc;
}

it.each([
  "First line\nsecond line",
  "Hallo,\n\nGruesse",
  "Use Array<string> here, a==b",
  "See README.md",
  "run install.sh then app.py",
  "write to anna@example.org",
  "~5 min or ~10 min",
  "Viele Gruesse\nAnna\n--\nAnna Muster",
  "Notizen\n=====",
  "24. Dezember geht nicht, lieber 3. Januar",
  "2026. Plan",
  "5*3*2",
  "@anna and Z-12",
  "From: Anna <anna@example.org>",
  "cost $5 | 3 | 4",
  "Привет, Анна!",
  "👍🏽 and 👨‍👩‍👧",
])("stores typed lines byte for byte: %j", (text) => {
  expect(commentBody(type(text))).toBe(text);
});

it("keeps a typed horizontal rule separate from the preceding text", () => {
  const doc = type("Teil eins\n---");
  expect(doc.content?.[1].type).toBe("horizontalRule");
  expect(commentBody(doc)).toBe("Teil eins\n\n---");
});

it.each([
  "src/*.ts test/*.ts",
  "PATH=~/bin:~/go/bin",
  "if (a==b && c==d)",
  "C:\\Users\\me\\.ssh",
])("reads back ambiguous punctuation in %s", (text) => {
  const stored = commentBody(type(text));
  expect(storedDocument(stored).content?.map(textOf).join("\n")).toBe(text);
});

it.each([
  "https://en.wikipedia.example/wiki/Foo_(bar)",
  "https://example.org/~anna/x",
  "https://example.org/_next/image",
  "https://example.org/a~b/*x*",
  "https://example.org/a==b",
  "https://example.org/a[b]c",
  "https://example.org/[a](b)",
  "https://example.org/a*b",
  "https://example.org/x_(y)",
  "https://example.org/a_b?x=1&y=2 ok",
  "see https://example.org/a_b and Array<string>",
  "(https://example.org/x)",
  "https://example.org/x ~5 min or ~10 min, a==b, List<int>",
  "look at https://example.org/x\nthen run foo<T> and *.ts",
  "www.example.org ok",
  "**Docs** https://example.org/~anna/Foo_(bar)",
  "https://example.org/~anna/Foo_(bar) **docs**",
])("keeps an address and the text around it intact: %s", (text) => {
  expect(commentBody(type(text))).toBe(text);
});

it("keeps the link target in a comment with other formatting", () => {
  const url = "https://example.org/~anna/Foo_(bar)";
  const body = commentBody(type(`**Read** ${url} next`));
  const link = storedDocument(body).content?.[0].content?.find(
    (node) => node.text === url,
  );
  expect(link?.marks?.[0].attrs?.href).toBe(url);
});

it.each([
  "delete *.log and *.tmp please",
  "*.ts and *.js files",
  "2 * 3 * 4",
  "Preis 3 * 4,50 EUR * 2",
  "if x == 1 and y == 2",
  "SELECT * FROM a; SELECT * FROM b",
  "*args, **kwargs",
  "2 ** 3 ** 4",
  "_ a _ b",
  "~~ a ~~ b",
  "== a == b",
  "` a ` b",
  "__init__.py",
  "__main__.py",
  "from __init__.py and __main__.py",
  "some__name__more",
  "__name__more",
  "__name__",
  "the __init__ method",
  "__tests__/foo.test.ts",
  "__foo_bar2__ next",
  "__Größe__ next",
  'if __name__ == "__main__":',
])("keeps plain input literal: %s", (text) => {
  const doc = type(text);
  expect(doc.content?.[0].content).toEqual([{ type: "text", text }]);
  expect(commentBody(doc)).toBe(text);
  expect(markdownText(text)).toBe(text);
});

it.each(["**", "__", "*", "_", "~~", "==", "`"])(
  "requires non-space characters inside both %s markers",
  (marker) => {
    for (const inner of [" word", "word "]) {
      const text = `some ${marker}${inner}${marker} text`;
      const doc = type(text);
      expect(doc.content?.[0].content).toEqual([{ type: "text", text }]);
      expect(commentBody(doc)).toBe(text);
    }
  },
);

it.each([
  ["**bold**", "bold", "**bold**"],
  ["__two words__", "bold", "**two words**"],
  ["*em*", "italic", "*em*"],
  ["_em_", "italic", "*em*"],
  ["~~strike~~", "strike", "~~strike~~"],
  ["==mark==", "highlight", "==mark=="],
  ["`code`", "code", "`code`"],
])("applies %s when typing intentional formatting", (source, mark, stored) => {
  const doc = type(`${source} next`);
  expect(doc.content?.[0].content?.[0].marks?.[0].type).toBe(mark);
  expect(commentBody(doc)).toBe(`${stored} next`);
  const atEnd = storedDocument(commentBody(type(source)));
  expect(atEnd.content?.[0].content?.[0].marks?.[0].type).toBe(mark);
});

it.each([
  "![shot](https://example.org/a.png) see",
  "before ![shot](https://example.org/a.png) after",
])("keeps typed image syntax and following text in %s", (text) => {
  const doc = type(text);
  expect(textOf(doc)).toBe(text);
  const body = commentBody(doc);
  expect(textOf(storedDocument(body))).toBe(text);
  expect(markdownText(body)).toBe(text);
});
