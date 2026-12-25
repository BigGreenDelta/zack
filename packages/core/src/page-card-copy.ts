import { type Language, t } from "@zack/i18n";
import type { PageCard } from "./page-cards.ts";

/** A page card's title in its reader's language, as every app shows it. */
export function formatPageCard(card: PageCard, language: Language) {
  if (card.kind === "doc_suggestions")
    return t(language, "pageReview.suggestionsTitle", { page: card.docTitle });
  return card.docTitle
    ? t(language, "pageReview.reportTitle", { page: card.docTitle })
    : t(language, "pageReview.reportTitleNoPage");
}
