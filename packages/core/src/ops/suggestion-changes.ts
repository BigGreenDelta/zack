import { createHash } from "node:crypto";
import type * as s from "../db/schema.ts";

type Doc = typeof s.doc.$inferSelect;
type Suggestion = typeof s.docSuggestion.$inferSelect;

/** The fields a page suggestion changes, in the order a person reads them. */
const order = [
  "title",
  "kind",
  "standMd",
  "bodyMd",
  "agentNotes",
  "playbook",
  "standSources",
] as const;

/** What the page holds now and what accepting would write, field by field. */
export function suggestedChanges(doc: Doc, suggestion: Suggestion) {
  const empty = { bodyMd: "", kind: "note", standSources: [] };
  return order
    .filter((field) => Object.hasOwn(suggestion.base, field))
    .map((field) => ({
      field,
      before: doc[field] ?? null,
      after:
        suggestion[field] ??
        (field in empty ? empty[field as keyof typeof empty] : null),
    }));
}

/**
 * Names exactly the difference a person was shown. Accepting sends it back, so
 * a page that changed in between is shown again instead of overwritten.
 */
export function shownChange(doc: Doc, suggestion: Suggestion) {
  return createHash("sha256")
    .update(
      JSON.stringify([
        suggestion.id,
        doc.id,
        suggestion.mergeDocId,
        suggestedChanges(doc, suggestion),
      ]),
    )
    .digest("base64url")
    .slice(0, 22);
}

/** Whether the page still holds what the suggestion was written against. */
export const pageMovedOn = (doc: Doc, suggestion: Suggestion) =>
  suggestedChanges(doc, suggestion).some(
    ({ field, before }) =>
      JSON.stringify(before) !== JSON.stringify(suggestion.base[field] ?? null),
  );
