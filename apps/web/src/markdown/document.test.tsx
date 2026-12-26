import { markdownText } from "@zack/core/markdown-text";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it } from "vitest";
import { textOf } from "../wiki/editor/nodes";
import { commentBody, pastedComment } from "./comment";
import { storedDocument } from "./document";
import { renderStored } from "./StaticText";

const html = (source: string) =>
  renderToStaticMarkup(renderStored(source, "en"));

it.each([
  "Please check again\nbefore shipping.",
  "Morning\n\nEvening",
  "First\n\n\nLast",
  "A\n\n\n\nB",
  "  west\n  east",
  "    at build (index.js:2)\n    at run (index.js:5)",
  "\tworker 42\n\texit 1",
  "request_id = api_access_key",
  "Room size 2*3*4",
  "#",
  "Next\n#\nDone",
  "<angle brackets>",
  "Use <input> here",
  "a < b && b > c",
  "GET /api/foo?x=1&y=2",
  "17:23:12 ERROR unable to bind\n    retry in 3s",
  "Ticket #112, #113",
  "[INFO] started\n[WARN] missing profile",
  "C:\\work\\docs\\file.txt",
  "Downtime 1 + 2 = 3",
  "Price * quantity = total",
  "A\n   B\n       C",
  "alice@example.org",
  "foo_bar.baz_qux()",
])("leaves the lines of %j intact", (source) => {
  expect(storedDocument(source).content?.map(textOf).join("\n")).toBe(source);
  expect(html(source)).not.toMatch(/<(em|strong|h1|pre)\b/);
});

it.each([1, 2, 3, 4])("retains %i line feeds before a list", (n) => {
  expect(html(`Next${"\n".repeat(n)}- check`)).toContain(
    `<p>Next</p>${"<p></p>".repeat(n - 1)}<ul>`,
  );
});
it("keeps a blank line between loose list items", () => {
  expect(html("- one\n\n- two")).toContain("<p>one</p><p></p>");
});
it("renders safe links and workspace images only", () => {
  const markup = html(
    "[good](https://example.org) [bad](javascript:alert) [bad](data:text/html,x)\n\n![local](/api/v1/files/abc)\n\n![remote](https://example.org/a.png)",
  );
  expect(markup).toContain('href="https://example.org"');
  expect(markup).toContain(
    'target="_blank" rel="noopener noreferrer nofollow"',
  );
  expect(markup).not.toMatch(/href="(javascript|data):|src="https:/);
  expect(markup).toContain('src="/api/v1/files/abc"');
});
it("opens task links in a new tab to preserve the current draft", () => {
  expect(html("[Task](/tasks)")).toContain('href="/tasks" target="_blank"');
});
it("prints raw HTML and keeps artifact fences inert", () => {
  const markup = html(
    "<img src=x onerror=alert(1)>\n\n**safe** <script>alert(1)</script>\n\n```html artifact\n<iframe></iframe>\n```",
  );
  expect(markup).not.toMatch(/<(img|script|iframe)/);
  expect(markup).toContain("&lt;img");
  expect(markup).toContain("<strong>safe</strong>");
});
it("shows inline tags as plain text without code chips", () => {
  expect(html("Array<string> and <b>x</b>")).toBe(
    "<p>Array&lt;string&gt; and &lt;b&gt;x&lt;/b&gt;</p>",
  );
  expect(html("`Array<string>`")).toContain("<code>Array&lt;string&gt;</code>");
});
it("scrolls tables in their own wrapper and flattens previews", () => {
  const source =
    "| Item | Status |\n| --- | --- |\n| **Sync** | [Ready](/tasks) |";
  expect(html(source)).toContain('class="tableWrapper"><table>');
  expect(markdownText(source)).toBe("Item · Status\nSync · Ready");
});
it("removes Markdown from notifications without rewriting calculations", () => {
  expect(markdownText("**Done**\n- `sync`\n- [review](/test)")).toBe(
    "Done\nsync\nreview",
  );
  expect(markdownText("2*3*4 and snake_case")).toBe("2*3*4 and snake_case");
});

