import { expect, it } from "vitest";
import {
  groupStep,
  onlySilentWord,
  silentWord,
  withoutSilentWord,
} from "../src/line-work-step.ts";

it("leaves nothing of an answer that is only the silent word", () => {
  for (const text of [
    silentWord,
    ` ${silentWord}.\n`,
    "[[No-Reply]]",
    "[[NO_REPLY]]!",
    "[[no reply]]",
    "[[no\u2011reply]]",
    "`[[no-reply]]`",
    "```\n[[no-reply]]\n```",
    '**"[[no-reply]]"**',
    "\\[\\[no-reply\\]\\]",
    "[no-reply]",
    "[[no-reply]",
    "[[no-[[no-reply]]reply]]",
    "[[no-[[no-re",
    "[[no reply]].",
    "[[no-[[no-reply]]reply]]!",
    "[[no-re",
    "[[no-re\n",
    "[[",
  ])
    expect(withoutSilentWord(text), text).toBe("");
});

it("takes the word out of a text and keeps every other word", () => {
  for (const [text, rest] of [
    ["Here it is. `[[No-Reply]]`", "Here it is. "],
    ["Done [[no-re", "Done "],
    ["Done \\[\\[no-reply\\]\\]", "Done "],
    ["\u{1f44d} [[no-reply]]", "\u{1f44d} "],
    ["Write to [no-reply](https://example.org)", undefined],
    ["The sender is no-reply", undefined],
    ["[[note]] and [[no]] stay", undefined],
    ["a[0] = [", undefined],
    ["`", undefined],
  ])
    expect(withoutSilentWord(text as string), text).toBe(rest ?? text);
  expect(withoutSilentWord(`Done ${"[".repeat(60)}`)).toMatch(/^Done /);
  expect(withoutSilentWord("[[no-".repeat(20))).toBe("");
  expect(onlySilentWord("No-reply.")).toBe(true);
  expect(onlySilentWord("No reply from Bob")).toBe(false);
});

it("stays fast on a long text of brackets", () => {
  for (const text of ["[", "[[no-", "\\[ ", "`", "[[no-reply]]"]) {
    const start = performance.now();
    withoutSilentWord(text.repeat(200_000 / text.length));
    expect(performance.now() - start).toBeLessThan(2_000);
  }
});

it("shows no part of the word in a step, also from an older listener", () => {
  const shown = (text: string) =>
    groupStep({ name: "", text, said: true }).text;
  expect(shown("`[[No-Reply]]`")).toBe("");
  expect(shown("no-reply")).toBe("");
  expect(shown(`${"a".repeat(110)} ${silentWord}`)).not.toContain("[");
  expect(shown(`${"a".repeat(112)} [[no-re`)).not.toContain("[");
  expect(shown(`Looking it up. ${silentWord}`)).toBe("Looking it up. ");
});
