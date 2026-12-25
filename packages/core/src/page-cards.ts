/**
 * This fork's inbox cards about a wiki page: suggestions that wait on it, and
 * a report that something is missing or wrong. Both are rows of the author's
 * kind `notice` with one of these actions, so his tables stay as they are and
 * every app can at least show their title. Pure, so the browser loads it too.
 */
export const suggestionsAction = "review-suggestions";
export const reportAction = "review-report";
export const pageCardActions = [suggestionsAction, reportAction];

/** One card per page; what waits on it is read when it is shown. */
export type SuggestionsCard = {
  kind: "doc_suggestions";
  docId: string;
  doc: string;
  docTitle: string;
  /** Filed in bulk by an import: listed, but no push message. */
  quiet?: boolean;
};
export type ReportCard = {
  kind: "doc_report";
  /** The same report has the same key. */
  key: string;
  docId?: string;
  doc?: string;
  docTitle?: string;
  text: string;
  looked?: string;
  count: number;
  /** Handles of those who reported it, the first one first. */
  by: string[];
};
export type PageCard = SuggestionsCard | ReportCard;

/** The page card a row's `meta` describes, or null for any other row. */
export function pageCard(meta: unknown): PageCard | null {
  const kind = (meta as { kind?: unknown } | null | undefined)?.kind;
  return kind === "doc_suggestions" || kind === "doc_report"
    ? (meta as PageCard)
    : null;
}
