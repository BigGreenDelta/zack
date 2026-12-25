import { useQuery } from "@tanstack/react-query";
import { useState } from "react";
import { useT } from "../i18n";
import { opQuery } from "../lib/api";
import { Button } from "../ui/Button";
import { lookMs, SuggestionBy, SuggestionDiff } from "./SuggestionDiff";
import { useDecideSuggestion } from "./suggestions";

/** The page's banner: what waits on the viewer, each with its difference. */
export function PageSuggestions({ slug }: { slug: string }) {
  const t = useT();
  const decide = useDecideSuggestion();
  const { data, isError } = useQuery(
    opQuery("suggestion.preview", { doc: slug }),
  );
  const [busy, setBusy] = useState(false);
  if (isError && !data)
    return (
      <p role="alert" className="text-meta text-text-2">
        {t("pageReview.bannerFailed")}
      </p>
    );
  if (!data?.suggestions.length) return null;
  const run = async (
    accept: boolean,
    suggestion: (typeof data.suggestions)[number],
  ) => {
    setBusy(true);
    await decide(accept, suggestion).catch(() => undefined);
    // The next one moves up under the same finger: a double tap must not take it.
    setTimeout(() => setBusy(false), lookMs);
  };
  return (
    <section
      id="vorschlaege"
      aria-label={t("webWiki.offeneVorschlaege")}
      className="flex scroll-mt-20 flex-col gap-2"
    >
      {data.suggestions.map((suggestion) => (
        <div
          key={suggestion.id}
          className="wiki-suggestion flex flex-col gap-3 rounded-[16px] bg-glut/10 px-4 py-3 shadow-[inset_0_0_0_1px_rgb(from_var(--color-glut)_r_g_b/0.34)]"
        >
          <div className="flex flex-wrap items-center justify-between gap-2">
            <SuggestionBy suggestion={suggestion} />
            <div className="flex shrink-0 gap-1.5">
              <Button
                size="sm"
                variant="primary"
                disabled={busy}
                onClick={() => void run(true, suggestion)}
              >
                {t("webWiki.uebernehmen")}
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={busy}
                onClick={() => void run(false, suggestion)}
              >
                {t("webWiki.verwerfen")}
              </Button>
            </div>
          </div>
          <SuggestionDiff suggestion={suggestion} />
        </div>
      ))}
    </section>
  );
}