it("counts whitespace-only lines before a list", () => {
  expect(html("First\n  \n\n- one")).toContain(
    "<p>First</p><p></p><p></p><ul>",
  );
});
it("flattens only the table in a bounded card", () => {
  const markup = renderToStaticMarkup(
    renderStored("**Done**\n\n| A | B |\n|---|---|\n| 1 | 2 |", "en", true),
  );
  expect(markup).toContain("<strong>Done</strong>");
  expect(markup).toContain("A · B · 1 · 2");
  expect(markup).not.toContain("<table");
});

it.each([
  "Viele Gruesse\nAnna\n--\nAnna Muster",
  "Notizen\n=====",
  "Teil eins\n---",
])("shows the underline in %j without creating a heading", (source) => {
  expect(html(source)).toBe(`<p>${source}</p>`);
  expect(markdownText(source)).toBe(source);
});

it("keeps reference links, explicit headings and code around signatures", () => {
  const source =
    "# Report\n\n[Plan][p]\n--\nAnna\n\n[p]: /tasks\n\n```\nTitle\n===\n```";
  const markup = html(source);
  expect(markup).toContain("<h1>Report</h1>");
  expect(markup).toContain('href="/tasks"');
  expect(markup).toContain("\n--\nAnna");
  expect(markup).toContain("Title\n===");
  expect(markup).not.toContain("<h2>");
});

it("keeps signatures in quoted mail and underlined list items", () => {
  const quote = "> Regards\n> --\n> Anna";
  expect(html(quote)).not.toMatch(/<h[12]>/);
  expect(markdownText(quote)).toBe("Regards\n--\nAnna");
  const list = "- First\n- Title\n  ===";
  expect(html(list)).not.toMatch(/<h[12]>/);
  expect(markdownText(list)).toBe("First\nTitle\n===");
});

it("preserves filename markers and spaced backticks without changing code or links", () => {
  const text = "__init__.py and __main__.py with ` spaces `";
  expect(html(text)).toBe(`<p>${text}</p>`);
  expect(markdownText(text)).toBe(text);
  const url = "https://example.org/__init__.py";
  const formatted = html(`__two words__ [source](${url}) \`__main__.py\``);
  expect(formatted).toContain("<strong>two words</strong>");
  expect(formatted).toContain(`href="${url}"`);
  expect(formatted).toContain("<code>__main__.py</code>");
});

it.each([
  "- __init__.py\n- __main__.py",
  "1. __init__.py\n2. app.py",
  "> __init__.py is empty\nok",
  "Files\n\n- src/__init__.py",
  "# __init__.py",
  "**see __init__.py**",
  "| a | b |\n|---|---|\n| __init__.py | <anna@example.org> |",
  "[__init__.py](https://example.org/__init__.py) __init__.py",
  "- a\n  ```\n  __init__.py\n  ```\n- __init__.py",
])("preserves filenames when posting and pasting %j", (source) => {
  const names = (text: string) => text.match(/__\w+__\.py/g);
  const expected = names(source.replace(/\]\(.*?\)/g, "]"));
  const stored = commentBody({
    type: "doc",
    content: pastedComment(source, ""),
  });
  for (const body of [source, stored]) {
    expect(names(html(body).replace(/<[^>]*>/g, ""))).toEqual(expected);
    expect(names(markdownText(body))).toEqual(expected);
  }
});

it("keeps pasted identifiers literal beside intentional bold text", () => {
  const source = 'if __name__ == "__main__":\n    return __item_2__';
  const stored = commentBody({
    type: "doc",
    content: pastedComment(source, ""),
  });
  expect(stored).toBe(source);
  expect(markdownText(stored)).toBe(source);
  expect(html(stored)).toContain("__item_2__");
  expect(html("__name__ __two words__ **bold**")).toBe(
    "<p>__name__ <strong>two words</strong> <strong>bold</strong></p>",
  );
});
