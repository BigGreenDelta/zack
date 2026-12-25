import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { useT } from "../i18n";
import { errorText, op, opKey, opQuery } from "../lib/api";
import { toast } from "../ui/Toast";
import { Toggle } from "./Toggle";

/** Suggestions for the viewer's pages: at once, or with the daily digest. */
export function SuggestionSettings() {
  const t = useT();
  const client = useQueryClient();
  const { data } = useQuery(opQuery("inbox.settings", {}));
  const [busy, setBusy] = useState(false);
  const change = async (now: boolean) => {
    setBusy(true);
    try {
      const next = await op("inbox.settings", {
        suggestions: now ? "now" : "daily",
      });
      client.setQueryData(opKey("inbox.settings", {}), next);
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(false);
    }
  };
  return (
    <section aria-labelledby="suggestions" className="flex flex-col gap-1">
      <h3
        id="suggestions"
        className="pb-1 text-eyebrow font-semibold text-text-3"
      >
        {t("nav.inbox")}
      </h3>
      <Toggle
        label={t("pageReview.settingLabel")}
        hint={t("pageReview.settingHint")}
        checked={data?.suggestions !== "daily"}
        disabled={!data}
        busy={busy}
        onChange={(value) => void change(value)}
      />
    </section>
  );
}
