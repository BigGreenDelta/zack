import { type MouseEvent, useEffect, useRef, useState } from "react";
import { useFormat, useT } from "../i18n";
import { errorText, op } from "../lib/api";
import { useActors, useMe } from "../shell/data";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { Dialog } from "../ui/Dialog";
import { Textarea } from "../ui/Input";
import { IconAgent, IconMore, IconTrash } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { toast, undoToast } from "../ui/Toast";
import { Field } from "../wiki/SuggestionDiff";
import { publishShortcut } from "./shortcut";
import { Restored } from "./UnsavedText";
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
  const { byId, agents } = useActors();
  const me = useMe();
  const own = agents.filter((agent) => agent.ownerId === me.id);
  const [inviting, setInviting] = useState<Snapshot | null>(null);
  const { target, snapshot, refresh, remember, current, editor } = state;
  const draft = snapshot?.draft;
  const [compare, setCompare] = useState<Snapshot | null>(null);
  const [discarding, setDiscarding] = useState<Draft | null>(null);
  const [recovery, setRecovery] = useState<string | null>(null);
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
  const run = async (action: () => Promise<void>, editing = true) => {
    if ((editing && disabled) || running.current) return;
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
  const settle = async () => {
    if (await state.settle()) return true;
    toast.error(t("publish.notReady"));
    return false;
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
      if (!publishShortcut(event, editor?.view.dom)) return;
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
          replaces: discarding.base,
          restoreClash: discarding.clash,
          revision: null,
          firstPublication,
        })
          .then((answer) => {
            refresh();
            if (answer.status === "clash") setRecovery(text);
          })
          .catch((error) => {
            setRecovery(text);
            fail(error);
          });
      });
    });
  const keep = () =>
    run(async () => {
      if (!snapshot || !draft?.clash) return;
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
  const helpers = () =>
    run(async () => {
      const next = await op("draft.get", { ...target, helpers: true });
      if (!next.draft || next.draft.id !== draft?.id) {
        refresh();
        toast.error(t("publish.changed"));
        return;
      }
      setInviting(next);
    }, false);
  const invite = (agent: string, revoke: boolean) =>
    run(async () => {
      if (!inviting?.draft) return;
      setInviting(null);
      await op("draft.ask", {
        ...target,
        revision: inviting.draft.revision,
        draftId: inviting.draft.id,
        agent,
        revoke,
      });
      toast(
        revoke
          ? t("publish.removed", { agent })
          : t("publish.invited", { agent }),
      );
    }, false);
  const compact = target.kind !== "rules" && target.kind !== "page";
  // Blurring the editor can apply a deferred change and move the bar
  // between mouse down and click. Keep the selection until the action runs.
  const keepSelection = (event: MouseEvent) => {
    if (compact && editor?.isFocused) event.preventDefault();
  };
  const status =
    draft &&
    t(compact ? "publish.textStatus" : "publish.status", {
      names: names(draft),
      time:
        format.dayMonthYear(draft.since) === format.dayMonthYear(Date.now())
          ? format.clock(draft.since)
          : format.date(draft.since, {
              dateStyle: "medium",
              timeStyle: "short",
            }),
    });
  const off = busy || disabled || !editor;
  return (
    <div
      ref={slot}
      className={
        compact
          ? "@container pointer-events-none"
          : "@container sticky top-0 z-10 pointer-events-none"
      }
    >
      {state.discardRestored && <Restored discard={state.discardRestored} />}
      <div
        className={
          compact
            ? draft
              ? "pt-2"
              : "hidden"
            : "h-[102px] @[600px]:h-14 pt-1.5"
        }
      >
        {draft && (
          <div className="pointer-events-auto flex flex-col gap-1.5 rounded-[16px] bg-bg p-2 text-meta shadow-float @[600px]:flex-row @[600px]:items-center">
            <div className="flex min-w-0 flex-1 items-center gap-2 pl-1.5">
              <span className="size-2 shrink-0 rounded-full bg-bernstein" />
              <span
                role="status"
                className="line-clamp-2 text-text @[600px]:block @[600px]:truncate"
                title={status ?? undefined}
              >
                {status}
              </span>
              {(target.kind === "page" || target.kind === "task") &&
                own.length > 0 && (
                  <Menu
                    label={t("publish.more")}
                    trigger={
                      <Button
                        className="ml-auto"
                        variant="ghost"
                        size="sm"
                        square
                        icon={<IconMore size={15} />}
                      />
                    }
                    items={[
                      {
                        label: t("publish.help"),
                        icon: <IconAgent size={14} />,
                        disabled: busy,
                        onSelect: helpers,
                      },
                    ]}
                  />
                )}
            </div>
            <div
              className={cx(
                "flex items-center justify-end gap-1 @max-[420px]:[&_button]:px-1.5! @max-[360px]:[&_button]:text-[12px]!",
                compact && target.kind !== "task" && "flex-wrap gap-y-4",
              )}
            >
              <Button
                size="sm"
                variant="ghost"
                disabled={off}
                aria-label={t("publish.discard")}
                onMouseDown={keepSelection}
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
                onMouseDown={keepSelection}
                onClick={changes}
              >
                {t("publish.changes")}
              </Button>
              {draft.clash ? (
                <Button
                  size="sm"
                  disabled={off}
                  onMouseDown={keepSelection}
                  onClick={keep}
                >
                  {t("publish.keep")}
                </Button>
              ) : (
                <Button
                  size="sm"
                  variant="primary"
                  disabled={off}
                  onMouseDown={keepSelection}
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
          className="pointer-events-auto mt-1.5 rounded-[16px] bg-bg px-3 py-2 text-meta text-glut shadow-float"
        >
          {t("publish.clash")}
        </p>
      )}
      {recovery !== null && (
        <div className="pointer-events-auto grid max-h-[50vh] gap-2 overflow-auto bg-bg p-3 text-meta">
          <p role="alert">{t("publish.recover")}</p>
          <Textarea
            readOnly
            value={recovery}
            aria-label={t("publish.recover")}
          />
          <Button onClick={() => setRecovery(null)}>
            {t("publish.discard")}
          </Button>
        </div>
      )}
      <Dialog
        open={!!inviting}
        onOpenChange={() => setInviting(null)}
        title={t("publish.help")}
        description={t("publish.access")}
      >
        <div className="grid gap-2 overflow-y-auto px-6 pt-4 pb-6">
          {!inviting?.helpers?.length && <p>{t("publish.noHelpers")}</p>}
          {inviting?.helpers?.map(({ handle, invited }) => (
            <Button
              key={handle}
              disabled={busy}
              onClick={() => invite(handle, invited)}
            >
              {invited ? t("publish.remove", { agent: handle }) : `@${handle}`}
            </Button>
          ))}
        </div>
      </Dialog>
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
