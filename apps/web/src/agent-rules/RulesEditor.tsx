import { useBlocker } from "@tanstack/react-router";
import type { OpOutput } from "@zack/core";
import { fieldLimits } from "@zack/core/text-limits";
import { useMemo, useRef, useState } from "react";
import { DraftBar } from "../drafts/DraftBar";
import { draftText, useDraft } from "../drafts/useDraft";
import { useFormat, useT } from "../i18n";
import { useActors } from "../shell/data";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { TextConflict } from "../wiki/editor/useSharedMarkdown";
import { useWikiEditor, WikiEditor } from "../wiki/editor/useWikiEditor";

export default function RulesEditor({
  rules,
}: {
  rules: OpOutput<"agent.rules">;
}) {
  const t = useT();
  const format = useFormat();
  const { list } = useActors();
  const people = useMemo(
    () => new Map(list.map((a) => [a.handle, a.name])),
    [list],
  );
  const value = useMemo(
    () => ({
      bodyMd: rules.text,
      updatedAt: rules.publishedAt ?? "",
    }),
    [rules],
  );
  const [initial] = useState(value);
  const [uploads, setUploads] = useState(0);
  const [typed, setTyped] = useState<number | null>(null);
  const { editor, callbacks } = useWikiEditor({
    markdown: initial.bodyMd,
    onChange: (current) => {
      schedule(current);
      setTyped(pending()?.length ?? null);
    },
    onUploads: (delta) => setUploads((n) => n + delta),
    onLeaveTop: () => editor?.commands.blur(),
    lookup: async (query) =>
      list
        .filter((a) => a.handle.startsWith(query.toLowerCase()))
        .slice(0, 6)
        .map((a) => ({
          id: a.id,
          group: t("webWiki.peopleGroup"),
          title: a.name,
          glyph: "@",
          hint: `@${a.handle}`,
          run: (e, range) =>
            e
              .chain()
              .focus()
              .deleteRange(range)
              .insertContent(`@${a.handle} `)
              .run(),
        })),
    people: () => people,
  });
  const {
    draft,
    schedule,
    pending,
    settle,
    save,
    status,
    conflict,
    choose,
    reset,
    base,
  } = useDraft({
    target: { kind: "rules" },
    editor,
    initial,
    value,
    onApplied: () => setTyped(null),
    paused: () => !!uploads || (typed ?? 0) > fieldLimits.agentRules,
  });
  const { snapshot } = draft;
  const used = typed ?? (snapshot ? draftText(snapshot) : rules.text).length;
  const tooLong = used > fieldLimits.agentRules;
  const blocker = useBlocker({
    shouldBlockFn: async () => !!uploads || !(await settle()),
    enableBeforeUnload: false,
    withResolver: true,
  });
  const stayButton = useRef<HTMLButtonElement>(null);
  return (
    <section
      aria-label={t("agentRules.title")}
      className="grid min-w-0 gap-2 py-2"
    >
      <p className="text-meta text-text-2">{t("agentRules.hint")}</p>
      <DraftBar state={draft} disabled={!!uploads || tooLong || !!conflict} />
      {snapshot?.draft && (
        <p role="status" className="text-meta text-text-2">
          {rules.publishedAt
            ? t("publish.rulesVersion", {
                date: format.dayMonth(rules.publishedAt),
              })
            : t("publish.noRules")}
        </p>
      )}
      {conflict && (
        <TextConflict choose={choose}>
          {t("agentRules.changedHint")}
        </TextConflict>
      )}
      <div className="min-h-36 min-w-0 rounded-[16px] bg-fill-1 p-4">
        {editor && <WikiEditor editor={editor} callbacks={callbacks} />}
      </div>
      <div className="flex flex-wrap justify-between gap-2 text-meta">
        <span
          aria-live="polite"
          className={tooLong ? "text-glut" : "text-text-3"}
        >
          {t("agentRules.count", {
            used: format.number(used),
            limit: format.number(fieldLimits.agentRules),
          })}
        </span>
        {status === "error" && (
          <Button size="sm" onClick={() => void save()}>
            {t("webWiki.nichtGespeichert")} · {t("webWiki.nochmal")}
          </Button>
        )}
      </div>
      <Dialog
        open={blocker.status === "blocked"}
        onOpenChange={(open) => !open && blocker.reset?.()}
        title={t("webTasks.notSavedTitle")}
        initialFocus={stayButton}
      >
        <div className="flex flex-wrap justify-end gap-2 px-6 pt-5 pb-6">
          <Button
            variant="danger"
            onClick={() => {
              reset(base.current);
              blocker.proceed?.();
            }}
          >
            {t("webTasks.discardAndLeave")}
          </Button>
          <Button ref={stayButton} variant="primary" onClick={blocker.reset}>
            {t("webTasks.stayAndKeep")}
          </Button>
        </div>
      </Dialog>
    </section>
  );
}
