import { textDiff } from "../lib/text-diff";

/** Offer the unsaved additions for copying, without redisplaying the draft. */
export function additions(before: string, after: string) {
  return textDiff(before, after)
    .flatMap((row) =>
      row.type === "added"
        ? row.parts
            .filter((part) => row.parts.length === 1 || part.changed)
            .map((part) => part.text)
        : [],
    )
    .join("\n")
    .trim();
}

/** Someone discarded the draft while we were adding to a line that was
 * itself extended in the draft. Carry over only the new suffix. Leave
 * replacements and uncertain matches for the ordinary conflict prompt. */
export function afterDiscard(before: string, mine: string, published: string) {
  const old = before.replace(/\n+$/, "").split("\n");
  const edited = mine.replace(/\n+$/, "").split("\n");
  const plain = published.replace(/\n+$/, "");
  const live = plain.split("\n");
  if (old.length !== edited.length || live.length !== old.length) return null;
  for (const [i, line] of old.entries()) {
    if (line === edited[i]) continue;
    if (!live[i] || !line.startsWith(live[i]) || !edited[i].startsWith(line))
      return null;
    const gap = line !== live[i] && /\S$/.test(live[i]) ? " " : "";
    live[i] += edited[i].slice(line.length).replace(/^(?=[\p{L}\p{N}])/u, gap);
  }
  return live.join("\n") + published.slice(plain.length);
}
