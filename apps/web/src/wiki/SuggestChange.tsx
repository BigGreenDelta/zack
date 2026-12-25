import { useState } from "react";
import { useT } from "../i18n";
import { Button } from "../ui/Button";

/**
 * On a page the person has View in: says so, and once the title or the text
 * is changed, sends the change as a suggestion or takes it back. The page is
 * not saved by itself there: every pause would be another suggestion.
 */
export function SuggestChange({
  changed,
  onSend,
  onDiscard,
}: {
  changed: boolean;
  onSend: () => Promise<void>;
  onDiscard: () => void;
}) {
  const t = useT();
  const [busy, setBusy] = useState(false);
  return (
    <section
      aria-label={t("groups.suggestion")}
      className="glass-tile sticky top-2 z-10 mb-4 flex min-h-[52px] flex-wrap items-center gap-x-3 gap-y-2 rounded-[16px] px-4 py-2 text-meta"
    >
      <span className="min-w-0 flex-1 basis-60 text-text-2">
        {t("groups.viewOnlyPage")}
      </span>
      {changed && (
        <span className="flex gap-1.5">
          <Button
            size="sm"
            variant="primary"
            disabled={busy}
            onClick={async () => {
              setBusy(true);
              await onSend();
              setBusy(false);
            }}
          >
            {t("groups.sendSuggestion")}
          </Button>
          <Button size="sm" variant="ghost" disabled={busy} onClick={onDiscard}>
            {t("webWiki.verwerfen")}
          </Button>
        </span>
      )}
    </section>
  );
}
