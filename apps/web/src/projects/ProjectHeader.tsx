import { Link } from "@tanstack/react-router";
import { useState } from "react";
import { errorText } from "../lib/api";
import { useActors, useMe } from "../shell/data";
import { useShell } from "../shell/shell-state";
import { type Project, type Side, sideLabel, tierLabel } from "../tasks/model";
import { ActorName, Avatar } from "../ui/Avatar";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage, Textarea } from "../ui/Input";
import { IconChevron, IconPlus } from "../ui/icons";
import { MetalFill } from "../ui/Metal";
import { useProjectActions } from "./data";
import { fade } from "./Stand";
import { ageDays, ago, freshness, sinceLabel } from "./time";

const STATUS_MAX = 600;

/** Sales | Produkt as a two-button toggle; pressing the active side clears it. */
function FocusToggle({ project }: { project: Project }) {
  const actions = useProjectActions();
  return (
    <fieldset className="flex items-center gap-2">
      <legend className="sr-only">Fokus</legend>
      <span className="text-meta text-text-3">Fokus</span>
      <div className="flex items-center rounded-full border border-line-strong p-0.5">
        {(["sales", "produkt"] as Side[]).map((side) => {
          const on = project.focus === side;
          return (
            <button
              key={side}
              type="button"
              aria-pressed={on}
              title={on ? "Fokus aufheben" : `Fokus auf ${sideLabel[side]}`}
              onClick={() => void actions.setFocus(project, on ? null : side)}
              className={cx(
                "press flex h-6 items-center gap-1.5 rounded-full px-2.5 text-meta outline-none transition-colors duration-150 focus-visible:ring-2 focus-visible:ring-chrome/50",
                on
                  ? "bg-white/[0.08] text-text"
                  : "text-text-3 hover-fine:text-text-2",
              )}
            >
              <MetalFill
                kind={side === "sales" ? "rose" : "gunmetal"}
                className={cx(
                  "size-1.5 rounded-full transition-opacity duration-150",
                  !on && "opacity-40",
                )}
              />
              {sideLabel[side]}
            </button>
          );
        })}
      </div>
    </fieldset>
  );
}

/**
 * "Stand": the short, current state every agent reads before working.
 * Shows who set it and when; old text fades and says how old it is.
 */
