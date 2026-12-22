import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type ReactNode, useEffect, useState } from "react";
import { slot, useT } from "../i18n";
import { opQuery } from "../lib/api";
import { Areas } from "../settings/Areas";
import { openTranscript } from "../sources/TranscriptDrop";
import { Button } from "../ui/Button";
import { Dialog } from "../ui/Dialog";
import { Fold } from "../ui/Fold";
import { IconPlus, IconSpark, IconTranscript } from "../ui/icons";
import { StateRing } from "../ui/StateRing";
import { useAreaOn } from "./areas";
import { useActors, useAi, useMe, useProjects } from "./data";
import { useNewTask } from "./new-task";

const anyTask = opQuery("task.list", {
  statuses: ["draft", "backlog", "todo", "doing", "review", "done"],
  limit: 20,
});
const docs = opQuery("doc.list", { limit: 1 });
/** Per account in this browser: steps once done, and whether it was put away. */
type Saved = { done: string[]; hidden: boolean; areasDone?: boolean };
const key = (actorId: string) => `zack.firstSteps.${actorId}`;
function load(actorId: string): Saved {
  try {
    const raw = localStorage.getItem(key(actorId));
    if (raw) return { done: [], hidden: false, ...JSON.parse(raw) };
  } catch {
    // Unavailable or unreadable: start fresh.
  }
  return { done: [], hidden: false };
}
function save(actorId: string, saved: Saved) {
  try {
    localStorage.setItem(key(actorId), JSON.stringify(saved));
  } catch {
    // Private mode: it holds for this visit.
  }
}

function Step({
  done,
  title,
  children,
}: {
  done: boolean;
  title: ReactNode;
  children: ReactNode;
}) {
  return (
    <li className="flex items-start gap-3 py-2">
      <span className="mt-[3px] shrink-0">
        <StateRing state={done ? "done" : "open"} size={18} />
      </span>
      <span className="min-w-0">
        <span
          className={
            done
              ? "block text-body font-medium text-text-3 line-through decoration-text-3/60"
              : "block text-body font-medium text-text"
          }
        >
          {title}
        </span>
        {!done && (
          <span className="block text-meta text-text-2">{children}</span>
        )}
      </span>
    </li>
  );
}

const linkClass =
  "rounded-[4px] font-medium text-text underline decoration-text-3 underline-offset-4 outline-none hover-fine:decoration-text focus-visible:outline-solid";

/**
 * The first thing a new person can do with real data: drop notes, a meeting
 * transcript or a voice note on Heute (the page takes it, see
 * `useTranscriptPage`); text becomes drafts in the Inbox, a voice note a
 * task. Clicking opens the same dialog, where text can be pasted.
 */
function Dropzone() {
  const t = useT();
  return (
    <button
      type="button"
      onClick={openTranscript}
      className="group mt-3 flex w-full flex-col items-center gap-1.5 rounded-[18px] border border-dashed border-line-strong bg-fill-1 px-5 py-7 text-center outline-none transition-[background-color,border-color,transform] duration-150 ease-[var(--ease-out)] select-none hover-fine:border-strom/60 hover-fine:bg-fill-2 focus-visible:outline-solid active:scale-[0.985] active:bg-fill-2 max-sm:py-6"
    >
      <span className="mb-1.5 grid size-11 place-items-center rounded-full bg-fill-2 text-strom transition-transform duration-150 ease-[var(--ease-out)] hover-fine:group-hover:-translate-y-0.5">
        <IconTranscript size={22} />
      </span>
      <span className="text-lede font-semibold text-text">
        {t("webShell.dropTitle")}
      </span>
      <span className="max-w-[46ch] text-meta text-text-2">
        {t("webShell.dropBody")}
      </span>
      <span className="mt-1.5 text-meta font-medium text-strom-ink underline decoration-strom/40 underline-offset-4">
        {t("webShell.dropAction")}
      </span>
    </button>
  );
}

/**
 * In the drop zone's place while the server has no AI key, so notes would go
 * nowhere by themselves: the two things that work at once.
 */
function Beginnings({ task, agent }: { task: boolean; agent: boolean }) {
  const t = useT();
  const newTask = useNewTask();
  const navigate = useNavigate();
  return (
    <div className="mt-3 flex flex-wrap gap-2">
      {!task && (
        <Button variant="primary" icon={<IconPlus />} onClick={newTask}>
          {t("webShell.stepTaskTitle")}
        </Button>
      )}
      {!agent && (
        <Button
          variant="secondary"
          icon={<IconSpark />}
          onClick={() => void navigate({ to: "/agents" })}
        >
          {t("webShell.stepAgentTitle")}
        </Button>
      )}
    </div>
  );
}

/**
 * What a new person sees first on Heute: a place to drop what they already
 * have, then the few things to set up once, folded. Each step ticks itself
 * off from the workspace's real state; the card is gone when all are done
 * or it is put away.
 */
