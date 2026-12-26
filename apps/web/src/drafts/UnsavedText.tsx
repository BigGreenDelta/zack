import { createContext, type ReactNode, useState } from "react";
import { useT } from "../i18n";
import { Dialog } from "../ui/Dialog";

export const KeepText = createContext<(text: string) => void>(() => {});

/** Outlive a closed editor, but never the signed-in session. */
export function UnsavedText({ children }: { children: ReactNode }) {
  const t = useT();
  const [queue, setQueue] = useState<string[]>([]);
  const text = queue[0];
  return (
    <KeepText value={(addition) => setQueue((items) => [...items, addition])}>
      {children}
      {text !== undefined && (
        <Dialog
          open
          onOpenChange={(open) => {
            if (!open) setQueue((items) => items.slice(1));
          }}
          title={t("webTasks.notSavedTitle")}
          description={
            text ? t("publish.copyChanges") : t("publish.closedUnsaved")
          }
        >
          {text && (
            <div className="px-6 py-5">
              <textarea
                readOnly
                value={text}
                aria-label={t("webTasks.notSavedTitle")}
                onFocus={(e) => e.currentTarget.select()}
                rows={6}
                className="well w-full resize-y p-3 text-body"
              />
            </div>
          )}
        </Dialog>
      )}
    </KeepText>
  );
}
