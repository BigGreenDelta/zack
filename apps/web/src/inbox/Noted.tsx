import { useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useActors, useProjects } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { cx } from "../ui/cx";
import type { Card, CardOption } from "./contract";

/** The option a row's main button runs: the card's right-hand one. */
export const keepOf = (card: Card): CardOption | undefined =>
  card.options.find((option) => option.swipe === "right") ??
  (card.options.length === 1 ? card.options[0] : undefined);
const dropOf = (card: Card): CardOption | undefined =>
  card.options.find((option) => option.swipe === "left");

/**
 * Records and notes: things nobody waits for. A different form from the
 * pile on purpose: flat rows, grouped by who wrote them, with a sentence that
 * says what this is, one action for all and one per row. It sits under the
 * pile, never in it, and is not counted. A harvest of many proposals is one
 * row ("44 Vorschläge aus der Ernte") with "Durchsehen", not 44 rows.
 */
export function Noted({
  cards,
  onChoose,
  onKeepAll,
}: {
  cards: Card[];
  onChoose: (card: Card, option: CardOption) => void;
  onKeepAll: () => void;
}) {
  const t = useT();
  const actors = useActors();
  if (!cards.length) return null;
  const batches = new Map<string, Card[]>();
  const groups = new Map<string, Card[]>();
  for (const card of cards) {
    if (card.batch) {
      batches.set(card.batch.key, [
        ...(batches.get(card.batch.key) ?? []),
        card,
      ]);
      continue;
    }
    const key = card.from?.handle ?? "";
    groups.set(key, [...(groups.get(key) ?? []), card]);
  }
  // The header action reaches single rows only; a harvest is reviewed first.
  const single = cards.filter((card) => !card.batch && keepOf(card));
  const keepsOnly = single.every(
    (card) => keepOf(card)?.label === t("webInbox.optionKeep"),
  );
  return (
    <section
      aria-label={t("webInbox.noted")}
      data-noted
      className="mt-10 w-full min-w-0 border-t border-line pt-5 wrap-anywhere tabular-nums [&_button]:touch-manipulation max-md:mb-24"
    >
      <header className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0 flex-1 basis-44">
          <h2 className="flex items-baseline gap-2 text-meta font-medium text-text-2">
            {t("webInbox.noted")}
            <span className="font-normal text-text-3">{cards.length}</span>
          </h2>
          <p className="mt-0.5 text-meta text-text-3">
            {t("webInbox.notedSentence")}
          </p>
        </div>
        {single.length > 0 && (
          <button
            type="button"
            onClick={onKeepAll}
            className="press h-bar shrink-0 rounded-full bg-fill-1 px-3.5 text-meta font-medium text-text-2 shadow-[inset_0_0_0_1px_var(--color-line)] outline-none hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid"
          >
            {keepsOnly ? t("webInbox.keepAll") : t("webInbox.tickAll")}
          </button>
        )}
      </header>
      <div className="mt-3 grid grid-cols-[minmax(0,1fr)] gap-3">
        {[...batches].map(([key, rows]) => (
          <Batch key={key} rows={rows} onChoose={onChoose} />
        ))}
        {[...groups].map(([handle, rows]) => {
          const actor = actors.byHandle.get(handle);
          return (
            <div key={handle}>
              <p className="flex items-center gap-2 py-1 font-mono text-[12.5px] text-text-2">
                {actor && <Avatar actor={actor} size="xs" />}
                {handle || t("webInbox.notes")}
              </p>
              <ul className="grid grid-cols-[minmax(0,1fr)]">
                {rows.map((card) => (
                  <Row key={card.key} card={card} onChoose={onChoose} />
                ))}
              </ul>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function Batch({
  rows,
  onChoose,
}: {
  rows: Card[];
  onChoose: (card: Card, option: CardOption) => void;
}) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const label = rows[0]?.batch?.label(rows.length) ?? "";
  return (
    <div>
      <div className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1">
        <p className="min-w-0 flex-1 basis-48 text-[15px] leading-5 text-text">
          {label}
        </p>
        <div className="flex shrink-0 items-center gap-1">
          <RowButton onClick={() => setOpen(!open)} expanded={open}>
            {open ? t("inbox.fold") : t("inbox.review")}
          </RowButton>
        </div>
      </div>
      {open && (
        <>
          <ul className="grid grid-cols-[minmax(0,1fr)] border-t border-line/60">
            {rows.map((card) => (
              <Row key={card.key} card={card} onChoose={onChoose} />
            ))}
          </ul>
          {/* Only after they were shown: accepting in a group is a decision about what is on screen. */}
          <div className="flex justify-end border-t border-line/60 py-1">
            <RowButton
              strong
              onClick={() => {
                for (const card of rows) {
                  const keep = keepOf(card);
                  if (keep) onChoose(card, keep);
                }
              }}
            >
              {t("inbox.adoptAll")}
            </RowButton>
          </div>
        </>
      )}
    </div>
  );
}

function Row({
  card,
  onChoose,
}: {
  card: Card;
  onChoose: (card: Card, option: CardOption) => void;
}) {
  const t = useT();
  const language = useLanguage();
  const projects = useProjects();
  const [expanded, setExpanded] = useState(card.type === "memory_digest");
  const keep = keepOf(card);
  const drop = dropOf(card);
  const project = card.project ? projects.bySlug.get(card.project) : undefined;
  return (
    <li className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 border-t border-line/60 py-2 first:border-t-0">
      <div className="min-w-0 flex-1 basis-48">
        <p className="line-clamp-2 text-[15px] leading-5 text-text max-sm:line-clamp-4">
          {card.title}
        </p>
        {card.answerLate && card.ask && (
          <p className="line-clamp-2 text-meta text-text-2">{card.ask}</p>
        )}
        <p className="flex items-center gap-1.5 text-meta text-text-2">
          {timeAgo(card.at, undefined, language)}
          {project && (
            <>
              <Bead hue={projects.hue(project.slug)} />
              <span className="truncate">{project.name}</span>
            </>
          )}
        </p>
      </div>
      <div className="flex shrink-0 items-center gap-1 max-sm:-ml-3">
        {card.detail && (
          <RowButton onClick={() => setExpanded(!expanded)} expanded={expanded}>
            {expanded ? t("inbox.fold") : t("webInbox.details")}
          </RowButton>
        )}
        {card.open && (
          <RowButton onClick={() => card.open?.()}>
            {t("webInbox.open")}
          </RowButton>
        )}
        {card.answerLate && (
          <RowButton onClick={card.answerLate}>
            {t("webInbox.answerAnyway")}
          </RowButton>
        )}
        {drop && (
          <RowButton onClick={() => onChoose(card, drop)}>
            {drop.label}
          </RowButton>
        )}
        {keep && (
          <RowButton strong onClick={() => onChoose(card, keep)}>
            {keep.label}
          </RowButton>
        )}
      </div>
      {expanded && card.detail && (
        <div className="w-full pt-2">{card.detail}</div>
      )}
    </li>
  );
}

function RowButton({
  children,
  strong,
  expanded,
  onClick,
}: {
  children: React.ReactNode;
  strong?: boolean;
  expanded?: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      aria-expanded={expanded}
      onClick={onClick}
      className={cx(
        "press min-h-11 rounded-control px-3 text-meta font-medium last:-mr-3 outline-none focus-visible:outline-2 focus-visible:outline-strom",
        strong
          ? "text-strom-ink hover-fine:bg-fill-2"
          : "text-text-2 hover-fine:bg-fill-2",
      )}
    >
      {children}
    </button>
  );
}