export function FirstSteps() {
  const t = useT();
  const { list: projects } = useProjects();
  const { humans, agents } = useActors();
  const tasks = useQuery(anyTask);
  const wikiOn = useAreaOn("wiki");
  const wiki = useQuery({ ...docs, enabled: wikiOn });
  const newTask = useNewTask();
  const me = useMe();
  const ai = useAi();
  // Read after mount: the server render cannot see this browser's storage.
  const [areaChoice, setAreaChoice] = useState(false);
  const [saved, setSaved] = useState<Saved | null>(null);
  useEffect(() => setSaved(load(me.id)), [me.id]);
  const live = {
    project: projects.length > 0,
    // Work for someone: what Zack left on the board for an agent is not it.
    task: !!tasks.data?.some((task) => task.assignee),
    team: humans.length > 1,
    agent: agents.length > 0,
  };
  // A step once done stays done: archiving the last project or disabling
  // the last agent does not bring the card back.
  const newlyDone = saved
    ? Object.entries(live)
        .filter(([step, done]) => done && !saved.done.includes(step))
        .map(([step]) => step)
    : [];
  useEffect(() => {
    if (!saved || !newlyDone.length) return;
    const next = { ...saved, done: [...saved.done, ...newlyDone] };
    save(me.id, next);
    setSaved(next);
  }, [saved, newlyDone, me.id]);
  if (!saved || !tasks.data) return null;
  const steps = Object.fromEntries(
    Object.entries(live).map(([step, done]) => [
      step,
      done || saved.done.includes(step),
    ]),
  ) as typeof live;
  const all = Object.values(steps).every(Boolean);
  const chooseAreas =
    me.role === "owner" && !saved.areasDone && !live.project && !live.task;
  if (saved.hidden || all) return null;
  const hide = () => {
    const next = { ...saved, hidden: true };
    save(me.id, next);
    setSaved(next);
  };
  const splitSlot = (text: string, element: ReactNode) => {
    const [before, after] = text.split(slot);
    return (
      <>
        {before}
        {element}
        {after}
      </>
    );
  };
  const showWiki = wikiOn && (wiki.data?.length ?? 0) > 0;
  return (
    <section
      aria-labelledby="first-steps"
      className="glass-tile mb-8 rounded-[18px] px-5 pt-4 pb-3"
    >
      <div className="flex items-baseline gap-3">
        <h2 id="first-steps" className="flex-1 text-title font-semibold">
          {t("webShell.welcome")}
        </h2>
        <button
          type="button"
          onClick={hide}
          className="press -mr-2 h-8 rounded-full px-3 text-meta text-text-2 outline-none transition-[background-color,color] duration-150 ease-[var(--ease-out)] hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-11"
        >
          {t("webShell.dismiss")}
        </button>
      </div>
      {ai ? <Dropzone /> : <Beginnings task={steps.task} agent={steps.agent} />}
      {chooseAreas && (
        <>
          <button
            type="button"
            className={`mt-2 text-meta ${linkClass}`}
            onClick={() => setAreaChoice(true)}
          >
            {t("webShell.customizeAreas")}
          </button>
          <Dialog
            open={areaChoice}
            onOpenChange={setAreaChoice}
            title={t("webShell.whatDoYouNeed")}
          >
            <div className="px-6 pt-2 pb-5">
              <Areas
                done={() => {
                  const next = { ...saved, areasDone: true };
                  save(me.id, next);
                  setSaved(next);
                  setAreaChoice(false);
                }}
              />
            </div>
          </Dialog>
        </>
      )}
      <Fold
        className="mt-3"
        summary={t("webShell.setupProgress", {
          done: Object.values(steps).filter(Boolean).length,
          total: Object.values(steps).length,
        })}
      >
        <p className="mt-1 max-w-[62ch] text-meta text-text-2">
          {t("webShell.intro")}
        </p>
        <ol className="mt-1 flex flex-col">
          <Step done={steps.project} title={t("webShell.stepProjectTitle")}>
            {splitSlot(
              t("webShell.stepProjectBody", { link: slot }),
              <Link to="/projekte" search={{ neu: true }} className={linkClass}>
                {t("nav.projects")}
              </Link>,
            )}
          </Step>
          <Step done={steps.task} title={t("webShell.stepTaskTitle")}>
            {splitSlot(
              t("webShell.stepTaskBody", { action: slot }),
              <button type="button" onClick={newTask} className={linkClass}>
                {t("shell.newTask")}
              </button>,
            )}
          </Step>
          <Step done={steps.team} title={t("webShell.stepTeamTitle")}>
            {splitSlot(
              t("webShell.stepTeamBody", { link: slot }),
              <Link to="/team" className={linkClass}>
                {t("nav.team")}
              </Link>,
            )}
          </Step>
          <Step done={steps.agent} title={t("webShell.stepAgentTitle")}>
            {splitSlot(
              t("webShell.stepAgentBody", { link: slot }),
              <Link to="/agents" className={linkClass}>
                {t("nav.agents")}
              </Link>,
            )}
          </Step>
        </ol>
      </Fold>
      <p className="mt-2 border-t border-line pt-3 text-meta text-text-2">
        {showWiki
          ? (() => {
              const parts = t("webShell.footerDesktopAndWiki", {
                desktop: `${slot}desktop${slot}`,
                wiki: `${slot}wiki${slot}`,
              }).split(slot);
              return parts.map((part, index) =>
                part === "desktop" ? (
                  <Link key="desktop" to="/desktop-app" className={linkClass}>
                    {t("shell.desktopApp")}
                  </Link>
                ) : part === "wiki" ? (
                  <Link key="wiki" to="/wiki" className={linkClass}>
                    {t("nav.wiki")}
                  </Link>
                ) : (
                  // biome-ignore lint/suspicious/noArrayIndexKey: static template fragments
                  <span key={`p-${index}`}>{part}</span>
                ),
              );
            })()
          : splitSlot(
              t("webShell.footerDesktopOnly", { desktop: slot }),
              <Link to="/desktop-app" className={linkClass}>
                {t("shell.desktopApp")}
              </Link>,
            )}{" "}
        <span className="max-md:hidden">
          {splitSlot(
            t("webShell.footerShortcuts", { key: slot }),
            <kbd className="font-mono">?</kbd>,
          )}
        </span>
      </p>
    </section>
  );
}
