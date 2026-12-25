import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Link, useBlocker } from "@tanstack/react-router";
import { fieldLimits } from "@zack/core/text-limits";
import { type FormEvent, useId, useRef, useState } from "react";
import { useFormat, useT } from "../i18n";
import { ApiError, errorText, opQuery, opWithEvents } from "../lib/api";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { FieldMessage, Textarea } from "../ui/Input";
import { IconChevron } from "../ui/icons";
import { toast, undoToast } from "../ui/Toast";

const rulesQuery = opQuery("agent.rules", {});

/** The text every agent reads, among the workspace settings of its owner. */
export function AgentRules() {
  const t = useT();
  const format = useFormat();
  const client = useQueryClient();
  const { data, error: loadError } = useQuery(rulesQuery);
  const [draft, setDraft] = useState<string | null>(null);
  // The saved text this draft started from, and a newer one found on saving.
  const [base, setBase] = useState("");
  const [newer, setNewer] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const id = useId();
  const saved = data?.text ?? "";
  const text = draft ?? saved;
  const used = text.trim().length;
  const tooLong = used > fieldLimits.agentRules;
  const dirty = !!data && text.trim() !== saved;

  const blocker = useBlocker({
    shouldBlockFn: () => dirty,
    enableBeforeUnload: () => dirty,
    withResolver: true,
  });
  const stayButton = useRef<HTMLButtonElement>(null);

  const save = async (replaces: string) => {
    if (!dirty || tooLong || busy) return;
    setBusy(true);
    setError(null);
    try {
      const { data: next, events } = await opWithEvents("agent.rules", {
        text,
        replaces,
      });
      client.setQueryData(rulesQuery.queryKey, next);
      setDraft(null);
      const refresh = () => client.invalidateQueries({ queryKey: ["op"] });
      void refresh();
      const change = events[0];
      if (change)
        undoToast(t("agentRules.saved"), () => {
          void opWithEvents("history.revert", { id: change })
            .then(refresh)
            .catch((failure) => toast.error(errorText(failure)));
        });
    } catch (failure) {
      if (failure instanceof ApiError && failure.code === "conflict")
        await client
          .fetchQuery({ ...rulesQuery, staleTime: 0 })
          .then((now) => setNewer(now.text))
          .catch((lost) => setError(errorText(lost)));
      else setError(errorText(failure));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <form
        onSubmit={(event: FormEvent) => {
          event.preventDefault();
          void save(base);
        }}
        className="flex flex-col gap-1.5 py-2"
      >
        <label htmlFor={id} className="text-body font-medium text-text">
          {t("agentRules.title")}
        </label>
        <p id={`${id}-hint`} className="text-meta text-text-2">
          {t("agentRules.hint")}
        </p>
        <Textarea
          id={id}
          rows={4}
          value={text}
          disabled={!data || busy}
          placeholder={t("agentRules.placeholder")}
          aria-invalid={tooLong || undefined}
          aria-describedby={`${id}-hint ${id}-count ${id}-error`}
          onChange={(event) => {
            const { value } = event.target;
            if (draft === null) setBase(saved);
            // Back at the saved text there is no draft left.
            setDraft(value === saved ? null : value);
            setError(null);
          }}
          className="max-h-72 min-h-24 overflow-y-auto"
        />
        <div className="flex items-center justify-between gap-3">
          <span
            id={`${id}-count`}
            className={
              tooLong ? "text-[12px] text-glut" : "text-[12px] text-text-3"
            }
          >
            {t("agentRules.count", {
              used: format.number(used),
              limit: format.number(fieldLimits.agentRules),
            })}
          </span>
          <Button type="submit" disabled={!dirty || tooLong || busy}>
            {busy ? t("settings.saving") : t("agentRules.save")}
          </Button>
        </div>
        <FieldMessage id={`${id}-error`}>
          {error ?? (loadError ? errorText(loadError) : null)}
        </FieldMessage>
      </form>
      <Dialog
        open={newer !== null}
        onOpenChange={(open) => !open && setNewer(null)}
        title={t("agentRules.changedTitle")}
        description={t("agentRules.changedHint")}
        initialFocus={stayButton}
      >
        <p className="mx-6 mt-3 max-h-60 shrink-0 overflow-y-auto text-body wrap-anywhere whitespace-pre-wrap text-text">
          {newer || t("agentRules.changedEmpty")}
        </p>
        <div className="flex flex-wrap justify-end gap-2 px-6 pt-5 pb-6">
          <Button
            variant="danger"
            onClick={() => {
              setNewer(null);
              void save(newer ?? base);
            }}
          >
            {t("agentRules.replace")}
          </Button>
          <Button
            ref={stayButton}
            variant="primary"
            onClick={() => setNewer(null)}
          >
            {t("webTasks.stayAndKeep")}
          </Button>
        </div>
      </Dialog>
      <Dialog
        open={blocker.status === "blocked"}
        onOpenChange={(open) => !open && blocker.reset?.()}
        title={t("webTasks.notSavedTitle")}
        initialFocus={stayButton}
      >
        <div className="flex flex-wrap justify-end gap-2 px-6 pt-5 pb-6">
          <Button variant="danger" onClick={() => blocker.proceed?.()}>
            {t("webTasks.discardAndLeave")}
          </Button>
          <Button ref={stayButton} variant="primary" onClick={blocker.reset}>
            {t("webTasks.stayAndKeep")}
          </Button>
        </div>
      </Dialog>
    </>
  );
}

export const backgroundAiHash = "background-ai";

/** The way to the budget of background AI, on the Agents page. */
export function BackgroundAiLink() {
  const t = useT();
  return (
    <Link
      to="/agents"
      hash={backgroundAiHash}
      className="flex min-h-12 items-center justify-between gap-4 rounded-control text-body"
    >
      <span>
        <span className="block font-medium text-text">
          {t("webAgents.backgroundAi")}
        </span>
        <span className="block text-meta text-text-2">
          {t("agentRules.budgetHint")}
        </span>
      </span>
      <IconChevron className="shrink-0 text-text-2" />
    </Link>
  );
}
