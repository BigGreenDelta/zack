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
