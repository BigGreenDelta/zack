import { useEffect, useRef, useState } from "react";
import { useFormat, useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useActors } from "../shell/data";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { IconTrash } from "../ui/icons";
import { toast, undoToast } from "../ui/Toast";
import { Field } from "../wiki/SuggestionDiff";
import type { Snapshot, useDraft } from "./useDraft";

type State = ReturnType<typeof useDraft>["draft"];
type Draft = NonNullable<Snapshot["draft"]>;

/** A stable space above the text, even before the first save. */
export function DraftBar({
  state,
  disabled,
}: {
  state: State;
  disabled?: boolean;
}) {
  const t = useT();
  const format = useFormat();
  const { byId } = useActors();
  const { target, snapshot, refresh, remember, settle, current, editor } =
    state;
  const draft = snapshot?.draft;
  const [compare, setCompare] = useState<Snapshot | null>(null);
  const [discarding, setDiscarding] = useState<Draft | null>(null);
  const [busy, setBusy] = useState(false);
  const running = useRef(false);
  const slot = useRef<HTMLDivElement>(null);
  const cancel = useRef<HTMLButtonElement>(null);
  const names = (row: Draft) =>
    new Intl.ListFormat(format.language).format(
      row.contributors.map((id) => byId.get(id)?.name ?? t("webWiki.jemand")),
    );
  const fail = (error: unknown) => {
    refresh();
    toast.error(errorText(error));
  };
  const run = async (action: () => Promise<void>) => {
    if (disabled || running.current) return;
    running.current = true;
    setBusy(true);
    try {
      await action();
    } catch (error) {
      fail(error);
    } finally {
      running.current = false;
      setBusy(false);
    }
  };
  const publish = () =>
    run(async () => {
      if (draft?.clash || !(await settle())) return;
      const saved = current()?.draft;
      if (!saved) return;
      const next = await op("draft.publish", {
        ...target,
        revision: saved.revision,
      });
      remember({ published: next.published, draft: next.draft });
      if (next.status === "published") toast(t("publish.published"));
      else toast.error(t("publish.changed"));
    });
  useEffect(() => {
    const root = slot.current?.parentElement;
    if (!root) return;
    const key = (event: KeyboardEvent) => {
      if (
        event.key !== "Enter" ||
        !(event.ctrlKey || event.metaKey) ||
        event.isComposing
      )
        return;
      event.preventDefault();
      event.stopPropagation();
      if (!event.repeat) void publish();
    };
    root.addEventListener("keydown", key, true);
    return () => root.removeEventListener("keydown", key, true);
  });

  const changes = () =>
    run(async () => {
      if (!draft?.clash && !(await settle())) return;
      const next = await op("draft.changes", target);
      const local = draft?.clash ? state.pending() : undefined;
      setCompare(
        local !== undefined &&
          next.draft?.revision === draft?.revision &&
          next.draft
          ? { ...next, draft: { ...next.draft, text: local } }
          : next,
      );
    });
  const confirm = () =>
    run(async () => {
      if (draft?.clash)
        return setDiscarding({ ...draft, text: state.pending() ?? draft.text });
      if (await settle()) setDiscarding(current()?.draft ?? null);
    });
  const discard = () =>
    run(async () => {
      if (!discarding) return;
      setDiscarding(null);
      const { revision, text, firstPublication } = discarding;
      const submitted = state.pending();
      const { published } = await op("draft.discard", { ...target, revision });
      const next = { published, draft: null };
      remember(next);
      state.reconcile(next, submitted);
      undoToast(t("publish.discarded"), () => {
        void op("draft.save", {
          ...target,
          text,
          replaces: published,
          revision: null,
          firstPublication,
        })
          .then((answer) => {
            refresh();
            if (answer.status === "clash") toast.error(t("publish.changed"));
          })
          .catch(fail);
      });
    });
  const keep = () =>
    run(async () => {
      if (!draft?.clash) return;
      const submitted = state.pending();
      const next = await op("draft.save", {
        ...target,
        draftId: draft.id,
        revision: draft.revision,
        replaces: draft.text,
        text: submitted ?? draft.text,
        resolveAgainst: snapshot.published,
      });
      const resolved = { published: next.published, draft: next.draft };
      remember(resolved);
      if (next.status !== "clash") state.reconcile(resolved, submitted);
    });
  const status =
    draft &&
    t("publish.status", {
      names: names(draft),
      time: format.clock(draft.since),
    });
  const off = busy || disabled || !editor;
  return (
    <div
      ref={slot}
      className="@container sticky top-0 z-10 pointer-events-none"
    >
      <div className="h-[102px] @[600px]:h-14 pt-1.5">
        {draft && (
          <div className="pointer-events-auto flex flex-col gap-1.5 rounded-[16px] bg-bg p-2 text-meta shadow-float @[600px]:flex-row @[600px]:items-center">
            <div className="flex min-w-0 flex-1 items-center gap-2 pl-1.5">
              <span className="size-2 shrink-0 rounded-full bg-bernstein" />
              <span
                role="status"
                className="line-clamp-2 text-text @[600px]:block @[600px]:truncate"
                title={status}
              >
                {status}
              </span>
            </div>
            <div className="flex items-center justify-end gap-1 @max-[420px]:[&_button]:px-1.5! @max-[360px]:[&_button]:text-[12px]!">
              <Button
                size="sm"
                variant="ghost"
                disabled={off}
                aria-label={t("publish.discard")}
                onClick={confirm}
              >
                <IconTrash className="@[430px]:hidden" size={15} />
                <span className="@max-[430px]:hidden">
                  {t("publish.discard")}
                </span>
              </Button>
              <Button
                size="sm"
                variant="ghost"
                disabled={off}
                onClick={changes}
              >
                {t("publish.changes")}
              </Button>
              {draft.clash ? (
                <Button size="sm" disabled={off} onClick={keep}>
                  {t("publish.keep")}
                </Button>
              ) : (
                <Button
                  size="sm"
                  variant="primary"
                  disabled={off}
                  onClick={publish}
                >
                  {t("publish.publish")}
                </Button>
              )}
            </div>
          </div>
        )}
      </div>
      {draft?.clash && (
        <p
          role="alert"
          className="pointer-events-auto bg-bg px-3 py-2 text-meta text-glut"
        >
          {t("publish.clash")}
        </p>
      )}
      <Dialog
        open={!!compare}
        onOpenChange={() => setCompare(null)}
        title={t("publish.changes")}
      >
        <div className="overflow-y-auto px-6 pt-3 pb-6">
          {compare?.draft && (
            <Field
              field="bodyMd"
              before={compare.published}
              after={compare.draft.text}
            />
          )}
        </div>
      </Dialog>
      <Dialog
        open={!!discarding}
        onOpenChange={() => setDiscarding(null)}
        initialFocus={cancel}
        title={t("publish.confirm", {
          names: discarding ? names(discarding) : "",
        })}
      >
        <div className="flex justify-end gap-2 px-6 pt-5 pb-6">
          <Button ref={cancel} onClick={() => setDiscarding(null)}>
            {t("webUi.cancel")}
          </Button>
          <Button variant="danger" onClick={discard}>
            {t("publish.discard")}
          </Button>
        </div>
      </Dialog>
    </div>
  );
}
