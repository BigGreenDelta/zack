import type { ReactNode } from "react";
import { useLanguage, useT } from "../i18n";
import type { Card, CardOption } from "../inbox/contract";
import { useMe, useProjects } from "../shell/data";
import { type Actor, timeAgo } from "../tasks/model";
import { Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { kbdOnChrome } from "../ui/Button";
import { cx } from "../ui/cx";
import { IconAgent } from "../ui/icons";
import { Kbd } from "../ui/Kbd";

/** What Classic's card draws in its own way (`inbox/CardFrame.tsx`). */

export type Source = "person" | "own" | "other" | "system";

/** Who sent it: a ribbon where a name does not say it, the face, the facts. */
export function ClassicHead({
  card,
  source,
  sender,
  owner,
  keyChoices,
  step,
}: {
  card: Card;
  source: Source;
  sender?: Actor;
  owner?: string;
  keyChoices: boolean;
  step?: ReactNode;
}) {
  const t = useT();
  const me = useMe();
  const projects = useProjects();
  const project = card.project ? projects.bySlug.get(card.project) : undefined;
  const hue = card.project ? projects.hue(card.project) : undefined;
  const agent = source === "own" || source === "other";
  // A person is named right below with their face: only an agent's or the
  // system's origin needs a ribbon of its own.
  const ribbon =
    source === "person"
      ? null
      : source === "own"
        ? t("webInbox.yourAgent")
        : source === "other"
          ? t("webInbox.agentOf", { owner: owner ?? "" })
          : "Zack";
  return (
    <>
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
                  card.type === "request"
                    ? "wrap-anywhere text-text"
                    : "truncate text-text",
                  agent
                    ? "font-mono text-[13.5px] font-medium"
                    : "font-semibold",
                )}
              >
                {sender?.kind === "human" ? sender.name : card.from.handle}
                {card.to && (
                  <span className="text-text-2">
                    {" "}
                    {t("desks.handsShort", { to: card.to.handle })}
                  </span>
                )}
              </span>
            )}
            <span
              className={cx(
                "col-start-2 row-start-1 text-meta font-medium",
                card.chip === "gold" ? "text-glut-ink" : "text-text-2",
              )}
            >
              {step ?? card.eyebrow}
            </span>
            <Facts
              card={card}
              project={project?.name}
              hue={hue}
              className={card.from ? "col-span-2" : "col-start-1 row-start-1"}
            />
          </div>
        </div>
      )}
    </>
  );
}

/** Project, time, number. What is too long gives way to an ellipsis; the line never wraps. */
function Facts({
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
          // "vor 2 Minuten" may be a minute older by the first paint.
          suppressHydrationWarning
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

/**
 * Where it comes from when the header cannot say it: your own agent is a
 * blue plate with the robot, another person's agent the same robot on a
 * dashed outline. A person needs none; their face and name sit right below.
 */
function SourceRibbon({ source, label }: { source: Source; label: string }) {
  return (
    <span
      data-source={source}
      className={cx(
        "flex min-w-0 shrink items-center gap-1.5 rounded-full py-1 pr-3 pl-2.5 text-meta font-semibold",
        source === "own" &&
          "bg-strom/25 text-strom-ink shadow-[inset_0_0_0_1px_rgb(from_var(--color-strom)_r_g_b/0.55)]",
        source === "other" &&
          "text-strom-ink shadow-[inset_0_0_0_1.5px_rgb(from_var(--color-strom)_r_g_b/0.55)] [background-image:repeating-linear-gradient(135deg,rgb(from_var(--color-strom)_r_g_b/0.16)_0_6px,transparent_6px_12px)]",
        source === "system" && "bg-fill-2 text-text-2",
      )}
    >
      {(source === "own" || source === "other") && (
        <IconAgent size={13} aria-hidden="true" />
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
    "bg-glut/15 text-glut-ink-soft shadow-[inset_0_0_0_1px_rgb(from_var(--color-glut)_r_g_b/0.42)] hover-fine:bg-glut/25 active:bg-glut/25",
};

/** One answer: its key, its words, what it leads to at the end of the line. */
export function ClassicOption({
  option,
  index,
  numbered,
  tall,
  armed,
  disabled,
  onChoose,
}: {
  option: CardOption;
  index: number;
  numbered: boolean;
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
      data-option={option.tone ?? "plain"}
      aria-keyshortcuts={numbered ? String(index + 1) : undefined}
      className={cx(
        "press @container col-span-2 flex w-full items-center gap-3 rounded-[15px] px-4 text-left text-title font-medium outline-none transition-[background-color,filter,transform] duration-150 ease-out focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-strom",
        tall ? "min-h-14" : "min-h-12",
        optionTone[option.tone ?? "plain"],
        option.disabled && "opacity-50",
        armed && "outline-2 outline-offset-2 outline-strom",
      )}
    >
      {numbered && <Kbd keys={[String(index + 1)]} />}
      {/* Where it is narrow, the hint goes under the words instead of beside them. */}
      <span className="flex min-w-0 flex-1 items-center gap-3 py-1 @max-[380px]:flex-col @max-[380px]:items-start @max-[380px]:gap-0 @max-[380px]:py-2">
        <span className="min-w-0 flex-1 wrap-anywhere" title={option.label}>
          {option.label}
        </span>
        {armed ? (
          <span className="shrink-0 text-meta font-semibold">
            {t("webInbox.again")}
          </span>
        ) : (
          option.hint && (
            <span
              className="wrap-anywhere text-meta font-medium opacity-90 @min-[380px]:max-w-2/5 @min-[380px]:text-right"
              title={option.hint}
            >
              {option.hint}
            </span>
          )
        )}
      </span>
    </button>
  );
}
