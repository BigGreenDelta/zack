import { scrubSecrets } from "./credential.ts";

/** The whole answer to talk that was not meant for the agent. Never shown. */
export const silentWord = "[[no-reply]]";

// A model can write the word in capitals, with other dashes, in quotes or
// code marks, with escaped brackets, or cut off at the end.
const gap = "[\\s_\\p{Pd}\\p{Cf}]{0,4}";
const open = String.raw`(?:\\?\[\s{0,4}){2,4}`;
const word = `${open}no${gap}reply(?:\\s{0,4}\\\\?\\]){1,4}`;
const marks = "[\"'`*_~]{1,3}";
const whole = new RegExp(`(${marks})\\s{0,2}${word}\\s{0,2}\\1|${word}`, "giu");
const cutOff = new RegExp(
  `${open}(?:no?|no${gap}(?:r(?:e(?:p(?:ly?)?)?)?)?)?\\s{0,4}$`,
  "iu",
);
const edge = "[\\s\\p{P}\\p{C}`~^|<>=+$]*";
const empty = new RegExp(`^${edge}$`, "u");
const alone = new RegExp(`^${edge}no[-_\\u2010-\\u2015]?reply${edge}$`, "iu");

/** The text without the word. Nothing is left if that was the whole answer. */
export function withoutSilentWord(text: string) {
  if (text.includes("[") && onlySilentWord(text)) return "";
  let rest = text;
  // The word can hold itself. Nobody answers with it ten times over.
  for (let i = 0; i < 10; i++) {
    const next = rest.replace(whole, "").replace(cutOff, "");
    if (next === rest) return rest === text || !empty.test(rest) ? rest : "";
    rest = next;
  }
  // Only pieces of the word are left, or an answer that must not get lost.
  const pieces = /no|r(?:e(?:p(?:ly?)?)?)?/giu;
  return empty.test(rest.replace(pieces, "")) ? "" : rest;
}

/** Nothing but the word, even without its brackets. */
export const onlySilentWord = (text: string) => alone.test(text);

const tools = new Set(["Read", "Glob", "Grep", "Edit", "Write", "WebSearch"]);

// Even a basename or a tool argument can give away a private file.
export function groupStep(step: { name: string; text: string; said?: true }) {
  if (!step.said)
    return { name: tools.has(step.name) ? step.name : "Tool", text: "" };
  const said = withoutSilentWord(step.text);
  const text =
    /[\\/]|\.telegram-inbox|\d{8}-\d{6}-/.test(said) || onlySilentWord(said)
      ? ""
      : scrubSecrets(said)
          .slice(0, 120)
          .replace(/\p{Cs}/gu, "");
  return { name: "" as const, text, said: true as const };
}
