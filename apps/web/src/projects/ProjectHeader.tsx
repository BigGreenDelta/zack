import { useQuery } from "@tanstack/react-query";
import { Link, useNavigate } from "@tanstack/react-router";
import { type CSSProperties, type ReactNode, useState } from "react";
import { errorText } from "../lib/api";
import { useAreaOn } from "../shell/areas";
import { useActors, useMe } from "../shell/data";
import { PageHeader } from "../shell/PageHeader";
import { terms, tierHint } from "../shell/terms";
import { type Project, type Side, sideLabel, tierLabel } from "../tasks/model";
import { ActorName, Avatar } from "../ui/Avatar";
import { Bead } from "../ui/Bead";
import { Button } from "../ui/Button";
import { cx } from "../ui/cx";
import { FieldMessage, Textarea } from "../ui/Input";
import { IconChevron, IconPencil } from "../ui/icons";
import { Menu } from "../ui/Menu";
import { Tooltip } from "../ui/Tooltip";
import { docsQuery } from "../wiki/actions";
import { useProjectActions } from "./data";
import { ProjectSettings } from "./ProjectSettings";
import { fade } from "./Stand";
import { ageDays, ago, freshness, sinceLabel } from "./time";

const STATUS_MAX = 600;

/** Sales | Produkt as a two-button toggle; pressing the active side clears it. */
function FocusToggle({ project }: { project: Project }) {
  const actions = useProjectActions();
  return (
    <fieldset className="flex items-center gap-2">
      <legend className="sr-only">Fokus</legend>
      <Tooltip content={terms.fokus}>
        <span className="text-meta text-text-2 max-sm:sr-only">Fokus</span>
      </Tooltip>
      <div className="segmented h-8 pointer-coarse:h-[38px]">
        {(["sales", "produkt"] as Side[]).map((side) => {
          const on = project.focus === side;
          return (
            <button
              key={side}
              type="button"
              aria-pressed={on}
              title={on ? "Fokus aufheben" : `Fokus auf ${sideLabel[side]}`}
              onClick={() => void actions.setFocus(project, on ? null : side)}
              className="segment px-3 outline-none focus-visible:outline-solid"
            >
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
export function StandCard({
  project,
  hue,
}: {
  project: Project;
  hue?: string;
}) {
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
      style={{ "--h": hue } as CSSProperties}
      className="glass-tile relative overflow-hidden rounded-[18px] px-5 pt-3.5 pb-4"
    >
      <span
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 bg-[radial-gradient(60%_120%_at_0%_0%,color-mix(in_oklab,var(--h)_22%,transparent),transparent_70%)]"
      />
      <div className="relative flex h-7 items-center gap-2">
        <Tooltip content={terms.stand}>
          <h2
            id="stand-heading"
            className="text-eyebrow font-semibold text-text-2"
          >
            Stand
          </h2>
        </Tooltip>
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
        <div className="relative mt-1">
          <Textarea
            autoFocus
            value={draft}
            aria-label="Stand des Projekts"
            aria-invalid={error ? true : undefined}
            placeholder="Was ist gerade der Stand? Kurz, für Menschen und Agents."
            onChange={(event) => {
              setDraft(event.target.value);
              setError(null);
            }}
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
            <Button size="sm" variant="primary" onClick={save}>
              Speichern
            </Button>
          </div>
        </div>
      ) : project.statusText && project.statusAt && state ? (
        <>
          <p
            className={cx(
              "relative mt-1 max-w-[68ch] text-lede whitespace-pre-line",
              state === "fresh" ? "text-text" : fade[state],
            )}
          >
            {project.statusText}
          </p>
          <p className="relative mt-2.5 flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1 text-meta text-text-3">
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
        <p className="relative mt-1 text-body text-text-2">
          Noch kein Stand. Ein, zwei Sätze, was gerade läuft, helfen jedem
          Agent.
        </p>
      )}
    </section>
  );
}

/**
 * The project page's header: the same PageHeader as every destination, so
 * the title never moves. The path and the open count sit in the meta line;
 * focus and settings at the top right.
 */
export function ProjectHeader({
  project,
  parent,
  open,
  hue,
  tabs,
}: {
  project: Project;
  parent?: Project;
  open: number;
  /** The project's bead hue. */
  hue?: string;
  tabs?: ReactNode;
}) {
  const [editing, setEditing] = useState(false);
  return (
    <>
      <PageHeader
        title={project.name}
        meta={
          <span className="flex min-w-0 flex-wrap items-center gap-x-1.5 gap-y-1">
            <Bead hue={hue} size={10} className="mr-1" />
            <Tooltip content={tierHint[project.tier]}>
              <Link
                to="/projekte"
                className="rounded-[4px] outline-none hover-fine:text-text focus-visible:outline-solid"
              >
                {tierLabel[project.tier]}
              </Link>
            </Tooltip>
            {parent && (
              <>
                <IconChevron size={12} className="text-text-3" />
                <Link
                  to="/projekte/$slug"
                  params={{ slug: parent.slug }}
                  className="truncate rounded-[4px] outline-none hover-fine:text-text focus-visible:outline-solid"
                >
                  {parent.name}
                </Link>
              </>
            )}
            <span className="px-1 text-text-3">·</span>
            <span className="tabular">
              {open === 0 ? "Nichts offen" : `${open} offen`}
            </span>
            <ProjectDocs project={project} />
          </span>
        }
        actions={
          <>
            {project.tier === "produkt" && <FocusToggle project={project} />}
            <Button
              icon={<IconPencil size={14} />}
              onClick={() => setEditing(true)}
              aria-label={`${project.name} bearbeiten`}
              className="max-sm:aspect-square max-sm:px-0 max-sm:[&>span]:sr-only"
            >
              <span>Bearbeiten</span>
            </Button>
          </>
        }
        tabs={tabs}
      />
      <ProjectSettings
        project={project}
        open={editing}
        onOpenChange={setEditing}
      />
    </>
  );
}

/** The project's wiki documents, one click from its page. */
function ProjectDocs({ project }: { project: Project }) {
  const navigate = useNavigate();
  const wiki = useAreaOn("wiki");
  const docs = (useQuery({ ...docsQuery, enabled: wiki }).data ?? []).filter(
    (doc) => doc.project === project.slug && !doc.archivedAt,
  );
  if (!wiki || docs.length === 0) return null;
  const link =
    "rounded-[4px] outline-none hover-fine:text-text hover-fine:underline underline-offset-4 focus-visible:outline-solid";
  const [first] = docs;
  return (
    <>
      <span className="px-1 text-text-3">·</span>
      {docs.length === 1 && first ? (
        <Link to="/wiki/$slug" params={{ slug: first.slug }} className={link}>
          Dokument: {first.title}
        </Link>
      ) : (
        <Menu
          align="start"
          label={`Dokumente zu ${project.name}`}
          trigger={
            <button type="button" className={cx("tabular", link)}>
              {docs.length} Dokumente
            </button>
          }
          items={docs.map((doc) => ({
            label: doc.title,
            onSelect: () =>
              void navigate({ to: "/wiki/$slug", params: { slug: doc.slug } }),
          }))}
        />
      )}
    </>
  );
}
