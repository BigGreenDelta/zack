import { useQueries } from "@tanstack/react-query";
import { useNavigate } from "@tanstack/react-router";
import { pageCard, type SuggestionsCard } from "@zack/core/inbox-cards";
import { type ReactNode, useEffect, useState } from "react";
import { useT } from "../../i18n";
import { opQuery } from "../../lib/api";
import {
  lookMs,
  SuggestionBy,
  SuggestionDiff,
  type SuggestionPreview,
} from "../../wiki/SuggestionDiff";
import { useDecideSuggestion } from "../../wiki/suggestions";
import type { Card, CardOption, CardType } from "../contract";
import type { InboxItem } from "../model";

/**
 * Suggestions that wait on one of this person's pages: one card per page. It
 * shows them one after the other with their difference, and leaves with the
 * last one. Accepting writes exactly what the card shows.
 */

const own = (item: InboxItem) =>
  pageCard(item.meta)?.kind === "doc_suggestions";

/** What is on screen: another suggestion, or the same one with another difference. */
const lookOf = ({ id, shown }: SuggestionPreview) => `${id}:${shown}`;

/** Drawn on the top card only: says so once `look` has been on screen a moment. */
function Look({
  look,
  onSeen,
  children,
}: {
  look: string;
  onSeen: (look: string | null) => void;
  children: ReactNode;
}) {
  useEffect(() => {
    const timer = setTimeout(() => onSeen(look), lookMs);
    return () => {
      clearTimeout(timer);
      onSeen(null);
    };
  }, [look, onSeen]);
  return <div className="flex flex-col gap-3">{children}</div>;
}

function useCards(items: InboxItem[]): Card[] {
  const t = useT();
  const navigate = useNavigate();
  const decide = useDecideSuggestion();
  // Decided here and still in the list until it has been read again.
  const [decided, setDecided] = useState<ReadonlySet<string>>(new Set());
  const [later, setLater] = useState<ReadonlySet<string>>(new Set());
  // The next suggestion takes the place of the last one, under the same finger:
  // it can be decided only once it was there to be seen.
  const [seen, setSeen] = useState<string | null>(null);
  const rows = items.filter(own);
  const previews = useQueries({
    queries: rows.map((item) =>
      opQuery("suggestion.preview", {
        doc: (item.meta as SuggestionsCard).doc,
      }),
    ),
  });
  const mark = (id: string, on: boolean) =>
    setDecided((ids) => {
      const next = new Set(ids);
      if (on) next.add(id);
      else next.delete(id);
      return next;
    });

  return rows.map((item, index): Card => {
    const { doc, docTitle } = item.meta as SuggestionsCard;
    const { data, isError } = previews[index];
    const open = () =>
      void navigate({
        to: "/wiki/$slug",
        params: { slug: doc },
        hash: "vorschlaege",
      });
    const waiting = (data?.suggestions ?? []).filter(
      ({ id }) => !decided.has(id),
    );
    const suggestion =
      waiting.find(({ id }) => !later.has(id)) ?? waiting.at(0);
    const more = waiting.length > 1;
    const writing = waiting.length < (data?.suggestions.length ?? 0);
    const option = (
      accept: boolean,
      shown: SuggestionPreview | undefined,
    ): CardOption => ({
      label: t(accept ? "webWiki.uebernehmen" : "webWiki.verwerfen"),
      tone: accept ? "primary" : "danger",
      swipe: accept ? "right" : "left",
      disabled: !shown || writing || seen !== lookOf(shown),
      step: more,
      run: async () => {
        if (!shown) return;
        // While others wait the card stays and shows the next one.
        if (!more) return decide(accept, shown);
        mark(shown.id, true);
        // Read again by then: it is gone, or it waits again (also after an undo).
        await decide(accept, shown).catch(() => undefined);
        mark(shown.id, false);
      },
    });
    return {
      key: item.card,
      type: "page-suggestions",
      at: item.createdAt,
      eyebrow: more
        ? t("pageReview.suggestionOf", {
            number: (data?.suggestions.length ?? 0) - waiting.length + 1,
            count: data?.suggestions.length ?? 0,
          })
        : t("pageReview.suggestionEyebrow"),
      title: data?.title ?? docTitle,
      body: isError ? t("pageReview.previewFailed") : undefined,
      detail: suggestion && (
        <Look key={suggestion.id} look={lookOf(suggestion)} onSeen={setSeen}>
          <SuggestionBy suggestion={suggestion} clip />
          <SuggestionDiff suggestion={suggestion} />
        </Look>
      ),
      unfolded: true,
      rowSwipe: false,
      open,
      options: [
        option(true, suggestion),
        option(false, suggestion),
        ...(more && suggestion
          ? [
              {
                label: t("pageReview.next"),
                step: true,
                run: async () =>
                  setLater((ids) => {
                    const next = new Set(ids).add(suggestion.id);
                    // Once around: start again with the first one.
                    return waiting.every(({ id }) => next.has(id))
                      ? new Set()
                      : next;
                  }),
              },
            ]
          : []),
        {
          label: t("pageReview.openPage"),
          step: true,
          run: async () => open(),
        },
      ],
      items: [item],
    };
  });
}

export const cardType: CardType = {
  id: "page-suggestions",
  groupKey: (item) => (own(item) ? item.card : null),
  useCards,
};
