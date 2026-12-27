import { type ReactNode, useEffect, useRef, useState } from "react";
import { ClassicHead, ClassicOption, type Source } from "../classic/CardParts";
import { useLanguage, useT } from "../i18n";
import { StoredText } from "../markdown/StoredText";
import { useClassic } from "../settings/view";
import { useActors, useMe, useProjects } from "../shell/data";
import { type Actor, timeAgo } from "../tasks/model";
import { taskAddress } from "../tasks/task-link";
import { Avatar } from "../ui/Avatar";
import { cx } from "../ui/cx";
import { IconArrowRight, IconInbox } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import type { Card, CardOption, CardReply } from "./contract";

/**
 * What every card looks like, whatever it is. The same regions in the same
 * places: sender and label on top, the headline, a body that gives way, the
 * question, up to four options, and the free-text answers. Long requests
 * scroll above the decisions so the actions stay reachable.
 */
export function CardFrame({
  page = false,
  card,
  active,
  detailOpen,
  armed,
  onChoose,
  onReply,
  onToggleDetail,
  replyRefs,
  step,
  footer,
  numbered = true,
}: {
  /** On a page of its own (Classic's Inbox): as tall as it needs. */
  page?: boolean;
  card: Card;
  /** The top card: its controls work. */
  active: boolean;
  detailOpen: boolean;
  /** Label of the option that a swipe or key armed: it asks for one more. */
  armed?: string;
  onChoose: (option: CardOption) => void;
  onReply: (reply: CardReply, value: string) => void;
  onToggleDetail: () => void;
  replyRefs?: (
    index: number,
  ) => (element: HTMLInputElement | HTMLButtonElement | null) => void;
  /** Where in the pile it lies ("1 von 4"), as the way to all of them. */
  step?: ReactNode;
  /** The quiet row at the foot: put away, next, back. */
  footer?: ReactNode;
  /** The keys 1 to 4 answer here, so the answers show them. */
  numbered?: boolean;
}) {
  const t = useT();
  const classic = useClassic();
  const actors = useActors();
  const projects = useProjects();
  const me = useMe();
  const sender = card.from ? actors.byHandle.get(card.from.handle) : undefined;
  const listener = card.items[0]?.listener;
  const kind = sender?.kind ?? card.from?.kind ?? null;
  const agent = kind === "agent";
  const project = card.project ? projects.bySlug.get(card.project) : undefined;
  const hasDetail = !!card.detail && !card.unfolded;
  // Requests can contain whole key collections. Keep the decision buttons
  // together outside a single scrolling region, even on a short phone.
  const request = card.type === "request";
  const keyChoices = !!card.selection?.groups;
  // The fade only when the body is cut: a short body ends crisp.
  const body = useRef<HTMLDivElement | null>(null);
  const [clipped, setClipped] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: measure again when the card or the open detail swaps the body's content
  useEffect(() => {
    const element = body.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const measure = () =>
      setClipped(
        element.scrollHeight - element.scrollTop > element.clientHeight + 1,
      );
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    if (element.firstElementChild) observer.observe(element.firstElementChild);
    element.addEventListener("scroll", measure, { passive: true });
    return () => {
      observer.disconnect();
      element.removeEventListener("scroll", measure);
    };
  }, [card, detailOpen]);
  const owner = sender?.ownerId ? actors.byId.get(sender.ownerId) : undefined;
  const source: Source = !card.from
    ? "system"
    : !agent
      ? "person"
      : !owner || owner.id === me.id
        ? "own"
        : "other";
  const receiver = card.to ? actors.byHandle.get(card.to.handle) : undefined;
  const name = card.from
    ? sender?.kind === "human"
      ? sender.name
      : card.from.handle
    : "Zack";

  const choices = card.selection && (
    <fieldset disabled={!active} className="grid min-w-0 gap-1">
      <legend className={keyChoices ? "sr-only" : "text-meta text-text-2"}>
        {card.selection.legend ?? t("webUi.multipleAnswers")}
      </legend>
      {(
        card.selection.groups ?? [
          {
            heading: "",
            choices: card.selection.choices.map((value) => ({
              value,
              label: value,
            })),
          },
        ]
      ).map((group) => (
        <div key={group.heading} className="contents">
          {group.heading && (
            <p className="mt-1 text-meta font-semibold text-text-2 [overflow-wrap:anywhere]">
              {group.heading}
            </p>
          )}
          {group.choices.map(({ value: choice, label }) => (
            <label
              key={choice}
              className="flex min-h-11 min-w-0 cursor-pointer items-center gap-2 rounded-control bg-fill-1 px-3 py-1.5 [overflow-wrap:anywhere]"
            >
              <input
                type="checkbox"
                data-inbox-choice
                checked={card.selection?.values.includes(choice)}
                onChange={() => card.selection?.toggle(choice)}
              />
              {choice === card.selection?.recommended
                ? t("webInbox.recommendedSuffix", { label })
                : label}
            </label>
          ))}
          {"description" in group && group.description && (
            <p className="text-meta text-text-2">{group.description}</p>
          )}
        </div>
      ))}
    </fieldset>
  );

  const factList = card.facts && (
    <dl
      className={cx(
        "grid gap-2.5 text-[15px] leading-[22px]",
        !keyChoices && "pt-1 pb-3",
      )}
    >
      {card.facts.map(({ name, value, words }) => (
        <div
          key={name}
          className={
            keyChoices
              ? "flex min-w-0 flex-wrap gap-x-2"
              : "grid min-w-0 gap-0.5"
          }
        >
          <dt className="text-meta font-semibold text-text-2">{name}</dt>
          <dd
            className={cx(
              "text-[13.5px] whitespace-pre-wrap text-text",
              !keyChoices && !words && "font-mono",
              words && "text-[15px]",
            )}
          >
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );

  // A row of its own for the answer that is meant and for every answer that
  // says what it leads to; short refusals share a row.
  const wide = (option: CardOption) =>
    option.tone === "primary" || !!card.question || !!option.hint;
  const short = card.options.filter((option) => !wide(option)).length;
  return (
    <div
      className={cx(
        "relative flex min-w-0 flex-col gap-3 overflow-y-auto tabular-nums wrap-anywhere [&_button]:touch-manipulation",
        page
          ? "max-h-[max(360px,calc(100dvh-220px-var(--dock,0px)-var(--desks)))] overscroll-contain [scrollbar-gutter:stable_both-edges] px-4 pt-4 pb-[18px] max-md:gap-2"
          : "no-scrollbar h-full min-h-[inherit] px-[22px] pt-5 pb-3 max-md:max-h-[max(400px,calc(100dvh-118px-var(--dock)-var(--safe-top)-var(--card-top,0px)))] max-md:gap-2.5 max-md:px-4 max-md:pt-4 md:overscroll-contain",
      )}
      data-form={card.question ? "question" : undefined}
    >
      {/* Someone is stopped until you act: Classic lights the card from its top edge. */}
      {classic && (!!card.question || !!card.waiting) && (
        <span
          aria-hidden="true"
          className="edge-glut pointer-events-none absolute top-0 left-1/2 h-[3px] w-28 -translate-x-1/2 rounded-b-full"
        />
      )}

      {/* biome-ignore lint/a11y/noStaticElementInteractions: keyboard users can scroll the request without moving the stack */}
      <div
        ref={request ? body : undefined}
        tabIndex={active && request ? 0 : undefined}
        onKeyDown={(event) => {
          if (request && event.key.startsWith("Arrow")) event.stopPropagation();
        }}
        className={
          request
            ? cx(
                "no-scrollbar flex min-h-24 flex-col gap-3 overflow-y-auto touch-pan-y rounded-[10px] outline-none focus-visible:outline-2 focus-visible:outline-strom max-md:gap-2.5 [&>*]:shrink-0",
                clipped &&
                  "[mask-image:linear-gradient(to_bottom,#000_calc(100%-22px),transparent)]",
              )
            : "contents"
        }
      >
        {classic ? (
          <ClassicHead
            card={card}
            source={source}
            sender={sender}
            owner={owner?.name}
            keyChoices={keyChoices}
            step={step}
          />
        ) : (
          <div
            className="relative flex shrink-0 items-center gap-[11px]"
            data-source={source}
          >
            <Face
              handle={card.from?.handle}
              actor={sender}
              me={card.from?.handle === me.handle}
            />
            {card.to && (
              <>
                <IconArrowRight
                  size={14}
                  aria-hidden="true"
                  className="-mx-1 shrink-0 text-text-2"
                />
                <Face handle={card.to.handle} actor={receiver} />
              </>
            )}
            <div className="grid min-w-0 flex-1 gap-px">
              <span className="flex h-5 min-w-0 items-center gap-2 text-body leading-5 text-text">
                <span className="min-w-0 flex-1 truncate font-semibold">
                  {name}
                  {card.to && (
                    <span className="font-normal text-text-2">
                      {" "}
                      {t("desks.handsShort", { to: card.to.handle })}
                    </span>
                  )}
                </span>
                {step}
              </span>
              <Sub
                card={card}
                active={active}
                project={project?.name}
                owner={source === "other" ? owner?.name : undefined}
              />
            </div>
          </div>
        )}

        <h2
          className={cx(
            "relative shrink-0 font-semibold tracking-[-0.024em] text-balance hyphens-auto text-text glass:mt-1",
            !request && "line-clamp-4",
            classic
              ? keyChoices
                ? "text-[20px] leading-6"
                : cx(
                    "text-[25px] leading-[29px]",
                    request && "max-sm:text-[20px] max-sm:leading-6",
                  )
              : keyChoices
                ? "text-[21px] leading-[25px]"
                : card.title.length > 90
                  ? "text-[21px] leading-[26px] tall:text-[24px] tall:leading-[29px]"
                  : "text-[24px] leading-[28px] tall:text-[29px] tall:leading-[33px]",
          )}
        >
          {card.title}
        </h2>

        {listener && (
          <p className="relative -mt-1 text-meta text-text-2 wrap-anywhere">
            {t("webAgents.aiWith", { agent: listener })}
          </p>
        )}
        {card.why && (!detailOpen || keyChoices) && (
          <p
            className={cx(
              "relative -mt-1 shrink-0 text-[14px] leading-5 text-text-2",
              !request && "line-clamp-2",
            )}
          >
            {card.why}
          </p>
        )}

        {keyChoices && choices}
        {/* The one part that gives way. Facts (what is approved) and open
          details scroll; a plain body is cut with a fade. */}
        {/* biome-ignore lint/a11y/noStaticElementInteractions: arrows scroll this text instead of moving the stack */}
        <div
          tabIndex={
            active && !request && (detailOpen || card.facts) ? 0 : undefined
          }
          title={card.facts ? t("webInbox.factsTitle") : undefined}
          // A click must not trap the arrow keys here: only Tab reaches the text.
          onMouseDown={(event) => event.preventDefault()}
          onKeyDown={(event) => {
            // Arrows scroll the text here, they do not move the stack.
            if (event.key.startsWith("Arrow")) event.stopPropagation();
          }}
          ref={request ? undefined : body}
          className={cx(
            "relative min-h-0 shrink md:overscroll-contain rounded-[10px] outline-none focus-visible:outline-2 focus-visible:outline-strom",
            request
              ? "empty:hidden"
              : detailOpen || card.facts
                ? "max-h-[clamp(160px,calc(100dvh-440px),440px)] min-h-24 touch-pan-y overflow-y-auto"
                : "max-h-[clamp(96px,calc(100dvh-560px),300px)] overflow-hidden",
            !request &&
              (!detailOpen || card.unfolded) &&
              !card.facts &&
              clipped &&
              "[mask-image:linear-gradient(to_bottom,#000_calc(100%-28px),transparent)]",
          )}
        >
          {detailOpen && card.detail && !keyChoices ? (
            <>
              {factList}
              {card.detail}
            </>
          ) : (
            <>
              {card.body && card.type === "task" ? (
                <StoredText
                  compact
                  flattenTables
                  className="leading-6 glass:text-[16px] glass:text-text-2 classic:text-[16.5px] classic:text-contrast/90"
                >
                  {card.body}
                </StoredText>
              ) : (
                card.body && (
                  <p className="whitespace-pre-line leading-6 glass:text-[16px] glass:text-text-2 classic:text-[16.5px] classic:text-contrast/90">
                    {card.body}
                  </p>
                )
              )}
              {factList}
            </>
          )}
        </div>

        {(card.ask || hasDetail) && (
          <div className="relative flex shrink-0 items-start gap-3">
            <p
              className={cx(
                "min-w-0 flex-1",
                card.askTone === "quiet"
                  ? "text-meta text-text-2"
                  : "text-[15px] leading-[22px] font-medium",
                card.askTone === "danger"
                  ? "text-glut-ink"
                  : card.askTone !== "quiet" && "text-text",
                !card.ask && "invisible",
              )}
            >
              {card.ask ?? "·"}
            </p>
            {hasDetail && (
              <button
                type="button"
                tabIndex={active ? 0 : -1}
                onClick={onToggleDetail}
                aria-expanded={detailOpen}
                className="press touch-hit flex min-h-7 shrink-0 items-center gap-1.5 rounded-control px-2 text-meta font-medium outline-none focus-visible:outline-2 focus-visible:outline-strom glass:text-text-2 glass:underline glass:decoration-line-strong glass:underline-offset-4 glass:hover-fine:text-text classic:text-strom-ink"
              >
                {detailOpen ? t("webInbox.less") : t("webInbox.details")}
                <Kbd keys={["D"]} />
              </button>
            )}
          </div>
        )}

        {!keyChoices && choices}
        {keyChoices && detailOpen && card.detail}
      </div>
      <div
        className={cx(
          "relative mt-auto grid shrink-0 grid-cols-2",
          classic
            ? cx("gap-2", request && "border-t border-line pt-2")
            : "gap-[9px] pt-1",
        )}
      >
        {card.options.map((option, index) =>
          // Open already: the way to the details has done its job.
          option.details && detailOpen ? null : classic ? (
            <ClassicOption
              key={option.label}
              option={option}
              index={index}
              numbered={numbered}
              tall={!!card.question}
              armed={armed === option.label}
              disabled={!active || !!option.disabled}
              onChoose={() => onChoose(option)}
            />
          ) : (
            <OptionRow
              key={option.label}
              option={option}
              index={index}
              numbered={numbered}
              wide={wide(option) || (short % 2 === 1 && lastShort(card, index))}
              tall={!!card.question}
              armed={armed === option.label}
              disabled={!active || !!option.disabled}
              onChoose={() => onChoose(option)}
            />
          ),
        )}
        {card.replies?.map((reply, index) => (
          <ReplyRow
            key={reply.label}
            draftKey={`${card.key}:${index}`}
            reply={reply}
            startClosed={keyChoices}
            disabled={!active}
            first={index === 0}
            named={classic || !!reply.secret || (card.replies?.length ?? 0) > 1}
            inputRef={active ? replyRefs?.(index) : undefined}
            onSubmit={(value) => onReply(reply, value)}
          />
        ))}
        {!card.selection && !card.options.length && !card.replies?.length && (
          <p className="col-span-2 text-meta text-text-2">
            {t("webInbox.noOptions")}
          </p>
        )}
        {footer && <div className="col-span-2">{footer}</div>}
      </div>
    </div>
  );
}

/** The last of the short answers: alone in its row, it takes all of it. */
const lastShort = (card: Card, index: number) =>
  !card.options
    .slice(index + 1)
    .some((option) => option.tone !== "primary" && !option.hint);

/** Who: their disc, or the agent's plate, large and in full contrast. */
function Face({
  handle,
  actor,
  me,
}: {
  handle?: string;
  actor?: Actor;
  me?: boolean;
}) {
  if (actor) return <Avatar actor={actor} size="lg" me={me} />;
  return (
    <span
      aria-hidden="true"
      title={handle}
      className="grid size-9 shrink-0 place-items-center rounded-[11px] bg-fill-2 text-text-2"
    >
      <IconInbox size={16} />
    </span>
  );
}

/** What it is, whose agent, project, number (which opens it), time. */
function Sub({
  card,
  active,
  project,
  owner,
}: {
  card: Card;
  active: boolean;
  project?: string;
  /** Whose agent it is, unless it is one of yours. */
  owner?: string;
}) {
  const t = useT();
  const language = useLanguage();
  const facts = [
    // Two faces and an arrow already say that it is a hand-over.
    !card.to && card.eyebrow,
    owner && t("webInbox.agentOf", { owner }),
    project,
    card.from?.viaAgent &&
      t("taskHandover.viaAgent", { agent: card.from.viaAgent }),
    ...(card.meta ?? []),
    card.at && timeAgo(card.at, undefined, language),
  ].filter((fact): fact is string => !!fact);
  return (
    // One line: what does not fit whole is left out, never cut in the middle.
    <span className="flex h-[18px] min-w-0 flex-wrap overflow-hidden text-meta text-text-2">
      {facts.map((fact, index) => (
        <span key={fact} className="flex max-w-full min-w-0 whitespace-pre">
          {index > 0 && (
            <span aria-hidden="true" className="text-text-3">
              {" · "}
            </span>
          )}
          {card.open && taskAddress(fact) ? (
            <button
              type="button"
              tabIndex={active ? 0 : -1}
              onClick={card.open}
              title={t("webInbox.open")}
              aria-label={`${t("webInbox.open")}: ${fact}`}
              className="touch-hit rounded-[4px] underline decoration-line-strong underline-offset-3 outline-none hover-fine:text-text focus-visible:outline-solid"
            >
              {fact}
            </button>
          ) : (
            <span
              // "vor 2 Minuten" may be a minute older by the first paint.
              suppressHydrationWarning
              className={cx(
                "truncate",
                fact === card.eyebrow &&
                  card.chip === "gold" &&
                  "font-medium text-glut-ink",
              )}
            >
              {fact}
            </span>
          )}
        </span>
      ))}
    </span>
  );
}

const optionTone = {
  plain: "key hover-fine:brightness-[1.08]",
  primary: "chrome-face hover-fine:brightness-[1.04]",
  danger: "key hover-fine:brightness-[1.08]",
};

/** One answer as a key of metal; the one that is meant is polished. */
function OptionRow({
  option,
  index,
  numbered,
  wide,
  tall,
  armed,
  disabled,
  onChoose,
}: {
  option: CardOption;
  index: number;
  numbered: boolean;
  /** It has the row to itself. */
  wide: boolean;
  tall: boolean;
  armed: boolean;
  disabled: boolean;
  onChoose: () => void;
}) {
  const t = useT();
  const primary = option.tone === "primary";
  const hint = armed ? t("webInbox.again") : option.hint;
  return (
    <button
      type="button"
      data-key
      data-option={option.tone ?? "plain"}
      disabled={disabled}
      tabIndex={disabled ? -1 : 0}
      onClick={onChoose}
      aria-keyshortcuts={numbered ? String(index + 1) : undefined}
      className={cx(
        "press flex w-full min-w-0 items-center gap-3 rounded-[15px] text-left outline-none transition-[filter,transform] duration-150 ease-out focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-strom",
        wide ? "col-span-2 px-3.5 py-1.5" : "justify-center px-3 py-1.5",
        primary
          ? "min-h-[58px] tall:min-h-[66px]"
          : tall
            ? "min-h-[52px] tall:min-h-[58px]"
            : "min-h-[46px]",
        optionTone[option.tone ?? "plain"],
        option.disabled && "opacity-50",
        armed && "outline-2 outline-offset-2 outline-lamp",
      )}
    >
      {numbered && (
        <span
          aria-hidden="true"
          className="min-w-6 shrink-0 text-center text-[16px] leading-none font-semibold pointer-coarse:hidden"
        >
          {index + 1}
        </span>
      )}
      <span
        className={cx(
          "min-w-0",
          wide && (numbered ? "flex-1 pointer-coarse:pl-1" : "flex-1 pl-1"),
        )}
        title={option.label}
      >
        <span
          className={cx(
            "block font-semibold wrap-anywhere",
            primary && option.label.length <= 60
              ? "text-[18px] leading-[22px] tall:text-[19px]"
              : "text-[15.5px] leading-5",
          )}
        >
          {option.label}
        </span>
        {hint && (
          <span
            className={cx(
              "block text-[13.5px] leading-[17px] wrap-anywhere",
              primary ? "opacity-80" : "text-text-2",
            )}
          >
            {hint}
          </span>
        )}
      </span>
    </button>
  );
}

/**
 * What was typed and not sent, per card and field. A card leaves the screen
 * when the page changes or the pile is put away; its words are there again
 * when it comes back. Never a secret.
 */
const drafts = new Map<string, string>();

function ReplyRow({
  draftKey,
  reply,
  startClosed,
  disabled,
  first,
  named,
  inputRef,
  onSubmit,
}: {
  draftKey: string;
  reply: CardReply;
  startClosed: boolean;
  disabled: boolean;
  first: boolean;
  /** The button says its name instead of showing an arrow. */
  named: boolean;
  inputRef?: (element: HTMLInputElement | HTMLButtonElement | null) => void;
  onSubmit: (value: string) => void;
}) {
  const t = useT();
  const [value, setText] = useState(() => drafts.get(draftKey) ?? "");
  const setValue = (next: string) => {
    setText(next);
    if (next) drafts.set(draftKey, next);
    else drafts.delete(draftKey);
  };
  // A secret is never held in React state: only whether something is typed.
  // It is read from the field at submit, sent exactly as typed, and wiped.
  const [filled, setFilled] = useState(false);
  const field = useRef<HTMLInputElement | null>(null);
  const secret = !!reply.secret;
  const [closed, setClosed] = useState(startClosed);
  const focusOnOpen = useRef(false);
  const reopen = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (closed && !startClosed) reopen.current?.focus();
  }, [closed, startClosed]);
  // A secret is cleared when its card goes behind another or away.
  useEffect(() => {
    if (secret && disabled && field.current) {
      field.current.value = "";
      setFilled(false);
    }
  }, [secret, disabled]);
  // The field leaves the page (list view, another route): wipe the node itself,
  // which the keyboard guard may still hold on to.
  useEffect(() => {
    if (!secret || closed) return;
    const node = field.current;
    return () => {
      if (node) node.value = "";
    };
  }, [secret, closed]);
  if (closed)
    return (
      <button
        type="button"
        ref={(button) => {
          reopen.current = button;
          inputRef?.(button);
        }}
        disabled={disabled}
        className={
          secret
            ? "well col-span-2 h-12 w-full rounded-[15px] px-4 text-left text-text"
            : "col-span-2 min-h-11 text-meta font-medium text-text-2"
        }
        onClick={() => {
          focusOnOpen.current = true;
          setClosed(false);
        }}
      >
        {reply.label} {!secret && <Kbd keys={["R"]} />}
      </button>
    );
  return (
    <div className="col-span-2">
      <form
        // One field with its button inside; Classic sets the two side by side.
        className="relative flex items-center glass:well glass:min-h-[46px] glass:rounded-[15px] glass:transition-[box-shadow,background-color] glass:duration-150 glass:ease-out glass:focus-within:bg-well-focus glass:focus-within:shadow-[inset_0_0_0_1.5px_var(--color-strom)] classic:min-h-12 classic:gap-2"
        onKeyDownCapture={(event) => {
          if (!secret || event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          if (field.current) field.current.value = "";
          setFilled(false);
          setClosed(true);
        }}
        onSubmit={(event) => {
          event.preventDefault();
          if (disabled) return;
          if (secret) {
            const exact = field.current?.value ?? "";
            if (!exact || !field.current) return;
            field.current.value = "";
            setFilled(false);
            onSubmit(exact);
            return;
          }
          const trimmed = value.trim();
          if (!trimmed && !reply.optional) return;
          setValue("");
          onSubmit(trimmed);
        }}
      >
        <label className="relative flex min-w-0 flex-1 items-center">
          <span className="sr-only">{reply.label}</span>
          <input
            ref={(element) => {
              field.current = element;
              inputRef?.(element);
              if (element && focusOnOpen.current) {
                focusOnOpen.current = false;
                element.focus();
              }
            }}
            type={secret ? "password" : "text"}
            autoComplete="off"
            disabled={disabled}
            tabIndex={disabled ? -1 : 0}
            {...(secret ? {} : { value })}
            maxLength={reply.maxLength}
            placeholder={reply.placeholder}
            title={secret ? t("webInbox.secretNote") : undefined}
            onChange={(event) =>
              secret
                ? setFilled(!!event.currentTarget.value)
                : setValue(event.currentTarget.value)
            }
            onKeyDown={(event) => {
              // Esc gives the keyboard back to the stack; nothing else may leak out.
              if (event.key === "Escape") {
                event.stopPropagation();
                event.currentTarget.blur();
              } else if (
                event.key.length > 1 ||
                !(event.ctrlKey || event.metaKey)
              )
                event.stopPropagation();
            }}
            className="w-full min-w-0 rounded-[15px] text-text outline-none placeholder:text-text-3 glass:h-[46px] glass:bg-transparent glass:pr-2 glass:pl-4 glass:text-[15.5px] classic:well classic:h-12 classic:pr-12 classic:pl-4 classic:text-base classic:transition-[box-shadow,background-color] classic:duration-150 classic:focus:bg-well-focus classic:focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(from_var(--color-strom)_r_g_b/0.22)] classic:max-md:px-2"
          />
          {first && (
            <Kbd
              keys={["R"]}
              className={cx(
                "pointer-events-none absolute right-1 classic:right-3",
                (filled || !!value) && "opacity-0",
              )}
            />
          )}
        </label>
        <button
          type="submit"
          aria-label={named ? undefined : reply.label}
          title={named ? undefined : reply.label}
          disabled={
            disabled || (secret ? !filled : !value.trim() && !reply.optional)
          }
          className={cx(
            "press grid shrink-0 place-items-center text-text outline-none focus-visible:outline-2 focus-visible:outline-strom glass:m-1 glass:min-h-[38px] glass:rounded-[11px] glass:hover-fine:bg-fill-2 glass:disabled:text-text-3 classic:min-h-12 classic:rounded-[15px] classic:bg-fill-2 classic:shadow-[inset_0_0_0_1px_var(--color-line)] classic:hover-fine:bg-fill-3 classic:disabled:opacity-40",
            named
              ? "max-w-1/2 px-3 text-[14.5px] font-semibold"
              : "w-[38px] pointer-coarse:w-11",
          )}
        >
          {named ? reply.label : <IconArrowRight size={17} />}
        </button>
      </form>
      {reply.note && (
        <p className="mt-1.5 text-meta leading-4 text-text-2">{reply.note}</p>
      )}
    </div>
  );
}
