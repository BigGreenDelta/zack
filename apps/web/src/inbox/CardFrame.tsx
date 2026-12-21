import { useEffect, useRef, useState } from "react";
import { useLanguage, useT } from "../i18n";
import { useActors, useMe, useProjects } from "../shell/data";
import { timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { kbdOnChrome } from "../ui/Button";
import { Chip } from "../ui/Chip";
import { cx } from "../ui/cx";
import { IconSpark } from "../ui/icons";
import { Kbd } from "../ui/Kbd";
import type { Card, CardOption, CardReply } from "./contract";

/**
 * What every card looks like, whatever it is. The same regions in the same
 * places: sender and label on top, the headline, a body that gives way, the
 * question, up to four options, and the free-text answers. The card hugs
 * its content; only the body gives way when there is more than fits.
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
  // The fade only when the body is cut: a short body ends crisp.
  const body = useRef<HTMLDivElement | null>(null);
  const [clipped, setClipped] = useState(false);
  // biome-ignore lint/correctness/useExhaustiveDependencies: measure again when the card or the open detail swaps the body's content
  useEffect(() => {
    const element = body.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const measure = () =>
      setClipped(element.scrollHeight > element.clientHeight + 1);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    if (element.firstElementChild) observer.observe(element.firstElementChild);
    return () => observer.disconnect();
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

  const factList = card.facts && (
    <dl className="grid gap-2.5 pt-1 pb-3 text-[15px] leading-[22px]">
      {card.facts.map(({ name, value }) => (
        <div key={name} className="grid min-w-0 gap-0.5">
          <dt className="text-meta font-semibold text-text-2">{name}</dt>
          <dd className="font-mono text-[13.5px] whitespace-pre-wrap text-text">
            {value}
          </dd>
        </div>
      ))}
    </dl>
  );

  return (
    <div
      className="relative flex max-h-[max(360px,calc(100dvh-220px-var(--dock,0px)))] min-w-0 flex-col gap-3 overflow-y-auto overscroll-contain tabular-nums wrap-anywhere [scrollbar-gutter:stable] [&_button]:touch-manipulation px-[22px] pt-4 pb-[18px] max-md:gap-2 max-md:px-4"
      data-form={card.question ? "question" : undefined}
    >
      <span
        aria-hidden="true"
        className="card-aura pointer-events-none absolute inset-x-0 top-0 h-[200px] bg-[radial-gradient(90%_100%_at_85%_-20%,color-mix(in_oklab,var(--h)_44%,transparent),transparent_70%)]"
        style={{
          ["--h" as string]: waitsOnYou
            ? "var(--color-glut)"
            : (hue ?? "var(--color-silber)"),
        }}
      />
      {/* Someone is stopped until you act: the card is lit from its top edge. */}
      {waitsOnYou && (
        <span
          aria-hidden="true"
          className="edge-glut pointer-events-none absolute top-0 left-1/2 h-[3px] w-28 -translate-x-1/2 rounded-b-full"
        />
      )}

      {ribbon && (
        <div className="relative flex shrink-0 items-center gap-2">
          <SourceRibbon source={source} label={ribbon} />
        </div>
      )}

      <div className="relative flex min-h-[38px] shrink-0 items-center gap-2.5 text-[14.5px]">
        {card.from ? (
          <span className="flex min-w-0 items-center gap-2.5">
            {sender ? (
              <Avatar
                actor={sender}
                size="lg"
                me={card.from.handle === me.handle}
              />
            ) : (
              <span aria-hidden="true" className="size-[38px] shrink-0" />
            )}
            <span className="min-w-0 leading-tight">
              <span
                className={cx(
                  "block truncate text-text",
                  agent
                    ? "font-mono text-[13.5px] font-medium"
                    : "font-semibold",
                )}
              >
                {sender?.kind === "human" ? sender.name : card.from.handle}
              </span>
              <Sub card={card} project={project?.name} hue={hue} />
            </span>
          </span>
        ) : (
          <span className="min-w-0">
            <Sub card={card} project={project?.name} hue={hue} />
          </span>
        )}
        {/* The project sits in the header line itself: no empty corner above.
            A phone moves it down onto the time line, where it never clips. */}
        <span className="ml-auto flex max-w-[55%] min-w-0 items-center max-sm:shrink-0 gap-2.5 self-start pt-1.5">
          {project && (
            <span className="flex min-w-0 items-center gap-1.5 text-meta font-semibold text-text-2 max-sm:hidden">
              <Bead hue={hue} />
              <span className="truncate" title={project.name}>
                {project.name}
              </span>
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
            className="shrink-0"
          >
            {card.eyebrow}
          </Chip>
        </span>
      </div>

      <h2 className="relative shrink-0 line-clamp-3 text-[25px] leading-[29px] font-semibold tracking-[-0.024em] text-balance text-text">
        {card.title}
      </h2>

      {card.why && !detailOpen && (
        <p className="relative -mt-1 shrink-0 line-clamp-2 text-[14px] leading-5 text-text-2">
          {card.why}
        </p>
      )}

      {/* The one part that gives way. Facts (what is approved) and open
          details scroll; a plain body is cut with a fade. */}
      {/* biome-ignore lint/a11y/noStaticElementInteractions: arrows scroll this text instead of moving the stack */}
      <div
        tabIndex={active && (detailOpen || card.facts) ? 0 : undefined}
        title={card.facts ? t("webInbox.factsTitle") : undefined}
        // A click must not trap the arrow keys here: only Tab reaches the text.
        onMouseDown={(event) => event.preventDefault()}
        onKeyDown={(event) => {
          // Arrows scroll the text here, they do not move the stack.
          if (event.key.startsWith("Arrow")) event.stopPropagation();
        }}
        ref={body}
        className={cx(
          "relative min-h-0 shrink overscroll-contain rounded-[10px] outline-none focus-visible:outline-2 focus-visible:outline-strom",
          detailOpen || card.facts
            ? "max-h-[clamp(160px,calc(100dvh-440px),440px)] min-h-24 touch-pan-y overflow-y-auto"
            : "max-h-[clamp(96px,calc(100dvh-560px),300px)] overflow-hidden",
          !detailOpen &&
            !card.facts &&
            clipped &&
            "[mask-image:linear-gradient(to_bottom,#000_calc(100%-28px),transparent)]",
        )}
      >
        {detailOpen && card.detail ? (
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
              className="press -my-2 flex min-h-11 shrink-0 items-center gap-1.5 rounded-control px-2 text-meta font-semibold text-strom-ink outline-none focus-visible:outline-2 focus-visible:outline-strom"
            >
              {detailOpen ? t("webInbox.less") : t("webInbox.details")}
              <Kbd keys={["D"]} />
            </button>
          )}
        </div>
      )}

      <div className="relative flex shrink-0 flex-col gap-2">
        {card.selection && (
          <fieldset disabled={!active} className="grid min-w-0 gap-1">
            <legend className="text-meta text-text-2">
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
              </div>
            ))}
          </fieldset>
        )}
        {card.options.map((option, index) => (
          <OptionRow
            key={option.label}
            option={option}
            index={index}
            tall={!!card.question}
            armed={armed === option.label}
            disabled={!active || !!option.disabled}
            onChoose={() => onChoose(option)}
          />
        ))}
        {card.replies?.map((reply, index) => (
          <ReplyRow
            key={reply.label}
            reply={reply}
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

function Sub({
  card,
  project,
  hue,
}: {
  card: Card;
  /** Shown on a phone only, where the header line has no room for it. */
  project?: string;
  hue?: string | null;
}) {
  const t = useT();
  const language = useLanguage();
  return (
    <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 text-meta text-text-2">
      {card.from?.viaAgent && (
        <span className="truncate">
          {t("taskHandover.viaAgent", { agent: card.from.viaAgent })} ·
        </span>
      )}
      <span className="max-w-full truncate whitespace-nowrap">
        {timeAgo(card.at, undefined, language)}
      </span>
      {card.meta?.map((piece, index) => (
        <span
          key={piece}
          className={cx(
            "min-w-0 truncate",
            index === (card.meta?.length ?? 0) - 1 &&
              /^[A-Z]+-\d+$/.test(piece) &&
              "font-mono text-[12.5px]",
          )}
        >
          <span aria-hidden="true">· </span>
          {piece}
        </span>
      ))}
      {project && (
        <span className="flex min-w-0 items-center gap-1.5 font-semibold sm:hidden">
          <span aria-hidden="true">·</span>
          <Bead hue={hue} />
          <span className="whitespace-nowrap">{project}</span>
        </span>
      )}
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
        tall ? "h-14" : "h-12",
        optionTone[option.tone ?? "plain"],
        armed && "outline-2 outline-offset-2 outline-strom",
      )}
    >
      <Kbd keys={[String(index + 1)]} />
      <span className="min-w-0 flex-1 truncate" title={option.label}>
        {option.label}
      </span>
      {armed ? (
        <span className="shrink-0 text-meta font-semibold">
          {t("webInbox.again")}
        </span>
      ) : (
        option.hint && (
          <span
            className="max-w-2/5 truncate text-meta font-medium opacity-90"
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
  disabled,
  first,
  inputRef,
  onSubmit,
}: {
  reply: CardReply;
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
  const [closed, setClosed] = useState(false);
  const focusOnOpen = useRef(false);
  const reopen = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (closed) reopen.current?.focus();
  }, [closed]);
  // The card went behind another or away: nothing typed stays in the field.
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
  if (secret && closed)
    return (
      <button
        type="button"
        ref={(button) => {
          reopen.current = button;
          inputRef?.(button);
        }}
        disabled={disabled}
        className="well h-12 w-full truncate rounded-[15px] px-4 text-left text-text"
        onClick={() => {
          focusOnOpen.current = true;
          setClosed(false);
        }}
      >
        {reply.label}
      </button>
    );
  return (
    <div>
      <form
        className="flex h-12 items-center gap-2"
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
            className="well h-12 w-full min-w-0 rounded-[15px] pr-12 pl-4 text-base text-text outline-none transition-[box-shadow,background-color] duration-150 ease-out placeholder:text-text-3 focus:bg-well-focus focus:shadow-[inset_0_0_0_1.5px_var(--color-strom),0_0_0_4px_rgb(111_157_255/0.22)]"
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
          className="press h-12 max-w-1/2 shrink-0 truncate rounded-[15px] bg-fill-2 px-4 text-[14.5px] font-semibold text-text shadow-[inset_0_0_0_1px_var(--color-line)] outline-none hover-fine:bg-fill-3 focus-visible:outline-2 focus-visible:outline-strom disabled:opacity-40"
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
