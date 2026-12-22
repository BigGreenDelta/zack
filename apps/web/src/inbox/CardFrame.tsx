import { useEffect, useRef, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useActors, useMe, useProjects } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { kbdOnChrome } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconSpark } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import type { Card, CardOption, CardReply } from "./contract";

/**
 * What every card looks like, whatever it is. The same regions in the same
 * places: sender and label on top, the headline, a body that gives way, the
 * question, up to four options, and the free-text answers. Long requests
 * scroll above the decisions so the actions stay reachable.
 */
export function CardFrame({
  card,
  active,
  detailOpen,
  armed,
  onChoose,
  onReply,
  onToggleDetail,
  replyRefs,
}: {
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
}) {
  const t = useT();
  const actors = useActors();
  const projects = useProjects();
  const me = useMe();
  const sender = card.from ? actors.byHandle.get(card.from.handle) : undefined;
  const kind = sender?.kind ?? card.from?.kind ?? null;
  const agent = kind === "agent";
  const project = card.project ? projects.bySlug.get(card.project) : undefined;
  const hue = card.project ? projects.hue(card.project) : undefined;
  const hasDetail = !!card.detail;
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
  /** A blocker, not a note: an agent's question, or someone stopped until you act. */
  const waitsOnYou = !!card.question || !!card.waiting;
  const owner = sender?.ownerId ? actors.byId.get(sender.ownerId) : undefined;
  const source: Source = !card.from
    ? "system"
    : !agent
      ? "person"
      : !owner || owner.id === me.id
        ? "own"
        : "other";
  // A person is named right below with their face: only an agent's or the
  // system's origin needs a ribbon of its own.
  const ribbon =
    source === "person"
      ? null
      : source === "own"
        ? t("webInbox.yourAgent")
        : source === "other"
          ? t("webInbox.agentOf", { owner: owner?.name ?? "" })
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
      {card.facts.map(({ name, value }) => (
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
              !keyChoices && "font-mono",
            )}
          >
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );

  return (
    <div
      className="relative flex max-h-[max(360px,calc(100dvh-220px-var(--dock,0px)))] min-w-0 flex-col gap-3 overflow-y-auto overscroll-contain tabular-nums wrap-anywhere [scrollbar-gutter:stable_both-edges] [&_button]:touch-manipulation px-4 pt-4 pb-[18px] max-md:gap-2"
      data-form={card.question ? "question" : undefined}
    >
      {/* Someone is stopped until you act: the card is lit from its top edge. */}
      {waitsOnYou && (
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
                "flex min-h-24 flex-col gap-3 overflow-y-auto touch-pan-y outline-none focus-visible:outline-2 focus-visible:outline-strom max-md:gap-2 [&>*]:shrink-0",
                clipped &&
                  "[mask-image:linear-gradient(to_bottom,#000_calc(100%-22px),transparent)]",
              )
            : "contents"
        }
      >
        {ribbon && (
          <div className="relative flex shrink-0 items-center gap-2">
            <SourceRibbon source={source} label={ribbon} />
            {keyChoices && (
              <span className="ml-auto shrink-0 text-meta font-medium text-glut-ink">
                {card.eyebrow}
              </span>
            )}
          </div>
        )}

        {/* A key checklist already names the agent in the heading. */}
        {(!keyChoices || !ribbon) && (
          <div className="relative flex min-h-[38px] shrink-0 items-center gap-2.5 text-[14.5px] leading-5">
            {card.from &&
              (sender ? (
                <Avatar
                  actor={sender}
                  size="lg"
                  me={card.from.handle === me.handle}
                />
              ) : (
                <span aria-hidden="true" className="size-[38px] shrink-0" />
              ))}
            <div className="grid min-w-0 flex-1 grid-cols-[minmax(0,1fr)_auto] items-center gap-x-2.5">
              {card.from && (
                <span
                  className={cx(
                    request ? "wrap-anywhere text-text" : "truncate text-text",
                    agent
                      ? "font-mono text-[13.5px] font-medium"
                      : "font-semibold",
                  )}
                >
                  {sender?.kind === "human" ? sender.name : card.from.handle}
                </span>
              )}
              <span
                className={cx(
                  "col-start-2 row-start-1 text-meta font-medium",
                  card.chip === "gold" ? "text-glut-ink" : "text-text-2",
                )}
              >
                {card.eyebrow}
              </span>
              <Sub
                card={card}
                project={project?.name}
                hue={hue}
                className={card.from ? "col-span-2" : "col-start-1 row-start-1"}
              />
            </div>
          </div>
        )}

        <h2
          className={cx(
            "relative shrink-0 font-semibold tracking-[-0.024em] text-balance text-text",
            !request && "line-clamp-3",
            request && "max-sm:text-[20px] max-sm:leading-6",
            keyChoices ? "text-[20px] leading-6" : "text-[25px] leading-[29px]",
          )}
        >
          {card.title}
        </h2>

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
            "relative min-h-0 shrink overscroll-contain rounded-[10px] outline-none focus-visible:outline-2 focus-visible:outline-strom",
            request
              ? "empty:hidden"
              : detailOpen || card.facts
                ? "max-h-[clamp(160px,calc(100dvh-440px),440px)] min-h-24 touch-pan-y overflow-y-auto"
                : "max-h-[clamp(96px,calc(100dvh-560px),300px)] overflow-hidden",
            !request &&
              !detailOpen &&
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
              {card.body && (
                <p className="text-[16.5px] leading-6 whitespace-pre-line text-contrast/90">
                  {card.body}
                </p>
              )}
              {factList}
            </>
          )}
        </div>

        {(card.ask || hasDetail) && (
          <div className="relative flex shrink-0 items-start gap-3">
            <p
              className={cx(
                "min-w-0 flex-1 text-[15.5px] leading-[22px] font-medium",
                card.askTone === "danger" ? "text-glut-ink" : "text-text",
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
                className="press -my-[8px] flex min-h-11 shrink-0 items-center gap-1.5 rounded-control px-2 text-meta font-medium text-strom-ink outline-none focus-visible:outline-2 focus-visible:outline-strom"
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
          "relative shrink-0 gap-2",
          keyChoices
            ? "grid grid-cols-2 [&>div]:col-span-2 [&:has(>div)>button]:col-span-2 [&>.chrome-face]:col-span-2"
            : "flex flex-col",
          request && "border-t border-line pt-2",
        )}
      >
        {card.options.map((option, index) =>
          // Open already: the way to the details has done its job.
          option.details && detailOpen ? null : (
            <OptionRow
              key={option.label}
              option={option}
              index={index}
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
            reply={reply}
            startClosed={keyChoices}
            disabled={!active}
            first={index === 0}
            inputRef={active ? replyRefs?.(index) : undefined}
            onSubmit={(value) => onReply(reply, value)}
          />
        ))}
        {!card.selection && !card.options.length && !card.replies?.length && (
          <p className="text-meta text-text-2">{t("webInbox.noOptions")}</p>
        )}
      </div>
    </div>
  );
}

