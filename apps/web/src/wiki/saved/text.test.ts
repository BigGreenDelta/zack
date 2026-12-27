import { expect, it } from "vitest";
import { textParts } from "./text";

const chat = (turns: number, words: number) =>
  Array.from(
    { length: turns },
    (_, i) =>
      `## ${i % 2 ? "Assistant" : "User"}, 2026-03-04 10:${String(i % 60).padStart(2, "0")}\n\n${"glaze 😀 kiln\n\n".repeat(words)}`,
  ).join("\n\n");

it("starts a part at each turn and loses no character", () => {
  const text = `Note from the user: glazes\n\n---\n\n${chat(3, 2)}`;
  const parts = textParts(text);
  expect(parts).toHaveLength(4);
  expect(parts[1]).toMatch(/^## User, /);
  expect(parts.join("")).toBe(text);
});

it("cuts endless turns, also without a single break", () => {
  for (const text of [
    chat(5, 11_000),
    "x".repeat(100_000),
    `x${"😀".repeat(60_000)}`,
  ]) {
    const parts = textParts(text);
    expect(parts.join("")).toBe(text);
    expect(Math.max(...parts.map((part) => part.length))).toBeLessThanOrEqual(
      12_000,
    );
    expect(parts.some((part) => /^[\uDC00-\uDFFF]/.test(part))).toBe(false);
  }
});

it("does not cut a code block that fits into a part", () => {
  const code = `\`\`\`sh\n${"echo one\n\n".repeat(300)}\`\`\``;
  const text = `${"word\n\n".repeat(1800)}${code}\n\n${"word\n\n".repeat(1800)}`;
  expect(textParts(text).some((part) => part.includes(code))).toBe(true);
});
