import { Editor } from "@tiptap/core";
import { expect, it } from "vitest";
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
      !plugins.some(({ props }) =>
        props.handleTextInput?.(view, from, to, key, insert),
      )
    )
      view.dispatch(insert());
  }
  const doc = editor.getJSON();
  editor.destroy();
  return doc;
}

it.each([
  "https://en.wikipedia.example/wiki/Foo_(bar)",
  "https://example.org/~anna/x",
  "https://example.org/_next/image",
  "https://example.org/a~b/*x*",
  "https://example.org/a==b",
  "https://example.org/a[b]c",
  "https://example.org/[a](b)",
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
