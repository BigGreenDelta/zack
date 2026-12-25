import { useQueryClient } from "@tanstack/react-query";
import { useT } from "../i18n";
import { opKey } from "../lib/api";
import { useTaskActions } from "../tasks/actions";
import type { SuggestionPreview } from "./SuggestionDiff";

/**
 * Accepts or discards a suggestion as it was shown. When the page changed in
 * between, the server refuses and the difference is read again.
 */
export function useDecideSuggestion() {
  const t = useT();
  const client = useQueryClient();
  const actions = useTaskActions();
  return async (accept: boolean, { id, shown }: SuggestionPreview) => {
    try {
      await actions.run({
        name: accept ? "suggestion.apply" : "suggestion.dismiss",
        input: { id, shown },
        undoLabel: t(
          accept ? "webWiki.suggestionAccepted" : "webWiki.suggestionDiscarded",
        ),
      });
    } finally {
      await client.invalidateQueries({ queryKey: opKey("suggestion.preview") });
    }
  };
}
