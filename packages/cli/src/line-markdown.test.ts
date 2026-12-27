import { expect, it } from "vitest";
import { splitMarkdown } from "./line-markdown.ts";

it.each(["````", "~~~"])(
  "reopens %s with the language and keeps shorter ticks inside",
  (marker) => {
    const open = `${marker}ts`;
    const code = Array.from(
      { length: 40 },
      (_, i) => `  print(${i})\n\x60\x60\x60`,
    ).join("\n");
    const parts = splitMarkdown([open, code, marker].join("\n"), 85);
    expect(parts.length).toBeGreaterThan(1);
    for (const part of parts) {
      expect(part.length).toBeLessThanOrEqual(85);
      expect(part.startsWith(`${open}\n`)).toBe(true);
      expect(part.endsWith(`\n${marker}`)).toBe(true);
    }
    expect(
      parts
        .map((part) => part.slice(open.length + 1, -marker.length - 1))
        .join("\n"),
    ).toBe(code);
  },
);

it("closes an interrupted block and preserves a long line with emoji", () => {
  const code = "a".repeat(21) + "😀b".repeat(50);
  const parts = splitMarkdown(`\`\`\`js\n${code}`, 32);
  for (const part of parts) {
    expect(part.length).toBeLessThanOrEqual(32);
    expect(part).toMatch(/^```js\n.+\n```$/);
    expect(part).not.toMatch(/[\uD800-\uDFFF]/u);
  }
  expect(parts.map((part) => part.slice(6, -4)).join("")).toBe(code);
});

it("keeps complete rows in each table and shows every value once", () => {
  const rows = Array.from({ length: 30 }, (_, i) => `| row ${i} | ${i} |`);
  const table = ["| name | n |", "| --- | ---: |", ...rows].join("\n");
  const parts = splitMarkdown(table, 80);
  expect(parts.length).toBeGreaterThan(1);
  for (const part of parts) {
    expect(part.length).toBeLessThanOrEqual(80);
    expect(part.split("\n")[1]).toMatch(/---:/);
  }
  expect(parts.flatMap((part) => part.split("\n").slice(2))).toEqual(rows);
  expect(parts.join("").match(/name/g)).toHaveLength(1);
});

it("keeps a long line intact across emoji boundaries", () => {
  const text = "abc😀".repeat(100);
  const parts = splitMarkdown(text, 14);
  expect(parts.join("")).toBe(text);
  for (const part of parts) {
    expect(part.length).toBeLessThanOrEqual(14);
    expect(part).not.toMatch(/[\uD800-\uDFFF]/u);
  }
});

it("does not expose a closing fence at a hard cut", () => {
  const code = `${"x".repeat(20)}\x60\x60\x60`;
  const parts = splitMarkdown(["```", code, "```"].join("\n"), 28);
  expect(parts.map((part) => part.slice(4, -4)).join("")).toBe(code);
  for (const part of parts) expect(part.slice(4, -4)).not.toBe("```");
});

it.each(["```", "~~~"])(
  "bounds the part count for long runs of %s",
  (marker) => {
    const body = `${marker[0].repeat(20000)}x`;
    const parts = splitMarkdown([marker, body, marker].join("\n"));
    expect(parts.length).toBeLessThanOrEqual(8);
    expect(parts.join("").replaceAll("\n", "")).toBe(marker + body + marker);
  },
);

it.each(["1. ", "    ", "- 2) "])(
  "continues a list fence with prefix %j",
  (prefix) => {
    const indent = " ".repeat(prefix.length);
    const code = "x".repeat(130);
    const end = `${indent}\`\`\``;
    const parts = splitMarkdown(
      [`${prefix}\`\`\`ts`, code, end, "after"].join("\n"),
      45,
    );
    expect(parts.length).toBeGreaterThan(1);
    const lines = parts.join("\n").split("\n");
    expect(lines.pop()).toBe("after");
    expect(lines.shift()).toBe(`${prefix}\`\`\`ts`);
    expect(lines.pop()).toBe(end);
    expect(
      lines.join("\n").split(`\n\`\`\`\n${indent}\`\`\`ts\n`).join(""),
    ).toBe(code);
  },
);

it("splits long prose at a space", () => {
  expect(splitMarkdown("first second third", 10)).toEqual([
    "first",
    "second",
    "third",
  ]);
});

it("skips blank lines that would form an empty code message", () => {
  const code = "a".repeat(60);
  const parts = splitMarkdown(["```", "", "  ", code, "```"].join("\n"), 28);
  expect(parts).toEqual(
    Array(3).fill(["```", "a".repeat(20), "```"].join("\n")),
  );
});
