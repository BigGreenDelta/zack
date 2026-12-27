import { createContext, type ReactNode, useEffect, useState } from "react";
import { useT } from "../i18n";
import { op } from "../lib/api";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { browserWords, type WordStore } from "./localWords";
import type { Target } from "./useDraft";

export const KeepText = createContext<(text: string) => void>(() => {});
export const LocalWords = createContext<WordStore>(undefined);

export function Restored({ discard }: { discard: () => void }) {
  const t = useT();
  return (
    <div
      role="status"
      className="pointer-events-auto flex items-center gap-2 rounded-card bg-bg px-2 text-meta"
    >
      {t("publish.restoredWords")}
      <Button size="sm" variant="ghost" onClick={discard}>
        {t("publish.discard")}
      </Button>
    </div>
  );
}

/** Outlive a closed editor, but never the signed-in session. */
export function UnsavedText({
  person,
  children,
}: {
  person: string;
  children: ReactNode;
}) {
  const t = useT();
  const [queue, setQueue] = useState<string[]>([]);
  const [store, setStore] = useState<WordStore>();
  useEffect(() => {
    const words = browserWords(
      person,
      async (key) => {
        const [kind, id] = key.split(":");
        if (kind === "task-comment") return op("task.get", { id });
        if (kind === "idea-comment") return op("idea.get", { id });
        return op("draft.get", {
          kind: kind as Target["kind"],
          id: id || undefined,
        });
      },
      (addition) => setQueue((items) => [...items, addition]),
    );
    setStore(() => words);
  }, [person]);
  const text = queue[0];
  return (
    <KeepText value={(addition) => setQueue((items) => [...items, addition])}>
      <LocalWords value={store}>{children}</LocalWords>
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
