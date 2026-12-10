import { useEffect, useRef } from "react";
import { useLanguage, useT } from "../i18n";
import { useActors, useMe } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { Kbd } from "../ui/Kbd";
import type { Card } from "./contract";

/**
 * The same cards as the stack, one line each, in the same order: for seeing
 * everything at once. Nothing here knows a kind; a row is what a card says
 * about itself. The selected row answers to the arrow keys like the top card.
 */
export function List({
  cards,
  selected,
  onOpen,
}: {
  cards: Card[];
  /** The key of the selected card. */
  selected: string | undefined;
  onOpen: (key: string) => void;
}) {
  const t = useT();
  const refs = useRef(new Map<string, HTMLLIElement>());
  useEffect(() => {
    if (selected)
      refs.current.get(selected)?.scrollIntoView({ block: "nearest" });
  }, [selected]);
  return (
    <ul
      aria-label={t("webInbox.cards")}
      className="flex w-full flex-col gap-1.5"
    >
      {cards.map((card) => (
        <Row
          key={card.key}
          card={card}
          selected={card.key === selected}
          liRef={(element) => {
            if (element) refs.current.set(card.key, element);
            else refs.current.delete(card.key);
          }}
          onClick={() => onOpen(card.key)}
        />
      ))}
    </ul>
  );
}

function Row({
  card,
  selected,
  liRef,
  onClick,
}: {
  card: Card;
  selected: boolean;
  liRef: (element: HTMLLIElement | null) => void;
  onClick: () => void;
}) {
  const t = useT();
  const language = useLanguage();
  const actors = useActors();
  const me = useMe();
  const sender = card.from ? actors.byHandle.get(card.from.handle) : undefined;
  const right = card.options.find((option) => option.swipe === "right");
  const left = card.options.find((option) => option.swipe === "left");
  return (
    <li ref={liRef} aria-current={selected || undefined}>
      <button
        type="button"
        onClick={onClick}
        className={cx(
          "press flex min-h-14 w-full items-center gap-3 rounded-card px-3.5 py-2 text-left outline-none focus-visible:outline-2 focus-visible:outline-strom",
          selected ? "glass-lit" : "hover-fine:bg-fill-1",
        )}
      >
        <span className="grid size-[30px] shrink-0 place-items-center">
          {sender ? (
            <Avatar actor={sender} size="md" me={sender.handle === me.handle} />
          ) : (
            <span className="size-2 rounded-full bg-text-3" />
          )}
        </span>
        <span className="min-w-0 flex-1">
          <span className="block truncate text-body font-medium text-text">
            {card.title}
          </span>
          <span className="block truncate text-meta text-text-2">
            {card.from?.handle && (
              <>
                {card.from.handle}
                {card.from.viaAgent &&
                  ` ${t("taskHandover.viaAgent", { agent: card.from.viaAgent })}`}
                {" · "}
              </>
            )}
            {timeAgo(card.at, undefined, language)}
          </span>
        </span>
        {selected && (right || left) && (
          <span className="hidden shrink-0 items-center gap-3 text-meta text-text-2 sm:flex">
            {left && (
              <span className="flex items-center gap-1.5">
                <Kbd keys={["←"]} />
                {left.label.replace(" …", "")}
              </span>
            )}
            {right && (
              <span className="flex items-center gap-1.5">
                <Kbd keys={["→"]} />
                {right.label.replace(" …", "")}
              </span>
            )}
          </span>
        )}
        <Chip
          tone={
            card.chip === "draft"
              ? "draft"
              : card.chip === "gold"
                ? "gold"
                : "default"
          }
          className="max-sm:hidden"
        >
          {card.eyebrow}
        </Chip>
      </button>
    </li>
  );
}
