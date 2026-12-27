import type { OpOutput } from "@zack/core";
import { useMemo, useState } from "react";
import { type PlainKey, useT } from "../i18n";
import { type DiffRow, textDiff } from "../lib/text-diff";
import { useActors } from "../shell/data";
import { ActorName } from "../ui/Avatar";
import { cx } from "../ui/cx";

export type SuggestionPreview =
  OpOutput<"suggestion.preview">["suggestions"][number];

/** How long a suggestion is on screen before it can be decided: longer than a double tap. */
export const lookMs = 700;

const fieldName: Record<string, PlainKey> = {
  title: "webInbox.fieldTitle",
  standMd: "webInbox.fieldStand",
  standSources: "webInbox.fieldSources",
  agentNotes: "webInbox.fieldAgentNotes",
  bodyMd: "webInbox.fieldBody",
  kind: "webInbox.fieldKind",
  playbook: "webInbox.fieldPlaybook",
};
const kindName: Record<string, PlainKey> = {
  note: "webWiki.notiz",
  entity: "webWiki.knowledgePage",
  playbook: "webWiki.playbook",
};

/** Longer than this it is folded, in lines of about 60 characters. */
const foldAt = 16;
const height = (row: DiffRow) =>
  row.type === "gap"
    ? 1
    : Math.max(
        1,
        Math.ceil(
          row.parts.reduce((sum, part) => sum + part.text.length, 0) / 60,
        ),
      );

const rowStyle = {
  same: "text-text-2",
  removed: "bg-glut/12 text-text",
  added: "bg-minze/14 text-text",
};
const sign = { same: "", removed: "-", added: "+" };

function Row({ row }: { row: DiffRow }) {
  const t = useT();
  if (row.type === "gap")
    return (
      <div className="px-2.5 py-1 text-[12px] text-text-3">
        {t("pageReview.unchangedLines", { count: row.lines })}
      </div>
    );
  const Tag =
    row.type === "removed" ? "del" : row.type === "added" ? "ins" : "div";
  return (
    <Tag className={cx("flex gap-1.5 px-2.5 no-underline", rowStyle[row.type])}>
      <span aria-hidden className="w-2.5 shrink-0 font-mono select-none">
        {sign[row.type]}
      </span>
      <span className="min-w-0 flex-1 whitespace-pre-wrap [overflow-wrap:anywhere]">
        {row.parts.map((part, index) =>
          part.changed ? (
            <span
              // biome-ignore lint/suspicious/noArrayIndexKey: the parts of one line never move
              key={index}
              className={cx(
                "rounded-[4px] font-semibold",
                row.type === "removed"
                  ? "bg-glut/26 line-through decoration-1"
                  : "bg-minze/30",
              )}
            >
              {part.text}
            </span>
          ) : (
            part.text || "\u00a0"
          ),
        )}
      </span>
    </Tag>
  );
}

export function Field({
  field,
  before,
  after,
}: SuggestionPreview["fields"][number]) {
  const t = useT();
  const [all, setAll] = useState(false);
  const rows = useMemo(() => {
    const words = (value: string | null) =>
      field === "kind" && value && kindName[value]
        ? t(kindName[value])
        : (value ?? "");
    return textDiff(words(before), words(after));
  }, [field, before, after, t]);
  const folds = rows.reduce((sum, row) => sum + height(row), 0) > foldAt;
  return (
    <div>
      <div className="mb-1 text-[12px] font-semibold text-text-3">
        {fieldName[field] ? t(fieldName[field]) : field}
      </div>
      {rows.every(({ type }) => type === "same" || type === "gap") ? (
        <p className="text-meta text-text-2">{t("pageReview.alreadyThere")}</p>
      ) : (
        <div className="overflow-hidden rounded-[10px] bg-well text-[13.5px] leading-[21px]">
          <div
            className={cx(
              "py-1.5",
              folds &&
                !all &&
                "max-h-[300px] overflow-hidden [mask-image:linear-gradient(to_bottom,#000_calc(100%-36px),transparent)]",
            )}
          >
            {rows.map((row, index) => (
              // biome-ignore lint/suspicious/noArrayIndexKey: the rows of one difference never move
              <Row key={index} row={row} />
            ))}
          </div>
          {folds && (
            <button
              type="button"
              aria-expanded={all}
              onClick={() => setAll(!all)}
              className="press flex min-h-8 w-full items-center px-2.5 text-meta font-medium text-text-2 outline-none hover-fine:text-text focus-visible:outline-2 focus-visible:-outline-offset-2 focus-visible:outline-strom pointer-coarse:min-h-11"
            >
              {t(all ? "pageReview.showLess" : "pageReview.showAll")}
            </button>
          )}
        </div>
      )}
    </div>
  );
}

/** Who suggests it and why; `clip` keeps a long reason from hiding the difference. */
export function SuggestionBy({
  suggestion,
  clip = false,
}: {
  suggestion: SuggestionPreview;
  clip?: boolean;
}) {
  const t = useT();
  const { byHandle } = useActors();
  const author = byHandle.get(suggestion.author);
  return (
    <p className={cx("min-w-0 text-meta text-text-2", clip && "line-clamp-3")}>
      <span className="font-semibold text-text">
        {t("webWiki.vorschlagVon")}{" "}
        {suggestion.listener ? (
          t("webAgents.aiWith", { agent: suggestion.listener })
        ) : author ? (
          <ActorName actor={author} />
        ) : (
          `@${suggestion.author}`
        )}
      </span>
      {suggestion.reason && ` · ${suggestion.reason}`}
    </p>
  );
}

/** Exactly what accepting writes: the page now and the page then. */
export function SuggestionDiff({
  suggestion,
}: {
  suggestion: SuggestionPreview;
}) {
  const t = useT();
  return (
    <div className="flex flex-col gap-3">
      {suggestion.pageChanged && (
        <p className="text-meta font-medium text-text">
          {t("pageReview.pageChanged")}
        </p>
      )}
      {suggestion.merges && (
        <p className="text-meta font-medium text-text">
          {t("pageReview.merges", { page: suggestion.merges.title })}
        </p>
      )}
      {suggestion.fields.map((field) => (
        <Field key={field.field} {...field} />
      ))}
    </div>
  );
}
