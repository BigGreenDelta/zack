import { useQuery } from "@tanstack/react-query";
import { Link } from "@tanstack/react-router";
import { type ReactNode, useEffect, useState } from "react";
import { opQuery } from "../lib/api";
import { StateRing } from "../ui/StateRing";
import { useActors, useProjects } from "./data";
import { useNewTask } from "./new-task";

const anyTask = opQuery("task.list", {
  statuses: ["draft", "backlog", "todo", "doing", "review", "done"],
  limit: 1,
});
const docs = opQuery("doc.list", { limit: 1 });
const DISMISSED = "zack.firstSteps";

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
  const wiki = useQuery(docs);
  const newTask = useNewTask();
  const [dismissed, setDismissed] = useState(true);
  useEffect(() => {
    try {
      setDismissed(localStorage.getItem(DISMISSED) === "1");
    } catch {
      setDismissed(false);
    }
  }, []);
  if (!tasks.data || !wiki.data) return null;
  const steps = {
    project: projects.length > 0,
    task: tasks.data.length > 0,
    team: humans.length > 1,
    agent: agents.length > 0,
  };
  const all = Object.values(steps).every(Boolean);
  if (dismissed || all) return null;
  const hide = () => {
    setDismissed(true);
    try {
      localStorage.setItem(DISMISSED, "1");
    } catch {
      // Private mode: it stays hidden for this visit.
    }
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
        {wiki.data.length > 0 ? (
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
