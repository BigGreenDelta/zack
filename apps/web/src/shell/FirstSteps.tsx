import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useEffect, useState } from "react";
import { opQuery } from "../lib/api";
import { Areas } from "../settings/Areas";
import { Dialog } from "../ui/Dialog";
import { StateRing } from "../ui/StateRing";
import { useAreaOn } from "./areas";
import { useActors, useMe, useProjects } from "./data";
import { useNewTask } from "./new-task";

const anyTask = opQuery("task.list", {
  statuses: ["draft", "backlog", "todo", "doing", "review", "done"],
  limit: 1,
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
 * What a new person sees first on Heute: what Zack is for and the few
 * things to do once. Each step ticks itself off from the workspace's real
 * state; the card is gone when all are done or it is put away.
 */
export function FirstSteps() {
  const { list: projects } = useProjects();
  const { humans, agents } = useActors();
  const tasks = useQuery(anyTask);
  const wikiOn = useAreaOn("wiki");
  const wiki = useQuery({ ...docs, enabled: wikiOn });
  const newTask = useNewTask();
  const me = useMe();
  // Read after mount: the server render cannot see this browser's storage.
  const [areaChoice, setAreaChoice] = useState(false);
  const [saved, setSaved] = useState<Saved | null>(null);
  useEffect(() => setSaved(load(me.id)), [me.id]);
  const live = {
    project: projects.length > 0,
    task: (tasks.data?.length ?? 0) > 0,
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
  return (
    <section
      aria-labelledby="first-steps"
      className="glass-tile mb-8 rounded-[18px] px-5 pt-4 pb-3"
    >
      <div className="flex items-baseline gap-3">
        <h2 id="first-steps" className="flex-1 text-title font-semibold">
          Willkommen bei Zack
        </h2>
        <button
          type="button"
          onClick={hide}
          className="press -mr-2 h-8 rounded-full px-3 text-meta text-text-2 outline-none hover-fine:bg-fill-2 hover-fine:text-text focus-visible:outline-solid pointer-coarse:h-11"
        >
          Ausblenden
        </button>
      </div>
      <p className="mt-1 max-w-[62ch] text-body text-text-2">
        Hier liegen die Aufgaben und das Wissen des Teams, für Menschen und
        Agents. Eine Aufgabe ist eine Überschrift und zwei Sätze. Was du für
        heute vorhast, steht auf dieser Seite.
      </p>
      {chooseAreas && (
        <>
          <button
            type="button"
            className={`mt-2 text-meta ${linkClass}`}
            onClick={() => setAreaChoice(true)}
          >
            Bereiche anpassen
          </button>
          <Dialog
            open={areaChoice}
            onOpenChange={setAreaChoice}
            title="Was braucht ihr?"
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
      <ol className="mt-2 flex flex-col">
        <Step done={steps.project} title="Ein Projekt anlegen">
          Unter{" "}
          <Link to="/projekte" search={{ neu: true }} className={linkClass}>
            Projekte
          </Link>
          , nach Firma, Produkten oder Beratung geordnet.
        </Step>
        <Step done={steps.task} title="Die erste Aufgabe schreiben">
          <button type="button" onClick={newTask} className={linkClass}>
            Neue Aufgabe
          </button>{" "}
          oder die Taste C. Überschrift reicht, der Rest ist freiwillig.
        </Step>
        <Step done={steps.team} title="Das Team dazuholen">
          Wer freigeschaltet ist, meldet sich mit der eigenen E-Mail-Adresse an
          und steht dann unter{" "}
          <Link to="/team" className={linkClass}>
            Team
          </Link>
          .
        </Step>
        <Step done={steps.agent} title="Einen Agent verbinden">
          Unter{" "}
          <Link to="/agents" className={linkClass}>
            Agents
          </Link>{" "}
          den Prompt kopieren und in Claude Code, Codex oder T3 Code einfügen.
        </Step>
      </ol>
      <p className="mt-1 border-t border-line pt-3 text-meta text-text-2">
        Für den Schreibtisch gibt es die{" "}
        <Link to="/desktop-app" className={linkClass}>
          Desktop-App
        </Link>
        {wikiOn && (wiki.data?.length ?? 0) > 0 ? (
          <>
            , und im{" "}
            <Link to="/wiki" className={linkClass}>
              Wiki
            </Link>{" "}
            steht schon, was das Team weiß.
          </>
        ) : (
          "."
        )}{" "}
        <span className="max-md:hidden">
          Alle Tasten zeigt <kbd className="font-mono">?</kbd>.
        </span>
      </p>
    </section>
  );
}