/** Project, time, number. What is too long gives way to an ellipsis; the line never wraps. */
function Sub({
  card,
  project,
  hue,
  className,
}: {
  card: Card;
  project?: string;
  hue?: string | null;
  className?: string;
}) {
  const t = useT();
  const language = useLanguage();
  const facts = [
    card.from?.viaAgent &&
      t("taskHandover.viaAgent", { agent: card.from.viaAgent }),
    card.at && timeAgo(card.at, undefined, language),
    ...(card.meta ?? []),
  ].filter((fact): fact is string => !!fact);
  return (
    <span
      className={cx(
        "flex min-w-0 items-center text-meta text-text-2",
        className,
      )}
    >
      {project && (
        <span className="flex min-w-[4ch] items-center gap-1.5" title={project}>
          <Bead hue={hue} />
          <span className="truncate">{project}</span>
        </span>
      )}
      {facts.map((fact, index) => (
        <span
          key={fact}
          className={cx(
            "whitespace-pre",
            fact.length > 16 ? "min-w-[6ch] truncate" : "shrink-0",
          )}
        >
          {(project || index > 0) && (
            <span aria-hidden="true" className="text-text-3">
              {" · "}
            </span>
          )}
          {fact}
        </span>
      ))}
    </span>
  );
}

type Source = "person" | "own" | "other" | "system";

/**
 * Where it comes from when the header cannot say it: your own agent is a
 * blue plate with the spark, another person's agent the same spark on a
 * dashed outline. A person needs none; their face and name sit right below.
 */
