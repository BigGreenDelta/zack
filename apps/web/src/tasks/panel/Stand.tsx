import { useMutation, useQueryClient } from "@tanstack/react-query";
import { fieldLimits } from "@zack/core/text-limits";
import { useId, useRef, useState } from "react";
import { type PlainKey, useLanguage, useT } from "../../i18n";
import { op } from "../../lib/api";
import { Button } from "../../ui/Button";
import { cx } from "../../ui/cx";
import { FieldMessage, Input } from "../../ui/Input";
import { IconCheck, IconCopy, IconPencil } from "../../ui/icons";
import { toast } from "../../ui/Toast";
import { DictateButton } from "../Dictate";
import { type TaskDetail, timeAgo } from "../model";

/** The five lines of a Stand, in reading order; the peek shows three. */
export const standFields: Record<
  "goal" | "done" | "next" | "where" | "open",
  { label: PlainKey; hint: PlainKey }
> = {
  goal: { label: "webTasks.standGoal", hint: "webTasks.standGoalHint" },
  done: { label: "webTasks.standDone", hint: "webTasks.standDoneHint" },
  next: { label: "webTasks.standNext", hint: "webTasks.standNextHint" },
  where: { label: "webTasks.standWhere", hint: "webTasks.standWhereHint" },
  open: { label: "webTasks.standOpen", hint: "webTasks.standOpenHint" },
};
type Key = keyof typeof standFields;
const keys = Object.keys(standFields) as Key[];

/** Whether the task has a handover state worth showing near the top. */
export const hasStand = (task: TaskDetail) =>
  !!task.stand || !!task.clarifications?.length;

/**
 * The handover state of a task: where it stands, in five short lines, for
 * whoever carries on (mostly written by agents). Without one it is a single
 * quiet line that says what it is; with one it reads like a card.
 */
