import { expect, it } from "vitest";
import { markdownText } from "../src/markdown-text.ts";

it.each([
  "24. Dezember geht nicht, lieber 3. Januar",
  "2026. Plan",
  "7. Seven\n8. Eight",
  "0. Zero\n1. One",
])("retains ordered item numbers in %j", (text) => {
  expect(markdownText(text)).toBe(text);
});

it("separates nested list items in excerpts", () => {
  expect(markdownText("- a\n  - b\n  - c\n- d")).toBe("a\nb\nc\nd");
  expect(markdownText("1. a\n   1. b\n   2. c")).toBe("1. a\n1. b\n2. c");
});

it.each([
  "- Run this:\n  ```\n  bun install\n  ```",
  "- Run this:\n  > bun install",
  "> Run this:\n> ```\n> bun install\n> ```",
])("separates nested code and quotes in %j", (text) => {
  expect(markdownText(text)).toBe("Run this:\nbun install");
});

it("decodes escaped text once and leaves code alone", () => {
  expect(markdownText("Array&lt;string&gt; &amp; &quot;ok&quot;")).toBe(
    'Array<string> & "ok"',
  );
  expect(markdownText("&amp;lt; and `&lt;`")).toBe("&lt; and &lt;");
});