function SourceRibbon({ source, label }: { source: Source; label: string }) {
  return (
    <span
      data-source={source}
      className={cx(
        "flex min-w-0 shrink items-center gap-1.5 rounded-full py-1 pr-3 pl-2.5 text-meta font-semibold",
        source === "own" &&
          "bg-strom/25 text-strom-ink shadow-[inset_0_0_0_1px_rgb(111_157_255/0.55)]",
        source === "other" &&
          "text-strom-ink shadow-[inset_0_0_0_1.5px_rgb(111_157_255/0.55)] [background-image:repeating-linear-gradient(135deg,rgb(111_157_255/0.16)_0_6px,transparent_6px_12px)]",
        source === "system" && "bg-fill-2 text-text-2",
      )}
    >
      {(source === "own" || source === "other") && (
        <IconSpark size={13} aria-hidden="true" />
      )}
      <span className="truncate">{label}</span>
    </span>
  );
}

const optionTone = {
  plain:
    "bg-fill-2 text-text shadow-[inset_0_0_0_1px_var(--color-line),inset_0_1px_0_rgb(255_255_255/0.1)] hover-fine:bg-fill-3 active:bg-fill-3",
  primary: cx(
    "chrome-face font-semibold hover-fine:brightness-[1.06] active:brightness-[0.92]",
    kbdOnChrome,
  ),
  danger:
    "bg-glut/15 text-glut-ink-soft shadow-[inset_0_0_0_1px_rgb(255_111_74/0.42)] hover-fine:bg-glut/25 active:bg-glut/25",
};

function OptionRow({
  option,
  index,
  tall,
  armed,
  disabled,
  onChoose,
}: {
  option: CardOption;
  index: number;
  tall: boolean;
  armed: boolean;
  disabled: boolean;
  onChoose: () => void;
}) {
  const t = useT();
  return (
    <button
      type="button"
      disabled={disabled}
      tabIndex={disabled ? -1 : 0}
      onClick={onChoose}
      aria-keyshortcuts={String(index + 1)}
      className={cx(
        "press flex w-full items-center gap-3 rounded-[15px] px-4 text-left text-title font-medium outline-none transition-[background-color,filter,transform] duration-150 ease-out focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-strom",
        tall ? "min-h-14" : "min-h-12",
        optionTone[option.tone ?? "plain"],
        option.disabled && "opacity-50",
        armed && "outline-2 outline-offset-2 outline-strom",
      )}
    >
      <Kbd keys={[String(index + 1)]} />
      <span className="min-w-0 flex-1 py-1 wrap-anywhere" title={option.label}>
        {option.label}
      </span>
      {armed ? (
        <span className="shrink-0 text-meta font-semibold">
          {t("webInbox.again")}
        </span>
      ) : (
        option.hint && (
          <span
            className="max-w-2/5 py-1 text-right wrap-anywhere text-meta font-medium opacity-90"
            title={option.hint}
          >
            {option.hint}
          </span>
        )
      )}
    </button>
  );
}

function ReplyRow({
  reply,
  startClosed,
  disabled,
  first,
  inputRef,
  onSubmit,
}: {
  reply: CardReply;
  startClosed: boolean;
  disabled: boolean;
  first: boolean;
  inputRef?: (element: HTMLInputElement | HTMLButtonElement | null) => void;
  onSubmit: (value: string) => void;
}) {
  const t = useT();
  const [value, setValue] = useState("");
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
            ? "well h-12 w-full rounded-[15px] px-4 text-left text-text"
            : "min-h-11 text-meta font-medium text-strom-ink"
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
    <div>
      <form
        className="flex min-h-12 items-center gap-2"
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
            className="well h-12 w-full min-w-0 rounded-[15px] pr-12 pl-4 max-md:px-2 text-base text-text outline-none transition-[box-shadow,background-color] duration-150 ease-out placeholder:text-text-3 focus:bg-well-focus focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(111_157_255/0.22)]"
          />
          {first && (
            <Kbd
              keys={["R"]}
              className="pointer-events-none absolute right-3"
            />
          )}
        </label>
        <button
          type="submit"
          disabled={
            disabled || (secret ? !filled : !value.trim() && !reply.optional)
          }
          className="press min-h-12 max-w-1/2 shrink-0 rounded-[15px] bg-fill-2 px-2 py-1 text-[14.5px] font-semibold text-text shadow-[inset_0_0_0_1px_var(--color-line)] outline-none hover-fine:bg-fill-3 focus-visible:outline-2 focus-visible:outline-strom disabled:opacity-40"
        >
          {reply.label}
        </button>
      </form>
      {reply.note && (
        <p className="mt-1.5 text-meta leading-4 text-text-2">{reply.note}</p>
      )}
    </div>
  );
}