export function StandCard({ project }: { project: Project }) {
  const actions = useProjectActions();
  const actors = useActors();
  const me = useMe();
  const [draft, setDraft] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const author = project.statusBy
    ? actors.byId.get(project.statusBy)
    : undefined;
  const state = project.statusAt ? freshness(project.statusAt) : null;
  const editing = draft !== null;

  const save = () => {
    if (draft === null) return;
    const text = draft.trim();
    if (text === (project.statusText ?? "")) return setDraft(null);
    setError(null);
    setDraft(null);
    actions.setStatus(project, text, me.id).catch((failure) => {
      setDraft(text);
      setError(errorText(failure));
    });
  };

  return (
    <section
      aria-labelledby="stand-heading"
      className="rounded-card border border-line px-4 pt-3 pb-3.5"
    >
      <div className="flex h-7 items-center gap-2">
        <h2
          id="stand-heading"
          className="text-eyebrow font-medium uppercase text-text-3"
        >
          Stand
        </h2>
        {!editing && (
          <Button
            variant="ghost"
            size="sm"
            className="-mr-2 ml-auto"
            onClick={() => setDraft(project.statusText ?? "")}
          >
            {project.statusText ? "Aktualisieren" : "Stand setzen"}
          </Button>
        )}
      </div>
      {editing ? (
        <div className="mt-1">
          <Textarea
            autoFocus
            value={draft}
            aria-label="Stand des Projekts"
            aria-invalid={error ? true : undefined}
            placeholder="Was ist gerade der Stand? Kurz, für Menschen und Agents."
            onChange={(event) => setDraft(event.target.value)}
            onFocus={(event) =>
              event.currentTarget.setSelectionRange(
                event.currentTarget.value.length,
                event.currentTarget.value.length,
              )
            }
            onKeyDown={(event) => {
              if (event.key === "Enter" && !event.shiftKey) {
                event.preventDefault();
                save();
              }
              if (event.key === "Escape") {
                event.preventDefault();
                event.stopPropagation();
                setError(null);
                setDraft(null);
              }
            }}
            className="min-h-[88px] text-body"
          />
          <FieldMessage>{error}</FieldMessage>
          <div className="mt-2 flex items-center gap-2">
            <span
              className={cx(
                "text-meta tabular",
                draft.length > STATUS_MAX ? "text-danger" : "text-text-3",
              )}
            >
              {draft.length}/{STATUS_MAX}
            </span>
            <span className="text-meta text-text-3 max-sm:hidden">
              · Enter speichert, Shift+Enter neue Zeile
            </span>
            <Button
              size="sm"
              variant="ghost"
              className="ml-auto"
              onClick={() => {
                setError(null);
                setDraft(null);
              }}
            >
              Abbrechen
            </Button>
            <Button size="sm" onClick={save}>
              Speichern
            </Button>
          </div>
        </div>
      ) : project.statusText && project.statusAt && state ? (
        <>
          <p
            className={cx(
              "mt-1 max-w-[68ch] text-body whitespace-pre-line",
              state === "fresh" ? "text-text" : fade[state],
            )}
          >
            {project.statusText}
          </p>
          <p className="mt-2 flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 text-meta text-text-3">
            {author && (
              <Avatar actor={author} size="xs" me={author.id === me.id} />
            )}
            {author && <ActorName actor={author} className="text-text-2" />}
            {author && <span aria-hidden="true">·</span>}
            <time dateTime={project.statusAt} suppressHydrationWarning>
              {ago(project.statusAt)}
            </time>
            {state === "stale" && (
              <span className="text-text-2">
                · Seit {sinceLabel(ageDays(project.statusAt))} nicht
                aktualisiert
              </span>
            )}
          </p>
        </>
      ) : (
        <p className="mt-1 text-body text-text-3">
          Noch kein Stand. Ein, zwei Sätze, was gerade läuft, helfen jedem
          Agent.
        </p>
      )}
    </section>
  );
}

/** Breadcrumb, name, focus and the new-task action of a project page. */
export function ProjectHeader({
  project,
  parent,
  open,
}: {
  project: Project;
  parent?: Project;
  open: number;
}) {
  const { openComposer } = useShell();
  return (
    <header className="pt-8 pb-5 max-sm:pt-5">
      <nav
        aria-label="Pfad"
        className="flex min-w-0 items-center gap-1 text-meta text-text-3"
      >
        <Link
          to="/projekte"
          className="rounded-[4px] outline-none hover-fine:text-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50"
        >
          {tierLabel[project.tier]}
        </Link>
        {parent && (
          <>
            <IconChevron size={12} className="-rotate-90" />
            <Link
              to="/projekte/$slug"
              params={{ slug: parent.slug }}
              className="truncate rounded-[4px] outline-none hover-fine:text-text-2 focus-visible:ring-2 focus-visible:ring-chrome/50"
            >
              {parent.name}
            </Link>
          </>
        )}
      </nav>
      <div className="mt-1 flex items-end gap-4">
        <h1 className="min-w-0 flex-1 text-page font-medium break-words">
          {project.name}
        </h1>
        <Button
          icon={<IconPlus size={14} />}
          shortcut="newTask"
          onClick={() =>
            openComposer({ project: project.slug, side: project.focus })
          }
          className="max-sm:hidden"
        >
          Neue Aufgabe
        </Button>
      </div>
      <div className="mt-3 flex flex-wrap items-center gap-x-4 gap-y-2">
        {project.tier === "produkt" && <FocusToggle project={project} />}
        <span className="text-meta text-text-2 tabular">
          {open === 0 ? "Nichts offen" : `${open} offen`}
        </span>
      </div>
    </header>
  );
}