export function TaskStand({
  task,
  readOnly = false,
}: {
  task: TaskDetail;
  readOnly?: boolean;
}) {
  const t = useT();
  const language = useLanguage();
  const client = useQueryClient();
  const id = useId();
  const [open, setOpen] = useState(false);
  const [copied, setCopied] = useState(false);
  const stand = task.stand;
  const [draft, setDraft] = useState<Record<Key, string>>(
    () =>
      Object.fromEntries(keys.map((key) => [key, ""])) as Record<Key, string>,
  );
  const begin = () => {
    setDraft(
      Object.fromEntries(
        keys.map((key) => [key, stand?.[key] ?? ""]),
      ) as Record<Key, string>,
    );
    setOpen(true);
  };
  const save = useMutation({
    mutationFn: () => op("task.stand", { id: task.num, ...draft }),
    onSuccess: () => {
      setOpen(false);
      return client.invalidateQueries({ queryKey: ["op"] });
    },
  });

  const form = (
    <form
      className="grid gap-2.5"
      onSubmit={(event) => {
        event.preventDefault();
        save.mutate();
      }}
    >
      {keys.map((key) => (
        <label
          key={key}
          htmlFor={`${id}-${key}`}
          className="grid gap-1 text-meta text-text-2"
        >
          {t(standFields[key].label)}
          <StandLine
            id={`${id}-${key}`}
            value={draft[key]}
            hint={t(standFields[key].hint)}
            onChange={(value) =>
              setDraft((current) => ({
                ...current,
                [key]: value.slice(0, fieldLimits.standLine),
              }))
            }
            onCancel={() => setOpen(false)}
          />
        </label>
      ))}
      <FieldMessage>
        {save.isError
          ? t("webTasks.standValidation", { limit: fieldLimits.standLine })
          : null}
      </FieldMessage>
      <div className="flex gap-2">
        <Button
          type="submit"
          size="sm"
          variant="secondary"
          disabled={save.isPending}
          className="max-sm:h-11 pointer-coarse:h-11"
        >
          {t("webTasks.standSave")}
        </Button>
        <Button
          size="sm"
          variant="ghost"
          className="max-sm:h-11 pointer-coarse:h-11"
          onClick={() => setOpen(false)}
        >
          {t("webTasks.cancel")}
        </Button>
      </div>
    </form>
  );

  if (!hasStand(task))
    return open ? (
      <section className="glass-tile grid gap-2 rounded-[18px] p-3.5">
        <h3 className="font-semibold">{t("webTasks.standRecord")}</h3>
        <p className="text-meta text-text-2">{t("webTasks.standPrompt")}</p>
        {form}
      </section>
    ) : (
      <button
        type="button"
        onClick={begin}
        className="press -mx-2 flex min-h-9 items-center gap-2 rounded-control px-2 text-left text-meta text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-1 hover-fine:text-text focus-visible:outline-solid max-sm:min-h-11"
      >
        <span className="font-semibold text-text">
          {t("webTasks.standRecord")}
        </span>
        <span className="truncate">{t("webTasks.standShortHint")}</span>
      </button>
    );

  const lines = stand ? keys.filter((key) => stand[key]) : [];
  const copy = () => {
    if (!stand) return;
    void navigator.clipboard?.writeText(
      lines
        .map((key) => `${t(standFields[key].label)}: ${stand[key]}`)
        .join("\n"),
    );
    setCopied(true);
    toast(t("webWiki.kopiert"));
  };
  const tool =
    "press grid size-9 place-items-center rounded-full text-text-2 outline-none transition-colors duration-150 hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid max-sm:size-11 pointer-coarse:size-11";

  return (
    <section
      className={cx(
        "glass-tile relative grid gap-2.5 rounded-[18px] p-4 wrap-anywhere",
        // The current hand-off is the one to carry on from: a Strom hairline.
        stand?.current &&
          !open &&
          "shadow-[inset_0_0_0_1px_color-mix(in_oklab,var(--color-strom)_34%,transparent)]",
      )}
    >
      <div className="flex items-center gap-2">
        {stand?.current && (
          <span
            aria-hidden="true"
            className="size-1.5 shrink-0 rounded-full bg-strom"
          />
        )}
        <h3 className="text-meta font-semibold tracking-[0.01em] text-text">
          {t("webTasks.standHeading")}
          {stand?.current && stand.takenOverAt && t("webTasks.standTakenOver")}
        </h3>
        {stand?.at && (
          <time
            dateTime={stand.at}
            className="text-[12px] text-text-3 tabular-nums"
          >
            {timeAgo(stand.at, undefined, language)}
          </time>
        )}
        {!open && (
          <span className="-my-1.5 -mr-1.5 ml-auto flex items-center gap-0.5">
            {lines.length > 0 && (
              <button
                type="button"
                onClick={copy}
                onBlur={() => setCopied(false)}
                aria-label={t("webAgents.copy")}
                title={t("webAgents.copy")}
                className={tool}
              >
                {copied ? (
                  <IconCheck size={14} className="text-minze" />
                ) : (
                  <IconCopy size={14} />
                )}
              </button>
            )}
            {!readOnly && (
              <button
                type="button"
                onClick={begin}
                aria-label={t("webTasks.standRevise")}
                title={t("webTasks.standRevise")}
                className={tool}
              >
                <IconPencil size={14} />
              </button>
            )}
          </span>
        )}
      </div>
      {open ? (
        form
      ) : (
        <>
          {lines.length > 0 && (
            <dl className="grid gap-2">
              {lines.map((key) => (
                <div
                  key={key}
                  className="grid grid-cols-[minmax(0,7rem)_minmax(0,1fr)] gap-x-3 max-sm:grid-cols-1 max-sm:gap-y-0.5"
                >
                  <dt className="pt-px text-meta text-text-3">
                    {t(standFields[key].label)}
                  </dt>
                  <dd
                    className={cx(
                      "text-body",
                      key === "next" ? "font-medium text-text" : "text-text-2",
                    )}
                  >
                    {stand?.[key]}
                  </dd>
                </div>
              ))}
            </dl>
          )}
          {!!task.clarifications?.length && (
            <ul
              className={cx(
                "grid gap-1 text-meta text-text-2",
                lines.length > 0 && "border-t border-line pt-2.5",
              )}
            >
              {task.clarifications.map(({ question, answer }) => (
                <li key={question}>
                  <span className="text-text">{question}</span>
                  <span className="px-1.5 text-text-3">·</span>
                  {answer}
                </li>
              ))}
            </ul>
          )}
        </>
      )}
    </section>
  );
}

/** One line of the Stand, with the microphone at its end. */
function StandLine({
  id,
  value,
  hint,
  onChange,
  onCancel,
}: {
  id: string;
  value: string;
  hint: string;
  onChange: (value: string) => void;
  onCancel: () => void;
}) {
  const field = useRef<HTMLInputElement>(null);
  return (
    <span className="relative">
      <Input
        ref={field}
        id={id}
        value={value}
        placeholder={hint}
        maxLength={fieldLimits.standLine}
        required
        onChange={(event) => onChange(event.target.value)}
        onKeyDown={(event) => {
          if (event.key === "Escape") {
            event.stopPropagation();
            onCancel();
          }
        }}
        className="pr-12 max-sm:pr-14"
      />
      <span className="absolute top-1/2 right-1 -translate-y-1/2">
        <DictateButton field={field} onText={onChange} />
      </span>
    </span>
  );
}
