import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useState } from "react";
import { errorText, op, opKey } from "../lib/api";
import { useActors } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { ActorName } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { Sheet, SheetClose } from "../ui/Dialog";
import { IconClose } from "../ui/icons";
import { toast, undoToast } from "../ui/Toast";
import { docQuery, historyQuery } from "./actions";
import { type DocDetail, editedAt, parseTime } from "./model";

/**
 * Every saved version of a document, newest first. Restoring writes the old
 * text as a new version, so it can be undone like any other edit.
 */
export function History({
  open,
  onOpenChange,
  slug,
  beforeRestore,
  onRestored,
}: {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  slug: string;
  beforeRestore: () => Promise<void>;
  onRestored: (doc: DocDetail) => void;
}) {
  const client = useQueryClient();
  const { byHandle } = useActors();
  const { data: versions } = useQuery({ ...historyQuery(slug), enabled: open });
  const [busy, setBusy] = useState<string | null>(null);

  const restore = async (id: string, previous?: string) => {
    setBusy(id);
    try {
      await beforeRestore();
      const doc = await op("doc.restore", { slug, version: id });
      client.setQueryData(docQuery(slug).queryKey, doc);
      onRestored(doc);
      void client.invalidateQueries({ queryKey: opKey("doc.history") });
      void client.invalidateQueries({ queryKey: opKey("doc.list") });
      onOpenChange(false);
      if (previous)
        undoToast("Version wiederhergestellt", () => void restore(previous));
    } catch (error) {
      toast.error(errorText(error));
    } finally {
      setBusy(null);
    }
  };

  return (
    <Sheet open={open} onOpenChange={onOpenChange} title="Versionen">
      <div className="flex h-14 shrink-0 items-center justify-between border-b border-line px-5">
        <h2 className="text-body font-medium">Versionen</h2>
        <SheetClose
          render={
            <Button
              variant="ghost"
              square
              aria-label="Schließen"
              icon={<IconClose />}
            />
          }
        />
      </div>
      <ol className="flex-1 overflow-y-auto overscroll-contain px-3 py-3">
        {versions?.map((version, index) => {
          const actor = byHandle.get(version.actor);
          const current = index === 0;
          return (
            <li
              key={version.id}
              className="group flex min-h-14 items-center gap-3 rounded-card px-3 py-2 transition-colors duration-150 hover-fine:bg-white/[0.03]"
            >
              <span
                aria-hidden="true"
                className={
                  current
                    ? "size-2 shrink-0 rounded-full bg-chrome"
                    : "size-2 shrink-0 rounded-full border border-line-strong"
                }
              />
              <div className="min-w-0 flex-1">
                <p className="truncate text-meta text-text">
                  <time
                    dateTime={new Date(parseTime(version.at)).toISOString()}
                    title={editedAt(version.at)}
                    suppressHydrationWarning
                  >
                    {timeAgo(new Date(parseTime(version.at)).toISOString())}
                  </time>
                  {current && <span className="text-text-3"> · aktuell</span>}
                </p>
                <p className="truncate text-[12px] text-text-3">
                  {actor ? <ActorName actor={actor} /> : `@${version.actor}`}
                  {version.title && <span> · {version.title}</span>}
                </p>
              </div>
              {!current && (
                <Button
                  size="sm"
                  variant="ghost"
                  disabled={busy !== null}
                  onClick={() => void restore(version.id, versions[0]?.id)}
                  className="opacity-0 group-hover:opacity-100 focus-visible:opacity-100 pointer-coarse:opacity-100"
                >
                  {busy === version.id ? "Stellt her …" : "Wiederherstellen"}
                </Button>
              )}
            </li>
          );
        })}
        {versions?.length === 0 && (
          <li className="px-3 py-8 text-center text-meta text-text-3">
            Noch keine Versionen.
          </li>
        )}
      </ol>
    </Sheet>
  );
}
